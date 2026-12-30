//! 模型回复解析器：将一轮模型输出拆解为有序的 QQ [`ReplyAction`] 序列。
//!
//! 能力：
//! - 剥离推理泄漏（`<thinking>`/`<思考>`/`<reasoning>`/`<analysis>`/`<summary>`/`<compacted-summary>`/`<checkpoint>`）
//!   以及 `outbound_guard::clean_outbound_text` 协议/备忘/孤立 HTML 残片清洗；
//! - 识别 `[沉默]` / `［沉默］` / `(沉默)` / `（沉默）` 与空回复；
//! - 按 `|||` 与自然换行拆分为多条消息气泡，并强制私聊最多 5 条 / 群聊最多 3 条气泡上限；
//! - 单条出站字符硬上限 `MAX_OUTBOUND_CHARS = 1500`；
//! - 提取 `<voice>...</voice>`、`<sticker:标签>`、`<poke>`、`<reply:id>`、`![alt](url)`；
//! - 剥离 Markdown 痕迹（QQ 不渲染 Markdown）；
//! - 集成 [`expand_group_mentions`]、`<face:名字>` 转 `OneBotSegment::Face` 与受控头衔乒乓链斩断。

use serde::{Deserialize, Serialize};

use crate::chat::hub::ChatKind;
use crate::chat::inbound::face_id_by_name;
use crate::chat::outbound_guard::{
    clean_outbound_text, expand_group_mentions, fence_ranges,
    sanitize_outbound_segments_for_filtered_title, SILENCE_MARK,
};
use crate::onebot::{GroupMemberInfo, OneBotSegment};

pub const MAX_OUTBOUND_CHARS: usize = 1500;
pub const MAX_PRIVATE_BUBBLES: usize = 5;
pub const MAX_GROUP_BUBBLES: usize = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ReplyAction {
    Text {
        text: String,
        segments: Vec<OneBotSegment>,
    },
    Voice {
        text: String,
    },
    Sticker {
        tag: String,
    },
    Poke,
    Image {
        source: String,
    },
    ReplyRef {
        id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedReply {
    pub silent: bool,
    pub actions: Vec<ReplyAction>,
}

pub struct ReplyParseOptions<'a> {
    pub kind: ChatKind,
    pub allow_faces: bool,
    pub from_filtered_title: bool,
    pub group_members: &'a [GroupMemberInfo],
    pub is_filtered_uid: &'a dyn Fn(&str) -> bool,
}

impl Default for ReplyParseOptions<'static> {
    fn default() -> Self {
        static EMPTY_MEMBERS: &[GroupMemberInfo] = &[];
        static NEVER_FILTERED: fn(&str) -> bool = |_| false;
        Self {
            kind: ChatKind::Private,
            allow_faces: true,
            from_filtered_title: false,
            group_members: EMPTY_MEMBERS,
            is_filtered_uid: &NEVER_FILTERED,
        }
    }
}

/// 判定是否为沉默标记。
pub fn is_silence(text: &str) -> bool {
    let t = text.trim();
    t.is_empty() || t == SILENCE_MARK || t == "［沉默］" || t == "(沉默)" || t == "（沉默）"
}

