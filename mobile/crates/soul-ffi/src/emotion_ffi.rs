//! 情绪状态（FFI 21 B 节，内核 K-21 `soul_core::emotion`）。界面：灵境的情绪「底色」和「性格」设置。
//!
//! 进提示词按使用者给的 MORPH Affect V4 设计（`android-port/parity/v4.2.4-对齐/情绪-MORPH-Affect-V4.md`）：
//! 六维状态（效价、唤醒、支配、依恋、张力、私密亲密张力）只转成自然语言放进包尾「情绪姿态」段，不注入裸数值；
//! L0 侧写每轮都带，L1 冲激引导在本轮冲激强时挂上，L2 表达门控按状态加；普通回合 ≤ 200 token，自主回合 ≤ 320 token。
//! 开关 `set_emotion_inject` 默认开。电脑端普通对话不注入（只在主动搭话判断里注入），这里是有意不同。
//! 换了气质预设，下一轮的提示词就跟着变。

use chrono::{DateTime, Local, SecondsFormat};

use crate::engine::SoulEngine;
use crate::error::SoulError;

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EmotionPoint {
    /// 本地时区 ISO 8601。
    pub at: String,
    pub valence: f64,
    pub arousal: f64,
    pub dominant: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EmotionStateView {
    /// -1..1。
    pub valence: f64,
    /// 0..1。
    pub arousal: f64,
    /// 0..1。
    pub intensity: f64,
    /// `neutral` / `happy` / `tease` / `warm` / `think` / `curious` / `shock` / `shy` / `pout` / `sleepy`。
    pub dominant: String,
    /// 中文，如「温柔关切」。
    pub dominant_label: String,
    /// 当前气质预设的代码。
    pub preset: String,
    /// 还没演化过为 null。
    pub updated_at: Option<String>,
    /// 最近 ≤ 24 个点，旧的在前。
    pub timeline: Vec<EmotionPoint>,
    /// 情绪进提示词的开关（默认开）。
    #[uniffi(default = true)]
    pub inject_enabled: bool,
    /// MORPH Affect V4 的另外四维（0..1）：支配度、依恋度、认知张力、高阶亲密张力（私密维）。
    /// 公开场景下给的是对外投影：desire 为 0，affection 降级（≤ 0.5）。
    #[uniffi(default = 0.5)]
    pub dominance: f64,
    #[uniffi(default = 0.5)]
    pub affection: f64,
    #[uniffi(default = 0.2)]
    pub tension: f64,
    #[uniffi(default = 0.0)]
    pub desire: f64,
    /// 公开场景（Safe-Projection）标志，默认关（手机本机只有机主一个人，按私密受控场景处理）。
    #[uniffi(default = false)]
    pub public_scene: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EmotionPresetInfo {
    /// `balanced` / `lively` / `gentle` / `tsundere` / `calm`。
    pub code: String,
    pub label: String,
    pub description: String,
    pub current: bool,
}

fn iso(ms: u64) -> Option<String> {
    (ms > 0).then(|| DateTime::from_timestamp_millis(ms as i64).map(|d| d.with_timezone(&Local).to_rfc3339_opts(SecondsFormat::Millis, false))).flatten()
}

pub(crate) fn view(s: &soul_core::emotion::State) -> EmotionStateView {
    let s = &s.projected();
    EmotionStateView {
        dominance: s.dominance,
        affection: s.affection,
        tension: s.tension,
        desire: s.desire,
        public_scene: s.public_scene,
        valence: s.valence,
        arousal: s.arousal,
        intensity: s.intensity,
        dominant: s.dominant.clone(),
        dominant_label: soul_core::emotion::label(&s.dominant).into(),
        preset: s.preset.clone(),
        updated_at: iso(s.updated_at_ms),
        timeline: s
            .timeline
            .iter()
            .map(|p| EmotionPoint { at: iso(p.at_ms).unwrap_or_default(), valence: p.valence, arousal: p.arousal, dominant: p.emotion.clone() })
            .collect(),
        inject_enabled: s.inject,
    }
}

#[uniffi::export]
impl SoulEngine {
    /// 当前情绪，读的时候按时间做衰减。
    pub fn emotion_state(&self) -> EmotionStateView {
        view(&self.inner.agent.emotion_state())
    }

    /// 5 档气质预设和界面文字（文字由内核给）。
    pub fn emotion_presets(&self) -> Vec<EmotionPresetInfo> {
        let cur = self.inner.agent.emotion_state().preset;
        soul_core::emotion::PRESETS
            .iter()
            .map(|p| EmotionPresetInfo { code: p.code.into(), label: p.label.into(), description: p.description.into(), current: p.code == cur })
            .collect()
    }

    /// 换气质预设，立即生效：下一次自主回合的提示词跟着变，之后的情绪演化按新的灵敏度和衰减。
    /// 不认识的代码报 `Invalid(field = code)`；整体只读报 `ReadOnly`。
    pub fn set_emotion_preset(&self, code: String) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        if !self.inner.agent.set_emotion_preset(code.trim()) {
            return Err(SoulError::invalid("INVALID_INPUT", "code", format!("没有这个气质预设：{code}")));
        }
        Ok(())
    }

    /// 情绪进提示词的开关（默认开；使用者 12-15 定「先全注入」，留这个开关以后不想要能关）。
    /// 关掉以后情绪照样演化、照样给界面当底色，只是包尾不放情绪段；从下一个回合起生效。整体只读报 `ReadOnly`。
    pub fn set_emotion_inject(&self, enabled: bool) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        self.inner.agent.set_emotion_inject(enabled);
        Ok(())
    }

    /// 公开场景标志（Safe-Projection，MORPH Affect V4）：打开时 Desire 置 0、Affection 降级为泛用社交信赖，注入的侧写也跟着收敛。
    /// 手机本机默认关（私密受控场景）；以后接群聊或远程共享时用。整体只读报 `ReadOnly`。
    /// 参数不能叫 `public`：ArkTS 保留字，鸿蒙绑定编不过（p17 守卫拦）。
    pub fn set_emotion_public_scene(&self, enabled: bool) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        self.inner.agent.set_emotion_public_scene(enabled);
        Ok(())
    }
}
