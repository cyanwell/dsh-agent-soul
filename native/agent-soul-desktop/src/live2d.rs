use crate::config::{discover_assets, AssetManifest};
use crate::galaxy::GalaxyDimension;
use crate::models::{AvatarInfo, AvatarsListResponse};
use crate::theme::palette;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{
    pos2, vec2, Align2, Color32, ColorImage, CornerRadius, FontId, Painter, Pos2, Rect, Sense,
    Shape, Stroke, StrokeKind, TextureHandle, TextureId, TextureOptions, Ui, Vec2,
};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::path::Path;

/// 形象条目类型别名（直接对齐 `models::AvatarInfo`）
#[allow(dead_code)]
pub type AvatarEntry = AvatarInfo;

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
            Self::Idle => "月曜星辉已就位，随时听候调度。",
            Self::Happy => "太好了，今天也一起稳稳推进吧。",
            Self::Think => "嗯……让我梳理一下记忆图谱里的线索。",
            Self::Focus => "进入专注模式，六层核心指标实时盯守中。",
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

/// 5 套多阶段连贯编舞序列
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChoreographyId {
    ButterflyCall,   // 蝶讯唤起
    HeadPatCombo,    // 摸头连击
    SixLayerPatrol,  // 六层巡检
    MemoryEmerge,    // 主动记忆涌现
    MoonlightCruise, // 月夜巡航
}

