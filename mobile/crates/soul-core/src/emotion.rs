//! 情绪状态（K-21，移植电脑端 v3.2 `plugins/always-on-intent/lib/emotion-engine.mjs` 的连续 V/A 部分；FFI 21 B 节）。
//!
//! - 连续的 Valence（愉悦度，-1..1）/ Arousal（激活度，0..1），指数时间衰减：valence 回 0，arousal 回 neutral 的 0.15，
//!   时间常数随气质预设（默认 22 秒 / 6 秒）；
//! - 每个用户回合结束时，按这一轮的助手话（优先）或用户话（共情映射）的规则词表挑一种情绪，把状态往它的 V/A 锚点拉；
//!   工程 / 代码语境保持「专注思索」；
//! - 5 档气质预设（均衡 / 活泼 / 温柔 / 傲娇 / 沉静）决定灵敏度、触发阈值、表达幅度、衰减快慢；
//! - 最近 24 个点的时间线。
//!
//! 公式、常数、词表、锚点照抄电脑端。电脑端的规则情绪池、12 小时审计、校准、桌面传感器手机不适用，不搬。
//! **这一版不进提示词**（和电脑端不同，主会话定，进不进等使用者或作者定），只给灵境界面当底色。
//! 状态在 `hub/emotion-state.json`（原子写）；整体只读时只在内存里演化。

use std::path::PathBuf;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::paths::Paths;

pub const FILE: &str = "emotion-state.json";
pub const MAX_TIMELINE: usize = 24;

/// 10 种情绪：（代码，中文，V 锚点，A 锚点）。
pub const EMOTIONS: &[(&str, &str, f64, f64)] = &[
    ("neutral", "平静", 0.0, 0.15),
    ("happy", "开心", 0.78, 0.72),
    ("tease", "调侃坏笑", 0.52, 0.64),
    ("warm", "温柔关切", 0.65, 0.34),
    ("think", "专注思索", 0.08, 0.42),
    ("curious", "好奇倾听", 0.38, 0.58),
    ("shock", "干脆告警", -0.35, 0.88),
    ("shy", "害羞反差", 0.32, 0.54),
    ("pout", "轻嗔吐槽", -0.45, 0.62),
    ("sleepy", "慵懒留白", 0.05, 0.12),
];

fn anchor(e: &str) -> (f64, f64) {
    EMOTIONS.iter().find(|x| x.0 == e).map(|x| (x.2, x.3)).unwrap_or((0.0, 0.15))
}

pub fn label(e: &str) -> &'static str {
    EMOTIONS.iter().find(|x| x.0 == e).map(|x| x.1).unwrap_or("平静")
}

/// 语用簇和姿态（同电脑端 `EMOTION_META`）：（代码，簇，姿态）。
const META: &[(&str, &str, &str)] = &[
    ("neutral", "C_WARM", "平淡简洁陈述，极克制，点到即止"),
    ("warm", "C_WARM", "用陈述句温和接住当下，自然松弛，不反问"),
    ("tease", "C_TEASE", "熟人间的机灵调侃与善意打趣，带明显反差与促狭感，不端着"),
    ("pout", "C_TEASE", "带点灵动小吐槽或嘴硬关切，鲜活有反差，点到即止绝不说教催睡"),
    ("curious", "C_CURIOUS", "围绕当前画面随口抛一个鲜活轻问句，把话头递出去"),
    ("happy", "C_CURIOUS", "语调明快上扬，带由衷兴致或眼前一亮的小赞叹，鲜活不油腻"),
    ("think", "C_ANALYTIC", "冷静专业直指技术排查切入点，干脆利落，零闲聊废话"),
    ("shock", "C_ANALYTIC", "利落点出突发高压或异常风险并立刻给可执行动作，不拖泥带水"),
    ("shy", "C_SOFT_QUIET", "嘴上轻描淡写却默默在乎的小反差感，短促克制不黏糊"),
    ("sleepy", "C_SOFT_QUIET", "极简轻声、留白感强，不打扰不追问也绝不催睡"),
];

fn meta(e: &str) -> (&'static str, &'static str) {
    META.iter().find(|x| x.0 == e).map(|x| (x.1, x.2)).unwrap_or(("C_WARM", "平淡简洁陈述，极克制，点到即止"))
}

/// 反复抑制系数（电脑端 profile 默认 `antiRepeatDecay = 0.12`）。
const ANTI_REPEAT_DECAY: f64 = 0.12;
/// 自主回合在电脑端「规则 / 领域」里对应的键（手机只有这一种主动场景，领域按电脑端的 life / mixed）。
pub const AUTONOMY_RULE_KEY: &str = "domain:mixed";

/// 为一次主动事件挑中的情绪（同电脑端 `selectEmotionForEvent` 的返回）。
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub emotion: &'static str,
    pub zh: &'static str,
    pub cluster: &'static str,
    pub posture: &'static str,
    pub expression_intensity: f64,
}

/// 气质预设：（代码，中文，说明，基础触发阈值，表达幅度，arousal 衰减秒，valence 衰减秒，灵敏度 [happy, tease, warm, think, curious, shock, shy, pout, sleepy]）。
pub struct Preset {
    pub code: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    base_threshold: f64,
    amp: f64,
    arousal_decay: f64,
    valence_decay: f64,
    sens: [f64; 9],
}

const SENS_ORDER: [&str; 9] = ["happy", "tease", "warm", "think", "curious", "shock", "shy", "pout", "sleepy"];

pub const PRESETS: &[Preset] = &[
    Preset { code: "balanced", label: "均衡自然", description: "日常陪伴与工程任务兼顾，情绪分配与表达张力最稳健", base_threshold: 0.40, amp: 1.00, arousal_decay: 6.0, valence_decay: 22.0, sens: [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0] },
    Preset { code: "lively", label: "活泼外向", description: "强互动活力风格，放大开心/调侃/惊讶/好奇灵敏度与表达张力", base_threshold: 0.37, amp: 1.12, arousal_decay: 5.5, valence_decay: 20.0, sens: [1.35, 1.28, 1.05, 0.90, 1.20, 1.25, 1.05, 1.10, 0.85] },
    Preset { code: "gentle", label: "温柔治愈", description: "轻声松弛陪伴，放大温柔/害羞/慵懒灵敏度，收敛突兀情绪", base_threshold: 0.41, amp: 0.92, arousal_decay: 7.2, valence_decay: 26.0, sens: [1.08, 0.85, 1.38, 1.05, 1.00, 0.72, 1.22, 0.80, 1.18] },
    Preset { code: "tsundere", label: "灵动傲娇", description: "爱接梗吐槽与反差感，突出调侃/轻嗔/害羞的灵动表现", base_threshold: 0.38, amp: 1.08, arousal_decay: 5.8, valence_decay: 21.0, sens: [1.05, 1.38, 0.95, 0.92, 1.05, 1.12, 1.32, 1.35, 0.85] },
    Preset { code: "calm", label: "沉静克制", description: "高专注效率搭档，整体收敛波动，突出思索与温和关切", base_threshold: 0.46, amp: 0.82, arousal_decay: 7.5, valence_decay: 24.0, sens: [0.88, 0.78, 1.12, 1.22, 1.05, 0.62, 0.75, 0.72, 0.92] },
];

