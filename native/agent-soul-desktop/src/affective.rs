//! AgentSoulNative v2.2 `AffectiveDirector` —— 6 态声画情绪闭环状态机。
//!
//! 彻底取代旧版“每 120 字扫全文关键词导致重复惊讶/全程锁死托腮”的粗暴触发：
//! - **Reasoning**：深度思考增量阶段 → 触发 `think_chin` 托腮思索 + 视线微上抬，告别思考几十秒干瞪眼；
//! - **ToolWorking**：工具调用执行阶段 → 专注微倾姿态 + 瞳孔微追视活跃区；
//! - **Speaking**：流式正文 / 本机 TTS 朗读 → 自然柔和微点头 + PCM RMS / 协同口型；
//! - **Success**：回合成功完成 → 轻柔 `wave_hello` 或 `happy_cheer` + 笑眼；
//! - **Affection**：仅对**最新增量短句**含温情/表扬信号触发一次冷却防抖的 `heart_hands` / `wink_playful` / `shy_fidget` + 红晕；
//! - **NeedsApproval**：出现 `ask_user` / Artifact 审阅等待拍板 → 轻微警觉提醒。
//!
//! 内置严格冷却防抖（Cooldown）与 Zen 静谧模式尊重（Zen 模式下自动静默保持端庄待机）。

use crate::live2d::Live2DAction;

/// 全局普通 3D 动作最小防抖间隔（秒）。
pub const DEFAULT_MOTION_COOLDOWN_SEC: f64 = 4.5;
/// Affection 温情表演专属防抖间隔（秒）。
pub const DEFAULT_AFFECTION_COOLDOWN_SEC: f64 = 18.0;
/// NeedsApproval 等待拍板提醒防抖间隔（秒）。
pub const DEFAULT_APPROVAL_COOLDOWN_SEC: f64 = 6.0;
/// 增量短句滑动窗口字符上限（绝不回扫整篇历史正文）。
const RECENT_DELTA_WINDOW_CHARS: usize = 48;

/// 6 态声画情绪状态机（外加平静基准态 `Idle`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AffectiveState {
    /// 平静基准待机态
    #[default]
    Idle,
    /// 1. 深度思考增量阶段（托腮思索 + 视线微上抬）
    Reasoning,
    /// 2. 执行工具阶段（专注微倾 + 瞳孔微追视活跃区）
    ToolWorking,
    /// 3. 流式正文 / TTS 朗读（自然微点头 + 口型同步）
    Speaking,
    /// 4. 回合成功完成（轻柔挥手/欢呼 + 笑眼）
    Success,
    /// 5. 最新增量短句含温情/表扬信号（比心/眨眼/害羞 + 红晕）
    Affection,
    /// 6. 出现 `ask_user` 或待审阅 Artifact（轻微警觉提醒）
    NeedsApproval,
}

impl AffectiveState {
    #[allow(dead_code)]
    pub const ACTIVE_SIX: [Self; 6] = [
        Self::Reasoning,
        Self::ToolWorking,
        Self::Speaking,
        Self::Success,
        Self::Affection,
        Self::NeedsApproval,
    ];

    #[allow(dead_code)]
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Idle => "待机",
            Self::Reasoning => "思索",
            Self::ToolWorking => "专注",
            Self::Speaking => "诉说",
            Self::Success => "欣喜",
            Self::Affection => "温情",
            Self::NeedsApproval => "待拍板",
        }
    }
}

/// 实时叠加到 SoulRig / Live2D 的连续调制信号（每帧平滑融合，Zen 模式自动全零）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AffectiveModulation {
    /// 视线偏移 `[nx, ny]`（`+x` 向右，`+y` 向上；Reasoning 微上抬、ToolWorking 微追视活跃区）
    pub gaze_bias: [f32; 2],
    /// Speaking 阶段柔和微点头幅度 `[0.0, 1.0]`
    pub nod_intensity: f32,
    /// 脸颊红晕温和叠加 `[0.0, 1.0]`
    pub blush_boost: f32,
    /// 笑眼弧度温和叠加 `[0.0, 1.0]`
    pub smile_boost: f32,
}

impl AffectiveModulation {
    pub const ZERO: Self = Self {
        gaze_bias: [0.0, 0.0],
        nod_intensity: 0.0,
        blush_boost: 0.0,
        smile_boost: 0.0,
    };

