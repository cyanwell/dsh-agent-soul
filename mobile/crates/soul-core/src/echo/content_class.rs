//! ECHO 三面分类（K-08，移植电脑端 v3.1 `src/db/echo-injection-guard.mjs` 的 `classifyEchoText`）。
//!
//! 原话永不删除，污染治理只靠「分类面」：
//! - 对话（dialogue）：真实对话原话，默认参与检索和主动想起；
//! - 注入面（injection）：系统注入块、记忆回灌块、续接、继续执行、自主唤醒这类不属于任何人经历的文字，默认移出检索；
//! - 二手转录（secondhand）：跨会话的群聊 / 私聊合帧转录（二手的，不是假的），默认不混进检索，可以显式打开。
//!
//! 纯文本判定，检索时现算：不改索引格式，旧分片不用重建；打开开关就全回来，可逆。
//! 手机额外认自己写的几种注入文字：继续执行（`continue_turn`）、自主唤醒（`autonomy::prompt`）、既视感续接、检查点块。
//! 电脑端只有群聊回复说明书里的 `<at:…>` 这一条手机不收（手机没有群聊通道，其余指纹已能认出那段说明书）。

use std::sync::LazyLock;

use regex::Regex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextClass {
    Dialogue,
    Injection,
    Secondhand,
}

impl TextClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Dialogue => "dialogue",
            Self::Injection => "injection",
            Self::Secondhand => "secondhand_transcript",
        }
    }
}

/// 行首注入前缀（电脑端 `INJECTED_PREFIXES` 全量，加手机自己的几种）。
const INJECTED_PREFIXES: &[&str] = &[
    "<system-reminder>",
    "Current runtime context.",
    "Current runtime context",
    "Instructions from:",
    "Image-gen workbench canvas:",
    "[MNEMON",
    "MNEMON RUNTIME MEMORY SNAPSHOT",
    "⛬ 压缩索引",
    "This is an automatically generated checkpoint",
    "background job ",
    "===== ECHO ",
    "<system_reminder>",
    "<runtime_tail>",
    "<CONTEXT_SUMMARY>",
    "【系统提示",
    "=== 相关记忆",
    "以下记忆由系统自动注入",
    "你记得这些事，方括号里是什么时候的事",
    "（你记得这些事，方括号里是什么时候的事",
    "(你记得这些事，方括号里是什么时候的事",
    "[ECHO L0",
    "[ECHO L1",
    "[ECHO L2",
    "【会话接续】",
    "[Plugin context",
    "<!-- memory-system:",
    "Time sampled",
    "<hindsight_knowledge>",
    "[EAC",
    "[既视感]",
    // 手机：既视感续接帧（continuity.rs）、自主唤醒（autonomy::prompt）、检查点块（K-01）、继续执行（continue_turn）
    "【会话接续",
    "【自主】",
    "[CHECKPOINT_CONTEXT]",
    "请继续完成上一轮没做完的工作。",
];

/// 文中强注入指纹（出现在哪里都算）。故意不含裸 `<system_reminder>`，它另做「整块还是附注」的判断。
const INJECTED_BODY_SUBSTRINGS: &[&str] = &[
    "你记得这些事，方括号里是什么时候的事",
    "把这一段当成整体来回",
    "大多数时候直接说就行。只有想专门接其中某一条",
    "<reply:编号>",
    "<runtime_tail>",
    "以下记忆由系统自动注入",
    "=== 相关记忆",
    "<CONTEXT_SUMMARY>",
    "<!-- memory-system:",
    "<hindsight_knowledge>",
];

