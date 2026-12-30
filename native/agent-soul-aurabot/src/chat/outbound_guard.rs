//! 出站防泄露清洗、主动出站治理与受控头衔乒乓链斩断。
//!
//! 整合：
//! 1. 上游 `v1.3.2+` `leak-guard.js` + `html-fragments.js` + `reply.js` 出站清洗：
//!    - 拦截 DSML / antml / tool_call / function_calls 协议块与残片；
//!    - 拦截目的引擎 `内部备忘` 单/多头块（【目的】【需求】【情绪】【感受】【类型】【状态】【待续】【持续】）；
//!    - 拦截 `<system-reminder>...</system-reminder>`、`<thinking>...</thinking>`、`<state>...</state>`、`【写空间日记】现在是...`、
//!      `今天你在 QQ 上的聊天片段...`、宿主 `Current runtime context` / `Time sampled` / `【当前本机时间】` / `[memsearch]` 行；
//!    - 剥离孤立 HTML 块级收尾标签（`</p>`、`</div>`、`</section>`、`<acp ...>`），保留成对 `<div>内容</div>`、`<br>` 与代码围栏内原样代码；
//!    - TTS 朗读前剥离裸 `@`（如 `@小明`、`@1000000001`）但严格保留邮箱地址中的 `@`（如 `alice@example.com`）；
//! 2. 上游 `v1.3.2+` `outbound-policy.js` 主动发言出站治理（`Pass` / `Gate` / `Broker`、`admit` → `commit` / `release`、`uncertain` 不退款）；
//! 3. 乒乓链斩断：针对受控头衔成员剥除 `<at:QQ>`、`OneBotSegment::At`、`OneBotSegment::Reply`，不展开真 `@`。

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::onebot::{GroupMemberInfo, OneBotSegment};

pub const SILENCE_MARK: &str = "[沉默]";

const MEMO_HEADERS: &[&str] = &[
    "【目的】",
    "【需求】",
    "【情绪】",
    "【感受】",
    "【类型】",
    "【状态】",
    "【待续】",
    "【持续】",
    "[目的]",
    "[需求]",
    "[情绪]",
    "[感受]",
    "[类型]",
    "[状态]",
    "[待续]",
    "[持续]",
];

const BLOCK_HTML_TAGS: &[&str] = &[
    "p",
    "div",
    "br",
    "li",
    "ul",
    "ol",
    "dl",
    "dt",
    "dd",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "table",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "td",
    "th",
    "caption",
    "colgroup",
    "col",
    "section",
    "article",
    "main",
    "nav",
    "header",
    "footer",
    "aside",
    "figure",
    "figcaption",
    "blockquote",
    "pre",
    "hr",
    "form",
    "fieldset",
    "legend",
    "address",
    "details",
    "summary",
    "acp",
];

/// 代码围栏区间 `[start, end)`（字节偏移）。
pub fn fence_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut open: Option<(usize, char, usize)> = None;
    let mut pos = 0;

    for line in text.split('\n') {
        let trimmed = line.trim_start_matches([' ', '\t']);
        let marker_char = trimmed.chars().next();
        if matches!(marker_char, Some('`') | Some('~')) {
            let mc = marker_char.unwrap();
            let count = trimmed.chars().take_while(|&c| c == mc).count();
            if count >= 3 {
                let rest = &trimmed[count * mc.len_utf8()..];
                match open {
                    None => {
                        open = Some((pos, mc, count));
                    }
                    Some((start, om, olen)) => {
                        if mc == om && count >= olen && rest.trim().is_empty() {
                            ranges.push((start, pos + line.len()));
                            open = None;
                        }
                    }
                }
            }
        }
        pos += line.len() + 1;
    }

    if let Some((start, _, _)) = open {
        ranges.push((start, text.len()));
    }
    ranges
}