/// 电脑端 profile 里预设之外的几个固定值（`createProfileFromPreset`）。
const ENGINEERING_THRESHOLD: f64 = 0.65;
const LISTENER_CAP: f64 = 0.35;
const PROSODY_CAP: f64 = 0.30;

pub fn preset(code: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.code == code)
}

impl Preset {
    fn sensitivity(&self, e: &str) -> f64 {
        SENS_ORDER.iter().position(|x| *x == e).map(|i| self.sens[i]).unwrap_or(1.0)
    }
}

fn re(s: &str) -> Regex {
    Regex::new(&s.replace(r"\b", r"(?-u:\b)")).expect("合法正则")
}

/// 规则词表（同电脑端 `LEXICON_RULES`）：（情绪，正则，权重）。
static LEXICON: LazyLock<Vec<(&'static str, Regex, f64)>> = LazyLock::new(|| {
    vec![
        ("happy", re(r"(?i)哈哈|开心|太棒|太好了|耶|好耶|nice|awesome|棒极了|真香|爽|漂亮|厉害|搞定了|终于通了|赞|喜翻"), 0.46),
        ("tease", re(r"(?i)嘿嘿|笑死|嘴硬|手痒|又来|算你|捉到|偷懒|摸鱼|吃醋|调侃|坏笑|剁手|扩建|哟[，, ]"), 0.48),
        ("warm", re(r"(?i)辛苦了|抱抱|慢慢|陪你|放心|没事|我在|稳住|别急|暖|照顾好|茶|歇口气|松口气|舒服|治愈"), 0.44),
        ("think", re(r"(?i)分析|原因|排查|思路|架构|方案|原理|验证|实验|推演|拆解|对比|逻辑|边界|条件|权重|指标"), 0.40),
        ("curious", re(r"(?i)好奇|什么意思|怎么回事|为啥|为什么|哪款|哪个|怎么看|要不要|试试看|展开说说|有意思"), 0.44),
        ("shock", re(r"(?i)卧槽|离谱|竟然|居然|炸了|崩了|爆了|顶满|95%|OOM|惊了|吓|怎么会|没想到|暴涨"), 0.50),
        ("shy", re(r"(?i)害羞|不好意思|才不是|脸红|略尴尬|咳咳|别夸|怪不好|才没"), 0.48),
        ("pout", re(r"(?i)哼[，,!！。]?|气死|不理你|烦死了|讨厌|吐槽|无语|坑爹|破防|翻车|头大|太糙了|离大谱"), 0.46),
        ("sleepy", re(r"(?i)困了|好困|打哈欠|犯困|慵懒|发呆|放空|夜深|凌晨|迷糊"), 0.45),
    ]
});
/// 另外四维（和一条补充的低落规则）的冲击规则：MORPH Affect V4 的 ΔS 评估，手机不调模型，照电脑端词表的做法扩到六维。
/// 每条：（维度，正则，增量）。同一维命中几条就加几次，单维单轮的增量夹在 ±0.3 以内。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dim {
    Valence,
    Dominance,
    Affection,
    Tension,
    Desire,
}

static DIM_RULES: LazyLock<Vec<(Dim, Regex, f64)>> = LazyLock::new(|| {
    vec![
        // 支配度：被肯定、被信任 ↑；被质疑、被否定 ↓
        (Dim::Dominance, re(r"厉害|做得好|干得漂亮|你说得对|相信你|靠谱|就听你的|交给你了"), 0.12),
        // 「错了」只认冲着她说的（你错了、说错了…），免得「报错了」被当成质疑
        (Dim::Dominance, re(r"不对|你错了|说错了|搞错了|弄错了|你确定|又错|不靠谱|胡说|瞎说|你不懂|不是这样"), -0.15),
        // 依恋度：感谢、关心、亲近 ↑；敌意、驱赶 ↓
        (Dim::Affection, re(r"谢谢|多谢|辛苦了|抱抱|喜欢你|想你|晚安|早安|陪我|有你真好|爱你"), 0.10),
        (Dim::Affection, re(r"滚|闭嘴|烦死了|讨厌你|没用|废物|走开|别烦我"), -0.18),
        // 认知张力：催促、报错、出事 ↑；放松、不急 ↓
        (Dim::Tension, re(r"(?i)很急|着急|急死|急用|赶紧|马上|快点|报错|崩了|挂了|OOM|bug|deadline|来不及|出事了|救命"), 0.18),
        (Dim::Tension, re(r"不急|慢慢来|放松|没事的|随便聊聊|休息一下|歇会"), -0.12),
        // 高阶亲密张力（私密维）：只在私密受控场景演化
        (Dim::Desire, re(r"想你|抱紧|亲亲|贴贴|撒娇|靠着你|想抱你|好想见你"), 0.12),
        // 补充：低落（电脑端词表没有悲伤一类，这里补上，免得难过时 valence 不动）
        (Dim::Valence, re(r"难过|伤心|好累|崩溃|想哭|失落|沮丧|委屈|心累"), -0.2),
    ]
});

/// 冲激类别（L1 用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Impulse {
    Hostility,
    Challenge,
    Urgent,
    Sadness,
    Intimacy,
    Joy,
    Mild,
}

impl Impulse {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Hostility => "hostility",
            Self::Challenge => "challenge",
            Self::Urgent => "urgent",
            Self::Sadness => "sadness",
            Self::Intimacy => "intimacy",
            Self::Joy => "joy",
            Self::Mild => "mild",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        [Self::Hostility, Self::Challenge, Self::Urgent, Self::Sadness, Self::Intimacy, Self::Joy, Self::Mild].into_iter().find(|x| x.as_str() == s)
    }

    /// 应对姿态（L1 只给姿态，不给台词）。
    fn posture(&self) -> &'static str {
        match self {
            Self::Hostility => "对方情绪很冲，先稳住、不反击，简短确认对方在意的点再说事",
            Self::Challenge => "面对质疑或意见分歧，保持自信理性的从容阐述，不必急于退让迎合，也无须对抗",
            Self::Urgent => "对方很急，先给结论和马上能做的下一步，细节放后面",
            Self::Sadness => "对方有些低落，先共情、放慢节奏，不急着给建议",
            Self::Intimacy => "感受到对方的亲近，可以温柔地回应，自然不过度",
            Self::Joy => "接住对方的兴奋，真诚地一起高兴",
            Self::Mild => "顺着当下的气氛自然回应",
        }
    }
}