/// 剥离模型泄漏的思维链、内部摘要与 checkpoint 块（保护围栏代码块）。
pub fn strip_thinking_leaks(text: &str) -> String {
    let fences = fence_ranges(text);
    let mut placeholders: Vec<String> = Vec::new();
    let mut masked = String::with_capacity(text.len());
    let mut last = 0;
    for (s, e) in fences {
        if s > last {
            masked.push_str(&text[last..s]);
        }
        let idx = placeholders.len();
        placeholders.push(text[s..e].to_string());
        masked.push_str(&format!("\u{E000}CB_{idx}\u{E001}"));
        last = e;
    }
    if last < text.len() {
        masked.push_str(&text[last..]);
    }

    let tag_names = [
        "thinking",
        "思考",
        "reasoning",
        "analysis",
        "summary",
        "compacted-summary",
        "checkpoint",
    ];

    // 1. 成对精确剥离（支持嵌套）
    let mut s = masked;
    loop {
        let before = s.clone();
        for tag in tag_names {
            s = strip_exact_paired_tag(&s, tag);
        }
        if s == before {
            break;
        }
    }

    // 2. 仅有闭合标签：前面都是被截断的推理
    loop {
        let mut cut: Option<usize> = None;
        let lower = s.to_ascii_lowercase();
        for tag in tag_names {
            let close = format!("</{tag}>");
            if let Some(pos) = lower.find(&close) {
                let end = pos + close.len();
                cut = Some(cut.map(|c| c.max(end)).unwrap_or(end));
            }
        }
        if let Some(end) = cut {
            s = s[end..].to_string();
        } else {
            break;
        }
    }

    // 3. 仅有开标签：后面都是未闭合推理
    for tag in tag_names {
        let open_pat = format!("<{tag}");
        let lower = s.to_ascii_lowercase();
        if let Some(pos) = lower.find(&open_pat) {
            let after = &s[pos + open_pat.len()..];
            let next_ok = after
                .chars()
                .next()
                .map(|c| c == '>' || c.is_whitespace())
                .unwrap_or(false);
            if next_ok && after.contains('>') {
                s.truncate(pos);
            }
        }
    }

    // 4. 整段机器压缩摘要前缀
    let trimmed = s.trim();
    let lower_trim = trimmed.to_ascii_lowercase();
    if trimmed.starts_with("【会话压缩摘要】")
        || lower_trim.starts_with("[compacted-summary]")
        || lower_trim.starts_with("【compacted-summary】")
        || lower_trim.starts_with("[checkpoint]")
        || lower_trim.starts_with("=== compacted summary ===")
        || lower_trim.starts_with("this session is being continued from a previous conversation")
        || lower_trim.starts_with("conversation compacted")
        || lower_trim.starts_with("context checkpoint:")
    {
        s.clear();
    }

    // 还原代码块占位符
    let mut restored = s;
    for (idx, block) in placeholders.into_iter().enumerate() {
        let token = format!("\u{E000}CB_{idx}\u{E001}");
        if restored.contains(&token) {
            restored = restored.replace(&token, &block);
        }
    }

    restored.trim().to_string()
}

fn strip_exact_paired_tag(input: &str, tag: &str) -> String {
    let mut s = input.to_string();
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");
    loop {
        let lower = s.to_ascii_lowercase();
        let Some(start) = lower.find(&open_pat) else {
            break;
        };
        let after_name = start + open_pat.len();
        let next_ok = s[after_name..]
            .chars()
            .next()
            .map(|c| c == '>' || c.is_whitespace())
            .unwrap_or(false);
        if !next_ok {
            break;
        }
        let Some(gt_rel) = s[after_name..].find('>') else {
            break;
        };
        let body_start = after_name + gt_rel + 1;
        let lower_body = s[body_start..].to_ascii_lowercase();
        if let Some(close_rel) = lower_body.find(&close_pat) {
            let end = body_start + close_rel + close_pat.len();
            s.replace_range(start..end, "");
        } else {
            break;
        }
    }
    s
}

/// 去掉 Markdown 语法痕迹，保留人类可读正文（QQ 不渲染 Markdown）。
pub fn strip_markdown(text: &str) -> String {
    let mut s = strip_code_fences_keep_body(text);
    s = strip_inline_delim(&s, "`");
    s = strip_double_delim(&s, "**");
    s = strip_double_delim(&s, "__");
    s = replace_markdown_links(&s);

    let mut lines = Vec::new();
    for line in s.lines() {
        let mut l = line.trim_end();
        // 标题 `# ` .. `###### `
        let hashes = l.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&hashes) {
            let rest = &l[hashes..];
            if rest.starts_with(' ') || rest.starts_with('\t') {
                l = rest.trim_start();
            }
        }
        // 引用 `> `
        let trimmed_start = l.trim_start();
        if let Some(after_gt) = trimmed_start.strip_prefix("> ") {
            l = after_gt;
        } else if trimmed_start == ">" {
            l = "";
        }
        // 无序列表前缀 `- ` / `* ` / `+ `
        let trimmed_start = l.trim_start();
        if let Some(after) = trimmed_start
            .strip_prefix("- ")
            .or_else(|| trimmed_start.strip_prefix("* "))
            .or_else(|| trimmed_start.strip_prefix("+ "))
        {
            l = after;
        }
        lines.push(l.to_string());
    }

    let joined = lines.join("\n");
    collapse_blank_lines(&joined).trim().to_string()
}

fn strip_code_fences_keep_body(text: &str) -> String {
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("```") {
            continue;
        }
        out.push(line);
    }
    out.join("\n")
}

fn strip_inline_delim(text: &str, delim: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(delim) {
        out.push_str(&rest[..start]);
        let after = &rest[start + delim.len()..];
        if let Some(end) = after.find(delim) {
            let inner = &after[..end];
            if !inner.contains('\n') && !inner.is_empty() {
                out.push_str(inner);
                rest = &after[end + delim.len()..];
                continue;
            }
        }
        out.push_str(delim);
        rest = after;
    }
    out.push_str(rest);
    out
}