fn transform_outside_fences<F>(text: &str, mut f: F) -> String
where
    F: FnMut(&str) -> String,
{
    let fences = fence_ranges(text);
    if fences.is_empty() {
        return f(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (s, e) in fences {
        if s > last {
            out.push_str(&f(&text[last..s]));
        }
        out.push_str(&text[s..e]);
        last = e;
    }
    if last < text.len() {
        out.push_str(&f(&text[last..]));
    }
    out
}

/// 剥离指定成对或未闭合标签（大小写不敏感）。
fn strip_paired_tag(input: &str, open_prefix: &str, close_tag: &str) -> String {
    let mut s = input.to_string();
    loop {
        let lower = s.to_ascii_lowercase();
        let Some(start) = lower.find(&open_prefix.to_ascii_lowercase()) else {
            break;
        };
        let Some(open_end_rel) = s[start..].find('>') else {
            // 未闭合的开标签：删到末尾
            s.truncate(start);
            break;
        };
        let after_open = start + open_end_rel + 1;
        let lower_after = s[after_open..].to_ascii_lowercase();
        if let Some(close_rel) = lower_after.find(&close_tag.to_ascii_lowercase()) {
            let end = after_open + close_rel + close_tag.len();
            s.replace_range(start..end, "");
        } else {
            // 仅有开标签：删到文末
            s.truncate(start);
            break;
        }
    }
    s
}

/// 拦截 DSML / antml / tool_calls / function_calls 协议块与残渣。
pub fn strip_protocol_tool_blocks(text: &str) -> String {
    transform_outside_fences(text, |chunk| {
        let mut s = chunk.to_string();

        // 1. 常见 XML 风格工具调用块（成对或未闭合）
        let paired_blocks = [
            ("<antml:function_calls", "</antml:function_calls>"),
            ("<antml:invoke", "</antml:invoke>"),
            ("<function_calls", "</function_calls>"),
            ("<tool_calls", "</tool_calls>"),
            ("<tool_call", "</tool_call>"),
            ("<tool_use", "</tool_use>"),
            ("<invoke", "</invoke>"),
            ("<system-reminder", "</system-reminder>"),
            ("<thinking", "</thinking>"),
            ("<reasoning", "</reasoning>"),
            ("<compacted-summary", "</compacted-summary>"),
            ("<checkpoint", "</checkpoint>"),
            ("<state", "</state>"),
        ];
        for (open_p, close_t) in paired_blocks {
            s = strip_paired_tag(&s, open_p, close_t);
        }

        // 2. DSML 竖线协议块（兼容 ASCII `|` 与全角 `｜`）：
        //    如 `<|DSML|function_calls>...</|DSML|function_calls>` 或 `</｜DSML｜invoke>`
        s = strip_dsml_blocks(&s);

        // 3. 清理孤立的协议闭合标签与 </poke>
        for orphan in [
            "</antml:function_calls>",
            "</antml:invoke>",
            "</antml:parameter>",
            "</function_calls>",
            "</tool_calls>",
            "</tool_call>",
            "</tool_use>",
            "</invoke>",
            "</parameter>",
            "</system-reminder>",
            "</thinking>",
            "</reasoning>",
            "</state>",
            "</poke>",
        ] {
            let mut tmp = String::new();
            let mut rem = s.as_str();
            let lower_o = orphan.to_ascii_lowercase();
            while let Some(pos) = rem.to_ascii_lowercase().find(&lower_o) {
                tmp.push_str(&rem[..pos]);
                rem = &rem[pos + orphan.len()..];
            }
            tmp.push_str(rem);
            s = tmp;
        }

        s
    })
}

fn is_dsml_tag(tag_inner: &str) -> Option<bool> {
    let norm: String = tag_inner
        .chars()
        .map(|c| match c {
            '｜' => '|',
            '／' => '/',
            c if c.is_whitespace() => ' ',
            c => c.to_ascii_lowercase(),
        })
        .collect();
    let trimmed = norm.trim();
    if !trimmed.contains("dsml") {
        return None;
    }
    let has_bar = trimmed.contains('|');
    if !has_bar {
        return None;
    }
    let is_close = trimmed.starts_with('/')
        || trimmed.starts_with("|/")
        || trimmed.starts_with("||/")
        || trimmed.contains("| /")
        || trimmed.contains("dsml|/")
        || trimmed.contains("dsml||/");
    Some(is_close)
}

fn strip_dsml_blocks(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut depth: usize = 0;
    let bytes = input.as_bytes();

    while i < bytes.len() {
        if bytes[i] == b'<' {
            if let Some(rel_end) = input[i..].find('>') {
                let inner = &input[i + 1..i + rel_end];
                if let Some(is_close) = is_dsml_tag(inner) {
                    if is_close {
                        depth = depth.saturating_sub(1);
                    } else {
                        depth += 1;
                    }
                    i += rel_end + 1;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        if depth == 0 {
            out.push(ch);
        }
        i += ch.len_utf8();
    }
    out
}

/// 拦截目的引擎 `内部备忘` 单/多头块（对齐上游 `reply.js` `memoLeakRanges`）。
pub fn strip_internal_memo_blocks(text: &str) -> String {
    transform_outside_fences(text, |chunk| {
        let mut positions: Vec<usize> = Vec::new();
        for &hdr in MEMO_HEADERS {
            let mut search_from = 0;
            while let Some(rel) = chunk[search_from..].find(hdr) {
                positions.push(search_from + rel);
                search_from += rel + hdr.len();
            }
        }
        if positions.is_empty() {
            return chunk.to_string();
        }
        positions.sort_unstable();
        positions.dedup();
        let first_hdr = positions[0];

        // 检查第一个备忘头之前是否紧贴独占一行的「内部备忘」标题行
        let prefix = &chunk[..first_hdr];
        let title_start = find_trailing_memo_title(prefix);

        if positions.len() < 2 && title_start.is_none() {
            return chunk.to_string();
        }

        let cut_from = title_start.unwrap_or(first_hdr);
        // 遇到 `</draft>` 或 `<say` 提前停止，保护后面的真正正文
        let tail = &chunk[cut_from..];
        let tail_lower = tail.to_ascii_lowercase();
        let stop_rel = [tail_lower.find("</draft>"), tail_lower.find("<say")]
            .into_iter()
            .flatten()
            .min();

        let cut_end = match stop_rel {
            Some(rel) => cut_from + rel,
            None => chunk.len(),
        };

        let mut out = String::with_capacity(chunk.len());
        out.push_str(chunk[..cut_from].trim_end());
        if cut_end < chunk.len() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&chunk[cut_end..]);
        }
        out
    })
}

fn find_trailing_memo_title(prefix: &str) -> Option<usize> {
    let trimmed_end = prefix.trim_end_matches([' ', '\t', '\r', '\n']);
    let line_start = trimmed_end.rfind('\n').map(|p| p + 1).unwrap_or(0);
    let last_line = trimmed_end[line_start..].trim();
    if matches!(last_line, "内部备忘" | "内部备忘：" | "内部备忘:") {
        Some(line_start)
    } else {
        None
    }
}

/// 拦截空间日记提示词头、运行时上下文快照、时间上下文与 `[memsearch]` 注入行。
pub fn strip_prompt_and_diary_leaks(text: &str) -> String {
    transform_outside_fences(text, |chunk| {
        let mut s = chunk.to_string();

        // 空间日记提示词头：命中即截断到文末
        for marker in [
            "【写空间日记】现在是",
            "今天你在 QQ 上的聊天片段（「我」是你自己）：",
            "【你在自己家里",
        ] {
            if let Some(pos) = s.find(marker) {
                s.truncate(pos);
            }
        }

        // 逐行过滤宿主注入的 runtime / time-context / memsearch / Image handle
        let mut kept = Vec::new();
        let mut in_runtime_block = false;
        for line in s.split('\n') {
            let t = line.trim();
            let stripped_md = t.trim_start_matches(['>', '*', '_', '`', ' ', '\t']);

            if stripped_md.starts_with("Current runtime context")
                || t.starts_with("Time sampled while preparing turn ")
                || t.starts_with("【当前本机时间】")
            {
                in_runtime_block = true;
                continue;
            }

            if in_runtime_block {
                let still_runtime = t.is_empty()
                    || stripped_md.starts_with("This snapshot supersedes")
                    || stripped_md.starts_with("Current ")
                    || stripped_md.starts_with("Approval ")
                    || stripped_md.starts_with("Browser time zone")
                    || stripped_md.starts_with("Elapsed since the preceding")
                    || stripped_md.starts_with("【当前本机时间】")
                    || is_runtime_kv_line(stripped_md);
                if still_runtime {
                    continue;
                }
                in_runtime_block = false;
            }

            if t.to_ascii_lowercase()
                .starts_with("[memsearch] recall available")
                || t.starts_with("Browser time zone for this request:")
                || t.starts_with("Elapsed since the preceding ")
                || (t.starts_with("Image ")
                    && t.contains("sha256:")
                    && t.contains("request preview "))
                || t.starts_with("Normalized copy")
                || t.starts_with("[image omitted ")
            {
                continue;
            }

            kept.push(line);
        }

        kept.join("\n")
    })
}

fn is_runtime_kv_line(line: &str) -> bool {
    let Some((k, _)) = line.split_once(':') else {
        return false;
    };
    let k = k.trim();
    if k.is_empty() || k.len() > 40 {
        return false;
    }
    let mut chars = k.chars();
    let first_upper = chars
        .next()
        .map(|c| c.is_ascii_uppercase())
        .unwrap_or(false);
    first_upper && chars.all(|c| c.is_ascii_alphanumeric() || c == ' ')
}

#[derive(Debug, Clone)]
struct HtmlTagToken {
    name: String,
    close: bool,
    self_close: bool,
    start: usize,
    end: usize,
}

fn parse_block_html_tags(line: &str) -> Vec<HtmlTagToken> {
    let mut tokens = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let start = i;
        let mut j = i + 1;
        let close = if j < bytes.len() && bytes[j] == b'/' {
            j += 1;
            true
        } else {
            false
        };
        let name_start = j;
        if j < bytes.len() && bytes[j].is_ascii_alphabetic() {
            while j < bytes.len() && bytes[j].is_ascii_alphanumeric() {
                j += 1;
            }
        } else {
            i += 1;
            continue;
        }
        let name = line[name_start..j].to_ascii_lowercase();

        // 必须紧跟空白、`/` 或 `>`
        if j < bytes.len() && !matches!(bytes[j], b' ' | b'\t' | b'/' | b'>') {
            i += 1;
            continue;
        }

        // 扫描到闭合 `>`（跳过引号内字符）
        let mut quote: Option<u8> = None;
        let mut end = None;
        while j < bytes.len() {
            let b = bytes[j];
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                }
            } else if b == b'"' || b == b'\'' {
                quote = Some(b);
            } else if b == b'<' {
                break;
            } else if b == b'>' {
                end = Some(j + 1);
                break;
            }
            j += 1;
        }

        if let Some(tag_end) = end {
            if BLOCK_HTML_TAGS.contains(&name.as_str()) {
                let inner_before_gt = line[start + 1..tag_end - 1].trim_end();
                let self_close = !close && inner_before_gt.ends_with('/');
                tokens.push(HtmlTagToken {
                    name,
                    close,
                    self_close,
                    start,
                    end: tag_end,
                });
            }
            i = tag_end;
        } else {
            i += 1;
        }
    }
    tokens
}