/// 单轮冲激算「强」的门槛：六维增量的范数（L1 挂载条件）。
pub const STRONG_IMPULSE: f64 = 0.25;

static INLINE_TAG: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\[e:([a-z_]+)\]"));
static CODE_FENCE: LazyLock<Regex> = LazyLock::new(|| re(r"(?s)```.*?```"));
static SYSTEM_NOISE: LazyLock<Regex> = LazyLock::new(|| re(r#"(?is)^(?:\[SYSTEM|<SYSTEM_MESSAGE|<runtime_tail|\[TOOL_RESULT|\s*\{.*"(?:cmd|ok|tool|schema)")"#));
static ENG_CONTEXT: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)(?:```|src/|\.mjs|\.rs|\.json|HTTP\s*\d{3}|Error:|TypeError|cargo\s+test|git\s+|PR\b|API\b|token|shader|VRAM|OOM|E\d{4})"));

#[derive(Debug, Clone, Copy, PartialEq)]
enum Eval {
    Noise,
    Active { emotion: &'static str, inline: bool },
}

fn emotion_code(e: &str) -> Option<&'static str> {
    EMOTIONS.iter().find(|x| x.0 == e).map(|x| x.0)
}

/// 一段话挑一种情绪（同电脑端 `evaluateSample`）。
fn evaluate(text: &str, p: &Preset) -> Eval {
    let raw = text.trim();
    if raw.is_empty() || SYSTEM_NOISE.is_match(raw) {
        return Eval::Noise;
    }
    let has_code = CODE_FENCE.is_match(raw);
    let cleaned = CODE_FENCE.replace_all(raw, " ").split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.chars().count() < 3 {
        return Eval::Noise;
    }
    if let Some(e) = INLINE_TAG.captures(&cleaned).and_then(|c| emotion_code(&c[1].to_lowercase())) {
        return Eval::Active { emotion: e, inline: true };
    }
    let eng = has_code || ENG_CONTEXT.is_match(raw);
    let threshold = if eng { ENGINEERING_THRESHOLD } else { p.base_threshold };
    let (mut best, mut best_score) = ("neutral", 0.0f64);
    for (e, r, w) in LEXICON.iter() {
        if r.is_match(&cleaned) {
            let s = w * p.sensitivity(e);
            if s > best_score {
                best_score = s;
                best = e;
            }
        }
    }
    // 词表没过阈值时看标点（同电脑端的韵律兜底）
    if best_score < threshold {
        let pros = |cap_add: f64, ceil: f64, e: &'static str| (PROSODY_CAP + cap_add).min(ceil) * p.sensitivity(e);
        let cand = if cleaned.contains(['！', '!']) {
            Some(("happy", pros(0.14, 0.56, "happy")))
        } else if cleaned.contains(['？', '?']) {
            Some(("curious", pros(0.12, 0.52, "curious")))
        } else if cleaned.contains(['~', '～']) {
            Some(("warm", pros(0.12, 0.52, "warm")))
        } else {
            None
        };
        if let Some((e, s)) = cand
            && s >= threshold
            && s > best_score
        {
            best_score = s;
            best = e;
        }
    }
    Eval::Active { emotion: if best_score >= threshold { best } else { "neutral" }, inline: false }
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Point {
    pub at_ms: u64,
    pub emotion: String,
    pub valence: f64,
    pub arousal: f64,
    pub intensity: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    #[serde(default = "default_preset")]
    pub preset: String,
    #[serde(default = "default_dominant")]
    pub dominant: String,
    #[serde(default)]
    pub valence: f64,
    #[serde(default = "default_arousal")]
    pub arousal: f64,
    #[serde(default = "default_intensity")]
    pub intensity: f64,
    #[serde(default)]
    pub last_reason: String,
    /// 0 表示还没演化过。
    #[serde(default)]
    pub updated_at_ms: u64,
    #[serde(default)]
    pub timeline: Vec<Point>,
    /// 最近发出的情绪（最多 10 个，主动事件的反复抑制用）。
    #[serde(default)]
    pub recent: Vec<String>,
    /// 每个规则键上次发出的情绪。
    #[serde(default)]
    pub last_by_rule: std::collections::BTreeMap<String, String>,
    /// 情绪进提示词的开关（使用者 12-15 定「先全注入」，默认开；关掉以后只演化状态、不注入）。
    #[serde(default = "default_inject")]
    pub inject: bool,
    /// MORPH Affect V4 的另外四维（[0, 1]）：支配度、依恋度、认知张力、高阶亲密张力（私密维）。
    #[serde(default = "default_dominance")]
    pub dominance: f64,
    #[serde(default = "default_affection")]
    pub affection: f64,
    #[serde(default = "default_tension")]
    pub tension: f64,
    #[serde(default)]
    pub desire: f64,
    /// 公开场景（Safe-Projection）：打开时 Desire 置 0、Affection 降级为泛用社交信赖。手机本机灵魂只有机主一个人，默认关
    /// （私密受控场景）；以后接群聊或远程共享时用。
    #[serde(default)]
    pub public_scene: bool,
    /// 最近一次用户输入的冲激：类别（见 [`Impulse`]）和强度（ΔS 的范数），给 L1 用；瞬时的，下一句覆盖。
    #[serde(default)]
    pub last_impulse: Option<String>,
    #[serde(default)]
    pub last_impulse_strength: f64,
}

fn default_dominance() -> f64 {
    BASE_DOMINANCE
}
fn default_affection() -> f64 {
    BASE_AFFECTION
}
fn default_tension() -> f64 {
    BASE_TENSION
}

/// 四个新维度的稳态基线（MORPH Affect V4：离开基线时按 e^(-λΔt) 回归）。V / A 的基线沿用电脑端（valence 0、arousal 0.15）。
pub const BASE_DOMINANCE: f64 = 0.5;
pub const BASE_AFFECTION: f64 = 0.5;
pub const BASE_TENSION: f64 = 0.2;
pub const BASE_DESIRE: f64 = 0.0;
/// 四个新维度回归基线的时间常数（秒，1/λ）：支配感、张力回得快，依恋、亲密回得慢（关系是长期的）。
/// V / A 的时间常数随气质预设（同电脑端）。
pub const DOMINANCE_DECAY_SEC: f64 = 120.0;
pub const AFFECTION_DECAY_SEC: f64 = 6.0 * 3600.0;
pub const TENSION_DECAY_SEC: f64 = 90.0;
pub const DESIRE_DECAY_SEC: f64 = 30.0 * 60.0;
/// 公开场景下 Affection 的上限（降级为泛用社交信赖）。
pub const PUBLIC_AFFECTION_CAP: f64 = 0.5;

fn default_inject() -> bool {
    true
}

/// 情绪段在包尾里的上限（主会话定）：普通回合 200；自主回合单独放宽到 320（气质说明 + 这次的情绪两段都放得下；
/// 自主回合本来就少，也没有用户在等）。
pub const INJECT_MAX_TOKENS: u64 = 200;
pub const AUTONOMY_INJECT_MAX_TOKENS: u64 = 320;

fn cap_for(scene: Scene) -> u64 {
    match scene {
        Scene::Conversation => INJECT_MAX_TOKENS,
        Scene::Autonomy => AUTONOMY_INJECT_MAX_TOKENS,
    }
}

/// 护栏（群主定，注入时必带）。
pub const GUARD: &str = "遇代码、核查或排障时，情绪只留在称呼与收尾留白，绝不稀释事实与结论密度。";

/// 久别重逢：距上一个用户回合至少这么久（毫秒）。
pub const REUNION_GAP_MS: u64 = 12 * 3600 * 1000;

/// 行为投影：把主导情绪翻译成怎么说话（自主回合的姿态里用）。
fn projection(e: &str) -> &'static str {
    match e {
        "happy" => "兴致足，可以多聊两句，语气上扬一点",
        "curious" => "可以主动追问一句，把话头递回去",
        "warm" => "先接住对方的情绪，再说事",
        "tease" => "可以轻轻打趣一句，但不越界",
        "pout" => "可以小小吐槽一句，再回到正事",
        "think" => "收起闲聊，直奔要点",
        "shock" => "先说清楚风险和马上能做的动作",
        "shy" => "短句，点到为止",
        "sleepy" => "放慢、留白，不追问",
        _ => "平常心，照常说",
    }
}

impl State {
    /// 对外投影（Safe-Projection，MORPH Affect V4）：公开场景下 Desire 置 0、Affection 降级为泛用社交信赖（封顶 0.5）。
    /// 私密受控场景原样。
    pub fn projected(&self) -> State {
        let mut s = self.clone();
        if s.public_scene {
            s.desire = 0.0;
            s.affection = s.affection.min(PUBLIC_AFFECTION_CAP);
        }
        s
    }
}

/// L0 潜意识底色：六维坐标映射成一句心境侧写（只有自然语言，没有数值）。
fn portrait(s: &State) -> String {
    // arousal 的基线是 0.15（电脑端 neutral 锚点），所以「倦意」要低于慵懒锚点 0.12 才算
    let energy = if s.arousal >= 0.55 {
        "精神饱满"
    } else if s.arousal <= 0.10 {
        "略带倦意"
    } else {
        "精神平稳"
    };
    let mood = if s.valence >= 0.4 {
        "心情明朗"
    } else if s.valence >= 0.15 {
        "心情不错"
    } else if s.valence <= -0.3 {
        "心情有些低落"
    } else if s.valence <= -0.1 {
        "有点闷"
    } else {
        "情绪安稳"
    };
    let mut parts = vec![energy, mood];
    if s.dominance >= 0.65 {
        parts.push("从容自信");
    } else if s.dominance <= 0.35 {
        parts.push("有些拿不准");
    }
    if s.tension >= 0.6 {
        parts.push("思虑有些重");
    } else if s.tension <= 0.15 {
        parts.push("松弛闲适");
    }
    if s.affection >= 0.7 {
        parts.push("对对方很亲近");
    } else if s.affection <= 0.3 {
        parts.push("有些拘谨");
    }
    if !s.public_scene && s.desire >= 0.5 {
        parts.push("心里有点想靠近对方");
    }
    format!("（当前状态侧写：{}。）", parts.join("，"))
}

/// L2 意志与表达门控（MORPH Affect V4）。
fn gates(s: &State, impulse: f64) -> Vec<String> {
    let mut v = Vec::new();
    if s.tension >= 0.6 || s.arousal <= 0.10 {
        v.push("（表达门控：精炼字数，少铺垫，不长篇大论。）".to_string());
    }
    if s.affection >= 0.65 && s.arousal >= 0.55 {
        v.push("（表达门控：可以多一点打趣和主动分享。）".to_string());
    }
    if impulse >= 0.45 || s.tension >= 0.8 {
        v.push("（表达门控：先想清楚再开口；意图不明时先确认，不急着抢答。）".to_string());
    }
    v
}

/// 按上限拼：L0 侧写必留；超了先去掉门控，再去掉重逢、冲激两行；护栏一直在。
fn fit(portrait: String, middle: Vec<String>, gates: Vec<String>, max: u64) -> Option<String> {
    let tokens = |s: &str| crate::agent::context::estimate_tokens(s);
    let build = |m: &[String], g: &[String]| {
        let mut lines = vec![portrait.clone()];
        lines.extend(m.iter().cloned());
        lines.extend(g.iter().cloned());
        lines.push(format!("（{GUARD}）"));
        lines.join("\n")
    };
    let (mut m, mut g) = (middle, gates);
    loop {
        let text = build(&m, &g);
        if tokens(&text) <= max {
            return Some(text);
        }
        if g.pop().is_some() || m.pop().is_some() {
            continue;
        }
        return None;
    }
}

/// 普通对话这一轮的情绪段（MORPH Affect V4 分级注入，**严禁裸数值**，只给自然语言）：
/// - L0 潜意识底色：每轮都带，一句心境侧写；
/// - 久别重逢（距上个用户回合 ≥ 12 小时）：加一句先打招呼、接上话头；
/// - L1 瞬时冲激：这一句的冲激强（六维增量范数 ≥ [`STRONG_IMPULSE`]）时，加应对姿态；
/// - L2 表达门控：张力高或唤醒低时精炼字数；依恋和唤醒双高时更愿打趣分享；冲激过载时先想清楚再开口。
///
/// 合计 ≤ [`INJECT_MAX_TOKENS`]，带护栏一句；开关关着返回 None。
pub fn conversation_cue(s: &State, reunion: bool) -> Option<String> {
    if !s.inject {
        return None;
    }
    let p = s.projected();
    let mut middle = Vec::new();
    if reunion {
        middle.push("（久别重逢：先自然地打个招呼，接上上次的话头。）".to_string());
    }
    let kind = s.last_impulse.as_deref().and_then(Impulse::parse);
    if let Some(k) = kind.filter(|k| *k != Impulse::Mild && s.last_impulse_strength >= STRONG_IMPULSE) {
        middle.push(format!("（冲激引导：{}。）", k.posture()));
    }
    fit(portrait(&p), middle, gates(&p, s.last_impulse_strength), INJECT_MAX_TOKENS)
}

/// 自主回合的情绪段（对应电脑端主动搭话）：侧写 + 这次挑中的情绪姿态（自然语言，不给数值）+ 门控 + 护栏，
/// 合计 ≤ [`AUTONOMY_INJECT_MAX_TOKENS`]。开关关着返回 None。
pub fn autonomy_cue(s: &State, pick: &Pick) -> Option<String> {
    if !s.inject {
        return None;
    }
    let p = s.projected();
    let middle = vec![format!("（自主时间：这次按「{}」的姿态——{}；{}。说话时不要说出情绪名。）", pick.zh, pick.posture, projection(pick.emotion))];
    fit(portrait(&p), middle, gates(&p, 0.0), AUTONOMY_INJECT_MAX_TOKENS)
}
/// 注入的场景：普通对话（使用者定的，电脑端没有）、自主回合（对应电脑端主动搭话的判断提示）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scene {
    Conversation,
    Autonomy,
}

fn default_preset() -> String {
    "balanced".into()
}
fn default_dominant() -> String {
    "neutral".into()
}
fn default_arousal() -> f64 {
    0.15
}
fn default_intensity() -> f64 {
    0.2
}

impl Default for State {
    fn default() -> Self {
        Self {
            preset: default_preset(),
            dominant: default_dominant(),
            valence: 0.0,
            arousal: 0.15,
            intensity: 0.2,
            last_reason: String::new(),
            updated_at_ms: 0,
            timeline: Vec::new(),
            recent: Vec::new(),
            last_by_rule: std::collections::BTreeMap::new(),
            inject: true,
            dominance: BASE_DOMINANCE,
            affection: BASE_AFFECTION,
            tension: BASE_TENSION,
            desire: BASE_DESIRE,
            public_scene: false,
            last_impulse: None,
            last_impulse_strength: 0.0,
        }
    }
}

/// 生活 / 混合领域的兜底情绪池（同电脑端 `buildDynamicFallbackPool` 的非紧急、非任务分支）：
/// 从四个正交语用簇里各取灵敏度高的代表，留前三，权重按灵敏度归一。
fn fallback_pool(p: &Preset) -> Vec<(&'static str, f64)> {
    let s = |e: &str| p.sensitivity(e);
    let mut c = vec![
        (if s("tease") >= s("pout") { "tease" } else { "pout" }, s("tease").max(s("pout"))),
        (if s("happy") >= s("curious") { "happy" } else { "curious" }, s("happy").max(s("curious"))),
        (if s("shy") >= s("sleepy") { "shy" } else { "sleepy" }, s("shy").max(s("sleepy"))),
        ("warm", s("warm")),
    ];
    c.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    c.truncate(3);
    let sum: f64 = c.iter().map(|x| x.1).sum::<f64>().max(f64::MIN_POSITIVE);
    c.into_iter().map(|(e, sc)| (e, ((sc / sum) * 100.0).round() / 100.0)).collect()
}

impl State {
    /// 为自主回合挑一种情绪（同电脑端 `selectEmotionForEvent`：兜底池 + 灵敏度 + 双轴反复抑制，按权重抽样）。
    /// `roll` 是 [0, 1) 的随机数（测试里固定它）。
    pub fn pick_for_autonomy(&self, roll: f64) -> Pick {
        let p = self.preset();
        let pool = fallback_pool(p);
        let recent2: Vec<&str> = self.recent.iter().rev().take(2).map(String::as_str).collect();
        let rule_last = self.last_by_rule.get(AUTONOMY_RULE_KEY).map(String::as_str);
        let scored: Vec<(&'static str, f64)> = pool
            .iter()
            .map(|(e, w)| {
                let mut eff = w.max(0.05);
                let sens = p.sensitivity(e);
                if sens > 0.0 {
                    eff *= sens.powf(0.55);
                }
                if recent2.contains(e) {
                    eff *= ANTI_REPEAT_DECAY;
                }
                if rule_last == Some(*e) && pool.len() > 1 {
                    eff *= ANTI_REPEAT_DECAY * 0.75;
                }
                (*e, eff.max(0.005))
            })
            .collect();
        let total: f64 = scored.iter().map(|x| x.1).sum::<f64>().max(f64::MIN_POSITIVE);
        let mut r = roll.clamp(0.0, 0.999_999) * total;
        let mut chosen = scored.last().map(|x| x.0).unwrap_or("neutral");
        for (e, eff) in &scored {
            r -= eff;
            if r <= 0.0 {
                chosen = e;
                break;
            }
        }
        let (cluster, posture) = meta(chosen);
        let amp = p.amp.clamp(0.65, 1.35);
        let intensity = ((p.sensitivity(chosen) * amp * 0.68).clamp(0.45, 1.5) * 100.0).round() / 100.0;
        Pick { emotion: emotion_code(chosen).unwrap_or("neutral"), zh: label(chosen), cluster, posture, expression_intensity: intensity }
    }

    /// 记下一次发出的情绪（同电脑端 `recordEmittedEmotion`）：进反复抑制的记录，并把状态往它的锚点拉（增益 0.6）。
    pub fn record_emitted(&mut self, rule_key: &str, emotion: &str, now_ms: u64) {
        let clean = emotion_code(emotion).unwrap_or("neutral");
        self.recent.push(clean.into());
        let extra = self.recent.len().saturating_sub(10);
        self.recent.drain(..extra);
        self.last_by_rule.insert(rule_key.into(), clean.into());
        let d = self.decayed(now_ms);
        let (av, aa) = anchor(clean);
        let amp = self.preset().amp.clamp(0.65, 1.35);
        let gain = 0.6;
        let v = round3((d.valence * (1.0 - gain) + av * gain).clamp(-1.0, 1.0));
        let ar = round3((d.arousal * (1.0 - gain) + aa * gain).clamp(0.0, 1.0));
        let inten = round3(((v * v * 0.6 + ar * ar * 0.4).sqrt() * amp).max(0.35).clamp(0.0, 1.0));
        self.dominant = clean.into();
        self.valence = v;
        self.arousal = ar;
        self.intensity = inten;
        self.last_reason = format!("自主回合触发「{}」", label(clean));
        self.updated_at_ms = now_ms;
        self.timeline.push(Point { at_ms: now_ms, emotion: clean.into(), valence: v, arousal: ar, intensity: inten });
        let extra = self.timeline.len().saturating_sub(MAX_TIMELINE);
        self.timeline.drain(..extra);
    }

    /// 气质档案的静态说明（同电脑端 `compileJudgingStaticBlock` 的格式；最后一行的「15~28 字短句」是电脑端主动搭话短消息的要求，
    /// 手机自主回合不是写短消息，改成按姿态说话）。
    pub fn static_block(&self) -> String {
        self.static_lines().join("\n")
    }

    /// 气质说明的各行：标题、档案、高灵敏度、低灵敏度、表达纪律。
    fn static_lines(&self) -> Vec<String> {
        let p = self.preset();
        let mut entries: Vec<(&str, f64)> = SENS_ORDER.iter().map(|e| (*e, p.sensitivity(e))).collect();
        entries.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let fmt = |(k, v): &(&str, f64)| format!("{k}({}:{}x)", label(k), trim_num(*v));
        let top: Vec<String> = entries.iter().filter(|x| x.1 >= 1.20).take(5).map(fmt).collect();
        let low: Vec<String> = entries.iter().filter(|x| x.1 <= 0.78).map(fmt).collect();
        let top = if top.is_empty() { "均衡自然".to_string() } else { top.join("、") };
        let low = if low.is_empty() { "无明显收敛项".to_string() } else { low.join("、") };
        [
            "[CALIBRATED EMOTION ENGINE PROFILE (ACTIVE TEMPERAMENT ANCHOR)]".to_string(),
            format!(
                "- 当前人格情绪档案：{}（{}：{}）| 基础门槛={} | 表达张力={}x | 工程门槛={}",
                p.code,
                p.label,
                p.description,
                trim_num(p.base_threshold),
                trim_num(p.amp),
                trim_num(ENGINEERING_THRESHOLD)
            ),
            format!("- 高灵敏度优势情绪（优先自然展现其辨识度与性格色彩）：{top}"),
            format!("- 低灵敏度收敛情绪（减少温吞套话）：{low}"),
            "- 表达纪律：严格按本轮 `selectedEmotion`、`expressionIntensity` 与 `pragmaticPosture` 的姿态说话，绝不自报情绪名、绝不催睡说教、工程紧急告警保持干脆利落。".to_string(),
        ]
        .to_vec()
    }

    /// 普通对话用的「这次的情绪」：就是当前的主导情绪（普通回合不重新抽样，状态已经按用户这句话演化过）。
    pub fn current_pick(&self) -> Pick {
        let e = emotion_code(&self.dominant).unwrap_or("neutral");
        let (cluster, posture) = meta(e);
        let p = self.preset();
        let intensity = ((p.sensitivity(e) * p.amp.clamp(0.65, 1.35) * 0.68).clamp(0.45, 1.5) * 100.0).round() / 100.0;
        Pick { emotion: e, zh: label(e), cluster, posture, expression_intensity: intensity }
    }

    /// 拼成包尾里的情绪段：气质说明 + 这次的情绪，两段合计不超过 [`INJECT_MAX_TOKENS`]。
    /// 超了先去掉气质说明里的高 / 低灵敏度两行，还超就只留这次的情绪。开关关着返回 None。
    pub fn compose(&self, pick: &Pick, scene: Scene) -> Option<String> {
        if !self.inject {
            return None;
        }
        let cue = format!("{}\n{GUARD}", cue_block_for(pick, scene));
        let max = cap_for(scene);
        let tokens = |s: &str| crate::agent::context::estimate_tokens(s);
        let mut lines = self.static_lines();
        loop {
            let text = format!("{}\n\n{cue}", lines.join("\n"));
            if tokens(&text) <= max {
                return Some(text);
            }
            // 依次去掉：低灵敏度、高灵敏度；再把档案缩成一行短的、去掉表达纪律（这次情绪段的最后一句已经说了不报情绪名）；
            // 还超就只留这次的情绪
            if let Some(i) = lines.iter().rposition(|l| l.starts_with("- 低灵敏度") || l.starts_with("- 高灵敏度")) {
                lines.remove(i);
                continue;
            }
            let p = self.preset();
            let short = vec![lines[0].clone(), format!("- 当前人格情绪档案：{}（{}）| 表达张力={}x", p.code, p.label, trim_num(p.amp))];
            if lines != short {
                lines = short;
                continue;
            }
            return Some(cue).filter(|c| tokens(c) <= max);
        }
    }
}

/// 数字照 JS 的写法（1.0 写成 1，0.4 写成 0.4）。
fn trim_num(x: f64) -> String {
    let s = format!("{}", (x * 100.0).round() / 100.0);
    s.trim_end_matches(".0").to_string()
}

/// 这次挑中的情绪（同电脑端 `compileJudgingEmotionCue` 的格式；字段顺序照抄；最后一句的 outreach / shortMessage 是电脑端主动搭话
/// JSON 的要求，手机自主回合改成「跟用户说话时」）。
pub fn cue_block(pick: &Pick) -> String {
    cue_block_for(pick, Scene::Autonomy)
}

/// 同 [`cue_block`]，最后一句按场景：自主回合「跟用户说话时」；普通对话「这一轮跟用户说话时」（使用者 12-15 定普通对话也注入）。
pub fn cue_block_for(pick: &Pick, scene: Scene) -> String {
    let tail = match scene {
        Scene::Autonomy => "If you speak to the user in this autonomous turn, embody pragmaticPosture & expressionIntensity without naming the emotion.",
        Scene::Conversation => "这一轮跟用户说话时按 pragmaticPosture 与 expressionIntensity 的姿态说，不要说出情绪名。",
    };
    format!(
        "[STATE-MACHINE SELECTED EMOTION FOR THIS EVENT]\n{{\"selectedEmotion\":\"{}\",\"emotionZh\":\"{}\",\"pragmaticCluster\":\"{}\",\"expressionIntensity\":{},\"pragmaticPosture\":\"{}\"}}\n{tail}",
        pick.emotion,
        pick.zh,
        pick.cluster,
        trim_num(pick.expression_intensity),
        pick.posture
    )
}

impl State {
    fn preset(&self) -> &'static Preset {
        preset(&self.preset).unwrap_or(&PRESETS[0])
    }

    /// 按时间衰减到 `now_ms` 的样子（同电脑端 `applyDecayToLiveState`，不改自己）。
    pub fn decayed(&self, now_ms: u64) -> State {
        let mut s = self.clone();
        if self.updated_at_ms == 0 {
            return s;
        }
        let dt = now_ms.saturating_sub(self.updated_at_ms) as f64 / 1000.0;
        let p = self.preset();
        let vf = (-dt / p.valence_decay.max(1.0)).exp();
        let af = (-dt / p.arousal_decay.max(1.0)).exp();
        let base_a = anchor("neutral").1;
        s.valence = round3((self.valence * vf).clamp(-1.0, 1.0));
        s.arousal = round3((base_a + (self.arousal - base_a) * af).clamp(0.0, 1.0));
        s.intensity = round3((0.2 + (self.intensity - 0.2) * af).clamp(0.0, 1.0));
        // 另外四维：S = baseline + (S - baseline) · e^(-Δt/τ)（MORPH Affect V4）
        let back = |x: f64, base: f64, tau: f64| round3((base + (x - base) * (-dt / tau).exp()).clamp(0.0, 1.0));
        s.dominance = back(self.dominance, BASE_DOMINANCE, DOMINANCE_DECAY_SEC);
        s.affection = back(self.affection, BASE_AFFECTION, AFFECTION_DECAY_SEC);
        s.tension = back(self.tension, BASE_TENSION, TENSION_DECAY_SEC);
        s.desire = if self.public_scene { 0.0 } else { back(self.desire, BASE_DESIRE, DESIRE_DECAY_SEC) };
        s
    }

    /// 后台余韵（Echo Tick，MORPH Affect V4）：长时间没交互时由心跳调，把衰减落实到状态里，下次唤醒不会断层跳变。
    /// 返回有没有变化（没演化过、刚演化过都不动）。
    pub fn echo_tick(&mut self, now_ms: u64) -> bool {
        if self.updated_at_ms == 0 || now_ms <= self.updated_at_ms {
            return false;
        }
        let d = self.decayed(now_ms);
        let changed = (d.valence, d.arousal, d.dominance, d.affection, d.tension, d.desire, d.intensity)
            != (self.valence, self.arousal, self.dominance, self.affection, self.tension, self.desire, self.intensity);
        if changed {
            *self = State { updated_at_ms: now_ms, ..d };
        }
        changed
    }

    /// 一个回合结束时演化一次（同电脑端 `observeConversationTurn`）。两段话都空时不变，返回 false。
    pub fn observe_turn(&mut self, user_text: &str, assistant_text: &str, now_ms: u64) -> bool {
        let (u, a) = (user_text.trim(), assistant_text.trim());
        if u.is_empty() && a.is_empty() {
            return false;
        }
        let p = self.preset();
        let dt = if self.updated_at_ms == 0 { f64::MAX } else { now_ms.saturating_sub(self.updated_at_ms) as f64 / 1000.0 };
        let d = self.decayed(now_ms);
        let eng = ENG_CONTEXT.is_match(u) || ENG_CONTEXT.is_match(a) || CODE_FENCE.is_match(u) || CODE_FENCE.is_match(a);
        let ae = if a.is_empty() { Eval::Noise } else { evaluate(a, p) };
        let ue = if u.is_empty() { Eval::Noise } else { evaluate(u, p) };
        let (chosen, drive, reason): (String, f64, String) = match (ae, ue) {
            (Eval::Active { emotion, inline }, _) if emotion != "neutral" => (
                emotion.into(),
                if inline { 0.85 } else { 0.65 },
                if inline { format!("助手句内标签 [e:{emotion}] 显式触发") } else { format!("助手回复语义触发「{}」", label(emotion)) },
            ),
            (_, Eval::Active { emotion, .. }) if emotion != "neutral" => {
                // 倾听共情映射
                let mapped = match emotion {
                    "shock" if eng => "think",
                    "shock" => "shock",
                    "shy" | "pout" | "sleepy" => "warm",
                    other => other,
                };
                (mapped.into(), (LISTENER_CAP + 0.22).min(0.65), format!("共情响应用户情绪「{}」→「{}」", label(emotion), label(mapped)))
            }
            _ if eng => ("think".into(), 0.38, "工程/代码语境保持冷静专注".into()),
            _ if dt < p.valence_decay.max(10.0) && d.valence.abs() >= 0.15 => (self.dominant.clone(), 0.12, "延续上一轮余温并自然衰减".into()),
            _ => ("neutral".into(), 0.25, "平稳对话衰减".into()),
        };
        let (av, aa) = anchor(&chosen);
        let sens = if chosen == "neutral" { 1.0 } else { p.sensitivity(&chosen) };
        let amp = p.amp.clamp(0.65, 1.35);
        let gain = (drive * sens.max(0.3).powf(0.45) * amp).clamp(0.12, 0.92);
        let v = round3((d.valence * (1.0 - gain) + av * gain).clamp(-1.0, 1.0));
        let ar = round3((d.arousal * (1.0 - gain) + aa * gain).clamp(0.0, 1.0));
        let mag = (v * v * 0.6 + ar * ar * 0.4).sqrt();
        let inten = round3((if chosen == "neutral" { (mag * 0.65).max(0.15) } else { (mag * amp).max(0.30) }).clamp(0.0, 1.0));
        // 另外四维（和补充的低落规则）：S = clamp(S + ΔS)，S 取衰减到此刻的值（MORPH Affect V4）
        let text = format!("{u}\n{a}");
        let mut delta = [0.0f64; 5];
        for (dim, r, w) in DIM_RULES.iter() {
            if r.is_match(&text) {
                delta[*dim as usize] += w;
            }
        }
        for x in &mut delta {
            *x = x.clamp(-0.3, 0.3);
        }
        if self.public_scene {
            delta[Dim::Desire as usize] = 0.0;
        }
        let v = round3((v + delta[Dim::Valence as usize]).clamp(-1.0, 1.0));
        let dv = v - d.valence;
        let da = ar - d.arousal;
        self.dominance = round3((d.dominance + delta[Dim::Dominance as usize]).clamp(0.0, 1.0));
        self.affection = round3((d.affection + delta[Dim::Affection as usize]).clamp(0.0, 1.0));
        self.tension = round3((d.tension + delta[Dim::Tension as usize]).clamp(0.0, 1.0));
        self.desire = if self.public_scene { 0.0 } else { round3((d.desire + delta[Dim::Desire as usize]).clamp(0.0, 1.0)) };
        // 冲激：强度是六维增量的范数；类别按优先级判
        let strength = (dv * dv + da * da + delta[1..].iter().map(|x| x * x).sum::<f64>()).sqrt();
        let kind = if delta[Dim::Affection as usize] < 0.0 {
            Impulse::Hostility
        } else if delta[Dim::Dominance as usize] < 0.0 {
            Impulse::Challenge
        } else if delta[Dim::Tension as usize] > 0.0 {
            Impulse::Urgent
        } else if dv <= -0.15 {
            Impulse::Sadness
        } else if delta[Dim::Desire as usize] > 0.0 || delta[Dim::Affection as usize] > 0.0 {
            Impulse::Intimacy
        } else if dv >= 0.25 {
            Impulse::Joy
        } else {
            Impulse::Mild
        };
        self.last_impulse = Some(kind.as_str().into());
        self.last_impulse_strength = round3(strength);
        self.dominant = chosen.clone();
        self.valence = v;
        self.arousal = ar;
        self.intensity = inten;
        self.last_reason = reason;
        self.updated_at_ms = now_ms;
        self.timeline.push(Point { at_ms: now_ms, emotion: chosen, valence: v, arousal: ar, intensity: inten });
        let extra = self.timeline.len().saturating_sub(MAX_TIMELINE);
        self.timeline.drain(..extra);
        true
    }
}

pub fn path(paths: &Paths) -> PathBuf {
    paths.hub().join(FILE)
}

/// 读盘；没有、坏了都从默认开始。
pub fn load(paths: &Paths) -> State {
    std::fs::read(path(paths)).ok().and_then(|b| serde_json::from_slice::<State>(&b).ok()).unwrap_or_default()
}

/// 原子写回。
pub fn save(paths: &Paths, s: &State) -> std::io::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(s).map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    if let Some(dir) = path(paths).parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::fsx::atomic_write(&path(paths), &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluate_follows_desktop_lexicon_and_prosody() {
        let p = &PRESETS[0];
        assert_eq!(evaluate("哈哈太好了，终于搞定了", p), Eval::Active { emotion: "happy", inline: false });
        assert_eq!(evaluate("[e:shy] 才没有呢", p), Eval::Active { emotion: "shy", inline: true });
        assert_eq!(evaluate("今天去超市买了菜", p), Eval::Active { emotion: "neutral", inline: false });
        assert_eq!(evaluate("<runtime_tail>噪音", p), Eval::Noise);
        // 工程语境阈值高：只有「分析」这种 0.40 的词过不了 0.65
        assert_eq!(evaluate("分析一下 cargo test 为什么挂", p), Eval::Active { emotion: "neutral", inline: false });
    }

    #[test]
    fn autonomy_pick_anti_repeat_and_blocks() {
        let mut s = State::default();
        // 均衡预设的兜底池：tease / happy / shy（灵敏度都是 1，按电脑端的排序取前三），权重各 0.33
        let pool = fallback_pool(&PRESETS[0]);
        assert_eq!(pool.iter().map(|x| x.0).collect::<Vec<_>>(), ["tease", "happy", "shy"]);
        let first = s.pick_for_autonomy(0.0);
        assert_eq!(first.emotion, "tease");
        s.record_emitted(AUTONOMY_RULE_KEY, first.emotion, 1_000);
        assert_eq!((s.dominant.as_str(), s.recent.len()), ("tease", 1));
        // 刚发过的被压低（×0.12，同规则上次再 ×0.09）：原来落在它那三分之一里的 roll 现在落到下一个
        assert_eq!(s.pick_for_autonomy(0.3).emotion, "happy");
        // 傲娇预设：高灵敏度一栏列出 tease、pout、shy
        let t = State { preset: "tsundere".into(), ..State::default() };
        let block = t.static_block();
        assert!(block.starts_with("[CALIBRATED EMOTION ENGINE PROFILE (ACTIVE TEMPERAMENT ANCHOR)]\n- 当前人格情绪档案：tsundere（灵动傲娇："), "{block}");
        assert!(block.contains("tease(调侃坏笑:1.38x)") && block.contains("表达张力=1.08x"), "{block}");
        let cue = cue_block(&first);
        assert!(cue.starts_with("[STATE-MACHINE SELECTED EMOTION FOR THIS EVENT]\n{\"selectedEmotion\":\"tease\",\"emotionZh\":\"调侃坏笑\",\"pragmaticCluster\":\"C_TEASE\""), "{cue}");
        assert!(!cue.contains("shortMessage"));
    }

    /// MORPH Affect V4：六维冲击（规则词表）、冲激分类、回归基线、后台余韵、公开场景投影、自然语言侧写（无数值）。
    #[test]
    fn six_dims_impulse_echo_and_projection() {
        let mut s = State::default();
        s.observe_turn("你错了，不对，这不是这样", "", 1_000);
        assert!(s.dominance < BASE_DOMINANCE && s.last_impulse.as_deref() == Some("challenge"), "{s:?}");
        s.observe_turn("出事了，赶紧，报错了来不及了", "", 2_000);
        assert!(s.tension > BASE_TENSION + 0.1 && s.last_impulse.as_deref() == Some("urgent"), "{s:?}");
        // 「报错了」不算质疑：支配度不再往下掉（只按时间回归）
        assert!(s.dominance > BASE_DOMINANCE - 0.16, "{s:?}");
        s.observe_turn("想你，贴贴", "", 3_000);
        assert!(s.desire > 0.0 && s.last_impulse.as_deref() == Some("intimacy"));
        // 回归基线：张力 90 秒的时间常数，十分钟以后基本回去；依恋慢得多
        let later = s.decayed(3_000 + 600_000);
        assert!((later.tension - BASE_TENSION).abs() < 0.01, "{later:?}");
        // 后台余韵把衰减落实到状态里
        assert!(s.echo_tick(3_000 + 600_000));
        assert!((s.tension - BASE_TENSION).abs() < 0.01 && s.updated_at_ms == 603_000);
        assert!(!s.echo_tick(603_000), "刚步进过不动");
        // 公开场景：投影 Desire 置 0、Affection 封顶
        let mut p = State { affection: 0.9, desire: 0.8, public_scene: true, ..State::default() };
        let pr = p.projected();
        assert_eq!((pr.desire, pr.affection), (0.0, PUBLIC_AFFECTION_CAP));
        p.observe_turn("想你，贴贴", "", 1);
        assert_eq!(p.desire, 0.0, "公开场景 Desire 不演化");
        // 侧写只有自然语言
        let hot = State { arousal: 0.8, valence: 0.6, affection: 0.8, ..State::default() };
        let text = conversation_cue(&hot, false).unwrap();
        assert!(text.starts_with("（当前状态侧写：精神饱满，心情明朗") && text.contains("打趣") && !text.chars().any(|c| c.is_ascii_digit()), "{text}");
    }

    #[test]
    fn observe_decay_and_timeline() {
        let mut s = State::default();
        assert!(!s.observe_turn("", "  ", 1_000));
        assert!(s.observe_turn("今天好累", "辛苦了，抱抱，慢慢来", 1_000));
        assert_eq!(s.dominant, "warm");
        assert!(s.valence > 0.2 && s.arousal > 0.15, "{s:?}");
        // 用户的情绪共情映射：害羞 → 温柔
        let mut t = State::default();
        t.observe_turn("哎呀不好意思", "好的", 0);
        assert_eq!(t.dominant, "warm");
        // 工程语境保持专注
        let mut e = State::default();
        e.observe_turn("帮我看看 src/main.rs", "好的我看看", 0);
        assert_eq!(e.dominant, "think");
        // 衰减：一分钟以后 valence 明显回落、arousal 回到 0.15 附近
        let later = s.decayed(61_000);
        assert!(later.valence.abs() < s.valence.abs() * 0.1 && (later.arousal - 0.15).abs() < 0.01, "{later:?}");
        // 时间线最多 24 个点
        for i in 0..30 {
            s.observe_turn("哈哈", "", 2_000 + i * 1_000);
        }
        assert_eq!(s.timeline.len(), MAX_TIMELINE);
        // 预设换了，衰减和灵敏度跟着变
        let mut c = State { preset: "calm".into(), ..State::default() };
        c.observe_turn("", "哈哈太好了", 0);
        let mut l = State { preset: "lively".into(), ..State::default() };
        l.observe_turn("", "哈哈太好了", 0);
        assert!(l.valence > c.valence, "活泼比沉静拉得更猛：{} vs {}", l.valence, c.valence);
    }
}