    #[allow(dead_code)]
    pub fn is_active(&self) -> bool {
        self.gaze_bias[0].abs() > 1e-3
            || self.gaze_bias[1].abs() > 1e-3
            || self.nod_intensity > 1e-3
            || self.blush_boost > 1e-3
            || self.smile_boost > 1e-3
    }
}

/// 离散声画切换指令（由主循环消费并下发给 `Live2DState` 与 `SoulRigStageController`）。
#[derive(Debug, Clone, PartialEq)]
pub struct AffectiveDirective {
    pub state: AffectiveState,
    pub action: Live2DAction,
    pub motion_id: Option<&'static str>,
    pub whisper: Option<String>,
}

/// `AffectiveDirector` —— 声画情绪闭环导演。
#[derive(Debug, Clone)]
pub struct AffectiveDirector {
    state: AffectiveState,
    zen_mode: bool,
    now_sec: f64,
    state_entered_sec: f64,
    last_motion_sec: f64,
    last_affection_sec: f64,
    last_approval_sec: f64,

    motion_cooldown_sec: f64,
    affection_cooldown_sec: f64,
    approval_cooldown_sec: f64,

    turn_active: bool,
    reasoning_motion_fired_this_turn: bool,
    affection_fired_this_turn: bool,
    tts_speaking: bool,
    affection_cycle: usize,
    success_cycle: usize,

    /// 仅缓存**最新增量短句**（滑窗 <= 48 字符，句末标点截断旧句，绝不扫全文）
    recent_delta_buf: String,
    pending_directive: Option<AffectiveDirective>,
}

impl Default for AffectiveDirector {
    fn default() -> Self {
        Self::new()
    }
}

impl AffectiveDirector {
    pub fn new() -> Self {
        Self {
            state: AffectiveState::Idle,
            zen_mode: false,
            now_sec: 100.0, // 预留充裕初始时钟偏移，保证首轮首次事件不被冷启动 0.0 误挡
            state_entered_sec: 100.0,
            last_motion_sec: 0.0,
            last_affection_sec: 0.0,
            last_approval_sec: 0.0,
            motion_cooldown_sec: DEFAULT_MOTION_COOLDOWN_SEC,
            affection_cooldown_sec: DEFAULT_AFFECTION_COOLDOWN_SEC,
            approval_cooldown_sec: DEFAULT_APPROVAL_COOLDOWN_SEC,
            turn_active: false,
            reasoning_motion_fired_this_turn: false,
            affection_fired_this_turn: false,
            tts_speaking: false,
            affection_cycle: 0,
            success_cycle: 0,
            recent_delta_buf: String::new(),
            pending_directive: None,
        }
    }

    #[allow(dead_code)]
    pub fn current_state(&self) -> AffectiveState {
        self.state
    }

    #[allow(dead_code)]
    pub fn is_zen_mode(&self) -> bool {
        self.zen_mode
    }

    /// 切换 Zen 静谧模式：开启时立即收敛为端庄待机并静默抑制所有新声画表演。
    pub fn set_zen_mode(&mut self, zen: bool) {
        if self.zen_mode == zen {
            return;
        }
        self.zen_mode = zen;
        if zen {
            self.state = AffectiveState::Idle;
            self.state_entered_sec = self.now_sec;
            self.recent_delta_buf.clear();
            self.pending_directive = Some(AffectiveDirective {
                state: AffectiveState::Idle,
                action: Live2DAction::Idle,
                motion_id: Some("free_idle"),
                whisper: None,
            });
        }
    }

    /// 推进逻辑时钟（秒），在短暂喜悦/温情状态自然收尾后平滑回归端庄待机。
    pub fn advance(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        self.now_sec += dt.clamp(0.0, 0.25) as f64;
        if self.zen_mode {
            self.state = AffectiveState::Idle;
            return;
        }
        let elapsed_in_state = self.now_sec - self.state_entered_sec;
        match self.state {
            AffectiveState::Success if elapsed_in_state >= 4.2 && !self.tts_speaking => {
                self.state = AffectiveState::Idle;
                self.state_entered_sec = self.now_sec;
            }
            AffectiveState::Affection
                if elapsed_in_state >= 4.5 && !self.turn_active && !self.tts_speaking =>
            {
                self.state = AffectiveState::Idle;
                self.state_entered_sec = self.now_sec;
            }
            AffectiveState::Speaking
                if !self.turn_active && !self.tts_speaking && elapsed_in_state >= 1.4 =>
            {
                self.state = AffectiveState::Idle;
                self.state_entered_sec = self.now_sec;
            }
            _ => {}
        }
    }