/// 剥离孤立 HTML 块级收尾/开标签及所有 `<acp>` 包装标记，保留成对 `<div>内容</div>`、`<br>` 与代码围栏。
pub fn strip_orphan_html_fragments(text: &str) -> String {
    transform_outside_fences(text, |chunk| {
        let lines: Vec<&str> = chunk.split('\n').collect();
        let mut processed: Vec<(String, bool)> = Vec::with_capacity(lines.len());

        for line in &lines {
            let tags = parse_block_html_tags(line);
            if tags.is_empty() {
                processed.push(((*line).to_string(), false));
                continue;
            }

            let mut keep_indices: HashSet<usize> = HashSet::new();
            let mut stack: Vec<(usize, String)> = Vec::new();
            for (idx, t) in tags.iter().enumerate() {
                if t.name == "acp" {
                    continue; // ACP 传输层标签成对也一律剥除
                }
                if t.name == "br" {
                    if !t.close {
                        keep_indices.insert(idx);
                    }
                    continue;
                }
                if t.self_close {
                    continue;
                }
                if !t.close {
                    stack.push((idx, t.name.clone()));
                } else if let Some(pos) = stack.iter().rposition(|(_, n)| n == &t.name) {
                    keep_indices.insert(stack[pos].0);
                    keep_indices.insert(idx);
                    stack.truncate(pos);
                }
            }

            let mut out = String::with_capacity(line.len());
            let mut last = 0;
            for (idx, t) in tags.iter().enumerate() {
                if !keep_indices.contains(&idx) {
                    out.push_str(&line[last..t.start]);
                    last = t.end;
                }
            }
            out.push_str(&line[last..]);

            // 检查剥完是否只剩块级标签和空白（单个 <br> 例外）
            let only_br = tags.len() == 1 && tags[0].name == "br" && !tags[0].close;
            let visible = if only_br {
                out.clone()
            } else {
                let remaining_tags = parse_block_html_tags(&out);
                let mut v = String::with_capacity(out.len());
                let mut l = 0;
                for t in remaining_tags {
                    v.push_str(&out[l..t.start]);
                    l = t.end;
                }
                v.push_str(&out[l..]);
                v
            };

            let whole_noise = visible.trim().is_empty() && !line.is_empty();
            processed.push((out, whole_noise));
        }

        // 删除整行噪音及其紧邻空行（防止 `</p>\n\n\n正文` 留下一堆空行）
        let mut drop_line = vec![false; processed.len()];
        for i in 0..processed.len() {
            if processed[i].1 {
                drop_line[i] = true;
                let mut k = i;
                while k > 0 && processed[k - 1].0.trim().is_empty() {
                    k -= 1;
                    drop_line[k] = true;
                }
                let mut j = i + 1;
                while j < processed.len() && processed[j].0.trim().is_empty() {
                    drop_line[j] = true;
                    j += 1;
                }
            }
        }

        let mut kept_lines = Vec::new();
        for (i, (line, _)) in processed.into_iter().enumerate() {
            if !drop_line[i] {
                kept_lines.push(line);
            }
        }
        kept_lines.join("\n")
    })
}