impl ChoreographyId {
    pub const ALL: [Self; 5] = [
        Self::ButterflyCall,
        Self::HeadPatCombo,
        Self::SixLayerPatrol,
        Self::MemoryEmerge,
        Self::MoonlightCruise,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::ButterflyCall => "蝶讯唤起",
            Self::HeadPatCombo => "摸头连击",
            Self::SixLayerPatrol => "六层巡检",
            Self::MemoryEmerge => "主动记忆涌现",
            Self::MoonlightCruise => "月夜巡航",
        }
    }

    pub fn accent_color(self) -> Color32 {
        match self {
            Self::ButterflyCall => palette::ICE_BLUE,
            Self::HeadPatCombo => Color32::from_rgb(0xFB, 0x71, 0x85),
            Self::SixLayerPatrol => palette::NEON_CYAN,
            Self::MemoryEmerge => palette::VIOLET,
            Self::MoonlightCruise => Color32::from_rgb(0x81, 0x8C, 0xF8),
        }
    }

    fn steps(self) -> &'static [ChoreoStep] {
        match self {
            Self::ButterflyCall => &[
                ChoreoStep {
                    action: Live2DAction::Focus,
                    duration: 0.95,
                    speech: "星辉蓄能……正在校准联邦晶蝶频道。",
                    burst: ChoreoBurst::PulseRing,
                    yaw_impulse: -0.6,
                    roll_impulse: -0.35,
                    bounce_impulse: 0.45,
                },
                ChoreoStep {
                    action: Live2DAction::Butterfly,
                    duration: 2.35,
                    speech: "蓝紫双螺旋晶蝶展翼——全域讯息同步中！",
                    burst: ChoreoBurst::DoubleHelix,
                    yaw_impulse: 0.85,
                    roll_impulse: 0.55,
                    bounce_impulse: 1.15,
                },
                ChoreoStep {
                    action: Live2DAction::Happy,
                    duration: 1.75,
                    speech: "蝶讯已顺利送达，各节点星桥畅通。",
                    burst: ChoreoBurst::Stardust,
                    yaw_impulse: 0.2,
                    roll_impulse: -0.45,
                    bounce_impulse: 0.8,
                },
            ],
            Self::HeadPatCombo => &[
                ChoreoStep {
                    action: Live2DAction::Happy,
                    duration: 1.25,
                    speech: "唔……突然摸头会有点害羞的啦。",
                    burst: ChoreoBurst::Hearts,
                    yaw_impulse: 0.3,
                    roll_impulse: 1.4,
                    bounce_impulse: 1.25,
                },
                ChoreoStep {
                    action: Live2DAction::Happy,
                    duration: 1.35,
                    speech: "星辉暖暖的……收到你的鼓励，继续加油！",
                    burst: ChoreoBurst::HeartsBlink,
                    yaw_impulse: -0.35,
                    roll_impulse: -1.1,
                    bounce_impulse: 0.75,
                },
                ChoreoStep {
                    action: Live2DAction::Idle,
                    duration: 1.30,
                    speech: "好啦，重新整理心情，继续为你护航。",
                    burst: ChoreoBurst::Stardust,
                    yaw_impulse: 0.0,
                    roll_impulse: 0.2,
                    bounce_impulse: 0.35,
                },
            ],
            Self::SixLayerPatrol => &[
                ChoreoStep {
                    action: Live2DAction::Think,
                    duration: 1.35,
                    speech: "正在逐层审视 ECHO 记忆、体征与能力脉络。",
                    burst: ChoreoBurst::PulseRing,
                    yaw_impulse: -0.75,
                    roll_impulse: -0.5,
                    bounce_impulse: 0.35,
                },
                ChoreoStep {
                    action: Live2DAction::Focus,
                    duration: 1.45,
                    speech: "双核自愈与宿主管线锁定校验完成。",
                    burst: ChoreoBurst::PulseRing,
                    yaw_impulse: 0.75,
                    roll_impulse: 0.2,
                    bounce_impulse: 0.55,
                },
                ChoreoStep {
                    action: Live2DAction::Butterfly,
                    duration: 1.90,
                    speech: "六层巡检完毕，所有轨道平稳运行！",
                    burst: ChoreoBurst::DoubleHelix,
                    yaw_impulse: 0.15,
                    roll_impulse: 0.35,
                    bounce_impulse: 0.9,
                },
            ],
            Self::MemoryEmerge => &[
                ChoreoStep {
                    action: Live2DAction::Alert,
                    duration: 0.95,
                    speech: "捕捉到隐马尔可夫图谱脉冲信号！",
                    burst: ChoreoBurst::PulseRing,
                    yaw_impulse: -0.5,
                    roll_impulse: -0.4,
                    bounce_impulse: 1.1,
                },
                ChoreoStep {
                    action: Live2DAction::Think,
                    duration: 1.45,
                    speech: "沿着高权记忆节点回溯关联上下文……",
                    burst: ChoreoBurst::Stardust,
                    yaw_impulse: 0.65,
                    roll_impulse: 0.55,
                    bounce_impulse: 0.4,
                },
                ChoreoStep {
                    action: Live2DAction::Butterfly,
                    duration: 1.95,
                    speech: "主动记忆已点亮，线索已推送至主视野。",
                    burst: ChoreoBurst::DoubleHelix,
                    yaw_impulse: 0.0,
                    roll_impulse: -0.25,
                    bounce_impulse: 0.85,
                },
            ],
            Self::MoonlightCruise => &[
                ChoreoStep {
                    action: Live2DAction::Idle,
                    duration: 1.50,
                    speech: "星海静谧，呼吸与深空频率同步中。",
                    burst: ChoreoBurst::Stardust,
                    yaw_impulse: 0.25,
                    roll_impulse: 0.2,
                    bounce_impulse: 0.25,
                },
                ChoreoStep {
                    action: Live2DAction::Think,
                    duration: 1.55,
                    speech: "整理今日墨录残片，归档进长期星河。",
                    burst: ChoreoBurst::PulseRing,
                    yaw_impulse: -0.4,
                    roll_impulse: -0.35,
                    bounce_impulse: 0.2,
                },
                ChoreoStep {
                    action: Live2DAction::Sleepy,
                    duration: 2.30,
                    speech: "进入月夜低耗巡航……有事轻唤我即可。",
                    burst: ChoreoBurst::Stardust,
                    yaw_impulse: 0.0,
                    roll_impulse: 0.4,
                    bounce_impulse: -0.25,
                },
            ],
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum ChoreoBurst {
    PulseRing,
    DoubleHelix,
    Hearts,
    HeartsBlink,
    Stardust,
}

#[derive(Debug, Clone, Copy)]
struct ChoreoStep {
    action: Live2DAction,
    duration: f32,
    speech: &'static str,
    burst: ChoreoBurst,
    yaw_impulse: f32,
    roll_impulse: f32,
    bounce_impulse: f32,
}

#[derive(Debug, Clone)]
struct ActiveChoreography {
    id: ChoreographyId,
    step_idx: usize,
    step_elapsed: f32,
    total_elapsed: f32,
    total_duration: f32,
    origin: Pos2,
}

/// 二阶阻尼弹簧物理节点：`acc = k * (target - pos) - d * vel`
#[derive(Debug, Clone, Copy)]
pub struct SpringNode {
    pub pos: f32,
    pub vel: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl SpringNode {
    pub fn new(stiffness: f32, damping: f32) -> Self {
        Self {
            pos: 0.0,
            vel: 0.0,
            stiffness,
            damping,
        }
    }

    pub fn step(&mut self, target: f32, dt: f32) {
        let acc = self.stiffness * (target - self.pos) - self.damping * self.vel;
        self.vel += acc * dt;
        self.pos += self.vel * dt;
    }

    pub fn impulse(&mut self, dv: f32) {
        self.vel += dv;
    }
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

#[derive(Debug, Clone)]
struct StagePulseRing {
    age: f32,
    max_age: f32,
    color: Color32,
}

/// 纯逻辑 Live2D 物理/动作/编舞/粒子状态机（无 GPU 依赖，100% 兼容 --self-check 与全部单测）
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

    // 7 节点二级耦合阻尼弹簧物理引擎
    pub head_yaw: SpringNode,
    pub head_pitch: SpringNode,
    pub head_roll: SpringNode,
    pub body_sway: SpringNode,
    pub breath_depth: SpringNode,
    pub hair_lag: SpringNode,
    pub skirt_lag: SpringNode,

    // 编舞与一镜到底联动状态
    choreo: Option<ActiveChoreography>,
    show_choreo_bar: bool,
    show_hotspot_hints: bool,
    double_helix_until: f32,
    speech_shown_at: f32,
    last_focused_dim: Option<GalaxyDimension>,
    focus_shift: f32,
    aura_rgb: [f32; 3],
    pulse_rings: Vec<StagePulseRing>,
    particles: Vec<StageParticle>,
    orbiters: Vec<OrbitButterfly>,
    rng_state: u64,

    // 角色形象切换浮窗状态（对齐 /api/avatars，供 main.rs 异步切换形象与重载立绘纹理）
    pub avatar_picker_open: bool,
    pub available_avatars: Vec<AvatarInfo>,
    pub active_avatar_id: String,
    #[allow(dead_code)]
    pub pending_select_avatar: Option<String>,
}

impl Default for Live2DState {
    fn default() -> Self {
        let mut orbiters = Vec::new();
        for i in 0..8 {
            let fi = i as f32;
            orbiters.push(OrbitButterfly {
                angle: (fi / 8.0) * TAU,
                radius: 0.25 + (i % 4) as f32 * 0.058,
                y_bias: -0.22 + (i % 4) as f32 * 0.13,
                speed: 0.24 + (i % 3) as f32 * 0.09,
                size: 5.8 + (i % 3) as f32 * 1.9,
                flap_phase: fi * 1.37,
                color: match i % 3 {
                    0 => palette::ICE_BLUE,
                    1 => palette::VIOLET,
                    _ => palette::NEON_CYAN,
                },
            });
        }
        let base_aura = Live2DAction::Idle.aura_color();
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

            // 差异化刚度与阻尼，形成头部敏捷、发梢与裙摆飘逸滞后的真实二级物理层次
            head_yaw: SpringNode::new(48.0, 9.8),
            head_pitch: SpringNode::new(46.0, 9.5),
            head_roll: SpringNode::new(36.0, 6.8),
            body_sway: SpringNode::new(22.0, 6.2),
            breath_depth: SpringNode::new(28.0, 7.6),
            hair_lag: SpringNode::new(19.0, 4.1),
            skirt_lag: SpringNode::new(15.0, 3.6),

            choreo: None,
            show_choreo_bar: true,
            show_hotspot_hints: false,
            double_helix_until: 0.0,
            speech_shown_at: 0.0,
            last_focused_dim: None,
            focus_shift: 0.0,
            aura_rgb: [base_aura.r() as f32, base_aura.g() as f32, base_aura.b() as f32],
            pulse_rings: Vec::new(),
            particles: Vec::new(),
            orbiters,
            rng_state: 0x9E37_79B9_7F4A_7C15,

            avatar_picker_open: false,
            available_avatars: Vec::new(),
            active_avatar_id: "default".to_string(),
            pending_select_avatar: None,
        }
    }
}

impl Live2DState {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::default()
    }

    /// 同步 `/api/avatars` 返回的可用形象列表与当前激活形象 ID。
    #[allow(dead_code)]
    pub fn apply_avatars_list(&mut self, resp: &AvatarsListResponse) {
        if !resp.avatars.is_empty() {
            self.available_avatars = resp.avatars.clone();
        }
        if !resp.active_id.trim().is_empty() {
            self.active_avatar_id = resp.active_id.clone();
        }
    }

    /// 取出用户在形象选择浮窗中选中的待切换形象 ID，供 `main.rs` 触发 `api.select_avatar`。
    #[allow(dead_code)]
    pub fn take_pending_avatar_select(&mut self) -> Option<String> {
        self.pending_select_avatar.take()
    }

    fn next_rand(&mut self) -> f32 {
        let mut x = self.rng_state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng_state = x;
        let v = x.wrapping_mul(0x2545_F491_4F6C_DD1D);
        ((v >> 40) as f32) / ((1u32 << 24) as f32)
    }

    pub fn set_action(&mut self, next: Live2DAction) {
        // 手动切动作时停止自动编舞，避免覆盖用户选择
        self.choreo = None;
        self.apply_action_internal(next, Some(next.default_speech()), 3.4);
    }

    #[allow(dead_code)]
    pub fn trigger_action(&mut self, next: Live2DAction) {
        self.set_action(next);
    }

    fn apply_action_internal(
        &mut self,
        next: Live2DAction,
        speech: Option<&str>,
        speech_dur: f32,
    ) {
        if self.action != next {
            self.prev_action = self.action;
            self.action = next;
            self.action_blend = 0.0;
            // 切换姿态瞬间给予柔和的物理微冲量与光波环
            self.bounce_vel += 0.55;
            self.head_roll.impulse(if next == Live2DAction::Think { -0.65 } else { 0.45 });
            self.pulse_rings.push(StagePulseRing {
                age: 0.0,
                max_age: 1.05,
                color: next.aura_color(),
            });
        }
        if next == Live2DAction::Butterfly {
            self.butterfly_storm_until = self.elapsed + 4.8;
            self.double_helix_until = self.elapsed + 4.8;
        }
        if let Some(txt) = speech {
            self.speak(txt, speech_dur);
        }
    }

    pub fn speak(&mut self, text: impl Into<String>, duration_sec: f32) {
        let dur = duration_sec.max(1.2);
        self.talk_until = self.talk_until.max(self.elapsed + dur.min(2.6));
        self.speech_shown_at = self.elapsed;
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
                self.pat_vel += dir * 2.4;
                self.bounce_vel += 1.65;
                self.head_roll.impulse(dir * 2.1);
                self.head_pitch.impulse(0.95);
                self.hair_lag.impulse(-dir * 1.6);
                self.blush_alpha = 1.0;
                self.blink_phase = 0.001;
                self.spawn_pat_particles(origin);
                let lines = [
                    "唔……突然摸头会有点害羞的啦。",
                    "头顶信号良好，今天也要一起加油！",
                    "星辉有点发烫呢……收到你的鼓励啦。",
                ];
                let idx = (self.pat_count as usize) % lines.len();
                self.speak(lines[idx], 3.4);
                // 连续摸头 2 次及以上自动衔接「摸头连击」多阶段编舞
                if self.pat_count >= 2 {
                    self.start_choreography(ChoreographyId::HeadPatCombo, origin);
                    self.blush_alpha = 1.0;
                }
            }
            HotspotZone::HairpinButterfly => {
                self.butterfly_count += 1;
                self.butterfly_storm_until = self.elapsed + 5.2;
                self.double_helix_until = self.elapsed + 5.4;
                self.pat_vel -= 1.15;
                self.bounce_vel += 0.95;
                self.head_yaw.impulse(-1.2);
                self.hair_lag.impulse(1.8);
                self.spawn_butterfly_burst(origin, 16);
                self.set_action(Live2DAction::Butterfly);
                self.speak("蓝紫晶蝶发饰共鸣中——双螺旋群蝶正环绕传讯！", 4.0);
            }
            HotspotZone::Body => {
                self.bounce_vel += 0.72;
                self.body_sway.impulse(if self.look_x >= 0.0 { 0.85 } else { -0.85 });
                self.skirt_lag.impulse(1.1);
                self.spawn_stardust(origin, 10);
                self.speak("我在认真值守呢，点击底部姿态条或左下剧情连招即可编舞。", 3.2);
            }
        }
    }

    #[allow(dead_code)]
    pub fn handle_hotspot_click(&mut self, zone: HotspotZone, origin: Pos2) {
        self.trigger_hotspot(zone, origin);
    }

    /// 启动 5 套多阶段连贯编舞序列之一
    pub fn start_choreography(&mut self, id: ChoreographyId, origin: Pos2) {
        let steps = id.steps();
        let total_duration: f32 = steps.iter().map(|s| s.duration).sum();
        self.choreo = Some(ActiveChoreography {
            id,
            step_idx: 0,
            step_elapsed: 0.0,
            total_elapsed: 0.0,
            total_duration: total_duration.max(0.5),
            origin,
        });
        if let Some(first) = steps.first() {
            self.enter_choreo_step(*first, origin);
        }
    }

    fn enter_choreo_step(&mut self, step: ChoreoStep, origin: Pos2) {
        self.apply_action_internal(step.action, Some(step.speech), step.duration + 0.6);
        self.head_yaw.impulse(step.yaw_impulse);
        self.head_roll.impulse(step.roll_impulse);
        self.bounce_vel += step.bounce_impulse;
        self.hair_lag.impulse(-step.yaw_impulse * 0.9);
        self.skirt_lag.impulse(step.roll_impulse * 0.7);

        match step.burst {
            ChoreoBurst::PulseRing => {
                self.pulse_rings.push(StagePulseRing {
                    age: 0.0,
                    max_age: 1.2,
                    color: step.action.aura_color(),
                });
                self.spawn_stardust(origin, 8);
            }
            ChoreoBurst::DoubleHelix => {
                self.butterfly_storm_until = self.elapsed + step.duration + 1.8;
                self.double_helix_until = self.elapsed + step.duration + 2.0;
                self.spawn_butterfly_burst(origin, 16);
            }
            ChoreoBurst::Hearts => {
                self.blush_alpha = 1.0;
                self.spawn_pat_particles(origin);
            }
            ChoreoBurst::HeartsBlink => {
                self.blush_alpha = 0.92;
                self.blink_phase = 0.001;
                self.spawn_pat_particles(origin);
            }
            ChoreoBurst::Stardust => {
                self.spawn_stardust(origin, 12);
            }
        }
    }

    pub fn active_choreography(&self) -> Option<(ChoreographyId, usize, usize, f32)> {
        self.choreo.as_ref().map(|c| {
            let total_steps = c.id.steps().len();
            let progress = (c.total_elapsed / c.total_duration).clamp(0.0, 1.0);
            (c.id, c.step_idx + 1, total_steps, progress)
        })
    }

    pub fn spawn_pat_particles(&mut self, origin: Pos2) {
        for i in 0..15 {
            let angle = -std::f32::consts::FRAC_PI_2 + (self.next_rand() - 0.5) * 1.9;
            let spd = 48.0 + self.next_rand() * 88.0;
            let is_heart = i % 2 == 0;
            let x = origin.x + (self.next_rand() - 0.5) * 44.0;
            let y = origin.y + (self.next_rand() - 0.5) * 20.0;
            let max_age = 1.3 + self.next_rand() * 0.95;
            let size = if is_heart {
                7.2 + self.next_rand() * 4.5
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
                vy: angle.sin() * spd - 18.0,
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
            let spd = 44.0 + self.next_rand() * 98.0;
            let x = origin.x + (self.next_rand() - 0.5) * 28.0;
            let y = origin.y + (self.next_rand() - 0.5) * 24.0;
            let max_age = 2.1 + self.next_rand() * 1.4;
            let size = 6.6 + self.next_rand() * 4.6;
            let phase = self.next_rand() * TAU;
            self.particles.push(StageParticle {
                kind: ParticleKind::Butterfly,
                x,
                y,
                vx: a.cos() * spd,
                vy: a.sin() * spd - 38.0,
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
        for i in 0..count {
            let a = self.next_rand() * TAU;
            let spd = 28.0 + self.next_rand() * 64.0;
            let max_age = 1.05 + self.next_rand() * 0.85;
            let size = 2.4 + self.next_rand() * 2.6;
            let phase = self.next_rand() * TAU;
            let sx = origin.x + (self.next_rand() - 0.5) * 32.0;
            let sy = origin.y + (self.next_rand() - 0.5) * 26.0;
            self.particles.push(StageParticle {
                kind: ParticleKind::Stardust,
                x: sx,
                y: sy,
                vx: a.cos() * spd,
                vy: a.sin() * spd - 14.0,
                age: 0.0,
                max_age,
                size,
                phase,
                color: if i % 2 == 0 {
                    palette::ICE_BLUE
                } else {
                    palette::NEON_CYAN
                },
            });
        }
    }

    pub fn active_particle_count(&self) -> usize {
        self.particles.len()
    }

    /// 兼容别名：步进物理状态机
    #[allow(dead_code)]
    pub fn step(&mut self, dt_raw: f32) {
        self.tick(dt_raw);
    }

    /// 按帧步进 7 节点二级耦合弹簧物理、300ms 交叉淡入淡出、多阶段编舞、眨眼、口型与粒子。
    pub fn tick(&mut self, dt_raw: f32) {
        let dt = dt_raw.clamp(0.001, 0.05);
        self.elapsed += dt;

        // 1. 多阶段编舞自动推进
        let mut next_step_to_enter: Option<(ChoreoStep, Pos2)> = None;
        let mut choreo_finished = false;
        if let Some(c) = &mut self.choreo {
            c.step_elapsed += dt;
            c.total_elapsed += dt;
            let steps = c.id.steps();
            if let Some(cur) = steps.get(c.step_idx) {
                if c.step_elapsed >= cur.duration {
                    c.step_elapsed -= cur.duration;
                    c.step_idx += 1;
                    if let Some(nxt) = steps.get(c.step_idx) {
                        next_step_to_enter = Some((*nxt, c.origin));
                    } else {
                        choreo_finished = true;
                    }
                }
            } else {
                choreo_finished = true;
            }
        }
        if choreo_finished {
            self.choreo = None;
        }
        if let Some((step, origin)) = next_step_to_enter {
            self.enter_choreo_step(step, origin);
        }

        // 2. 300ms 光学交叉淡入淡出（0.30s 完成 0.0 -> 1.0）
        if self.action_blend < 1.0 {
            self.action_blend = (self.action_blend + dt / 0.30).min(1.0);
        }

        // 3. 视线平滑追踪
        let follow = 1.0 - (-dt * 8.5).exp();
        self.look_x += (self.target_look_x - self.look_x) * follow;
        self.look_y += (self.target_look_y - self.look_y) * follow;

        // 4. 经典摸头歪头 & 弹性轻弹弹簧（保持外部字段读取兼容）
        let acc_pat = -34.0 * self.pat_tilt - 6.2 * self.pat_vel;
        self.pat_vel += acc_pat * dt;
        self.pat_tilt += self.pat_vel * dt;

        let acc_b = -42.0 * self.bounce - 7.4 * self.bounce_vel;
        self.bounce_vel += acc_b * dt;
        self.bounce += self.bounce_vel * dt;

        // 5. 7 节点二级耦合阻尼弹簧物理系统
        let (breath_freq, breath_amp, pose_roll, pose_pitch, sway_amp) = match self.action {
            Live2DAction::Idle => (1.55, 1.0, 0.0, 0.0, 0.55),
            Live2DAction::Happy => (2.15, 1.15, 0.16, -0.08, 0.85),
            Live2DAction::Think => (1.30, 0.90, -0.24, 0.14, 0.35),
            Live2DAction::Focus => (1.75, 0.78, 0.04, -0.05, 0.25),
            Live2DAction::Butterfly => (2.05, 1.18, 0.12, -0.10, 0.92),
            Live2DAction::Alert => (2.80, 1.25, -0.10, -0.12, 0.38),
            Live2DAction::Sleepy => (0.95, 1.35, 0.22, 0.24, 0.32),
        };

        let t = self.elapsed;
        let target_breath = (t * breath_freq).sin() * breath_amp
            + (t * breath_freq * 0.5 + 0.6).sin() * 0.22 * breath_amp;
        let target_sway = (t * 0.88).sin() * sway_amp
            + (t * 0.41 + 1.2).cos() * 0.22 * sway_amp
            + self.look_x * 0.42;
        let target_yaw = self.look_x * 0.95 + (t * 0.62).sin() * 0.14;
        let target_pitch = self.look_y * 0.85 + pose_pitch + target_breath * 0.08;
        let target_roll = pose_roll
            + self.pat_tilt * 1.15
            + self.look_x * 0.18
            + (t * 0.74 + 0.4).sin() * 0.12;

        // 一级躯干与头部弹簧
        self.breath_depth.step(target_breath, dt);
        self.body_sway.step(target_sway, dt);
        self.head_yaw.step(target_yaw, dt);
        self.head_pitch.step(target_pitch, dt);
        self.head_roll.step(target_roll, dt);

        // 二级耦合惯性滞后（发梢与裙摆追随一级骨骼位移与速度反冲）
        let target_hair = self.head_yaw.pos * 0.62
            + self.head_roll.pos * 0.85
            + self.body_sway.pos * 0.45
            - self.head_yaw.vel * 0.045;
        let target_skirt = self.body_sway.pos * 0.95
            - self.body_sway.vel * 0.06
            + self.bounce * 0.42;
        self.hair_lag.step(target_hair, dt);
        self.skirt_lag.step(target_skirt, dt);

        // 6. 腮红渐褪
        if self.blush_alpha > 0.0 {
            self.blush_alpha = (self.blush_alpha - dt * 0.32).max(0.0);
        }

        // 7. 自动眨眼（Sleepy 状态柔和半闭眼）
        if self.action == Live2DAction::Sleepy {
            self.blink_val += (0.86 - self.blink_val) * (dt * 4.0).min(1.0);
        } else if self.blink_phase > 0.0 {
            self.blink_phase += dt / 0.16;
            if self.blink_phase >= 1.0 {
                self.blink_phase = 0.0;
                self.blink_val = 0.0;
                self.blink_timer = 2.6 + self.next_rand() * 3.2;
            } else {
                self.blink_val = (self.blink_phase * PI).sin();
            }
        } else {
            self.blink_val = 0.0;
            self.blink_timer -= dt;
            if self.blink_timer <= 0.0 {
                self.blink_phase = 0.001;
            }
        }

        // 8. 说话口型动画
        if self.elapsed < self.talk_until {
            let target = 0.36 + 0.54 * ((self.elapsed * 14.5).sin() * 0.5 + 0.5);
            self.mouth_val += (target - self.mouth_val) * (dt * 18.0).min(1.0);
        } else {
            self.mouth_val = (self.mouth_val - dt * 8.0).max(0.0);
        }

        if let Some((_, exp)) = &self.speech {
            if self.elapsed > *exp {
                self.speech = None;
            }
        }

        // 9. 环绕晶蝶更新 + 能量脉冲环更新
        let storm = if self.elapsed < self.butterfly_storm_until {
            2.45
        } else {
            1.0
        };
        for b in &mut self.orbiters {
            b.angle += b.speed * storm * dt;
            b.flap_phase += dt * (8.8 * storm);
        }
        for ring in &mut self.pulse_rings {
            ring.age += dt;
        }
        self.pulse_rings.retain(|r| r.age < r.max_age);

        // 10. 粒子物理步进
        for p in &mut self.particles {
            p.age += dt;
            p.phase += dt * 11.2;
            match p.kind {
                ParticleKind::Heart => {
                    p.x += (p.vx + (p.age * 4.2 + p.phase).sin() * 22.0) * dt;
                    p.y += p.vy * dt;
                    p.vy -= 18.0 * dt;
                    p.vx *= 0.985;
                }
                ParticleKind::Butterfly => {
                    p.x += (p.vx + (p.age * 5.2 + p.phase).cos() * 40.0) * dt;
                    p.y += (p.vy - 14.0 + (p.age * 3.8).sin() * 19.0) * dt;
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

    fn sync_focus_and_aura(&mut self, dt: f32, focused_dim: Option<GalaxyDimension>) -> Color32 {
        if self.last_focused_dim != focused_dim {
            self.last_focused_dim = focused_dim;
            if let Some(dim) = focused_dim {
                // 切层时触发一镜到底物理微脉冲与光波反馈
                self.head_yaw.impulse(-0.65);
                self.head_roll.impulse(0.38);
                self.hair_lag.impulse(0.85);
                self.pulse_rings.push(StagePulseRing {
                    age: 0.0,
                    max_age: 1.15,
                    color: dim.base_color(),
                });
            }
        }

        let target_shift = if focused_dim.is_some() { 1.0 } else { 0.0 };
        let k_shift = 1.0 - (-dt * 7.5).exp();
        self.focus_shift += (target_shift - self.focus_shift) * k_shift;

        let target_col = match focused_dim {
            Some(dim) => lerp_color(self.action.aura_color(), dim.base_color(), 0.65),
            None => self.action.aura_color(),
        };
        let k_col = 1.0 - (-dt * 6.0).exp();
        self.aura_rgb[0] += (target_col.r() as f32 - self.aura_rgb[0]) * k_col;
        self.aura_rgb[1] += (target_col.g() as f32 - self.aura_rgb[1]) * k_col;
        self.aura_rgb[2] += (target_col.b() as f32 - self.aura_rgb[2]) * k_col;

        Color32::from_rgb(
            self.aura_rgb[0].round().clamp(0.0, 255.0) as u8,
            self.aura_rgb[1].round().clamp(0.0, 255.0) as u8,
            self.aura_rgb[2].round().clamp(0.0, 255.0) as u8,
        )
    }
}

/// GPU 纹理缓存（优先加载本地文件，缺失时优雅回退 HTTP 或默认矢量守护形态，绝不崩溃）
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

    /// 切换角色形象前清空旧立绘纹理槽（保留星云与工坊背景纹理），准备重载新形象立绘。
    #[allow(dead_code)]
    pub fn reset_avatar_textures(&mut self) {
        self.textures.clear();
    }

    /// 覆盖写入指定槽位的新形象立绘纹理（供形象切换后实时换装）。
    #[allow(dead_code)]
    pub fn replace_http_texture(&mut self, ctx: &egui::Context, key: &'static str, bytes: &[u8]) {
        if let Some(tex) = load_texture_from_bytes(ctx, &format!("live2d_avatar_{key}"), bytes, 1280) {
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

/// 渲染 60fps 旗舰级灵境 Live2D 原生 GPU 舞台：
/// - 7 节点二级耦合阻尼弹簧物理
/// - 36 切片解剖学柔变形 GPU Mesh + 300ms 光学交叉淡入淡出
/// - 5 套多阶段连贯编舞序列 + 蓝紫双螺旋晶蝶阵
/// - 与 Soul 六层 `focused_dim` 一镜到底光谱与镜头联动
pub fn render_live2d_stage(
    ui: &mut Ui,
    state: &mut Live2DState,
    bank: &mut Live2DTextureBank,
    elapsed: f32,
    dt: f32,
    focused_dim: Option<GalaxyDimension>,
) -> Option<Live2DAction> {
    bank.ensure_loaded(ui.ctx());
    let step_dt = if dt > 0.0001 {
        dt
    } else {
        ui.input(|i| i.stable_dt)
    }
    .clamp(0.001, 0.05);
    state.tick(step_dt);
    let aura = state.sync_focus_and_aura(step_dt, focused_dim);
    let anim_t = if elapsed > 0.0 { elapsed } else { state.elapsed };

    let avail = ui.available_rect_before_wrap();
    let (rect, response) = ui.allocate_exact_size(avail.size(), Sense::click());
    let painter = ui.painter_at(rect);

    // 1. 深空底图 + 视差星尘 + 轻柔极光丝带
    painter.rect_filled(rect, CornerRadius::ZERO, palette::BG_VOID);
    if let Some(bg) = &bank.nebula_bg {
        let uv = cover_uv(rect, bg.size_vec2());
        painter.image(
            bg.id(),
            rect,
            uv,
            Color32::from_rgba_unmultiplied(255, 255, 255, 108),
        );
        painter.rect_filled(
            rect,
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(8, 11, 18, 136),
        );
    }
    draw_ambient_starfield(&painter, rect, anim_t, state.focus_shift);

    // 2. 鼠标追踪归一化坐标（响应鼠标视差）
    let ptr = ui.ctx().pointer_latest_pos();
    if let Some(p) = ptr {
        if rect.contains(p) {
            let nx = ((p.x - rect.center().x) / (rect.width() * 0.5).max(1.0)).clamp(-1.0, 1.0);
            let ny = ((p.y - rect.center().y) / (rect.height() * 0.5).max(1.0)).clamp(-1.0, 1.0);
            state.set_pointer_normalized(nx, ny);
        }
    }

    // 当 focused_dim 激活时立绘优雅左移，为右侧毛玻璃抽屉腾出宽敞视觉空间
    let shift_x = -rect.width() * 0.135 * state.focus_shift;
    let stage_center = pos2(rect.center().x + shift_x, rect.center().y - 20.0);
    let halo_r = rect.width().min(rect.height()) * 0.35;
    let foot_center = pos2(stage_center.x, rect.bottom() - 96.0);

    // 2b. 斜向月辉极光体积光束（3 道柔和摇曳）+ 24 颗自下而上浮升微光星萤（位于星云图与立绘之间）
    draw_volumetric_aurora_beams(&painter, rect, stage_center, anim_t, aura);
    draw_rising_starfireflies(&painter, rect, stage_center, anim_t, aura);

    // 3. 20 层连续体积极光背光 + 立体 3D 透视月辉星盘法阵 + 扩散光波
    draw_volumetric_lunar_backdrop(
        &painter,
        stage_center,
        foot_center,
        halo_r,
        anim_t,
        aura,
        &state.pulse_rings,
    );

    // 4. 后层环绕晶蝶 + 后层蓝紫双螺旋晶蝶阵
    let storm_boost = if state.elapsed < state.butterfly_storm_until {
        1.48
    } else {
        1.0
    };
    let helix_active = state.elapsed < state.double_helix_until;
    if helix_active {
        draw_double_helix_butterflies(&painter, stage_center, halo_r, anim_t, false);
    }
    for b in &state.orbiters {
        if b.angle.sin() < 0.0 {
            let bx = stage_center.x + b.angle.cos() * halo_r * (0.98 + b.radius * storm_boost);
            let by = stage_center.y + b.y_bias * halo_r + b.angle.sin() * halo_r * 0.28;
            draw_butterfly(&painter, pos2(bx, by), b.size * 0.92, b.flap_phase, b.color, 170);
        }
    }

    // 5. 36 切片解剖学网格形变立绘 + 300ms 光学交叉淡入淡出 + 轮廓星辉背光
    let max_h = (rect.height() - 126.0).clamp(240.0, 740.0);
    let blend_ease = smoothstep(0.0, 1.0, state.action_blend);
    let transition_pop = 1.0 + 0.016 * (blend_ease * PI).sin();

    let draw_rect = if let Some(tex) = bank.texture_for_action(state.action) {
        let tex_size = tex.size_vec2();
        let aspect = (tex_size.x / tex_size.y.max(1.0)).clamp(0.42, 1.35);
        let h = max_h * transition_pop;
        let w = (h * aspect).min(rect.width() * 0.68);
        let h = w / aspect;

        let base_center = pos2(
            stage_center.x + state.body_sway.pos * 4.5 + state.look_x * 6.0,
            rect.bottom() - 92.0 - h * 0.5,
        );
        let r = Rect::from_center_size(base_center, vec2(w, h));

        // 角色贴身轮廓微光背衬（10 层椭圆柔辉）
        for k in (0..8).rev() {
            let kt = k as f32 / 7.0;
            let glow_r = w * (0.34 + kt * 0.34);
            let ga = ((1.0 - kt).powf(2.2) * 16.0) as u8;
            painter.circle_filled(
                pos2(r.center().x, r.top() + h * 0.42),
                glow_r,
                with_alpha(aura, ga),
            );
        }

        // 预计算 36 切片 × 3 列（左/中/右）共享形变网格顶点，前后态/眨眼/口型 100% 同步贴合！
        let grid = build_36_slice_deform_grid(r, state, anim_t);

        // 300ms 光学交叉淡出前态
        if blend_ease < 0.995 {
            if let Some(prev_tex) = bank.texture_for_action(state.prev_action) {
                let prev_a = ((1.0 - blend_ease) * 255.0).round() as u8;
                if prev_a > 1 {
                    draw_deformed_grid_texture(&painter, prev_tex.id(), &grid, prev_a);
                }
            }
        }

        // 主姿态立绘淡入
        let cur_a = (blend_ease * 255.0).round() as u8;
        draw_deformed_grid_texture(&painter, tex.id(), &grid, cur_a);

        // 眨眼贴图叠层（沿用同一套 36 切片网格，绝不错位）
        if state.blink_val > 0.05
            && matches!(
                state.action,
                Live2DAction::Idle | Live2DAction::Think | Live2DAction::Happy | Live2DAction::Butterfly
            )
        {
            if let Some(blink_tex) = bank.blink_texture() {
                let ba = (state.blink_val * 242.0) as u8;
                draw_deformed_grid_texture(&painter, blink_tex.id(), &grid, ba);
            }
        }

        // 说话口型贴图叠层（沿用同一套 36 切片网格）
        if state.mouth_val > 0.16 && state.action == Live2DAction::Idle {
            if let Some(talk_tex) = bank.talk_texture() {
                let ma = (state.mouth_val * 195.0) as u8;
                draw_deformed_grid_texture(&painter, talk_tex.id(), &grid, ma);
            }
        }

        // 摸头害羞脸颊绯红微光（跟随头部网格偏移）
        if state.blush_alpha > 0.02 {
            let head_shift = grid.sample_center_offset(0.255);
            let ba = (state.blush_alpha * 96.0) as u8;
            let blush_col = Color32::from_rgba_unmultiplied(251, 113, 133, ba);
            let lc = pos2(r.left() + r.width() * 0.415, r.top() + r.height() * 0.255) + head_shift;
            let rc = pos2(r.left() + r.width() * 0.585, r.top() + r.height() * 0.255) + head_shift;
            painter.circle_filled(lc, r.width() * 0.044, blush_col);
            painter.circle_filled(rc, r.width() * 0.044, blush_col);
        }

        // 眼眸星辉微光追踪
        let eye_shift = grid.sample_center_offset(0.215);
        let eye_dx = state.head_yaw.pos * r.width() * 0.006;
        let eye_dy = state.head_pitch.pos * r.height() * 0.004;
        let eye_glint = Color32::from_rgba_unmultiplied(240, 246, 255, 84);
        painter.circle_filled(
            pos2(r.left() + r.width() * 0.44 + eye_dx, r.top() + r.height() * 0.215 + eye_dy) + eye_shift,
            2.1,
            eye_glint,
        );
        painter.circle_filled(
            pos2(r.left() + r.width() * 0.56 + eye_dx, r.top() + r.height() * 0.215 + eye_dy) + eye_shift,
            2.1,
            eye_glint,
        );

        // 若开启「热点指引」，柔和标出摸头区与左侧晶蝶发饰区
        if state.show_hotspot_hints {
            draw_hotspot_guides(&painter, r, anim_t, head_shift_opt(&grid));
        }

        r
    } else {
        // 无本地 PNG 时的优雅高定矢量守护形态
        let r = Rect::from_center_size(
            pos2(stage_center.x + state.body_sway.pos * 8.0, stage_center.y - state.bounce * 10.0),
            vec2(260.0, 340.0),
        );
        for k in (0..12).rev() {
            let kt = k as f32 / 11.0;
            painter.circle_filled(
                pos2(r.center().x, r.top() + 92.0),
                42.0 + kt * 54.0,
                with_alpha(aura, ((1.0 - kt).powf(2.2) * 26.0) as u8),
            );
        }
        painter.circle_stroke(pos2(r.center().x, r.top() + 92.0), 54.0, mk_stroke(1.4, aura));
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            "AgentSoul 灵境 · 墨曜月灵\n（未发现本地立绘 PNG，已启用矢量守护形态）",
            FontId::proportional(13.0),
            palette::TEXT_SECONDARY,
        );
        r
    };

    // 6. 前层环绕晶蝶 + 前层双螺旋晶蝶阵 + 粒子
    if helix_active {
        draw_double_helix_butterflies(&painter, stage_center, halo_r, anim_t, true);
    }
    for b in &state.orbiters {
        if b.angle.sin() >= 0.0 {
            let bx = stage_center.x + b.angle.cos() * halo_r * (0.98 + b.radius * storm_boost);
            let by = stage_center.y + b.y_bias * halo_r + b.angle.sin() * halo_r * 0.28;
            draw_butterfly(&painter, pos2(bx, by), b.size * 1.15, b.flap_phase, b.color, 238);
        }
    }
    draw_stage_particles(&painter, &state.particles);

    // 7. 左上角极简暗玻璃状态卡 + 角色台词气泡
    draw_stage_status_card(&painter, rect, state, bank, aura, focused_dim, anim_t);
    draw_speech_bubble(&painter, rect, draw_rect, state, aura);

    // 8. 交互控件区（全自绘高定暗玻璃胶囊，零默认按钮，全量丝滑悬停微光过渡）
    let mut triggered_action: Option<Live2DAction> = None;
    let mut ui_consumed_click = false;

    // 8a. 底部中央 7 态动作胶囊条
    let (bar_rect, bar_action, bar_clicked) =
        render_bottom_action_bar(ui, &painter, rect, stage_center.x, state, aura);
    if let Some(act) = bar_action {
        state.set_action(act);
        if act == Live2DAction::Butterfly {
            state.spawn_butterfly_burst(stage_center, 14);
        } else if act == Live2DAction::Happy {
            state.spawn_pat_particles(pos2(stage_center.x, stage_center.y - 68.0));
        }
        triggered_action = Some(act);
    }
    if bar_clicked {
        ui_consumed_click = true;
    }

    // 8b. 左下角「剧情连招」5 套多阶段编舞控制面板
    let (choreo_clicked, choreo_action) =
        render_choreography_dock(ui, &painter, rect, stage_center, state, anim_t);
    if choreo_clicked {
        ui_consumed_click = true;
    }
    if choreo_action.is_some() {
        triggered_action = choreo_action;
    }

    // 8b+. 左下角「剧情连招」旁「切换形象」暗玻璃按钮与半透明毛玻璃形象选择浮窗
    if render_avatar_picker_dock(ui, &painter, rect, stage_center, state, anim_t) {
        ui_consumed_click = true;
    }

    // 8c. 右下角「热点指引」暗玻璃开关按钮
    if render_hotspot_toggle(ui, &painter, rect, bar_rect, state, anim_t) {
        ui_consumed_click = true;
    }

    // 9. 立绘交互热点点击响应（摸头害羞 / 左鬓发饰晶蝶阵 / 轻点身体）
    if !ui_consumed_click && response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            if draw_rect.contains(pos) {
                let nx = (pos.x - draw_rect.left()) / draw_rect.width().max(1.0);
                let ny = (pos.y - draw_rect.top()) / draw_rect.height().max(1.0);
                if let Some(zone) = Live2DState::hit_test_hotspot(nx, ny) {
                    let prev_act = state.action;
                    state.trigger_hotspot(zone, pos);
                    if state.action != prev_act {
                        triggered_action = Some(state.action);
                    }
                }
            } else {
                state.spawn_butterfly_burst(pos, 7);
            }
        }
    }

    // 10. 鼠标悬停热点微提示浮标
    if !ui_consumed_click {
        if let Some(p) = ptr {
            if draw_rect.contains(p) && !bar_rect.contains(p) {
                let nx = (p.x - draw_rect.left()) / draw_rect.width().max(1.0);
                let ny = (p.y - draw_rect.top()) / draw_rect.height().max(1.0);
                if let Some(zone) = Live2DState::hit_test_hotspot(nx, ny) {
                    let hint = match zone {
                        HotspotZone::HeadPat => Some(("点击摸头 · 触发害羞星尘", palette::NEON_CYAN)),
                        HotspotZone::HairpinButterfly => {
                            Some(("点击左鬓发饰 · 唤醒双螺旋晶蝶", palette::VIOLET))
                        }
                        HotspotZone::Body => None,
                    };
                    if let Some((txt, col)) = hint {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        let tip_w = 204.0;
                        let tip_x = (p.x + 14.0).min(rect.right() - tip_w - 12.0);
                        let tip_y = (p.y - 24.0).max(rect.top() + 12.0);
                        let tip_rect = Rect::from_min_size(pos2(tip_x, tip_y), vec2(tip_w, 26.0));
                        draw_aurora_glass_pill(&painter, tip_rect, col, 228);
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
    }

    ui.ctx().request_repaint();
    triggered_action
}

// ── 36 切片解剖学网格形变引擎 ──────────────────────────────────────────────────

const MESH_SLICES: usize = 36;

struct DeformGrid {
    /// 共 `(MESH_SLICES + 1)` 行，每行 3 列（左、中、右）屏幕坐标
    rows: Vec<[Pos2; 3]>,
    base_rect: Rect,
}

impl DeformGrid {
    fn sample_center_offset(&self, v_norm: f32) -> Vec2 {
        let idx = ((v_norm.clamp(0.0, 1.0) * MESH_SLICES as f32).round() as usize)
            .min(MESH_SLICES);
        let p = self.rows[idx][1];
        let base = pos2(
            self.base_rect.center().x,
            self.base_rect.top() + self.base_rect.height() * (idx as f32 / MESH_SLICES as f32),
        );
        p - base
    }
}

fn head_shift_opt(grid: &DeformGrid) -> Vec2 {
    grid.sample_center_offset(0.18)
}

fn build_36_slice_deform_grid(r: Rect, state: &Live2DState, elapsed: f32) -> DeformGrid {
    let w = r.width();
    let h = r.height();
    let cx = r.center().x;
    let mut rows = Vec::with_capacity(MESH_SLICES + 1);

    let yaw = state.head_yaw.pos;
    let pitch = state.head_pitch.pos;
    let roll = state.head_roll.pos;
    let sway = state.body_sway.pos;
    let breath = state.breath_depth.pos;
    let hair = state.hair_lag.pos;
    let skirt = state.skirt_lag.pos;
    let bounce = state.bounce;

    for i in 0..=MESH_SLICES {
        let v = i as f32 / MESH_SLICES as f32;
        let base_y = r.top() + v * h;

        // 解剖学区段权重曲线
        let head_w = smoothstep(0.40, 0.06, v);
        let face_w = gaussian(v, 0.21, 0.095);
        let chest_w = gaussian(v, 0.42, 0.135);
        let upper_w = smoothstep(0.95, 0.16, v);
        let hair_w = gaussian(v, 0.15, 0.12) * 0.55 + gaussian(v, 0.56, 0.18) * 0.85;
        let skirt_w = smoothstep(0.54, 0.98, v);

        // 水平柔变偏移
        let neck_lever = -(v - 0.34) * h * (roll * 0.058) * smoothstep(0.48, 0.10, v);
        let breeze = (elapsed * 2.15 - v * 4.4).sin() * 2.0 * skirt_w;
        let dx = sway * 9.5 * upper_w
            + neck_lever
            + yaw * 6.5 * head_w
            + hair * 6.8 * hair_w
            + skirt * 11.5 * skirt_w
            + breeze;

        // 垂直呼吸与弹跳偏移
        let dy = -breath * 4.2 * smoothstep(0.76, 0.18, v)
            + pitch * 4.2 * head_w
            - bounce * 10.5 * smoothstep(1.0, 0.12, v);

        // 胸腔呼吸微扩 & 裙摆微风轻展
        let half_w = (w * 0.5)
            * (1.0
                + breath * 0.015 * chest_w
                - bounce * 0.011 * chest_w
                + (elapsed * 1.7 + v * 3.1).sin() * 0.007 * skirt_w);

        // 头部侧倾带来的左右轻微高低差
        let roll_dy = half_w * (roll * 0.052) * smoothstep(0.44, 0.08, v);

        // 2.5D 中轴微转向（让眼鼻随视线真正有立体微转感而非整张纸片平移）
        let mid_dx = yaw * 4.6 * face_w + sway * 2.0 * chest_w;
        let mid_dy = pitch * 3.2 * face_w;

        let left_p = pos2(cx + dx - half_w, base_y + dy - roll_dy);
        let mid_p = pos2(cx + dx + mid_dx, base_y + dy + mid_dy);
        let right_p = pos2(cx + dx + half_w, base_y + dy + roll_dy);

        rows.push([left_p, mid_p, right_p]);
    }

    DeformGrid { rows, base_rect: r }
}

fn draw_deformed_grid_texture(painter: &Painter, tex_id: TextureId, grid: &DeformGrid, alpha: u8) {
    if alpha == 0 {
        return;
    }
    let col = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);
    let mut mesh = Mesh::with_texture(tex_id);
    mesh.vertices.reserve((MESH_SLICES + 1) * 3);
    mesh.indices.reserve(MESH_SLICES * 12);

    for (i, row) in grid.rows.iter().enumerate() {
        let v = i as f32 / MESH_SLICES as f32;
        mesh.vertices.push(Vertex {
            pos: row[0],
            uv: pos2(0.0, v),
            color: col,
        });
        mesh.vertices.push(Vertex {
            pos: row[1],
            uv: pos2(0.5, v),
            color: col,
        });
        mesh.vertices.push(Vertex {
            pos: row[2],
            uv: pos2(1.0, v),
            color: col,
        });
    }

    for i in 0..MESH_SLICES {
        let r0 = (i * 3) as u32;
        let r1 = ((i + 1) * 3) as u32;
        // 左半片
        mesh.add_triangle(r0, r0 + 1, r1 + 1);
        mesh.add_triangle(r0, r1 + 1, r1);
        // 右半片
        mesh.add_triangle(r0 + 1, r0 + 2, r1 + 2);
        mesh.add_triangle(r0 + 1, r1 + 2, r1 + 1);
    }

    painter.add(Shape::mesh(mesh));
}

// ── 体积背光、斜向月辉极光体积光束、浮升星萤、3D 月辉星盘法阵、双螺旋晶蝶阵 ─────────

/// 3 道极柔和（alpha 10~22）斜向月辉极光体积光束（位于星云图与立绘之间，随时间与光谱色缓慢摇曳呼吸）。
fn draw_volumetric_aurora_beams(
    painter: &Painter,
    rect: Rect,
    stage_center: Pos2,
    t: f32,
    aura: Color32,
) {
    let moon_white = Color32::from_rgb(0xEE, 0xF5, 0xFF);
    let specs: [(f32, f32, f32, f32, f32, Color32); 3] = [
        (
            -0.18,
            0.26,
            0.095,
            0.34,
            19.0,
            lerp_color(moon_white, aura, 0.55),
        ),
        (
            -0.02,
            0.31,
            0.125,
            -0.27,
            16.0,
            lerp_color(aura, palette::ICE_BLUE, 0.45),
        ),
        (
            0.13,
            0.23,
            0.085,
            0.22,
            13.0,
            lerp_color(aura, palette::VIOLET, 0.52),
        ),
    ];

    let w = rect.width().max(320.0);
    let y0 = rect.top() - 18.0;
    let y1 = rect.bottom() - 48.0;
    let span_y = (y1 - y0).max(120.0);
    let rows = 5usize;

    for (idx, (x_off_frac, slant, half_w_frac, speed, peak_alpha, col)) in specs.into_iter().enumerate() {
        let fi = idx as f32;
        let sway = (t * speed + fi * 1.9).sin() * (w * 0.024);
        let breathe = 0.72 + 0.28 * ((t * (0.55 + fi * 0.16) + fi * 1.3).sin() * 0.5 + 0.5);
        let alpha_peak = (peak_alpha * breathe).clamp(10.0, 22.0);

        let top_x = stage_center.x + x_off_frac * w + sway;
        let base_hw = (w * half_w_frac).clamp(44.0, 175.0);

        // 5 行 × 3 列（左羽化透明 / 中轴体积光峰值 / 右羽化透明）平滑体积光柱 Mesh
        let mut mesh = Mesh::default();
        mesh.vertices.reserve((rows + 1) * 3);
        for r in 0..=rows {
            let v = r as f32 / rows as f32;
            let py = y0 + v * span_y;
            let cx = top_x + v * span_y * slant + (t * 0.45 + v * 2.1 + fi).sin() * 6.0;
            let hw = base_hw * (0.68 + v * 0.72);
            // 纵向软包络：顶部淡入 -> 中上段最柔亮 -> 底部自然消散
            let v_env = smoothstep(0.0, 0.24, v) * (1.0 - smoothstep(0.58, 1.0, v));
            let row_a = (alpha_peak * v_env).round().clamp(0.0, 22.0) as u8;
            let c_mid = with_alpha(col, row_a);
            let c_edge = Color32::TRANSPARENT;

            mesh.vertices.push(Vertex { pos: pos2(cx - hw, py), uv: WHITE_UV, color: c_edge });
            mesh.vertices.push(Vertex { pos: pos2(cx, py), uv: WHITE_UV, color: c_mid });
            mesh.vertices.push(Vertex { pos: pos2(cx + hw, py), uv: WHITE_UV, color: c_edge });
        }
        for r in 0..rows {
            let r0 = (r * 3) as u32;
            let r1 = ((r + 1) * 3) as u32;
            mesh.add_triangle(r0, r0 + 1, r1 + 1);
            mesh.add_triangle(r0, r1 + 1, r1);
            mesh.add_triangle(r0 + 1, r0 + 2, r1 + 2);
            mesh.add_triangle(r0 + 1, r1 + 2, r1 + 1);
        }
        painter.add(Shape::mesh(mesh));
    }
}

/// 24 颗自下而上缓慢浮升的微光星萤光粒（营造灵境梦幻立体景深）。
fn draw_rising_starfireflies(
    painter: &Painter,
    rect: Rect,
    stage_center: Pos2,
    t: f32,
    aura: Color32,
) {
    let spread_x = (rect.width() * 0.46).clamp(180.0, 560.0);
    let rise_h = (rect.height() - 96.0).max(180.0);
    let start_y = rect.bottom() - 62.0;

    for i in 0..24 {
        let fi = i as f32;
        let speed = 0.036 + (i % 6) as f32 * 0.0085;
        let phase_u = (fi * 0.618_034 + t * speed).fract();
        let lane = ((fi * 0.754_877_6).fract() * 2.0 - 1.0) * spread_x;
        let sway = (t * (0.75 + (i % 5) as f32 * 0.18) + fi * 1.9).sin() * (14.0 + (i % 4) as f32 * 6.0);
        let px = (stage_center.x + lane + sway).clamp(rect.left() + 18.0, rect.right() - 18.0);
        let py = start_y - phase_u * rise_h;

        let life_env = (phase_u * PI).sin().powf(0.85);
        let shimmer = 0.52 + 0.48 * ((t * (2.2 + (i % 5) as f32 * 0.45) + fi * 2.3).sin() * 0.5 + 0.5);
        let intensity = life_env * shimmer;
        if intensity < 0.04 {
            continue;
        }

        let base_col = match i % 4 {
            0 => lerp_color(aura, palette::STARLIGHT, 0.35),
            1 => palette::ICE_BLUE,
            2 => palette::NEON_CYAN,
            _ => palette::VIOLET,
        };
        let core_r = 1.25 + (i % 3) as f32 * 0.55;
        let halo_r = core_r * 3.8;
        let halo_a = (intensity * 46.0) as u8;
        let mid_a = (intensity * 135.0) as u8;
        let core_a = (intensity * 220.0) as u8;

        let p = pos2(px, py);
        // 亮萤附带柔和向上飘逸微光尾
        if i % 4 == 0 {
            let tail_p = pos2(px - sway * 0.06, py + 11.0 + core_r * 3.0);
            painter.line_segment([p, tail_p], mk_stroke(1.0, with_alpha(base_col, halo_a)));
        }
        painter.circle_filled(p, halo_r, with_alpha(base_col, halo_a));
        painter.circle_filled(p, core_r * 1.65, with_alpha(base_col, mid_a));
        painter.circle_filled(p, core_r, Color32::from_rgba_unmultiplied(244, 250, 255, core_a));
    }
}

fn draw_volumetric_lunar_backdrop(
    painter: &Painter,
    c: Pos2,
    foot_c: Pos2,
    radius: f32,
    t: f32,
    aura: Color32,
    pulse_rings: &[StagePulseRing],
) {
    let moon_white = Color32::from_rgb(0xEE, 0xF5, 0xFF);
    let deep_violet = Color32::from_rgb(0x5B, 0x21, 0xB6);

    // 1. 20 层连续平滑指数衰减体积极光背光（彻底告别生硬同心圈）
    let layers = 20;
    for i in (0..layers).rev() {
        let f = i as f32 / (layers - 1) as f32;
        let r = radius * (0.28 + f * 1.18);
        let falloff = (1.0 - f).powf(2.4);
        let col = if f < 0.30 {
            lerp_color(moon_white, aura, f / 0.30)
        } else {
            lerp_color(aura, deep_violet, (f - 0.30) / 0.70)
        };
        let a = (falloff * 18.0).clamp(1.0, 22.0) as u8;
        painter.circle_filled(c, r, with_alpha(col, a));
    }

    // 2. 背后星盘精细弧线双环
    let r_out = radius * 0.95;
    let r_in = radius * 0.79;
    painter.circle_stroke(c, r_out, mk_stroke(1.0, with_alpha(aura, 52)));
    for seg in 0..12 {
        let a0 = t * 0.16 + seg as f32 * (TAU / 12.0);
        draw_arc_polyline(
            painter,
            c,
            r_in,
            a0,
            a0 + 0.30,
            8,
            mk_stroke(1.1, with_alpha(palette::VIOLET, 68)),
        );
    }
    for i in 0..6 {
        let a = (i as f32 / 6.0) * TAU + t * 0.22;
        let p = pos2(c.x + a.cos() * r_out, c.y + a.sin() * r_out);
        draw_vector_four_star(painter, p, 4.4, with_alpha(aura, 185));
    }

    // 3. 切层/切动作扩散能量脉冲环
    for ring in pulse_rings {
        let p = (ring.age / ring.max_age).clamp(0.0, 1.0);
        let rr = radius * (0.35 + p * 0.95);
        let a = ((1.0 - p).powf(2.0) * 110.0) as u8;
        painter.circle_stroke(c, rr, mk_stroke(1.8 * (1.0 - p * 0.5), with_alpha(ring.color, a)));
    }

    // 4. 立体月辉星盘法阵（柔和边缘辉光 + 双层逆向刻线 + 内接星纹 + 透视深度星轨节点）
    let disk_rx = radius * 0.90;
    let disk_ry = disk_rx * 0.245;

    // 4a. 8 层平滑边缘体积辉光底晕
    for k in (0..8).rev() {
        let kt = k as f32 / 7.0;
        let rx = disk_rx * (0.36 + kt * 0.78);
        let ry = disk_ry * (0.36 + kt * 0.78);
        let col = if kt < 0.45 {
            lerp_color(moon_white, aura, kt / 0.45)
        } else {
            lerp_color(aura, palette::VIOLET, (kt - 0.45) / 0.55)
        };
        let a = ((1.0 - kt).powf(2.1) * 26.0) as u8;
        if a > 0 {
            draw_ellipse_filled_approx(painter, foot_c, rx, ry, with_alpha(col, a));
        }
    }

    // 外缘柔光扩散圈（双层宽细叠合，形成边缘辉光）
    draw_ellipse_stroke(
        painter,
        foot_c,
        disk_rx * 1.04,
        disk_ry * 1.04,
        mk_stroke(4.8, with_alpha(aura, 24)),
        64,
    );
    draw_ellipse_stroke(
        painter,
        foot_c,
        disk_rx,
        disk_ry,
        mk_stroke(1.3, with_alpha(lerp_color(aura, moon_white, 0.25), 145)),
        64,
    );
    draw_ellipse_stroke(
        painter,
        foot_c,
        disk_rx * 0.87,
        disk_ry * 0.87,
        mk_stroke(0.85, with_alpha(aura, 74)),
        56,
    );
    draw_ellipse_stroke(
        painter,
        foot_c,
        disk_rx * 0.68,
        disk_ry * 0.68,
        mk_stroke(1.0, with_alpha(palette::VIOLET, 108)),
        48,
    );
    draw_ellipse_stroke(
        painter,
        foot_c,
        disk_rx * 0.44,
        disk_ry * 0.44,
        mk_stroke(0.8, with_alpha(aura, 64)),
        36,
    );

    // 4b. 内接慢旋双三角透视星盘法纹（极淡几何线，高级不抢镜）
    let hex_rot = t * 0.14;
    for tri in 0..2 {
        let mut pts = Vec::with_capacity(4);
        let base = hex_rot + tri as f32 * (PI / 3.0);
        for v in 0..=3 {
            let a = base + (v % 3) as f32 * (TAU / 3.0);
            pts.push(pos2(
                foot_c.x + a.cos() * disk_rx * 0.68,
                foot_c.y + a.sin() * disk_ry * 0.68,
            ));
        }
        let col = if tri == 0 {
            with_alpha(aura, 48)
        } else {
            with_alpha(palette::VIOLET, 44)
        };
        painter.add(Shape::line(pts, mk_stroke(0.85, col)));
    }

    // 4c. 外层顺时针 36 道精密刻度 + 12 道长刻度
    let cw = t * 0.24;
    for i in 0..36 {
        let a = (i as f32 / 36.0) * TAU + cw;
        let major = i % 3 == 0;
        let depth_vis = 0.58 + 0.42 * (a.sin() * 0.5 + 0.5);
        let inner_k = if major { 0.86 } else { 0.92 };
        let p0 = pos2(foot_c.x + a.cos() * disk_rx * inner_k, foot_c.y + a.sin() * disk_ry * inner_k);
        let p1 = pos2(foot_c.x + a.cos() * disk_rx * 1.00, foot_c.y + a.sin() * disk_ry * 1.00);
        let col = if major {
            with_alpha(lerp_color(aura, moon_white, 0.35), (145.0 * depth_vis) as u8)
        } else {
            with_alpha(aura, (72.0 * depth_vis) as u8)
        };
        painter.line_segment([p0, p1], mk_stroke(if major { 1.1 } else { 0.75 }, col));
    }

    // 4d. 中层逆时针旋转星轨弧段（12 段精细虚弧）+ 逆向内圈短刻度
    let ccw = -t * 0.34;
    for i in 0..12 {
        let a0 = (i as f32 / 12.0) * TAU + ccw;
        let a1 = a0 + 0.29;
        let mut arc = Vec::with_capacity(7);
        for s in 0..=6 {
            let th = a0 + (a1 - a0) * (s as f32 / 6.0);
            arc.push(pos2(
                foot_c.x + th.cos() * disk_rx * 0.78,
                foot_c.y + th.sin() * disk_ry * 0.78,
            ));
        }
        let col = if i % 2 == 0 {
            with_alpha(palette::VIOLET, 128)
        } else {
            with_alpha(aura, 112)
        };
        painter.add(Shape::line(arc, mk_stroke(1.15, col)));

        // 内核 12 道逆向微刻度
        let p0 = pos2(foot_c.x + a0.cos() * disk_rx * 0.44, foot_c.y + a0.sin() * disk_ry * 0.44);
        let p1 = pos2(foot_c.x + a0.cos() * disk_rx * 0.54, foot_c.y + a0.sin() * disk_ry * 0.54);
        painter.line_segment([p0, p1], mk_stroke(0.85, with_alpha(moon_white, 78)));
    }

    // 4e. 细密星轨发光节点（外环 6 颗顺行 + 中环 4 颗逆行，随 3D 透视深度调节亮度与尺寸）
    for i in 0..6 {
        let a = (i as f32 / 6.0) * TAU + cw * 1.15;
        let persp = 0.72 + 0.44 * (a.sin() * 0.5 + 0.5);
        let p = pos2(foot_c.x + a.cos() * disk_rx * 1.00, foot_c.y + a.sin() * disk_ry * 1.00);
        painter.circle_filled(p, 6.2 * persp, with_alpha(aura, (54.0 * persp) as u8));
        draw_vector_four_star(painter, p, 3.8 * persp, with_alpha(moon_white, (215.0 * persp).min(245.0) as u8));
    }
    for i in 0..4 {
        let a = (i as f32 / 4.0) * TAU + ccw * 1.45 + 0.4;
        let persp = 0.70 + 0.45 * (a.sin() * 0.5 + 0.5);
        let p = pos2(foot_c.x + a.cos() * disk_rx * 0.68, foot_c.y + a.sin() * disk_ry * 0.68);
        painter.circle_filled(p, 5.2 * persp, with_alpha(palette::VIOLET, (66.0 * persp) as u8));
        painter.circle_filled(p, 2.0 * persp, with_alpha(moon_white, (220.0 * persp).min(245.0) as u8));
    }
}

/// 蓝紫双螺旋晶蝶阵：两条相位差 π 的立体螺旋升空流带 + 10 只振翅晶蝶。
fn draw_double_helix_butterflies(
    painter: &Painter,
    center: Pos2,
    halo_r: f32,
    t: f32,
    front: bool,
) {
    let height = halo_r * 1.95;
    let base_y = center.y + halo_r * 0.95;
    let rad = halo_r * 0.78;

    for strand in 0..2 {
        let phase_off = strand as f32 * PI;
        let col = if strand == 0 {
            palette::ICE_BLUE
        } else {
            palette::VIOLET
        };

        // 螺旋柔光细丝（按 z 深度筛选前后半段）
        let steps = 36;
        let mut prev: Option<(Pos2, bool)> = None;
        for s in 0..=steps {
            let f = s as f32 / steps as f32;
            let th = f * TAU * 1.75 + t * 2.2 + phase_off;
            let z = th.sin();
            let is_front = z >= 0.0;
            let r_cur = rad * (1.0 - f * 0.28);
            let p = pos2(center.x + th.cos() * r_cur, base_y - f * height);
            if let Some((pp, pf)) = prev {
                if is_front == front && pf == front {
                    let bell = (f * PI).sin();
                    let a = (bell * if front { 115.0 } else { 52.0 }) as u8;
                    painter.line_segment([pp, p], mk_stroke(1.6, with_alpha(col, a)));
                }
            }
            prev = Some((p, is_front));
        }

        // 每条螺旋 5 只沿轨迹攀升的晶蝶
        for b in 0..5 {
            let f = (t * 0.28 + b as f32 * 0.2 + strand as f32 * 0.1).fract();
            let th = f * TAU * 1.75 + t * 2.2 + phase_off;
            let is_front = th.sin() >= 0.0;
            if is_front != front {
                continue;
            }
            let r_cur = rad * (1.0 - f * 0.28);
            let p = pos2(center.x + th.cos() * r_cur, base_y - f * height);
            let bell = (f * PI).sin();
            let a = (bell * if front { 240.0 } else { 145.0 }) as u8;
            draw_butterfly(
                painter,
                p,
                if front { 7.8 } else { 5.8 },
                t * 14.0 + b as f32 * 1.7,
                col,
                a,
            );
        }
    }
}

fn draw_hotspot_guides(painter: &Painter, r: Rect, t: f32, head_shift: Vec2) {
    let pulse = 0.55 + 0.45 * (t * 3.5).sin().abs();

    // 摸头热点指示圈
    let head_c = pos2(r.left() + r.width() * 0.50, r.top() + r.height() * 0.14) + head_shift;
    let hr = (r.width() * 0.12).clamp(24.0, 48.0);
    for seg in 0..8 {
        let a0 = t * 0.8 + seg as f32 * (TAU / 8.0);
        draw_arc_polyline(
            painter,
            head_c,
            hr,
            a0,
            a0 + 0.42,
            6,
            mk_stroke(1.4, with_alpha(palette::NEON_CYAN, (pulse * 195.0) as u8)),
        );
    }
    painter.text(
        head_c + vec2(0.0, -hr - 10.0),
        Align2::CENTER_BOTTOM,
        "摸头区",
        FontId::proportional(10.5),
        palette::NEON_CYAN,
    );

    // 左鬓发饰晶蝶指示圈
    let pin_c = pos2(r.left() + r.width() * 0.29, r.top() + r.height() * 0.245) + head_shift;
    let pr = (r.width() * 0.085).clamp(18.0, 34.0);
    for seg in 0..6 {
        let a0 = -t * 1.1 + seg as f32 * (TAU / 6.0);
        draw_arc_polyline(
            painter,
            pin_c,
            pr,
            a0,
            a0 + 0.58,
            6,
            mk_stroke(1.4, with_alpha(palette::VIOLET, (pulse * 210.0) as u8)),
        );
    }
    painter.text(
        pin_c + vec2(-pr - 6.0, 0.0),
        Align2::RIGHT_CENTER,
        "晶蝶发饰",
        FontId::proportional(10.5),
        palette::VIOLET,
    );
}

// ── 高定暗玻璃舞台 HUD 与交互控件（零默认灰白按钮、零豆腐块） ──────────────────

fn draw_stage_status_card(
    painter: &Painter,
    rect: Rect,
    state: &Live2DState,
    bank: &Live2DTextureBank,
    aura: Color32,
    focused_dim: Option<GalaxyDimension>,
    t: f32,
) {
    let card_w = 278.0_f32.min(rect.width() * 0.44);
    let card_h = 68.0;
    let card = Rect::from_min_size(rect.left_top() + vec2(16.0, 14.0), vec2(card_w, card_h));
    draw_aurora_glass_card(painter, card, aura, 214);

    // 矢量呼吸圆点
    let dot_c = pos2(card.left() + 16.0, card.top() + 20.0);
    let p = 0.55 + 0.45 * (t * 3.0).sin().abs();
    painter.circle_filled(dot_c, 5.8, with_alpha(aura, (p * 55.0) as u8));
    painter.circle_filled(dot_c, 3.0, aura);

    painter.text(
        card.left_top() + vec2(26.0, 12.0),
        Align2::LEFT_TOP,
        format!("灵境舞台 · 姿态「{}」", state.action.label_zh()),
        FontId::proportional(12.8),
        palette::TEXT_PRIMARY,
    );

    // 右上小徽章：当前联动维度光谱 or 物理引擎标识
    let badge_txt = focused_dim
        .map(|d| d.short_zh())
        .unwrap_or("7节点物理");
    let badge_col = focused_dim.map(|d| d.base_color()).unwrap_or(aura);
    let badge = Rect::from_min_size(pos2(card.right() - 74.0, card.top() + 10.0), vec2(62.0, 19.0));
    painter.rect_filled(badge, CornerRadius::same(9), with_alpha(badge_col, 34));
    painter.rect_stroke(
        badge,
        CornerRadius::same(9),
        mk_stroke(0.8, with_alpha(badge_col, 125)),
        StrokeKind::Inside,
    );
    painter.text(
        badge.center(),
        Align2::CENTER_CENTER,
        badge_txt,
        FontId::proportional(10.0),
        badge_col,
    );

    // 第二行：实时编舞进度或纹理数
    let sub_line = if let Some((cid, step, total, _)) = state.active_choreography() {
        format!("剧情连招: {} ({step}/{total}) · 36 切片柔变", cid.label_zh())
    } else {
        format!(
            "36 切片网格 · 纹理 {} 态 · 粒子 {}",
            bank.loaded_count(),
            state.active_particle_count()
        )
    };
    painter.text(
        card.left_top() + vec2(14.0, 38.0),
        Align2::LEFT_TOP,
        sub_line,
        FontId::proportional(10.8),
        palette::TEXT_SECONDARY,
    );

    // 底部 7 节点弹簧微型跃动能量条（7 根竖条实时映射 7 个弹簧节点！）
    let springs = [
        state.head_yaw.pos,
        state.head_pitch.pos,
        state.head_roll.pos,
        state.body_sway.pos,
        state.breath_depth.pos,
        state.hair_lag.pos,
        state.skirt_lag.pos,
    ];
    let bar_origin = pos2(card.right() - 62.0, card.bottom() - 11.0);
    for (i, val) in springs.iter().enumerate() {
        let h = (2.5 + val.abs().min(1.5) * 6.5).clamp(2.5, 11.0);
        let x = bar_origin.x + i as f32 * 7.5;
        painter.line_segment(
            [pos2(x, bar_origin.y), pos2(x, bar_origin.y - h)],
            mk_stroke(2.2, with_alpha(aura, 185)),
        );
    }
}

fn draw_speech_bubble(
    painter: &Painter,
    rect: Rect,
    draw_rect: Rect,
    state: &Live2DState,
    aura: Color32,
) {
    let Some((text, expire_at)) = &state.speech else {
        return;
    };
    // 细腻进入 / 退出过渡（0.24s 缓动淡入+微上浮，临近结束 0.35s 缓动淡出）
    let age = (state.elapsed - state.speech_shown_at).max(0.0);
    let enter_raw = if state.speech_shown_at <= 0.001 && state.elapsed > 0.24 {
        1.0
    } else {
        (age / 0.24).clamp(0.0, 1.0)
    };
    let enter = 1.0 - (1.0 - enter_raw).powi(3);
    let remain = (*expire_at - state.elapsed).max(0.0);
    let exit = (remain / 0.35).clamp(0.0, 1.0);
    let vis = (enter * exit).clamp(0.0, 1.0);
    if vis <= 0.02 {
        return;
    }

    let drawer_guard = 344.0 * state.focus_shift;
    let right_limit = (rect.right() - 18.0 - drawer_guard).max(rect.left() + 260.0);
    let max_w = (right_limit - rect.left() - 32.0).clamp(188.0, 420.0);
    let est_w: f32 = text
        .chars()
        .map(|c| if c.is_ascii() { 7.0 } else { 12.6 })
        .sum();
    let bubble_w = (est_w + 42.0).clamp(188.0, max_w);
    let max_chars = ((bubble_w - 38.0) / 12.4).floor().max(12.0) as usize;
    let display_txt = truncate_l2d_label(text, max_chars);

    let min_cx = rect.left() + bubble_w * 0.5 + 16.0;
    let max_cx = (right_limit - bubble_w * 0.5).max(min_cx);
    let target_x = (draw_rect.right() - 10.0).clamp(min_cx, max_cx);
    let lift_y = (1.0 - enter) * 9.0;
    let target_y = (draw_rect.top() + 56.0).max(rect.top() + 86.0) + lift_y;
    let bubble_rect = Rect::from_center_size(pos2(target_x, target_y), vec2(bubble_w, 44.0));

    let bg_a = (230.0 * vis).round() as u8;
    draw_aurora_glass_card(painter, bubble_rect, aura, bg_a);

    // 底部柔和极光描边（双层溢光细线，突出台词气泡悬浮精致感）
    let bot_y = bubble_rect.bottom() - 1.0;
    let bot_inset = (bubble_rect.width() * 0.12).clamp(14.0, 36.0);
    painter.line_segment(
        [pos2(bubble_rect.left() + bot_inset, bot_y), pos2(bubble_rect.right() - bot_inset, bot_y)],
        mk_stroke(3.2, with_alpha(aura, (52.0 * vis) as u8)),
    );
    painter.line_segment(
        [
            pos2(bubble_rect.left() + bot_inset + 6.0, bot_y),
            pos2(bubble_rect.right() - bot_inset - 6.0, bot_y),
        ],
        mk_stroke(1.25, with_alpha(lerp_color(aura, palette::STARLIGHT, 0.35), (190.0 * vis) as u8)),
    );

    // 左侧极光竖装饰光柱（带微外晕）
    let bar_x = bubble_rect.left() + 11.0;
    painter.line_segment(
        [pos2(bar_x, bubble_rect.top() + 11.0), pos2(bar_x, bubble_rect.bottom() - 11.0)],
        mk_stroke(4.8, with_alpha(aura, (44.0 * vis) as u8)),
    );
    painter.line_segment(
        [pos2(bar_x, bubble_rect.top() + 11.0), pos2(bar_x, bubble_rect.bottom() - 11.0)],
        mk_stroke(2.2, with_alpha(aura, (235.0 * vis) as u8)),
    );

    painter.text(
        pos2(bubble_rect.left() + 22.0, bubble_rect.center().y),
        Align2::LEFT_CENTER,
        display_txt,
        FontId::proportional(12.2),
        with_alpha(palette::STARLIGHT, (245.0 * vis) as u8),
    );
}

/// 底部 7 态动作暗玻璃胶囊条（全自绘矢量交互，丝滑悬停微光过渡，与 Soul 六层 Dock 零重叠）。
fn render_bottom_action_bar(
    ui: &mut Ui,
    painter: &Painter,
    rect: Rect,
    anchor_x: f32,
    state: &Live2DState,
    aura: Color32,
) -> (Rect, Option<Live2DAction>, bool) {
    let count = Live2DAction::ALL.len();
    let max_bar_w = if rect.width() >= 1600.0 { 596.0_f32 } else { 548.0_f32 };
    let bar_w = max_bar_w.min((rect.width() - 36.0).max(340.0));
    let right_guard = 126.0_f32;
    let min_cx = rect.left() + bar_w * 0.5 + 16.0;
    let max_cx = (rect.right() - bar_w * 0.5 - right_guard).max(min_cx);
    let cx = anchor_x.clamp(min_cx, max_cx);
    // 稳居 [bottom - 52, bottom - 10]，与上方 bottom - 64 的六层 Dock 保留 12px 呼吸空隙
    let bar_rect = Rect::from_center_size(pos2(cx, rect.bottom() - 31.0), vec2(bar_w, 42.0));

    draw_aurora_glass_pill(painter, bar_rect, aura, 228);

    let pad_x = 9.0;
    let gap = 6.0;
    let btn_w = ((bar_w - pad_x * 2.0 - gap * (count - 1) as f32) / count as f32).max(44.0);
    let btn_h = 28.0;
    let y0 = bar_rect.center().y - btn_h * 0.5;

    let mut chosen = None;
    let mut any_clicked = false;

    for (i, act) in Live2DAction::ALL.iter().enumerate() {
        let x0 = bar_rect.left() + pad_x + i as f32 * (btn_w + gap);
        let br = Rect::from_min_size(pos2(x0, y0), vec2(btn_w, btn_h));
        let resp = ui.interact(br, ui.id().with(("l2d_act", i)), Sense::click());
        let selected = state.action == *act;
        let col = act.aura_color();

        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        let hov = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("l2d_act_hov"), resp.hovered(), 0.14);
        let sel = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("l2d_act_sel"), selected, 0.18);
        let emphasis = sel.max(hov * 0.72);

        // 悬停/选中柔和外微光
        if emphasis > 0.04 {
            painter.rect_filled(
                br.expand(1.5),
                CornerRadius::same(15),
                with_alpha(col, (34.0 * emphasis) as u8),
            );
        }

        let fill_col = lerp_color(
            Color32::from_rgb(0x10, 0x17, 0x26),
            col,
            0.05 + 0.14 * hov + 0.18 * sel,
        );
        let fill_a = (128.0 + 70.0 * hov + 96.0 * sel).clamp(128.0, 236.0) as u8;
        let border_col = lerp_color(
            Color32::from_rgb(0x3B, 0x4E, 0x72),
            col,
            (0.20 + 0.55 * hov + 0.80 * sel).clamp(0.0, 1.0),
        );
        let border_a = (62.0 + 92.0 * hov + 148.0 * sel).clamp(62.0, 224.0) as u8;
        let border_w = 0.85 + 0.20 * hov + 0.35 * sel;

        painter.rect_filled(br, CornerRadius::same(14), with_alpha(fill_col, fill_a));
        painter.rect_stroke(
            br,
            CornerRadius::same(14),
            mk_stroke(border_w, with_alpha(border_col, border_a)),
            StrokeKind::Inside,
        );

        // 顶部柔和极光微折射丝 & 底部选中短流光条
        if emphasis > 0.05 {
            painter.line_segment(
                [pos2(br.left() + 11.0, br.top() + 1.0), pos2(br.right() - 11.0, br.top() + 1.0)],
                mk_stroke(1.15, with_alpha(lerp_color(palette::STARLIGHT, col, 0.4), (150.0 * emphasis) as u8)),
            );
        }
        if sel > 0.04 {
            let glow_w = (br.width() * 0.44 * sel).max(10.0 * sel);
            let glow_bar = Rect::from_center_size(
                pos2(br.center().x, br.bottom() - 2.0),
                vec2(glow_w, 2.0),
            );
            painter.rect_filled(glow_bar, CornerRadius::same(2), with_alpha(col, (225.0 * sel) as u8));
        }

        let txt_col = if sel > 0.5 {
            palette::STARLIGHT
        } else {
            lerp_color(palette::TEXT_SECONDARY, lerp_color(col, palette::STARLIGHT, 0.45), hov)
        };
        painter.text(
            br.center(),
            Align2::CENTER_CENTER,
            act.label_zh(),
            FontId::proportional(11.6),
            txt_col,
        );

        if resp.clicked() {
            chosen = Some(*act);
            any_clicked = true;
        }
    }

    (bar_rect, chosen, any_clicked)
}

/// 左下角「剧情连招」矢量按钮与 5 套多阶段编舞胶囊组（全丝滑悬停微光过渡）。
fn render_choreography_dock(
    ui: &mut Ui,
    painter: &Painter,
    rect: Rect,
    stage_center: Pos2,
    state: &mut Live2DState,
    t: f32,
) -> (bool, Option<Live2DAction>) {
    let mut consumed = false;
    let mut triggered_action = None;

    // 主切换胶囊：「剧情连招」+ 手绘播放三角图标（稳居左下安全区 x=[16, 126]，与六层 Dock 零重叠）
    let toggle_r = Rect::from_min_size(pos2(rect.left() + 16.0, rect.bottom() - 104.0), vec2(110.0, 30.0));
    let toggle_resp = ui.interact(toggle_r, ui.id().with("l2d_choreo_toggle"), Sense::click());
    let active_choreo = state.active_choreography();
    let accent = active_choreo
        .map(|(id, _, _, _)| id.accent_color())
        .unwrap_or(palette::VIOLET);

    if toggle_resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let toggle_hov = ui
        .ctx()
        .animate_bool_with_time(toggle_resp.id.with("l2d_ch_tog_hov"), toggle_resp.hovered(), 0.14);
    let toggle_open = ui
        .ctx()
        .animate_bool_with_time(toggle_resp.id.with("l2d_ch_tog_open"), state.show_choreo_bar, 0.14);
    let toggle_glow = toggle_hov.max(toggle_open * 0.8);

    if toggle_glow > 0.04 {
        painter.rect_filled(
            toggle_r.expand(2.0),
            CornerRadius::same(16),
            with_alpha(accent, (32.0 * toggle_glow) as u8),
        );
    }
    draw_aurora_glass_pill(
        painter,
        toggle_r,
        accent,
        (206.0 + 30.0 * toggle_glow) as u8,
    );
    draw_vector_play_icon(
        painter,
        pos2(toggle_r.left() + 18.0, toggle_r.center().y),
        5.0,
        lerp_color(accent, palette::STARLIGHT, 0.25 * toggle_hov),
    );
    painter.text(
        pos2(toggle_r.left() + 30.0, toggle_r.center().y),
        Align2::LEFT_CENTER,
        "剧情连招",
        FontId::proportional(11.5),
        lerp_color(palette::TEXT_PRIMARY, palette::STARLIGHT, toggle_glow),
    );
    if toggle_resp.clicked() {
        state.show_choreo_bar = !state.show_choreo_bar;
        if state.show_choreo_bar {
            state.avatar_picker_open = false;
        }
        consumed = true;
    }

    // 展开的 5 套编舞垂直胶囊列表（紧贴在按钮上方）
    if state.show_choreo_bar {
        let item_w = 136.0;
        let item_h = 28.0;
        let gap = 6.0;
        for (i, cid) in ChoreographyId::ALL.iter().rev().enumerate() {
            let y = toggle_r.top() - 8.0 - (i as f32 + 1.0) * item_h - i as f32 * gap;
            if y < rect.top() + 92.0 {
                break;
            }
            let ir = Rect::from_min_size(pos2(rect.left() + 16.0, y), vec2(item_w, item_h));
            let resp = ui.interact(ir, ui.id().with(("l2d_choreo_item", *cid)), Sense::click());
            let is_playing = active_choreo.map(|(id, _, _, _)| id == *cid).unwrap_or(false);
            let col = cid.accent_color();

            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }

            let hov = ui
                .ctx()
                .animate_bool_with_time(resp.id.with("l2d_ch_item_hov"), resp.hovered(), 0.14);
            let play_anim = ui
                .ctx()
                .animate_bool_with_time(resp.id.with("l2d_ch_item_play"), is_playing, 0.16);
            let glow = play_anim.max(hov * 0.78);

            if glow > 0.04 {
                painter.rect_filled(
                    ir.expand(1.5),
                    CornerRadius::same(15),
                    with_alpha(col, (28.0 * glow) as u8),
                );
            }
            let fill_c = lerp_color(
                Color32::from_rgb(0x0B, 0x10, 0x1C),
                col,
                0.04 + 0.11 * hov + 0.16 * play_anim,
            );
            let fill_a = (204.0 + 24.0 * hov + 26.0 * play_anim).min(238.0) as u8;
            let bd_a = (84.0 + 92.0 * hov + 130.0 * play_anim).min(226.0) as u8;

            painter.rect_filled(ir, CornerRadius::same(14), with_alpha(fill_c, fill_a));
            painter.rect_stroke(
                ir,
                CornerRadius::same(14),
                mk_stroke(0.85 + 0.35 * glow, with_alpha(col, bd_a)),
                StrokeKind::Inside,
            );
            if glow > 0.05 {
                painter.line_segment(
                    [pos2(ir.left() + 12.0, ir.top() + 1.0), pos2(ir.right() - 12.0, ir.top() + 1.0)],
                    mk_stroke(1.0, with_alpha(lerp_color(palette::STARLIGHT, col, 0.45), (120.0 * glow) as u8)),
                );
            }

            // 播放进度流光底线
            if let Some((_, _, _, prog)) = active_choreo.filter(|(id, _, _, _)| id == cid) {
                let pw = (ir.width() - 20.0) * prog;
                painter.line_segment(
                    [pos2(ir.left() + 10.0, ir.bottom() - 2.0), pos2(ir.left() + 10.0 + pw, ir.bottom() - 2.0)],
                    mk_stroke(2.0, col),
                );
            }

            // 左侧小星芒或呼吸点
            let dot_p = pos2(ir.left() + 15.0, ir.center().y);
            if is_playing {
                let pulse = 0.65 + 0.35 * (t * 5.0).sin().abs();
                draw_vector_four_star(painter, dot_p, 4.4 * pulse, col);
            } else {
                painter.circle_filled(dot_p, 4.2, with_alpha(col, (48.0 * hov) as u8));
                painter.circle_filled(dot_p, 2.4 + 0.5 * hov, with_alpha(col, (195.0 + 50.0 * hov) as u8));
            }

            painter.text(
                pos2(ir.left() + 26.0, ir.center().y),
                Align2::LEFT_CENTER,
                cid.label_zh(),
                FontId::proportional(11.2),
                lerp_color(palette::TEXT_SECONDARY, palette::STARLIGHT, glow),
            );

            if resp.clicked() {
                state.start_choreography(*cid, pos2(stage_center.x, stage_center.y - 30.0));
                triggered_action = Some(state.action);
                consumed = true;
            }
        }
    }

    (consumed, triggered_action)
}

/// 左下角「剧情连招」旁「切换形象」暗玻璃按钮与半透明毛玻璃形象选择浮窗（全丝滑悬停微光过渡，对齐 `/api/avatars`）。
fn render_avatar_picker_dock(
    ui: &mut Ui,
    painter: &Painter,
    rect: Rect,
    stage_center: Pos2,
    state: &mut Live2DState,
    t: f32,
) -> bool {
    let mut consumed = false;
    let btn_w = 108.0;
    let btn_h = 30.0;
    let btn_x = rect.left() + 134.0;
    if btn_x + btn_w > rect.right() - 16.0 {
        return false;
    }
    let toggle_r = Rect::from_min_size(pos2(btn_x, rect.bottom() - 104.0), vec2(btn_w, btn_h));
    let toggle_resp = ui.interact(toggle_r, ui.id().with("l2d_avatar_picker_toggle"), Sense::click());
    let accent = if state.avatar_picker_open {
        palette::NEON_CYAN
    } else {
        palette::ICE_BLUE
    };

    if toggle_resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let tog_hov = ui
        .ctx()
        .animate_bool_with_time(toggle_resp.id.with("l2d_av_tog_hov"), toggle_resp.hovered(), 0.14);
    let tog_open = ui
        .ctx()
        .animate_bool_with_time(toggle_resp.id.with("l2d_av_tog_open"), state.avatar_picker_open, 0.14);
    let tog_glow = tog_hov.max(tog_open);

    if tog_glow > 0.04 {
        painter.rect_filled(
            toggle_r.expand(2.0),
            CornerRadius::same(16),
            with_alpha(accent, (32.0 * tog_glow) as u8),
        );
    }
    draw_aurora_glass_pill(
        painter,
        toggle_r,
        accent,
        (208.0 + 30.0 * tog_glow) as u8,
    );
    draw_vector_avatar_icon(
        painter,
        pos2(toggle_r.left() + 18.0, toggle_r.center().y),
        6.0,
        lerp_color(accent, palette::STARLIGHT, 0.25 * tog_hov),
    );
    painter.text(
        pos2(toggle_r.left() + 31.0, toggle_r.center().y),
        Align2::LEFT_CENTER,
        "切换形象",
        FontId::proportional(11.5),
        lerp_color(palette::TEXT_PRIMARY, palette::STARLIGHT, tog_glow),
    );

    if toggle_resp.clicked() {
        state.avatar_picker_open = !state.avatar_picker_open;
        if state.avatar_picker_open {
            state.show_choreo_bar = false;
        }
        consumed = true;
    }

    if !state.avatar_picker_open {
        return consumed;
    }

    // 构造展示条目：优先使用 /api/avatars 下发的全量列表，空时优雅回退内置默认形象卡
    let fallback_list: Vec<AvatarInfo> = if state.available_avatars.is_empty() {
        vec![AvatarInfo {
            id: if state.active_avatar_id.trim().is_empty() {
                "default".to_string()
            } else {
                state.active_avatar_id.clone()
            },
            name: "墨曜月灵 · 默认形象".to_string(),
            subtitle: "36 切片柔变 · 7 节点弹簧原生守护".to_string(),
            kind: "layered-2d".to_string(),
            builtin: true,
            ..Default::default()
        }]
    } else {
        state.available_avatars.clone()
    };

    let visible_count = fallback_list.len().min(6);
    let card_h = 48.0_f32;
    let card_gap = 6.0_f32;
    let header_h = 38.0_f32;
    let footer_h = 26.0_f32;
    let pad_y = 12.0_f32;
    let popup_w = 278.0_f32.min((rect.width() - 32.0).max(210.0));
    let raw_h = header_h
        + pad_y * 2.0
        + visible_count as f32 * card_h
        + (visible_count.saturating_sub(1) as f32) * card_gap
        + footer_h;
    let max_h = (toggle_r.top() - rect.top() - 78.0).clamp(150.0, 386.0);
    let popup_h = raw_h.min(max_h);
    let popup_x = (rect.left() + 16.0).min((rect.right() - popup_w - 16.0).max(rect.left() + 16.0));
    let popup_y = (toggle_r.top() - popup_h - 10.0).max(rect.top() + 68.0);
    let popup_r = Rect::from_min_size(pos2(popup_x, popup_y), vec2(popup_w, popup_h));

    // 拦截浮窗区域点击，避免点穿触发背景立绘热点
    let bg_resp = ui.interact(popup_r, ui.id().with("l2d_avatar_picker_bg"), Sense::click());
    if bg_resp.clicked() {
        consumed = true;
    }

    draw_aurora_glass_card(painter, popup_r, palette::NEON_CYAN, 238);

    // 浮窗顶栏：标题 + 数量徽章 + 矢量关闭按钮
    let title_y = popup_r.top() + 22.0;
    draw_vector_four_star(
        painter,
        pos2(popup_r.left() + 18.0, title_y),
        4.6,
        palette::NEON_CYAN,
    );
    painter.text(
        pos2(popup_r.left() + 29.0, title_y),
        Align2::LEFT_CENTER,
        "角色形象切换",
        FontId::proportional(12.8),
        palette::STARLIGHT,
    );
    let cnt_badge = Rect::from_min_size(pos2(popup_r.left() + 114.0, title_y - 9.0), vec2(52.0, 18.0));
    painter.rect_filled(cnt_badge, CornerRadius::same(9), with_alpha(palette::ICE_BLUE, 30));
    painter.rect_stroke(
        cnt_badge,
        CornerRadius::same(9),
        mk_stroke(0.9, with_alpha(palette::ICE_BLUE, 120)),
        StrokeKind::Inside,
    );
    painter.text(
        cnt_badge.center(),
        Align2::CENTER_CENTER,
        format!("{} 款", fallback_list.len()),
        FontId::proportional(10.0),
        palette::ICE_BLUE,
    );

    let close_r = Rect::from_center_size(pos2(popup_r.right() - 20.0, title_y), vec2(20.0, 20.0));
    let close_resp = ui.interact(close_r, ui.id().with("l2d_avatar_picker_close"), Sense::click());
    if close_resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let close_hov = ui
        .ctx()
        .animate_bool_with_time(close_resp.id.with("l2d_av_close_hov"), close_resp.hovered(), 0.14);
    let close_bg = lerp_color(Color32::from_rgb(0x12, 0x1A, 0x2A), palette::SOFT_RED, 0.34 * close_hov);
    painter.circle_filled(close_r.center(), 9.5, with_alpha(close_bg, (182.0 + 48.0 * close_hov) as u8));
    let cd = 3.8;
    let c_col = lerp_color(palette::TEXT_SECONDARY, palette::STARLIGHT, close_hov);
    painter.line_segment(
        [close_r.center() + vec2(-cd, -cd), close_r.center() + vec2(cd, cd)],
        mk_stroke(1.3, c_col),
    );
    painter.line_segment(
        [close_r.center() + vec2(cd, -cd), close_r.center() + vec2(-cd, cd)],
        mk_stroke(1.3, c_col),
    );
    if close_resp.clicked() {
        state.avatar_picker_open = false;
        consumed = true;
        return consumed;
    }

    // 顶部分割微光线
    painter.line_segment(
        [
            pos2(popup_r.left() + 12.0, popup_r.top() + header_h),
            pos2(popup_r.right() - 12.0, popup_r.top() + header_h),
        ],
        mk_stroke(0.9, Color32::from_rgba_unmultiplied(148, 179, 255, 42)),
    );

    // 形象卡片列表
    let mut y_cursor = popup_r.top() + header_h + 10.0;
    let list_bottom_limit = popup_r.bottom() - footer_h - 4.0;
    for (idx, av) in fallback_list.iter().enumerate() {
        if y_cursor + card_h > list_bottom_limit + 2.0 {
            break;
        }
        let item_r = Rect::from_min_size(
            pos2(popup_r.left() + 12.0, y_cursor),
            vec2(popup_r.width() - 24.0, card_h),
        );
        let resp = ui.interact(
            item_r,
            ui.id().with(("l2d_avatar_item", idx, &av.id)),
            Sense::click(),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        let is_active = av.id == state.active_avatar_id
            || (state.active_avatar_id.is_empty() && av.id == "default");
        let item_col = avatar_accent_color(av, idx);
        let hov = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("l2d_av_item_hov"), resp.hovered(), 0.14);
        let act_anim = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("l2d_av_item_act"), is_active, 0.16);
        let hi = act_anim.max(hov * 0.78);

        if hi > 0.04 {
            painter.rect_filled(
                item_r.expand(1.4),
                CornerRadius::same(12),
                with_alpha(if is_active { palette::NEON_CYAN } else { item_col }, (26.0 * hi) as u8),
            );
        }

        let base_c = lerp_color(
            Color32::from_rgb(0x0C, 0x12, 0x20),
            if is_active { palette::NEON_CYAN } else { item_col },
            0.03 + 0.10 * hov + 0.16 * act_anim,
        );
        let fill = with_alpha(base_c, (200.0 + 26.0 * hov + 28.0 * act_anim).min(236.0) as u8);
        let bd_col = if is_active {
            palette::NEON_CYAN
        } else {
            lerp_color(Color32::from_rgb(0x4A, 0x5E, 0x82), item_col, 0.35 + 0.65 * hov)
        };
        let bd_a = (68.0 + 108.0 * hov + 150.0 * act_anim).min(224.0) as u8;
        let border = mk_stroke(0.9 + 0.35 * hi, with_alpha(bd_col, bd_a));

        painter.rect_filled(item_r, CornerRadius::same(11), fill);
        painter.rect_stroke(item_r, CornerRadius::same(11), border, StrokeKind::Inside);

        // 左侧色环徽标
        let disc_c = pos2(item_r.left() + 22.0, item_r.center().y);
        if is_active {
            let pulse = 0.65 + 0.35 * (t * 3.8).sin().abs();
            painter.circle_filled(disc_c, 13.0 * pulse, with_alpha(palette::NEON_CYAN, 44));
        } else if hov > 0.05 {
            painter.circle_filled(disc_c, 12.6, with_alpha(item_col, (38.0 * hov) as u8));
        }
        painter.circle_filled(disc_c, 10.5, with_alpha(item_col, (48.0 + 28.0 * hov) as u8));
        painter.circle_stroke(disc_c, 10.5, mk_stroke(1.2, item_col));
        draw_vector_avatar_icon(painter, disc_c, 5.2, palette::STARLIGHT);

        let display_name = if av.name.trim().is_empty() {
            av.id.as_str()
        } else {
            av.name.as_str()
        };
        let kind_lbl = if av.builtin {
            "内置"
        } else if av.kind.trim().is_empty() {
            "自定义"
        } else {
            av.kind.as_str()
        };
        let sub_text = if av.subtitle.trim().is_empty() {
            format!("ID: {} · {}", av.id, kind_lbl)
        } else {
            av.subtitle.clone()
        };

        painter.text(
            pos2(item_r.left() + 40.0, item_r.top() + 15.0),
            Align2::LEFT_CENTER,
            truncate_l2d_label(display_name, 16),
            FontId::proportional(12.2),
            lerp_color(palette::TEXT_PRIMARY, palette::STARLIGHT, hi),
        );
        painter.text(
            pos2(item_r.left() + 40.0, item_r.bottom() - 14.0),
            Align2::LEFT_CENTER,
            truncate_l2d_label(&sub_text, 22),
            FontId::proportional(10.2),
            palette::TEXT_MUTED,
        );

        // 右侧状态徽章（「当前」或类型胶囊）
        let tag_txt = if is_active { "当前" } else { kind_lbl };
        let tag_col = if is_active {
            palette::NEON_CYAN
        } else {
            item_col
        };
        let tag_r = Rect::from_min_size(pos2(item_r.right() - 52.0, item_r.top() + 8.0), vec2(44.0, 17.0));
        painter.rect_filled(tag_r, CornerRadius::same(8), with_alpha(tag_col, 32));
        painter.rect_stroke(
            tag_r,
            CornerRadius::same(8),
            mk_stroke(0.85, with_alpha(tag_col, 130)),
            StrokeKind::Inside,
        );
        painter.text(
            tag_r.center(),
            Align2::CENTER_CENTER,
            truncate_l2d_label(tag_txt, 6),
            FontId::proportional(9.5),
            tag_col,
        );

        if resp.clicked() {
            consumed = true;
            if !is_active {
                state.active_avatar_id = av.id.clone();
                state.pending_select_avatar = Some(av.id.clone());
                state.pulse_rings.push(StagePulseRing {
                    age: 0.0,
                    max_age: 1.15,
                    color: item_col,
                });
                state.spawn_stardust(stage_center, 14);
                state.speak(format!("正在切换形象「{display_name}」，星辉重构中……"), 3.2);
            }
            state.avatar_picker_open = false;
            break;
        }

        y_cursor += card_h + card_gap;
    }

    // 浮窗底部状态说明
    let foot_txt = if state.available_avatars.is_empty() {
        "等待 /api/avatars 同步全部形象"
    } else if state.available_avatars.len() > visible_count {
        "已展示前 6 款形象 · 点击即刻切换"
    } else {
        "点击任意形象即刻切换并重载立绘"
    };
    painter.text(
        pos2(popup_r.center().x, popup_r.bottom() - 13.0),
        Align2::CENTER_CENTER,
        foot_txt,
        FontId::proportional(10.0),
        palette::TEXT_MUTED,
    );

    consumed
}

fn avatar_accent_color(av: &AvatarInfo, idx: usize) -> Color32 {
    if let Some(hex) = av
        .palette
        .as_ref()
        .and_then(|v| v.get("accent").or_else(|| v.get("primary")))
        .and_then(|x| x.as_str())
    {
        if let Some(c) = parse_hex_color(hex) {
            return c;
        }
    }
    match idx % 4 {
        0 => palette::NEON_CYAN,
        1 => palette::VIOLET,
        2 => palette::ICE_BLUE,
        _ => palette::ROSE_GOLD,
    }
}

fn parse_hex_color(s: &str) -> Option<Color32> {
    let h = s.trim().strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()?;
    let g = u8::from_str_radix(&h[2..4], 16).ok()?;
    let b = u8::from_str_radix(&h[4..6], 16).ok()?;
    Some(Color32::from_rgb(r, g, b))
}

fn truncate_l2d_label(s: &str, max_chars: usize) -> String {
    let mut it = s.chars();
    let head: String = it.by_ref().take(max_chars).collect();
    if it.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

/// 纯矢量人像轮廓微图标（零 Emoji、零豆腐块）
fn draw_vector_avatar_icon(painter: &Painter, center: Pos2, r: f32, color: Color32) {
    let head_c = pos2(center.x, center.y - r * 0.34);
    painter.circle_stroke(head_c, r * 0.42, mk_stroke(1.25, color));
    let shoulders = [
        pos2(center.x - r * 0.78, center.y + r * 0.72),
        pos2(center.x - r * 0.56, center.y + r * 0.24),
        pos2(center.x, center.y + r * 0.14),
        pos2(center.x + r * 0.56, center.y + r * 0.24),
        pos2(center.x + r * 0.78, center.y + r * 0.72),
    ];
    painter.add(Shape::line(shoulders.to_vec(), mk_stroke(1.25, color)));
}

/// 右下角「热点指引」暗玻璃胶囊开关（丝滑悬停微光过渡，与 7 态动作条和六层 Dock 零重叠）。
fn render_hotspot_toggle(
    ui: &mut Ui,
    painter: &Painter,
    rect: Rect,
    bar_rect: Rect,
    state: &mut Live2DState,
    t: f32,
) -> bool {
    let btn_w = 102.0;
    let btn_h = 30.0;
    let x = (rect.right() - btn_w - 16.0).max(bar_rect.right() + 10.0);
    if x + btn_w > rect.right() - 6.0 {
        return false;
    }
    let r = Rect::from_min_size(pos2(x, rect.bottom() - 46.0), vec2(btn_w, btn_h));
    let resp = ui.interact(r, ui.id().with("l2d_hotspot_hint"), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let hov = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("l2d_hs_hov"), resp.hovered(), 0.14);
    let act = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("l2d_hs_act"), state.show_hotspot_hints, 0.14);
    let glow = act.max(hov * 0.85);
    let col = lerp_color(palette::ICE_BLUE, palette::NEON_CYAN, act);

    if glow > 0.04 {
        painter.rect_filled(
            r.expand(2.0),
            CornerRadius::same(16),
            with_alpha(col, (32.0 * glow) as u8),
        );
    }
    draw_aurora_glass_pill(
        painter,
        r,
        col,
        (200.0 + 36.0 * glow) as u8,
    );

    // 手绘矢量准星图标（开启或悬停时带柔和脉冲光环）
    let ic = pos2(r.left() + 17.0, r.center().y);
    if act > 0.1 {
        let pulse = 0.6 + 0.4 * (t * 3.6).sin().abs();
        painter.circle_filled(ic, 7.6, with_alpha(col, (48.0 * pulse * act) as u8));
    }
    painter.circle_stroke(ic, 5.2, mk_stroke(1.15, col));
    painter.circle_filled(ic, 1.9, lerp_color(col, palette::STARLIGHT, 0.4 * glow));
    painter.text(
        pos2(r.left() + 28.0, r.center().y),
        Align2::LEFT_CENTER,
        "热点指引",
        FontId::proportional(11.2),
        lerp_color(palette::TEXT_SECONDARY, lerp_color(col, palette::STARLIGHT, 0.45), glow),
    );

    if resp.clicked() {
        state.show_hotspot_hints = !state.show_hotspot_hints;
        return true;
    }
    false
}

// ── 矢量图形辅助工具 ─────────────────────────────────────────────────────────────

fn draw_ambient_starfield(painter: &Painter, rect: Rect, t: f32, focus_shift: f32) {
    let para_x = -focus_shift * 26.0;
    for i in 0..84 {
        let fi = i as f32;
        let depth = 0.3 + (i % 3) as f32 * 0.35;
        let u = (fi * 0.618_034 + 0.11).fract();
        let v = (fi * 0.381_966 + t * 0.0028 * depth).fract();
        let sx = rect.left() + (u * rect.width() + para_x * depth).rem_euclid(rect.width());
        let sy = rect.top() + v * rect.height();
        let twinkle = 0.30 + 0.70 * ((t * (1.1 + (i % 5) as f32 * 0.35) + fi * 1.7).sin() * 0.5 + 0.5);
        let alpha = (twinkle * 155.0) as u8;
        let col = match i % 4 {
            0 => Color32::from_rgba_unmultiplied(238, 243, 255, alpha),
            1 => with_alpha(palette::ICE_BLUE, alpha),
            2 => with_alpha(palette::VIOLET, alpha),
            _ => with_alpha(palette::NEON_CYAN, (alpha as f32 * 0.85) as u8),
        };
        let r = if i % 9 == 0 { 1.9 } else { 1.1 };
        painter.circle_filled(pos2(sx, sy), r, col);
    }
}

fn draw_aurora_glass_card(painter: &Painter, rect: Rect, accent: Color32, bg_alpha: u8) {
    let alpha_scale = bg_alpha as f32 / 255.0;
    // 双层深空柔和投影
    painter.rect_filled(
        rect.expand2(vec2(3.0, 3.5)).translate(vec2(0.0, 3.0)),
        CornerRadius::same(16),
        Color32::from_rgba_unmultiplied(3, 5, 11, (72.0 * alpha_scale) as u8),
    );
    painter.rect_filled(
        rect.expand(1.5).translate(vec2(0.0, 1.5)),
        CornerRadius::same(14),
        Color32::from_rgba_unmultiplied(4, 7, 14, (104.0 * alpha_scale) as u8),
    );
    // 主暗玻璃圆角底 + 双层微渐变面
    painter.rect_filled(
        rect,
        CornerRadius::same(13),
        Color32::from_rgba_unmultiplied(10, 15, 27, bg_alpha),
    );
    if rect.width() > 20.0 && rect.height() > 16.0 {
        let inner = rect.shrink(2.0);
        let top_c = with_alpha(
            lerp_color(Color32::from_rgb(0x16, 0x22, 0x3A), accent, 0.14),
            (86.0 * alpha_scale) as u8,
        );
        let bot_c = Color32::from_rgba_unmultiplied(6, 10, 19, (64.0 * alpha_scale) as u8);
        let mut grad = Mesh::default();
        grad.vertices.push(Vertex { pos: inner.left_top(), uv: WHITE_UV, color: top_c });
        grad.vertices.push(Vertex { pos: inner.right_top(), uv: WHITE_UV, color: top_c });
        grad.vertices.push(Vertex { pos: inner.left_bottom(), uv: WHITE_UV, color: bot_c });
        grad.vertices.push(Vertex { pos: inner.right_bottom(), uv: WHITE_UV, color: bot_c });
        grad.add_triangle(0, 1, 3);
        grad.add_triangle(0, 3, 2);
        painter.add(Shape::mesh(grad));

        let margin = (rect.width() * 0.12).clamp(12.0, 34.0);
        let y_top = rect.top() + 1.0;
        painter.line_segment(
            [pos2(rect.left() + margin, y_top), pos2(rect.right() - margin, y_top)],
            mk_stroke(2.4, with_alpha(accent, (44.0 * alpha_scale) as u8)),
        );
        painter.line_segment(
            [pos2(rect.left() + margin + 6.0, y_top), pos2(rect.right() - margin - 6.0, y_top)],
            mk_stroke(1.0, with_alpha(lerp_color(palette::STARLIGHT, accent, 0.45), (165.0 * alpha_scale) as u8)),
        );
    }
    painter.rect_stroke(
        rect,
        CornerRadius::same(13),
        mk_stroke(1.0, with_alpha(accent, (124.0 * alpha_scale) as u8)),
        StrokeKind::Inside,
    );
    if rect.width() > 8.0 && rect.height() > 8.0 {
        painter.rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(12),
            mk_stroke(0.75, Color32::from_rgba_unmultiplied(226, 236, 255, (18.0 * alpha_scale) as u8)),
            StrokeKind::Inside,
        );
    }
}

fn draw_aurora_glass_pill(painter: &Painter, rect: Rect, accent: Color32, bg_alpha: u8) {
    let alpha_scale = bg_alpha as f32 / 255.0;
    let r = (rect.height() * 0.5).clamp(8.0, 22.0) as u8;
    painter.rect_filled(
        rect.expand2(vec2(1.5, 2.0)).translate(vec2(0.0, 2.0)),
        CornerRadius::same(r.saturating_add(1)),
        Color32::from_rgba_unmultiplied(3, 5, 11, (76.0 * alpha_scale) as u8),
    );
    painter.rect_filled(
        rect,
        CornerRadius::same(r),
        Color32::from_rgba_unmultiplied(11, 16, 28, bg_alpha),
    );
    if rect.width() > 36.0 {
        let inset = (rect.height() * 0.45).clamp(10.0, 22.0);
        painter.line_segment(
            [pos2(rect.left() + inset, rect.top() + 1.0), pos2(rect.right() - inset, rect.top() + 1.0)],
            mk_stroke(1.0, with_alpha(lerp_color(palette::STARLIGHT, accent, 0.45), (105.0 * alpha_scale) as u8)),
        );
    }
    painter.rect_stroke(
        rect,
        CornerRadius::same(r),
        mk_stroke(1.0, with_alpha(accent, (132.0 * alpha_scale) as u8)),
        StrokeKind::Inside,
    );
}

fn draw_vector_play_icon(painter: &Painter, center: Pos2, r: f32, color: Color32) {
    painter.add(Shape::convex_polygon(
        vec![
            pos2(center.x - r * 0.7, center.y - r * 0.85),
            pos2(center.x + r * 0.95, center.y),
            pos2(center.x - r * 0.7, center.y + r * 0.85),
        ],
        color,
        Stroke::NONE,
    ));
}

fn draw_vector_four_star(painter: &Painter, c: Pos2, size: f32, color: Color32) {
    let inner = size * 0.28;
    painter.add(Shape::convex_polygon(
        vec![
            pos2(c.x, c.y - size),
            pos2(c.x + inner, c.y - inner),
            pos2(c.x, c.y + size),
            pos2(c.x - inner, c.y - inner),
        ],
        color,
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(
        vec![
            pos2(c.x + size, c.y),
            pos2(c.x + inner, c.y + inner),
            pos2(c.x - size, c.y),
            pos2(c.x - inner, c.y - inner),
        ],
        color,
        Stroke::NONE,
    ));
}

fn draw_arc_polyline(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    start_a: f32,
    end_a: f32,
    segs: usize,
    stroke: Stroke,
) {
    let n = segs.max(2);
    let mut pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let a = start_a + (end_a - start_a) * (i as f32 / n as f32);
        pts.push(pos2(center.x + a.cos() * radius, center.y + a.sin() * radius));
    }
    painter.add(Shape::line(pts, stroke));
}

fn draw_ellipse_stroke(
    painter: &Painter,
    center: Pos2,
    rx: f32,
    ry: f32,
    stroke: Stroke,
    segs: usize,
) {
    let mut pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let a = (i as f32 / segs as f32) * TAU;
        pts.push(pos2(center.x + a.cos() * rx, center.y + a.sin() * ry));
    }
    painter.add(Shape::line(pts, stroke));
}

fn draw_ellipse_filled_approx(painter: &Painter, center: Pos2, rx: f32, ry: f32, color: Color32) {
    let segs = 32;
    let mut pts = Vec::with_capacity(segs);
    for i in 0..segs {
        let a = (i as f32 / segs as f32) * TAU;
        pts.push(pos2(center.x + a.cos() * rx, center.y + a.sin() * ry));
    }
    painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

fn draw_butterfly(painter: &Painter, center: Pos2, size: f32, flap: f32, color: Color32, alpha: u8) {
    let wing = flap.cos().abs().max(0.24);
    let glow = with_alpha(color, alpha / 4);
    painter.circle_filled(center, size * 1.9, glow);

    let fill = with_alpha(color, alpha);
    let left_upper = vec![
        center,
        center + vec2(-size * 1.22 * wing, -size * 0.86),
        center + vec2(-size * 1.38 * wing, size * 0.16),
        center + vec2(-size * 0.22 * wing, size * 0.28),
    ];
    let right_upper = vec![
        center,
        center + vec2(size * 1.22 * wing, -size * 0.86),
        center + vec2(size * 1.38 * wing, size * 0.16),
        center + vec2(size * 0.22 * wing, size * 0.28),
    ];
    painter.add(Shape::convex_polygon(left_upper, fill, Stroke::NONE));
    painter.add(Shape::convex_polygon(right_upper, fill, Stroke::NONE));
    painter.circle_filled(
        center,
        (size * 0.22).max(1.2),
        Color32::from_rgba_unmultiplied(242, 248, 255, alpha),
    );
}

fn draw_stage_particles(painter: &Painter, particles: &[StageParticle]) {
    for p in particles {
        let life = 1.0 - (p.age / p.max_age).clamp(0.0, 1.0);
        let alpha = (life * 238.0) as u8;
        let pos = pos2(p.x, p.y);
        match p.kind {
            ParticleKind::Butterfly => draw_butterfly(painter, pos, p.size, p.phase, p.color, alpha),
            ParticleKind::Heart => {
                let c = with_alpha(p.color, alpha);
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
                let c = with_alpha(p.color, alpha);
                draw_vector_four_star(painter, pos, p.size * 1.15, c);
                painter.circle_filled(pos, p.size * 2.0, with_alpha(p.color, alpha / 4));
            }
        }
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let denom = edge1 - edge0;
    if denom.abs() < 1e-6 {
        return 0.0;
    }
    let t = ((x - edge0) / denom).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn gaussian(x: f32, mu: f32, sigma: f32) -> f32 {
    let d = (x - mu) / sigma.max(1e-4);
    (-0.5 * d * d).exp()
}

fn cover_uv(rect: Rect, tex_size: Vec2) -> Rect {
    let rw = rect.width().max(1.0);
    let rh = rect.height().max(1.0);
    let tw = tex_size.x.max(1.0);
    let th = tex_size.y.max(1.0);
    let r_aspect = rw / rh;
    let t_aspect = tw / th;
    if t_aspect > r_aspect {
        let keep = (r_aspect / t_aspect).clamp(0.1, 1.0);
        let pad = (1.0 - keep) * 0.5;
        Rect::from_min_max(pos2(pad, 0.0), pos2(1.0 - pad, 1.0))
    } else {
        let keep = (t_aspect / r_aspect).clamp(0.1, 1.0);
        let pad = (1.0 - keep) * 0.5;
        Rect::from_min_max(pos2(0.0, pad), pos2(1.0, 1.0 - pad))
    }
}

fn mk_stroke(width: f32, color: Color32) -> Stroke {
    Stroke::new(width, color)
}

fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let k = t.clamp(0.0, 1.0);
    let r = (a.r() as f32 + (b.r() as f32 - a.r() as f32) * k).round() as u8;
    let g = (a.g() as f32 + (b.g() as f32 - a.g() as f32) * k).round() as u8;
    let bl = (a.b() as f32 + (b.b() as f32 - a.b() as f32) * k).round() as u8;
    Color32::from_rgb(r, g, bl)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_7_spring_nodes_converge_and_lag_smoothly() {
        let mut st = Live2DState::new();
        st.set_pointer_normalized(0.85, -0.45);
        for _ in 0..40 {
            st.step(0.016);
        }
        assert!(st.head_yaw.pos > 0.3, "head_yaw 弹簧应跟随鼠标正偏航");
        assert!(st.head_pitch.pos < -0.1, "head_pitch 弹簧应跟随鼠标俯仰");
        assert!(st.hair_lag.pos.abs() > 0.05, "hair_lag 二级弹簧应产生耦合跟随");
        assert!(st.skirt_lag.pos.abs() > 0.02, "skirt_lag 二级弹簧应产生耦合摆动");
    }

    #[test]
    fn test_5_choreographies_multi_stage_progression() {
        for cid in ChoreographyId::ALL {
            let mut st = Live2DState::default();
            st.start_choreography(cid, pos2(400.0, 300.0));
            let first = st.active_choreography().expect("应进入第 1 阶段");
            assert_eq!(first.0, cid);
            assert_eq!(first.1, 1);
            assert_eq!(first.2, 3);

            // 步进至完成全部 3 阶段
            for _ in 0..400 {
                st.tick(0.02);
            }
            assert!(
                st.active_choreography().is_none(),
                "编舞 {:?} 应在总时长结束后优雅收势",
                cid
            );
        }
    }

    #[test]
    fn test_36_slice_deform_grid_topology() {
        let mut st = Live2DState::default();
        st.set_pointer_normalized(0.6, 0.2);
        st.tick(0.02);
        let r = Rect::from_min_size(pos2(200.0, 100.0), vec2(320.0, 520.0));
        let grid = build_36_slice_deform_grid(r, &st, 1.25);
        assert_eq!(grid.rows.len(), MESH_SLICES + 1);
        for row in &grid.rows {
            assert!(row[0].x < row[1].x && row[1].x < row[2].x);
        }
    }

    #[test]
    fn test_zero_tofu_characters_in_live2d_texts() {
        let forbidden = ['✦', '✧', '⌕', '🛡', '🦋', '🌌', '↻', '⚡', '♥', '♡'];
        for act in Live2DAction::ALL {
            for ch in forbidden {
                assert!(!act.default_speech().contains(ch));
                assert!(!act.label_zh().contains(ch));
            }
        }
        for cid in ChoreographyId::ALL {
            for ch in forbidden {
                assert!(!cid.label_zh().contains(ch));
            }
            for step in cid.steps() {
                for ch in forbidden {
                    assert!(!step.speech.contains(ch));
                }
            }
        }
    }

    #[test]
    fn test_avatar_picker_state_and_headless_render() {
        let mut st = Live2DState::default();
        assert!(!st.avatar_picker_open);
        assert_eq!(st.active_avatar_id, "default");
        assert!(st.available_avatars.is_empty());
        assert!(st.pending_select_avatar.is_none());

        let resp = AvatarsListResponse {
            ok: true,
            active_id: "aurora-mage".to_string(),
            stage_mode: "live2d".to_string(),
            avatars: vec![
                AvatarInfo {
                    id: "default".to_string(),
                    name: "墨曜月灵".to_string(),
                    subtitle: "默认原生守护".to_string(),
                    kind: "layered-2d".to_string(),
                    builtin: true,
                    ..Default::default()
                },
                AvatarInfo {
                    id: "aurora-mage".to_string(),
                    name: "极光星使".to_string(),
                    subtitle: "自定义导入形象".to_string(),
                    kind: "live2d".to_string(),
                    builtin: false,
                    ..Default::default()
                },
            ],
            error: None,
        };
        st.apply_avatars_list(&resp);
        assert_eq!(st.available_avatars.len(), 2);
        assert_eq!(st.active_avatar_id, "aurora-mage");

        // 展开形象选择浮窗并执行无头渲染，验证零 panic 且生成图元
        st.avatar_picker_open = true;
        let mut bank = Live2DTextureBank::new(None);
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = render_live2d_stage(ui, &mut st, &mut bank, 1.5, 0.016, None);
            });
        });
        assert!(!out.shapes.is_empty());

        st.pending_select_avatar = Some("default".to_string());
        assert_eq!(st.take_pending_avatar_select().as_deref(), Some("default"));
        assert!(st.take_pending_avatar_select().is_none());
    }
}