    /// 取出待下发给舞台的离散情绪表演指令。
    pub fn take_directive(&mut self) -> Option<AffectiveDirective> {
        self.pending_directive.take()
    }

    /// 获取当前帧连续调制参数（视线偏置 / 朗读微点头 / 红晕 / 笑眼）。
    pub fn current_modulation(&self) -> AffectiveModulation {
        if self.zen_mode {
            return AffectiveModulation::ZERO;
        }
        let age = (self.now_sec - self.state_entered_sec).max(0.0) as f32;
        match self.state {
            AffectiveState::Idle => AffectiveModulation::ZERO,
            AffectiveState::Reasoning => AffectiveModulation {
                gaze_bias: [0.16, 0.30], // 托腮思索时眼神自然微上抬
                nod_intensity: 0.0,
                blush_boost: 0.0,
                smile_boost: 0.0,
            },
            AffectiveState::ToolWorking => AffectiveModulation {
                gaze_bias: [-0.20, -0.14], // 专注微倾并轻微追视活跃工作区
                nod_intensity: 0.0,
                blush_boost: 0.0,
                smile_boost: 0.0,
            },
            AffectiveState::Speaking => AffectiveModulation {
                gaze_bias: [0.0, 0.02],
                nod_intensity: 0.62,
                blush_boost: 0.0,
                smile_boost: 0.16,
            },
            AffectiveState::Success => {
                let fade = (1.0 - (age / 4.2)).clamp(0.0, 1.0);
                AffectiveModulation {
                    gaze_bias: [0.0, 0.05 * fade],
                    nod_intensity: 0.0,
                    blush_boost: 0.18 * fade,
                    smile_boost: 0.72 * fade,
                }
            }
            AffectiveState::Affection => {
                let fade = (1.0 - (age / 4.8)).clamp(0.25, 1.0);
                AffectiveModulation {
                    gaze_bias: [0.0, 0.04 * fade],
                    nod_intensity: if self.turn_active || self.tts_speaking {
                        0.38
                    } else {
                        0.0
                    },
                    blush_boost: 0.68 * fade,
                    smile_boost: 0.78 * fade,
                }
            }
            AffectiveState::NeedsApproval => AffectiveModulation {
                gaze_bias: [0.0, 0.10],
                nod_intensity: 0.0,
                blush_boost: 0.0,
                smile_boost: 0.0,
            },
        }
    }

    /// 新一轮对话开始：重置本轮一次性计数与增量短句滑窗。
    pub fn on_turn_start(&mut self) {
        self.turn_active = true;
        self.reasoning_motion_fired_this_turn = false;
        self.affection_fired_this_turn = false;
        self.recent_delta_buf.clear();
    }

    /// 1. 深度思考增量阶段：`Reasoning` → 触发 `think_chin` 托腮思索 + 视线微上抬。
    pub fn on_reasoning_delta(&mut self, delta: &str) {
        if delta.trim().is_empty() {
            return;
        }
        self.turn_active = true;
        if self.zen_mode {
            return;
        }
        let entered_newly = self.state != AffectiveState::Reasoning;
        if entered_newly {
            self.state = AffectiveState::Reasoning;
            self.state_entered_sec = self.now_sec;
        }
        if !self.reasoning_motion_fired_this_turn && self.can_fire_motion() {
            self.reasoning_motion_fired_this_turn = true;
            self.last_motion_sec = self.now_sec;
            self.pending_directive = Some(AffectiveDirective {
                state: AffectiveState::Reasoning,
                action: Live2DAction::Think,
                motion_id: Some("think_chin"),
                whisper: None,
            });
        } else if entered_newly {
            self.pending_directive = Some(AffectiveDirective {
                state: AffectiveState::Reasoning,
                action: Live2DAction::Think,
                motion_id: None,
                whisper: None,
            });
        }
    }