/// TTS 语音合成前清洗：剥离裸 `@` / `＠`（如 `@小明`、`@12345`），但**保留邮箱中的 `@`**（如 `alice@example.com`）。
pub fn strip_bare_at_for_tts(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());

    for i in 0..chars.len() {
        let ch = chars[i];
        if ch == '@' || ch == '＠' {
            let prev_is_email_local = i > 0
                && matches!(chars[i - 1], 'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '_' | '%' | '+' | '-');
            let next_looks_like_domain = if i + 1 < chars.len() {
                let mut j = i + 1;
                let mut has_label = false;
                let mut has_dot = false;
                let mut after_dot_alpha = false;
                while j < chars.len()
                    && (chars[j].is_ascii_alphanumeric() || chars[j] == '-' || chars[j] == '.')
                {
                    if chars[j] == '.' {
                        if has_label {
                            has_dot = true;
                        }
                    } else if has_dot && chars[j].is_ascii_alphabetic() {
                        after_dot_alpha = true;
                    } else {
                        has_label = true;
                    }
                    j += 1;
                }
                has_label && has_dot && after_dot_alpha
            } else {
                false
            };

            if ch == '@' && prev_is_email_local && next_looks_like_domain {
                out.push('@');
            }
            // 否则为裸 @（群聊提及等），直接剥离符号本身，保留后面的称呼文字
            continue;
        }
        out.push(ch);
    }

    out
}