fn strip_double_delim(text: &str, delim: &str) -> String {
    strip_inline_delim(text, delim)
}

fn replace_markdown_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'[' && (i == 0 || bytes[i - 1] != b'!') {
            if let Some(rb_rel) = text[i + 1..].find(']') {
                let rb = i + 1 + rb_rel;
                if rb + 1 < bytes.len() && bytes[rb + 1] == b'(' {
                    if let Some(rp_rel) = text[rb + 2..].find(')') {
                        let rp = rb + 2 + rp_rel;
                        let label = &text[i + 1..rb];
                        let url = &text[rb + 2..rp];
                        if !label.contains('\n')
                            && (url.starts_with("http://") || url.starts_with("https://"))
                            && !url.contains(char::is_whitespace)
                        {
                            out.push_str(label);
                            out.push(' ');
                            out.push_str(url);
                            i = rp + 1;
                            continue;
                        }
                    }
                }
            }
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn collapse_blank_lines(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut nl = 0usize;
    for c in s.chars() {
        if c == '\n' {
            nl += 1;
            if nl <= 2 {
                out.push('\n');
            }
        } else {
            nl = 0;
            out.push(c);
        }
    }
    out
}

/// 按字符边界安全截断文本至 `max_chars`（超出时尾部加 `…`）。
pub fn truncate_outbound_chars(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    if max_chars <= 1 {
        return "…".to_string();
    }
    let mut out: String = text.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

/// 解析模型整轮输出为有序 [`ReplyAction`] 列表，自动执行防泄露、Markdown 清洗、气泡上限、字符上限、
/// 群提及展开与受控头衔乒乓链斩断。
pub fn parse_reply(raw: &str, opts: &ReplyParseOptions<'_>) -> ParsedReply {
    let pre_cleaned = clean_outbound_text(&strip_thinking_leaks(raw));
    if is_silence(&pre_cleaned) {
        return ParsedReply {
            silent: true,
            actions: Vec::new(),
        };
    }

    let mut actions: Vec<ReplyAction> = Vec::new();
    let mut has_poke = false;
    let mut has_reply_ref = false;

    for bubble in pre_cleaned.split("|||") {
        let part = bubble.trim();
        if part.is_empty() {
            continue;
        }
        parse_bubble_tokens(part, opts, &mut actions, &mut has_poke, &mut has_reply_ref);
    }

    let max_bubbles = match opts.kind {
        ChatKind::Group => MAX_GROUP_BUBBLES,
        ChatKind::Private | ChatKind::System => MAX_PRIVATE_BUBBLES,
    };
    let mut actions = cap_text_bubbles(actions, max_bubbles, opts);

    // 过滤空文本动作，强制 MAX_OUTBOUND_CHARS
    actions.retain_mut(|act| match act {
        ReplyAction::Text { text, segments } => {
            *text = truncate_outbound_chars(text.trim(), MAX_OUTBOUND_CHARS);
            if text.is_empty() || is_silence(text) {
                return false;
            }
            *segments = build_text_segments(text, opts);
            !segments.is_empty()
        }
        ReplyAction::Voice { text } => {
            *text = truncate_outbound_chars(text.trim(), MAX_OUTBOUND_CHARS);
            !text.is_empty()
        }
        ReplyAction::Sticker { tag } => !tag.trim().is_empty(),
        ReplyAction::Image { source } => !source.trim().is_empty(),
        ReplyAction::ReplyRef { id } => !id.trim().is_empty() && !opts.from_filtered_title,
        ReplyAction::Poke => true,
    });

    if actions.is_empty() {
        ParsedReply {
            silent: true,
            actions: Vec::new(),
        }
    } else {
        ParsedReply {
            silent: false,
            actions,
        }
    }
}

fn parse_bubble_tokens(
    part: &str,
    opts: &ReplyParseOptions<'_>,
    actions: &mut Vec<ReplyAction>,
    has_poke: &mut bool,
    has_reply_ref: &mut bool,
) {
    let mut i = 0;
    let mut text_start = 0;

    while i < part.len() {
        let rest = &part[i..];
        let lower = rest.to_ascii_lowercase();

        // 1) <poke> / <poke/> / 兼容模型偶发幻觉 <a poke> / <a_poke> / </poke>
        if lower.starts_with("<poke") || lower.starts_with("<a poke") || lower.starts_with("<a_poke")
        {
            if let Some(gt) = rest.find('>') {
                let prefix_len = if lower.starts_with("<poke") { 5 } else { 7 };
                let inner = rest[prefix_len..gt].trim();
                if inner.is_empty()
                    || inner == "/"
                    || inner.starts_with(':')
                    || inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '/' || c.is_whitespace())
                {
                    push_text_chunk(&part[text_start..i], opts, actions);
                    if !*has_poke {
                        actions.push(ReplyAction::Poke);
                        *has_poke = true;
                    }
                    i += gt + 1;
                    text_start = i;
                    continue;
                }
            }
        }
        if lower.starts_with("</poke>") || lower.starts_with("</a poke>") {
            if let Some(gt) = rest.find('>') {
                push_text_chunk(&part[text_start..i], opts, actions);
                i += gt + 1;
                text_start = i;
                continue;
            }
        }

        // 2) <reply:123>
        if lower.starts_with("<reply:") {
            if let Some(gt) = rest.find('>') {
                let id = rest[7..gt].trim();
                if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
                    push_text_chunk(&part[text_start..i], opts, actions);
                    if !*has_reply_ref && !opts.from_filtered_title {
                        actions.push(ReplyAction::ReplyRef { id: id.to_string() });
                        *has_reply_ref = true;
                    }
                    i += gt + 1;
                    text_start = i;
                    continue;
                }
            }
        }

        // 3) <voice>...</voice>
        if lower.starts_with("<voice>") {
            if let Some(close_rel) = lower.find("</voice>") {
                push_text_chunk(&part[text_start..i], opts, actions);
                let inner = strip_markdown(&rest[7..close_rel]);
                if !inner.is_empty() && !is_silence(&inner) {
                    actions.push(ReplyAction::Voice { text: inner });
                }
                i += close_rel + 8;
                text_start = i;
                continue;
            }
        }

        // 4) <sticker:tag>（可选紧跟 </sticker>）
        if lower.starts_with("<sticker:") {
            if let Some(gt) = rest.find('>') {
                let tag = rest[9..gt].trim();
                push_text_chunk(&part[text_start..i], opts, actions);
                if !tag.is_empty() {
                    actions.push(ReplyAction::Sticker {
                        tag: tag.to_string(),
                    });
                }
                let mut advance = gt + 1;
                let after = rest[advance..].trim_start();
                if after.to_ascii_lowercase().starts_with("</sticker>") {
                    let ws_len = rest[advance..].len() - after.len();
                    advance += ws_len + "</sticker>".len();
                }
                i += advance;
                text_start = i;
                continue;
            }
        }

        // 5) Markdown 图片 ![alt](url)
        if rest.starts_with("![") {
            if let Some(rb) = rest[2..].find(']') {
                let after_rb = 2 + rb + 1;
                if rest.as_bytes().get(after_rb) == Some(&b'(') {
                    if let Some(rp) = rest[after_rb + 1..].find(')') {
                        let url = rest[after_rb + 1..after_rb + 1 + rp].trim();
                        if !url.is_empty() && !url.contains(char::is_whitespace) {
                            push_text_chunk(&part[text_start..i], opts, actions);
                            actions.push(ReplyAction::Image {
                                source: url.to_string(),
                            });
                            i += after_rb + 1 + rp + 1;
                            text_start = i;
                            continue;
                        }
                    }
                }
            }
        }

        let ch = rest.chars().next().unwrap();
        i += ch.len_utf8();
    }

    push_text_chunk(&part[text_start..], opts, actions);
}