    /// 2. 执行工具阶段：`ToolWorking` → 专注微倾姿态 + 瞳孔微追视活跃区。
    pub fn on_tool_working(&mut self, tool_name: &str) {
        self.turn_active = true;
        let lower = tool_name.trim().to_ascii_lowercase();
        if lower == "ask_user" || lower.contains("ask_user") || lower.contains("request_approval") {
            self.on_needs_approval("有待拍板的确认问题，请查看对话区");
            return;
        }
        if self.zen_mode {
            return;
        }
        let entered_newly = self.state != AffectiveState::ToolWorking;
        if entered_newly {
            self.state = AffectiveState::ToolWorking;
            self.state_entered_sec = self.now_sec;
            self.pending_directive = Some(AffectiveDirective {
                state: AffectiveState::ToolWorking,
                action: Live2DAction::Focus,
                motion_id: None,
                whisper: None,
            });
        }
    }

    /// 3 & 5. 流式正文增量阶段：
    /// - 仅扫描**最新增量短句**（滑窗 <= 48 字），命中温情/表扬信号且冷却已过时触发一次 `Affection`；
    /// - 其余常规流式吐字进入 `Speaking`（自然微点头 + 口型协同）。
    pub fn on_speaking_delta(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        self.turn_active = true;
        self.push_recent_delta(delta);

        if self.zen_mode {
            return;
        }

        // 优先检测最新增量短句中的温情/表扬信号（严格防抖：每轮最多 1 次 + 18s 冷却）
        if !self.affection_fired_this_turn
            && self.can_fire_affection()
            && contains_affection_signal(&self.recent_delta_buf)
        {
            self.affection_fired_this_turn = true;
            self.last_affection_sec = self.now_sec;
            self.last_motion_sec = self.now_sec;
            self.state = AffectiveState::Affection;
            self.state_entered_sec = self.now_sec;

            const AFFECTION_MOTIONS: [&str; 3] = ["heart_hands", "wink_playful", "shy_fidget"];
            let mid = AFFECTION_MOTIONS[self.affection_cycle % AFFECTION_MOTIONS.len()];
            self.affection_cycle = self.affection_cycle.wrapping_add(1);

            self.pending_directive = Some(AffectiveDirective {
                state: AffectiveState::Affection,
                action: Live2DAction::Happy,
                motion_id: Some(mid),
                whisper: None,
            });
            return;
        }

        // 若当前已处于短时 Affection 展示期（< 3.2s），不立刻把红晕/笑眼抹掉
        if self.state == AffectiveState::Affection && (self.now_sec - self.state_entered_sec) < 3.2
        {
            return;
        }

        if self.state != AffectiveState::Speaking {
            self.state = AffectiveState::Speaking;
            self.state_entered_sec = self.now_sec;
            self.pending_directive = Some(AffectiveDirective {
                state: AffectiveState::Speaking,
                action: Live2DAction::Idle,
                motion_id: None,
                whisper: None,
            });
        }
    }

    /// 本机 TTS 原声朗读状态同步（播报期间同步驱动 `Speaking` 自然点头）。
    pub fn on_tts_speaking(&mut self, active: bool) {
        let prev = self.tts_speaking;
        self.tts_speaking = active;
        if self.zen_mode {
            return;
        }
        if active
            && !prev
            && !matches!(
                self.state,
                AffectiveState::Affection | AffectiveState::NeedsApproval
            )
        {
            self.state = AffectiveState::Speaking;
            self.state_entered_sec = self.now_sec;
        }
    }

    /// 4. 回合结束：正常成功完成 → `Success`（轻柔 `wave_hello` 或 `happy_cheer` + 笑眼）；
    ///    若异常中止或当前正在等待拍板，则不误播庆祝动作。
    pub fn on_turn_success(&mut self, had_error_or_abort: bool) {
        self.turn_active = false;
        self.recent_delta_buf.clear();
        if self.zen_mode {
            self.state = AffectiveState::Idle;
            return;
        }
        if had_error_or_abort {
            if self.state != AffectiveState::NeedsApproval {
                self.state = AffectiveState::Idle;
                self.state_entered_sec = self.now_sec;
                self.pending_directive = Some(AffectiveDirective {
                    state: AffectiveState::Idle,
                    action: Live2DAction::Idle,
                    motion_id: None,
                    whisper: None,
                });
            }
            return;
        }
        if self.state == AffectiveState::NeedsApproval {
            return;
        }
        // 若刚在本轮尾声展示过 Affection（< 3.5s），保持温柔收尾，不抢镜打断
        if self.state == AffectiveState::Affection && (self.now_sec - self.state_entered_sec) < 3.5
        {
            return;
        }

        self.state = AffectiveState::Success;
        self.state_entered_sec = self.now_sec;
        let motion_id = if self.can_fire_motion() {
            self.last_motion_sec = self.now_sec;
            const SUCCESS_MOTIONS: [&str; 2] = ["wave_hello", "happy_cheer"];
            let mid = SUCCESS_MOTIONS[self.success_cycle % SUCCESS_MOTIONS.len()];
            self.success_cycle = self.success_cycle.wrapping_add(1);
            Some(mid)
        } else {
            None
        };
        self.pending_directive = Some(AffectiveDirective {
            state: AffectiveState::Success,
            action: Live2DAction::Happy,
            motion_id,
            whisper: None,
        });
    }