/// 统一出站文本防泄露总清洗管线。
pub fn clean_outbound_text(raw: &str) -> String {
    let s = strip_protocol_tool_blocks(raw);
    let s = strip_internal_memo_blocks(&s);
    let s = strip_prompt_and_diary_leaks(&s);
    let s = strip_orphan_html_fragments(&s);
    collapse_excess_blank_lines(&s).trim().to_string()
}

fn normalize_for_repeat_check(text: &str) -> Vec<char> {
    text.chars()
        .filter(|c| !c.is_whitespace() && !c.is_ascii_punctuation() && !"。，、？！…~～·—「」『』（）()【】《》：；“”‘’".contains(*c))
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// 判定候选出站气泡是否与近期聊天（自己刚发或群友起哄复读）高度重复：
/// - 归一化去标点后完全一致（>=2 字），或
/// - 字符多重集 Dice 相似度 >= 0.78（>=4 字，覆盖如“诶...戳人家干嘛呀” vs “诶...干嘛戳人家呀”）。
pub fn is_repetitive_reply(candidate: &str, recent_texts: &[String]) -> bool {
    let cand = normalize_for_repeat_check(candidate);
    if cand.len() < 2 {
        return false;
    }
    for prev in recent_texts {
        let p = normalize_for_repeat_check(prev);
        if p.len() < 2 {
            continue;
        }
        if cand == p {
            return true;
        }
        if cand.len() >= 4 && p.len() >= 4 {
            let mut freq: std::collections::HashMap<char, usize> = std::collections::HashMap::new();
            for &ch in &p {
                *freq.entry(ch).or_insert(0) += 1;
            }
            let mut common = 0usize;
            for &ch in &cand {
                if let Some(cnt) = freq.get_mut(&ch) {
                    if *cnt > 0 {
                        *cnt -= 1;
                        common += 1;
                    }
                }
            }
            let dice = (2.0 * common as f64) / ((cand.len() + p.len()) as f64);
            if dice >= 0.78 {
                return true;
            }
        }
    }
    false
}

fn collapse_excess_blank_lines(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut nl_run = 0usize;
    for ch in input.chars() {
        if ch == '\n' {
            nl_run += 1;
            if nl_run <= 2 {
                out.push('\n');
            }
        } else {
            nl_run = 0;
            out.push(ch);
        }
    }
    out
}

/// ── 受控头衔乒乓链斩断（无损移植） ──

/// 从待发文本中剥除指向受控头衔成员的 `<at:QQ>` 标记（及紧随空白），防止反触发对方机器人被 `@` 必回钩子。
pub fn strip_filtered_title_at_tags<F>(text: &str, is_filtered: F) -> String
where
    F: Fn(&str) -> bool,
{
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let lower = text.to_ascii_lowercase();

    while i < text.len() {
        if lower[i..].starts_with("<at:") {
            if let Some(gt_rel) = text[i..].find('>') {
                let inner = text[i + 4..i + gt_rel].trim();
                let qq = inner.trim_start_matches('@').trim();
                if !qq.is_empty() && qq.chars().all(|c| c.is_ascii_digit()) && is_filtered(qq) {
                    i += gt_rel + 1;
                    while i < text.len() {
                        let c = text[i..].chars().next().unwrap();
                        if c == ' ' || c == '\t' {
                            i += c.len_utf8();
                        } else {
                            break;
                        }
                    }
                    continue;
                }
            }
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

/// 对出站 `OneBotSegment` 列表执行乒乓链斩断：
/// - 若某 `At { qq }` 命中受控头衔，直接剥除该段；
/// - 若当前回合来自受控头衔放行（`from_filtered_title == true`），剥除 `Reply` 段与任何指向受控头衔的 `At` 段，
///   彻底杜绝与对方 AI 形成「引用 ↔ 被引用必回」死循环。
pub fn sanitize_outbound_segments_for_filtered_title<F>(
    segments: Vec<OneBotSegment>,
    from_filtered_title: bool,
    is_filtered: F,
) -> Vec<OneBotSegment>
where
    F: Fn(&str) -> bool,
{
    let mut out = Vec::with_capacity(segments.len());
    for seg in segments {
        match seg {
            OneBotSegment::At { ref qq } if is_filtered(qq.trim()) => continue,
            OneBotSegment::Reply { .. } if from_filtered_title => continue,
            OneBotSegment::Text { text } => {
                let cleaned = strip_filtered_title_at_tags(&text, &is_filtered);
                if !cleaned.is_empty() {
                    out.push(OneBotSegment::Text { text: cleaned });
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// 将文本中的 `<at:QQ>` / `<at:群名片>` / `@群名片` 展开为真 `OneBotSegment::At`，
/// 同时跳过受控头衔成员（不将受控头衔成员展开为真 `@`）。
pub fn expand_group_mentions<F>(
    text: &str,
    members: &[GroupMemberInfo],
    is_filtered: F,
) -> Vec<OneBotSegment>
where
    F: Fn(&str) -> bool,
{
    let mut by_name: HashMap<String, HashSet<String>> = HashMap::new();
    for m in members {
        let uid = m.user_id.to_string();
        if is_filtered(&uid) {
            continue; // 受控头衔成员绝不进入名字→QQ 展开表
        }
        for raw in [&m.card, &m.nickname] {
            let n = raw.trim();
            if !n.is_empty() {
                by_name
                    .entry(n.to_string())
                    .or_default()
                    .insert(uid.clone());
            }
        }
    }

    let resolve = |who: &str| -> Option<String> {
        let w = who.trim().trim_start_matches('@').trim();
        if (5..=12).contains(&w.len()) && w.chars().all(|c| c.is_ascii_digit()) {
            if is_filtered(w) {
                return None;
            }
            return Some(w.to_string());
        }
        let set = by_name.get(w)?;
        if set.len() == 1 {
            set.iter().next().cloned()
        } else {
            None
        }
    };

    let clean_text = strip_filtered_title_at_tags(text, &is_filtered);
    let mut segs: Vec<OneBotSegment> = Vec::new();
    let mut buf = String::new();
    let mut i = 0;

    let flush_buf = |buf: &mut String, segs: &mut Vec<OneBotSegment>| {
        if !buf.is_empty() {
            segs.push(OneBotSegment::text(std::mem::take(buf)));
        }
    };

    while i < clean_text.len() {
        if clean_text[i..].to_ascii_lowercase().starts_with("<at:") {
            if let Some(gt_rel) = clean_text[i..].find('>') {
                let inner = &clean_text[i + 4..i + gt_rel];
                if let Some(qq) = resolve(inner) {
                    flush_buf(&mut buf, &mut segs);
                    segs.push(OneBotSegment::at(qq));
                } else {
                    buf.push('@');
                    buf.push_str(inner.trim().trim_start_matches('@'));
                }
                i += gt_rel + 1;
                continue;
            }
        }
        let ch = clean_text[i..].chars().next().unwrap();
        if ch == '@' || ch == '＠' {
            let rest = &clean_text[i + ch.len_utf8()..];
            let head: String = rest
                .chars()
                .take_while(|&c| !c.is_whitespace() && c != '@' && c != '＠')
                .take(20)
                .collect();
            let head_chars: Vec<char> = head.chars().collect();
            let mut matched: Option<(String, usize)> = None;
            for len in (1..=head_chars.len()).rev() {
                let cand: String = head_chars[..len].iter().collect();
                if let Some(qq) = resolve(&cand) {
                    matched = Some((qq, cand.len()));
                    break;
                }
            }
            if let Some((qq, byte_len)) = matched {
                flush_buf(&mut buf, &mut segs);
                segs.push(OneBotSegment::at(qq));
                i += ch.len_utf8() + byte_len;
                if i < clean_text.len() {
                    let next_c = clean_text[i..].chars().next().unwrap();
                    if !next_c.is_whitespace() {
                        buf.push(' ');
                    }
                }
                continue;
            }
        }
        buf.push(ch);
        i += ch.len_utf8();
    }
    flush_buf(&mut buf, &mut segs);
    segs
}

/// ── 上游 `v1.3.2+` 主动发言出站治理 (`outbound-policy.js`) ──

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutboundTier {
    Pass,
    Gate,
    Broker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutboundCause {
    Reply,
    Delegation,
    Background,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutboundAction {
    Allow,
    Deny,
    Defer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeliveryOutcome {
    Sent,
    Queued,
    Uncertain,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboundVerdict {
    pub action: OutboundAction,
    pub reason: String,
    pub managed: bool,
    pub reserve_id: Option<String>,
}

/// 轻量主动发言出站治理器（落实 `Pass`/`Gate`/`Broker`、`delegation` 豁免、`uncertain` 不退款）。
#[derive(Debug, Default)]
pub struct OutboundPolicyGovernor {
    pub tier: Option<OutboundTier>,
    pub owner_qq: String,
    pub policy_ready: bool,
    pub max_daily_budget: u32,
    pub used_budget: u32,
    reservations: HashMap<String, bool>,
    settled: HashSet<String>,
    seq: u64,
}

impl OutboundPolicyGovernor {
    pub fn new(tier: OutboundTier, owner_qq: impl Into<String>, max_daily_budget: u32) -> Self {
        Self {
            tier: Some(tier),
            owner_qq: owner_qq.into().trim().to_string(),
            policy_ready: true,
            max_daily_budget,
            used_budget: 0,
            reservations: HashMap::new(),
            settled: HashSet::new(),
            seq: 0,
        }
    }

    pub fn admit(&mut self, to: &str, cause: OutboundCause, allow_defer: bool) -> OutboundVerdict {
        if cause == OutboundCause::Delegation {
            return OutboundVerdict {
                action: OutboundAction::Allow,
                reason: "delegation".into(),
                managed: false,
                reserve_id: None,
            };
        }

        let governed =
            !self.owner_qq.is_empty() && to.trim() == format!("private:{}", self.owner_qq);
        if !governed {
            return OutboundVerdict {
                action: OutboundAction::Allow,
                reason: "out-of-scope".into(),
                managed: false,
                reserve_id: None,
            };
        }

        let tier = self.tier.unwrap_or(OutboundTier::Pass);
        if tier == OutboundTier::Pass {
            return OutboundVerdict {
                action: OutboundAction::Allow,
                reason: "tier-pass".into(),
                managed: false,
                reserve_id: None,
            };
        }

        if !self.policy_ready {
            return OutboundVerdict {
                action: OutboundAction::Deny,
                reason: "policy-error".into(),
                managed: true,
                reserve_id: None,
            };
        }

        if self.used_budget >= self.max_daily_budget {
            return OutboundVerdict {
                action: OutboundAction::Deny,
                reason: "budget".into(),
                managed: true,
                reserve_id: None,
            };
        }

        self.used_budget += 1;
        self.seq += 1;
        let rid = format!("rsv_{}", self.seq);
        self.reservations.insert(rid.clone(), true);

        let action = if tier == OutboundTier::Broker && allow_defer {
            OutboundAction::Defer
        } else {
            OutboundAction::Allow
        };

        OutboundVerdict {
            action,
            reason: if action == OutboundAction::Defer {
                "tier-broker".into()
            } else {
                "allowed".into()
            },
            managed: true,
            reserve_id: Some(rid),
        }
    }

    /// 结算预占：`Uncertain` 绝对不退回预算，防止重复打扰。
    pub fn commit(&mut self, reserve_id: &str, outcome: DeliveryOutcome) -> bool {
        if self.settled.contains(reserve_id) {
            return false;
        }
        if self.reservations.remove(reserve_id).is_none() {
            return false;
        }
        if outcome == DeliveryOutcome::Failed {
            self.used_budget = self.used_budget.saturating_sub(1);
        }
        // Sent / Queued / Uncertain 均不退款
        self.settled.insert(reserve_id.to_string());
        true
    }

    /// 显式释放未发出的预占并退款（已 settle 成 Uncertain 的无法再退款）。
    pub fn release(&mut self, reserve_id: &str) -> bool {
        if self.settled.contains(reserve_id) {
            return false;
        }
        if self.reservations.remove(reserve_id).is_none() {
            return false;
        }
        self.used_budget = self.used_budget.saturating_sub(1);
        self.settled.insert(reserve_id.to_string());
        true
    }
}
