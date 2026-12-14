//! 会话自动标题（照电脑端 dev `b5117e1`、`f16245e` 的 `deriveAutoTitle`）。
//!
//! - 规则：取第一条推得出标题的用户消息，去掉代码块、行内代码记号、图片、链接地址、Markdown 符号和开头的礼貌前缀，
//!   最多 22 个字（超出截断加「…」）。会话头里有标题（建会话时给的）就用它，不会被自动标题盖掉。
//! - **和电脑端有意不同：读的时候推导，不写盘。** 电脑端在写用户帧时改写 `frames.jsonl` 的首行会话头；
//!   手机的帧文件只追加，索引按字节偏移记录，改写首行会让整份索引对不上，断电还可能写坏整个会话。
//!   第一条用户消息落盘后不会再变，所以从它推出来的标题本身就稳定，效果同电脑端「命名一次就不再改」。
//! - 推导的材料是索引里的预览（前 [`super::store::PREVIEW_CHARS`] 个字），不额外读帧文件；预览里截出来的
//!   半个代码块（只有开头的 ```）连同后面的内容一起去掉，免得代码进标题。
//! - 跳过两种不是用户原话的用户帧：自主回合的提示（以「【自主】」开头），以及「继续执行」落的那句固定话。

use std::sync::LazyLock;

use regex::Regex;

use super::store::IndexLine;

/// 自动标题最多几个字（按 Unicode 字符数，同电脑端按码点计数）。
pub const AUTO_TITLE_MAX_CHARS: usize = 22;
/// 最多看前几条用户帧（前几句都推不出标题，就不再往后找）。
pub const AUTO_TITLE_SCAN_USER_FRAMES: usize = 8;
/// 「继续执行」落的那句固定话（soul-ffi `continueTurn`）。
pub const CONTINUE_TEXT: &str = "请继续完成上一轮没做完的工作。";
/// 自主回合提示的开头（`autonomy::prompt`）。
pub const AUTONOMY_PROMPT_PREFIX: &str = "【自主】";

static FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)```.*?```").unwrap());
static OPEN_FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)```.*$").unwrap());
static INLINE_CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"`([^`]+)`").unwrap());
static IMAGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!\[[^\]]*\]\([^)]*\)").unwrap());
static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]]+)\]\([^)]*\)").unwrap());
static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[#>*_~\r\n\t]+").unwrap());
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
static POLITE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:你好[，,！!\s]*|请问[，,：\s]*|帮我(?:看看|查一下|写一下|做一下)?[，,：\s]*|麻烦(?:你|帮我)?[，,：\s]*)").unwrap()
});

/// 从一句用户消息推出标题；推不出来（只剩空白、只有礼貌话、只有代码或图片）返回空串。
pub fn derive_auto_title(text: &str) -> String {
    let s = FENCE.replace_all(text, " ");
    // 手机多一步：预览可能截出没闭合的代码块，去掉它和后面的全部内容
    let s = OPEN_FENCE.replace_all(&s, " ");
    let s = INLINE_CODE.replace_all(&s, "$1");
    let s = IMAGE.replace_all(&s, " ");
    let s = LINK.replace_all(&s, "$1");
    let s = MARKS.replace_all(&s, " ");
    let mut s = SPACES.replace_all(&s, " ").trim().to_string();
    loop {
        let next = POLITE.replace(&s, "").trim().to_string();
        if next == s {
            break;
        }
        s = next;
    }
    if s.chars().count() > AUTO_TITLE_MAX_CHARS {
        let mut cut: String = s.chars().take(AUTO_TITLE_MAX_CHARS).collect();
        cut.push('…');
        return cut;
    }
    s
}

/// 从会话索引推自动标题：按顺序看前几条用户帧的预览，第一个推得出来的就是标题。
pub fn auto_title_from_index(idx: &[IndexLine]) -> Option<String> {
    idx.iter()
        .filter(|l| l.kind == "user")
        .take(AUTO_TITLE_SCAN_USER_FRAMES)
        .filter(|l| !l.preview.starts_with(AUTONOMY_PROMPT_PREFIX) && l.preview.trim() != CONTINUE_TEXT)
        .map(|l| derive_auto_title(&l.preview))
        .find(|t| !t.is_empty())
}

/// 会话的标题：会话头里显式给的（去掉首尾空白后非空）优先，否则用自动标题。
pub fn effective_title(header_title: Option<&str>, idx: &[IndexLine]) -> Option<String> {
    match header_title.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => Some(t.to_string()),
        None => auto_title_from_index(idx),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(seq: u64, kind: &str, preview: &str) -> IndexLine {
        IndexLine { seq, off: 0, len: 0, kind: kind.into(), preview: preview.into(), images: 0 }
    }

    /// 电脑端 `test/session-auto-title.test.mjs` 的三个推导样例。
    #[test]
    fn derive_matches_desktop_samples() {
        assert_eq!(derive_auto_title("你好，帮我看看为什么昨天报错了"), "为什么昨天报错了");
        assert_eq!(derive_auto_title("请问 `store.mjs` 里的缓存怎么清理？"), "store.mjs 里的缓存怎么清理？");
        let long = derive_auto_title(&"这是一句很长很长的话".repeat(5));
        assert_eq!(long.chars().count(), AUTO_TITLE_MAX_CHARS + 1);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn derive_strips_markup_and_empty_cases() {
        assert_eq!(derive_auto_title("你好"), "");
        assert_eq!(derive_auto_title("  \n\t "), "");
        assert_eq!(derive_auto_title("![图](a.png)"), "");
        assert_eq!(derive_auto_title("```rust\nfn main() {}\n```"), "");
        assert_eq!(derive_auto_title("看看 [这个链接](https://example.invalid/x) 讲了什么"), "看看 这个链接 讲了什么");
        assert_eq!(derive_auto_title("# 标题\n> 引用 *强调* ~删~"), "标题 引用 强调 删");
        assert_eq!(derive_auto_title("麻烦你，请问，帮我查一下天气"), "天气");
        // 预览截出半个代码块：代码不进标题
        assert_eq!(derive_auto_title("为什么编译失败 ```rust\nfn main() { let x"), "为什么编译失败");
    }

    #[test]
    fn index_picks_first_derivable_user_frame() {
        let idx = vec![
            line(0, "session", ""),
            line(1, "user", "你好"),
            line(2, "assistant", "你好，有什么可以帮你"),
            line(3, "user", "帮我看看 Rust 编译为什么报错"),
            line(4, "user", "另一句"),
        ];
        assert_eq!(auto_title_from_index(&idx).as_deref(), Some("Rust 编译为什么报错"));
        // 自主提示、继续执行的固定话、只发图片（预览为空）都跳过
        let idx = vec![line(1, "user", "【自主】静默 30 分钟，阈值 15 分钟。"), line(2, "user", CONTINUE_TEXT), line(3, "user", ""), line(4, "user", "整理一下周报")];
        assert_eq!(auto_title_from_index(&idx).as_deref(), Some("整理一下周报"));
        assert_eq!(auto_title_from_index(&[line(0, "session", "")]), None);
        // 显式标题优先
        assert_eq!(effective_title(Some(" 架构讨论 "), &idx).as_deref(), Some("架构讨论"));
        assert_eq!(effective_title(Some("  "), &idx).as_deref(), Some("整理一下周报"));
    }
}