    /// 6. 出现 `ask_user` / 待审阅 Artifact → `NeedsApproval`（轻微警觉提醒）。
    pub fn on_needs_approval(&mut self, reason: &str) {
        if self.zen_mode {
            return;
        }
        if (self.now_sec - self.last_approval_sec) < self.approval_cooldown_sec
            && self.state == AffectiveState::NeedsApproval
        {
            return;
        }
        self.last_approval_sec = self.now_sec;
        self.state = AffectiveState::NeedsApproval;
        self.state_entered_sec = self.now_sec;
        let whisper = {
            let trimmed = reason.trim();
            if trimmed.is_empty() {
                Some("有待拍板的事项，等待你的确认。".to_string())
            } else {
                Some(trimmed.chars().take(48).collect())
            }
        };
        let motion_id = if self.can_fire_motion() {
            self.last_motion_sec = self.now_sec;
            Some("point_explain")
        } else {
            None
        };
        self.pending_directive = Some(AffectiveDirective {
            state: AffectiveState::NeedsApproval,
            action: Live2DAction::Alert,
            motion_id,
            whisper,
        });
    }

    /// 用户已完成拍板/审阅后平滑解除 `NeedsApproval` 警觉态。
    pub fn on_approval_resolved(&mut self) {
        if self.state == AffectiveState::NeedsApproval {
            self.state = AffectiveState::Idle;
            self.state_entered_sec = self.now_sec;
            if !self.zen_mode {
                self.pending_directive = Some(AffectiveDirective {
                    state: AffectiveState::Idle,
                    action: Live2DAction::Idle,
                    motion_id: None,
                    whisper: None,
                });
            }
        }
    }

    fn can_fire_motion(&self) -> bool {
        (self.now_sec - self.last_motion_sec) >= self.motion_cooldown_sec
    }

    fn can_fire_affection(&self) -> bool {
        (self.now_sec - self.last_affection_sec) >= self.affection_cooldown_sec
    }

    /// 维护最新增量短句滑窗：遇到换行或句末强标点时只保留最新分句，防止旧词反复被扫。
    fn push_recent_delta(&mut self, delta: &str) {
        // 如果之前缓冲区已以句末标点收尾，新增量进来即开启全新一句
        if self
            .recent_delta_buf
            .chars()
            .next_back()
            .is_some_and(|c| matches!(c, '。' | '！' | '？' | '!' | '?' | '\n'))
        {
            self.recent_delta_buf.clear();
        }
        self.recent_delta_buf.push_str(delta);

        // 若增量本身包含多句，优先裁剪到最后一个未结束或刚结束的短句
        let char_count = self.recent_delta_buf.chars().count();
        if char_count > RECENT_DELTA_WINDOW_CHARS {
            let skip = char_count - RECENT_DELTA_WINDOW_CHARS;
            self.recent_delta_buf = self.recent_delta_buf.chars().skip(skip).collect();
        }
    }
}