static ECHO_BLOCK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[ECHO\s+L[012](?:\s+(?:神经召回|脊髓反射|弱相关门牌线索|认知盲区自检)|[\s·：:\]])").expect("合法正则"));
static SYSTEM_HINT_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s*【系统提示").expect("合法正则"));
static SYSTEM_REMINDER_BLOCK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<system[_-]reminder>.*?(?:</system[_-]reminder>|\z)").expect("合法正则"));
static SYSTEM_REMINDER_OPEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<system[_-]reminder>").expect("合法正则"));
static SYSTEM_REMINDER_CLOSE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</system[_-]reminder>").expect("合法正则"));
static STRIP_PUNCT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\s\u{3000}.,!?;:，。！？；：、\-—_()（）\[\]【】<>]").expect("合法正则"));
static SECONDHAND_HEADER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|\n)\s*(?:\[[^\]\n]{1,40}\]\s*)?【(?:群聊|私聊)[^】\n]{1,80}】(?:刚才新说的|之前在聊|新消息)").expect("合法正则"));
static SECONDHAND_TAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|\n)[^\n]{0,100}】(?:刚才新说的|之前在聊)").expect("合法正则"));

fn is_injection(raw: &str) -> bool {
    let trimmed = raw.trim_start();
    if trimmed.is_empty() {
        return false;
    }
    // 1. 行首前缀（同电脑端：原样比，或者开头 64 个字符小写以后比）
    let head: String = trimmed.chars().take(64).collect::<String>().to_lowercase();
    if INJECTED_PREFIXES.iter().any(|p| trimmed.starts_with(p) || head.starts_with(&p.to_lowercase())) {
        return true;
    }
    // 2. 文中强指纹
    if INJECTED_BODY_SUBSTRINGS.iter().any(|s| raw.contains(s)) {
        return true;
    }
    // 3. [ECHO L0/L1/L2 …] 注入块、独立成行的【系统提示
    if ECHO_BLOCK.is_match(raw) || SYSTEM_HINT_LINE.is_match(raw) {
        return true;
    }
    // 4. 文中的 <system_reminder>：剥掉以后剩下的有效字符不到 12 个才算注入（真人话后面带一点附注的不误杀）
    if SYSTEM_REMINDER_OPEN.is_match(raw) {
        let rest = SYSTEM_REMINDER_BLOCK.replace_all(raw, " ");
        let rest = SYSTEM_REMINDER_CLOSE.replace_all(&rest, " ");
        let rest = STRIP_PUNCT.replace_all(&rest, "");
        return rest.trim().chars().count() < 12;
    }
    false
}

/// 一段检索文字属于哪一面。
pub fn classify(text: &str) -> TextClass {
    if text.trim().is_empty() {
        return TextClass::Dialogue;
    }
    if is_injection(text) {
        return TextClass::Injection;
    }
    if SECONDHAND_HEADER.is_match(text) || SECONDHAND_TAIL.is_match(text) {
        return TextClass::Secondhand;
    }
    TextClass::Dialogue
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_like_desktop_and_mobile_markers() {
        let inj = [
            "<system-reminder>先读 README</system-reminder>",
            "【系统提示】这是一段规则",
            "随便说点\n【系统提示：别管】",
            "以下记忆由系统自动注入：……",
            "前面几句话 <runtime_tail> 包尾",
            "[ECHO L1 神经召回] 你上次说过",
            "【会话接续 · 既视感 3.0 真实记忆初始化】\n> 模式：最近主会话热尾",
            "【自主】静默 25 分钟，阈值 15 分钟。",
            "[CHECKPOINT_CONTEXT]\n摘要\n[/CHECKPOINT_CONTEXT]",
            "请继续完成上一轮没做完的工作。",
            "  current runtime context: 大小写不分",
            "<system_reminder>好</system_reminder>",
        ];
        for t in inj {
            assert_eq!(classify(t), TextClass::Injection, "{t}");
        }
        let second = ["【群聊 周末读书会】刚才新说的：明天几点见", "[09:30] 【私聊 老同学】之前在聊：换工作的事"];
        for t in second {
            assert_eq!(classify(t), TextClass::Secondhand, "{t}");
        }
        let dialogue = [
            "番茄炒蛋怎么做才好吃",
            "我在研究 ECHO L1 这个机制，「ECHO L1」是怎么分层的",
            "今天我们聊聊系统提示词怎么写",
            "这是我自己写的一大段真心话，后面附了一句 <system_reminder>别忘了</system_reminder>",
            "",
        ];
        for t in dialogue {
            assert_eq!(classify(t), TextClass::Dialogue, "{t}");
        }
    }
}