fn push_text_chunk(raw_chunk: &str, opts: &ReplyParseOptions<'_>, actions: &mut Vec<ReplyAction>) {
    let cleaned = strip_markdown(&strip_broken_reply_tags(&strip_thinking_leaks(raw_chunk)));
    if cleaned.is_empty() || is_silence(&cleaned) {
        return;
    }
    for piece in split_paragraphs(&cleaned) {
        if piece.is_empty() || is_silence(&piece) {
            continue;
        }
        let segments = build_text_segments(&piece, opts);
        if !segments.is_empty() {
            actions.push(ReplyAction::Text {
                text: piece,
                segments,
            });
        }
    }
}

fn strip_broken_reply_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let lower = s[i..].to_ascii_lowercase();
        if lower.starts_with("<reply") || lower.starts_with("</reply") {
            if let Some(gt) = s[i..].find('>') {
                i += gt + 1;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// 自然段落拆分：含代码块、超 240 字或明显列表不拆，其余按换行逐条发出。
pub fn split_paragraphs(text: &str) -> Vec<String> {
    let t = text.trim();
    if t.is_empty() {
        return Vec::new();
    }
    if t.contains("```") || t.chars().count() > 240 {
        return vec![t.to_string()];
    }
    let lines: Vec<String> = t
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(ToString::to_string)
        .collect();
    if lines.len() <= 1 {
        return lines;
    }
    let listy = lines.iter().filter(|l| is_list_like_line(l)).count();
    if listy >= lines.len().div_ceil(2) {
        return vec![t.to_string()];
    }
    lines
}

fn is_list_like_line(line: &str) -> bool {
    let mut chars = line.chars().peekable();
    if matches!(chars.peek(), Some('-' | '*' | '•' | '·')) {
        return true;
    }
    let mut digits = 0usize;
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            digits += 1;
            chars.next();
        } else {
            break;
        }
    }
    digits > 0 && matches!(chars.peek(), Some('.' | '、' | ')' | '）'))
}