/// 温情 / 表扬 / 鼓励语义信号检测（仅作用于最新增量短句）。
fn contains_affection_signal(snippet: &str) -> bool {
    let trimmed = snippet.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    const KEYS: &[&str] = &[
        "谢谢你",
        "多谢你",
        "辛苦啦",
        "辛苦了",
        "真棒",
        "太棒了",
        "好厉害",
        "干得漂亮",
        "很温暖",
        "温暖",
        "陪着你",
        "一直都在",
        "喜欢你",
        "比心",
        "害羞",
        "脸红",
        "俏皮",
        "心动",
        "夸你",
        "thank you",
        "appreciate you",
        "well done",
        "proud of you",
        "heart",
        "blush",
    ];
    KEYS.iter().any(|k| lower.contains(k))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 按真实帧步长 (50ms) 连续推进 `secs` 秒，真实模拟渲染主循环时钟步进（保留 `advance` 的 0.25s 单帧安全夹紧）。
    fn advance_secs(dir: &mut AffectiveDirector, secs: f32) {
        let steps = (secs / 0.05).ceil() as usize;
        for _ in 0..steps {
            dir.advance(0.05);
        }
    }

    #[test]
    fn test_01_all_six_states_transitions_and_modulations() {
        let mut dir = AffectiveDirector::new();
        assert_eq!(dir.current_state(), AffectiveState::Idle);
        assert_eq!(dir.current_modulation(), AffectiveModulation::ZERO);

        // 1. Reasoning（深度思考 → think_chin + 视线微上抬）
        dir.on_turn_start();
        dir.on_reasoning_delta("让我先梳理一下全局架构和调用链");
        assert_eq!(dir.current_state(), AffectiveState::Reasoning);
        let d1 = dir
            .take_directive()
            .expect("reasoning should emit directive");
        assert_eq!(d1.state, AffectiveState::Reasoning);
        assert_eq!(d1.action, Live2DAction::Think);
        assert_eq!(d1.motion_id, Some("think_chin"));
        assert!(
            dir.current_modulation().gaze_bias[1] > 0.2,
            "Reasoning 应上抬视线"
        );

        // 持续收到思考增量绝不重复刷 think_chin
        advance_secs(&mut dir, 1.0);
        dir.on_reasoning_delta("再核对一下边界条件...");
        assert!(
            dir.take_directive().is_none(),
            "同一轮持续思考不应重复触发动作"
        );

        // 2. ToolWorking（执行工具 → 专注微倾 + 瞳孔微追视活跃区）
        advance_secs(&mut dir, 1.0);
        dir.on_tool_working("read_file");
        assert_eq!(dir.current_state(), AffectiveState::ToolWorking);
        let d2 = dir
            .take_directive()
            .expect("tool working should emit Focus");
        assert_eq!(d2.action, Live2DAction::Focus);
        assert!(d2.motion_id.is_none());
        let mod_tool = dir.current_modulation();
        assert!(
            mod_tool.gaze_bias[0].abs() > 0.1,
            "ToolWorking 应微追视活跃区"
        );

        // 3. Speaking（流式正文 → 自然微点头）
        advance_secs(&mut dir, 1.0);
        dir.on_speaking_delta("我已经核对完相关模块的实现细节，");
        assert_eq!(dir.current_state(), AffectiveState::Speaking);
        let d3 = dir.take_directive().expect("speaking should emit Idle/nod");
        assert_eq!(d3.state, AffectiveState::Speaking);
        assert!(
            dir.current_modulation().nod_intensity > 0.5,
            "Speaking 应驱动自然微点头"
        );

        // 5. Affection（最新增量短句含温情信号 → heart_hands/wink_playful/shy_fidget + 红晕）
        advance_secs(&mut dir, 5.0);
        dir.on_speaking_delta("谢谢你一直以来的信任，我会陪着你稳稳推进！");
        assert_eq!(dir.current_state(), AffectiveState::Affection);
        let d5 = dir
            .take_directive()
            .expect("affection should emit directive");
        assert_eq!(d5.state, AffectiveState::Affection);
        assert_eq!(d5.action, Live2DAction::Happy);
        assert_eq!(d5.motion_id, Some("heart_hands"));
        assert!(
            dir.current_modulation().blush_boost > 0.5,
            "Affection 应叠加红晕"
        );

        // 4. Success（回合成功完成 → 轻柔 wave_hello / happy_cheer + 笑眼）
        advance_secs(&mut dir, 5.0);
        dir.on_turn_success(false);
        assert_eq!(dir.current_state(), AffectiveState::Success);
        let d4 = dir.take_directive().expect("success should emit directive");
        assert_eq!(d4.state, AffectiveState::Success);
        assert_eq!(d4.action, Live2DAction::Happy);
        assert!(matches!(d4.motion_id, Some("wave_hello" | "happy_cheer")));
        assert!(
            dir.current_modulation().smile_boost > 0.5,
            "Success 应叠加笑眼"
        );

        // 6. NeedsApproval（ask_user / Artifact 审阅等待拍板 → 轻微警觉提醒）
        advance_secs(&mut dir, 5.0);
        dir.on_needs_approval("产物实施计划等待你的 Proceed 审批");
        assert_eq!(dir.current_state(), AffectiveState::NeedsApproval);
        let d6 = dir
            .take_directive()
            .expect("approval should emit directive");
        assert_eq!(d6.state, AffectiveState::NeedsApproval);
        assert_eq!(d6.action, Live2DAction::Alert);
        assert!(d6.whisper.as_deref().is_some_and(|w| w.contains("Proceed")));

        // 拍板后恢复平静
        dir.on_approval_resolved();
        assert_eq!(dir.current_state(), AffectiveState::Idle);
    }

    #[test]
    fn test_02_affection_cooldown_and_incremental_only_never_repeats_on_long_reply() {
        let mut dir = AffectiveDirector::new();
        dir.on_turn_start();

        // 首次增量命中温情词 -> 触发一次 Affection
        dir.on_speaking_delta("谢谢你，这组设计真棒！");
        let first = dir.take_directive().expect("first affection must fire");
        assert_eq!(first.state, AffectiveState::Affection);
        assert_eq!(first.motion_id, Some("heart_hands"));

        // 同一轮后续再推 400 字普通技术内容和重复夸奖，绝不能每 120 字重复误触！
        for _ in 0..20 {
            advance_secs(&mut dir, 0.2);
            dir.on_speaking_delta("这里继续输出很长的技术细节说明与模块分析，谢谢你辛苦了。");
            if let Some(d) = dir.take_directive() {
                assert_ne!(
                    d.state,
                    AffectiveState::Affection,
                    "同一轮及冷却期内绝不能重复触发 Affection"
                );
            }
        }

        // 新一轮但在 18s 冷却期内依然被防抖拦截
        dir.on_turn_success(false);
        let _ = dir.take_directive();
        advance_secs(&mut dir, 5.0);
        dir.on_turn_start();
        dir.on_speaking_delta("干得漂亮，辛苦啦！");
        if let Some(d) = dir.take_directive() {
            assert_ne!(
                d.state,
                AffectiveState::Affection,
                "18s 冷却未满时新一轮也不应重复触发 Affection"
            );
        }

        // 超过 18s 冷却后新一轮恢复可触发，且轮换到下一个动作 wink_playful
        advance_secs(&mut dir, 20.0);
        dir.on_turn_start();
        dir.on_speaking_delta("太棒了，非常温暖的体验！");
        let second = dir
            .take_directive()
            .expect("post-cooldown affection should fire");
        assert_eq!(second.state, AffectiveState::Affection);
        assert_eq!(second.motion_id, Some("wink_playful"));
    }

    #[test]
    fn test_03_zen_mode_suppresses_all_affective_animations() {
        let mut dir = AffectiveDirector::new();
        dir.set_zen_mode(true);
        let zen_reset = dir
            .take_directive()
            .expect("entering zen should reset to free_idle");
        assert_eq!(zen_reset.state, AffectiveState::Idle);
        assert_eq!(zen_reset.motion_id, Some("free_idle"));

        // Zen 模式下所有 6 态事件均保持端庄静默，零指令、零调制
        dir.on_turn_start();
        dir.on_reasoning_delta("深度分析系统设计...");
        dir.on_tool_working("run_command");
        dir.on_speaking_delta("谢谢你，太棒了！");
        dir.on_needs_approval("等待审批");
        dir.on_turn_success(false);
        advance_secs(&mut dir, 1.0);

        assert_eq!(dir.current_state(), AffectiveState::Idle);
        assert!(
            dir.take_directive().is_none(),
            "Zen 模式下不应发出任何声画表演指令"
        );
        assert_eq!(dir.current_modulation(), AffectiveModulation::ZERO);

        // 退出 Zen 后立即恢复 6 态响应
        dir.set_zen_mode(false);
        advance_secs(&mut dir, 6.0);
        dir.on_turn_start();
        dir.on_reasoning_delta("重新开始深度推演");
        let after = dir
            .take_directive()
            .expect("leaving zen should resume affective director");
        assert_eq!(after.state, AffectiveState::Reasoning);
        assert_eq!(after.motion_id, Some("think_chin"));
    }

    #[test]
    fn test_04_ask_user_tool_maps_directly_to_needs_approval() {
        let mut dir = AffectiveDirector::new();
        dir.on_turn_start();
        dir.on_tool_working("ask_user");
        assert_eq!(dir.current_state(), AffectiveState::NeedsApproval);
        let d = dir.take_directive().expect("ask_user tool must alert");
        assert_eq!(d.action, Live2DAction::Alert);
        assert!(d.whisper.is_some());
    }
}