fn cap_text_bubbles(
    actions: Vec<ReplyAction>,
    max_bubbles: usize,
    opts: &ReplyParseOptions<'_>,
) -> Vec<ReplyAction> {
    let text_indices: Vec<usize> = actions
        .iter()
        .enumerate()
        .filter_map(|(idx, a)| matches!(a, ReplyAction::Text { .. }).then_some(idx))
        .collect();

    if text_indices.len() <= max_bubbles {
        return actions;
    }

    let keep_prefix_end = text_indices[max_bubbles - 1];
    let tail_texts: Vec<String> = text_indices[max_bubbles - 1..]
        .iter()
        .filter_map(|&idx| match &actions[idx] {
            ReplyAction::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    let merged_text = tail_texts.join("\n");
    let merged_segments = build_text_segments(&merged_text, opts);

    let mut out = Vec::with_capacity(actions.len());
    let mut placed_merged = false;
    for (idx, act) in actions.into_iter().enumerate() {
        match act {
            ReplyAction::Text { .. } if idx >= keep_prefix_end => {
                if !placed_merged {
                    out.push(ReplyAction::Text {
                        text: merged_text.clone(),
                        segments: merged_segments.clone(),
                    });
                    placed_merged = true;
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// 将文本转换为出站 `OneBotSegment`：
/// 1. 群聊时经 `expand_group_mentions` 展开 `<at:QQ>` / `@群名片`（跳过受控头衔成员）；
/// 2. 将 `<face:名字>` 转换为 `OneBotSegment::Face`（若 `allow_faces == false` 则剥离）；
/// 3. 经 `sanitize_outbound_segments_for_filtered_title` 兜底斩断受控头衔乒乓链。
pub fn build_text_segments(text: &str, opts: &ReplyParseOptions<'_>) -> Vec<OneBotSegment> {
    let base_segs = if opts.kind == ChatKind::Group {
        expand_group_mentions(text, opts.group_members, |uid| (opts.is_filtered_uid)(uid))
    } else {
        vec![OneBotSegment::text(text)]
    };

    let mut with_faces = Vec::with_capacity(base_segs.len());
    for seg in base_segs {
        match seg {
            OneBotSegment::Text { text } => {
                expand_face_tags_into(&text, opts.allow_faces, &mut with_faces);
            }
            other => with_faces.push(other),
        }
    }

    sanitize_outbound_segments_for_filtered_title(with_faces, opts.from_filtered_title, |uid| {
        (opts.is_filtered_uid)(uid)
    })
}

fn expand_face_tags_into(text: &str, allow_faces: bool, out: &mut Vec<OneBotSegment>) {
    let mut i = 0;
    let mut buf = String::new();
    let flush = |buf: &mut String, out: &mut Vec<OneBotSegment>| {
        if !buf.is_empty() {
            out.push(OneBotSegment::text(std::mem::take(buf)));
        }
    };

    while i < text.len() {
        let rest = &text[i..];
        if rest.to_ascii_lowercase().starts_with("<face:") {
            if let Some(gt) = rest.find('>') {
                let name = rest[6..gt].trim();
                let mut advance = gt + 1;
                let after = rest[advance..].trim_start();
                if after.to_ascii_lowercase().starts_with("</face>") {
                    let ws_len = rest[advance..].len() - after.len();
                    advance += ws_len + "</face>".len();
                }
                if allow_faces {
                    if let Some(fid) = face_id_by_name(name) {
                        flush(&mut buf, out);
                        out.push(OneBotSegment::face(fid));
                    }
                }
                i += advance;
                continue;
            }
        }
        let ch = rest.chars().next().unwrap();
        buf.push(ch);
        i += ch.len_utf8();
    }
    flush(&mut buf, out);
}
