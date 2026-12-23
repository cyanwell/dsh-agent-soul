//! `workspace/markdown.rs` —— 杂志级流式 Markdown 渲染引擎。
//!
//! 升级特性：
//! - **GFM 斑马纹表格**：表头真 Bold + `surface_2` 底纹 + 左/中/右对齐 + 行斑马纹 + 水平滚动防挤压；
//! - **轻量多语言词法高亮**：Rust / JS / TS / Python / JSON / TOML / SQL / Shell / HTML / CSS（关键字、字符串、注释、数字、类型/宏）+ 左侧行号列 + 水平滚动 + 一键复制；
//! - **真粗体 / 斜体 / 删除线 / 行内代码 / 可点击 `[文本](url)` 链接**（粗体直走 `font_family_bold()`，拒绝 fake bold）；
//! - **连续 `>` 引用块自动合并**：合并为一个优雅左侧主题色竖条玻璃块，而非碎裂逐行；
//! - **深度思考折叠区**：配备 `paint_chevron_rotated` 矢量箭头 0°->90° 平滑旋转展开；
//! - **消息悬停操作栏**：支持一键复制正文 / 引用到输入框 / 语音朗读（零常驻视觉噪音）。

use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle};
use crate::theme::{
    active_palette, active_theme, bold_family_for, font_family_bold, palette, type_scale, ThemeId,
};
use crate::ui_kit::{
    bold_text, mono_meta, paint_chevron_rotated, paint_icon, paint_themed_control_surface,
    semantic_badge, serif_heading, ControlRole, IconKind,
};
use egui::text::LayoutJob;
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Frame, Id,
    Layout, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, TextFormat, Ui,
};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

const MARKDOWN_AST_CACHE_MAX_ENTRIES: usize = 128;
const MARKDOWN_AST_CACHE_MAX_BYTES: usize = 16 * 1024 * 1024;

struct MarkdownAstEntry {
    hash: u64,
    source: Arc<str>,
    blocks: Arc<[MarkdownBlock]>,
    bytes: usize,
}

#[derive(Default)]
struct MarkdownAstCache {
    entries: VecDeque<MarkdownAstEntry>,
    bytes: usize,
    hits: u64,
    misses: u64,
}

thread_local! {
    static MARKDOWN_AST_CACHE: RefCell<MarkdownAstCache> = RefCell::new(MarkdownAstCache::default());
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownBlock {
    Heading {
        level: u8,
        text: String,
    },
    CodeBlock {
        lang: String,
        code: String,
    },
    Table {
        headers: Vec<String>,
        aligns: Vec<TableAlign>,
        rows: Vec<Vec<String>>,
    },
    Blockquote {
        lines: Vec<String>,
    },
    ListItem {
        ordered: bool,
        marker: String,
        text: String,
    },
    Rule,
    Paragraph {
        text: String,
    },
}

/// 词法高亮 Token 类别（跨四界主题按语义色板动态映射）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxKind {
    Plain,
    Keyword,
    StringLit,
    Comment,
    Number,
    TypeOrMacro,
    Key,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxSpan {
    pub kind: SyntaxKind,
    pub text: String,
}

/// 解析整段 Markdown 文本为块级 AST（支持 GFM 表格、多行围栏代码块、连续引用块合并、标题、列表、分隔线与段落）。
pub fn parse_markdown_blocks(input: &str) -> Vec<MarkdownBlock> {
    let lines: Vec<&str> = input.lines().collect();
    let mut blocks: Vec<MarkdownBlock> = Vec::new();
    let mut i = 0usize;

    while i < lines.len() {
        let raw = lines[i];
        let trimmed = raw.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // 1. 围栏代码块 ```lang ... ```
        if let Some(rest) = trimmed.strip_prefix("```") {
            let lang = rest.trim().to_string();
            let mut code_lines: Vec<&str> = Vec::new();
            i += 1;
            while i < lines.len() {
                if lines[i].trim().starts_with("```") {
                    i += 1;
                    break;
                }
                code_lines.push(lines[i]);
                i += 1;
            }
            blocks.push(MarkdownBlock::CodeBlock {
                lang,
                code: code_lines.join("\n"),
            });
            continue;
        }

        // 2. 分隔线 --- / *** / ___
        if is_horizontal_rule(trimmed) {
            blocks.push(MarkdownBlock::Rule);
            i += 1;
            continue;
        }

        // 3. 标题 #..######
        if let Some((level, text)) = parse_heading_line(trimmed) {
            blocks.push(MarkdownBlock::Heading {
                level,
                text: text.to_string(),
            });
            i += 1;
            continue;
        }

        // 4. GFM 表格（当前行含 `|` 且下一行是合法对齐分隔行 `|---|:---:|---:|`）
        if i + 1 < lines.len() && trimmed.contains('|') {
            if let Some(aligns) = parse_table_separator(lines[i + 1]) {
                let headers = split_table_row(trimmed);
                if !headers.is_empty() {
                    let col_count = headers.len().max(aligns.len());
                    let mut norm_aligns = aligns;
                    norm_aligns.resize(col_count, TableAlign::Left);
                    let mut norm_headers = headers;
                    norm_headers.resize(col_count, String::new());

                    let mut rows: Vec<Vec<String>> = Vec::new();
                    i += 2;
                    while i < lines.len() {
                        let rtrim = lines[i].trim();
                        if rtrim.is_empty() || !rtrim.contains('|') {
                            break;
                        }
                        if parse_table_separator(rtrim).is_some() {
                            i += 1;
                            continue;
                        }
                        let mut cells = split_table_row(rtrim);
                        cells.resize(col_count, String::new());
                        rows.push(cells);
                        i += 1;
                    }
                    blocks.push(MarkdownBlock::Table {
                        headers: norm_headers,
                        aligns: norm_aligns,
                        rows,
                    });
                    continue;
                }
            }
        }

        // 5. 连续 `>` 引用块自动合并
        if trimmed.starts_with('>') {
            let mut quote_lines: Vec<String> = Vec::new();
            while i < lines.len() {
                let qt = lines[i].trim();
                if let Some(body) = qt.strip_prefix('>') {
                    quote_lines.push(body.trim_start().to_string());
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(MarkdownBlock::Blockquote { lines: quote_lines });
            continue;
        }

        // 6. 无序 / 有序列表项
        if let Some((ordered, marker, body)) = parse_list_line(trimmed) {
            blocks.push(MarkdownBlock::ListItem {
                ordered,
                marker,
                text: body.to_string(),
            });
            i += 1;
            continue;
        }

        // 7. 普通段落（合并相邻非空普通行）
        let mut para: Vec<&str> = vec![raw];
        i += 1;
        while i < lines.len() {
            let nxt = lines[i];
            let nt = nxt.trim();
            if nt.is_empty()
                || nt.starts_with("```")
                || nt.starts_with('>')
                || is_horizontal_rule(nt)
                || parse_heading_line(nt).is_some()
                || parse_list_line(nt).is_some()
                || (i + 1 < lines.len()
                    && nt.contains('|')
                    && parse_table_separator(lines[i + 1]).is_some())
            {
                break;
            }
            para.push(nxt);
            i += 1;
        }
        blocks.push(MarkdownBlock::Paragraph {
            text: para.join("\n"),
        });
    }

    blocks
}

/// Bounded thread-local AST cache keyed by a content digest and verified source text.
pub fn parse_markdown_blocks_cached(input: &str) -> Arc<[MarkdownBlock]> {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    input.hash(&mut hasher);
    let hash = hasher.finish();
    MARKDOWN_AST_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(index) = cache
            .entries
            .iter()
            .position(|entry| entry.hash == hash && entry.source.len() == input.len() && entry.source.as_ref() == input)
        {
            let entry = cache.entries.remove(index).expect("AST cache entry index was checked");
            let blocks = Arc::clone(&entry.blocks);
            cache.entries.push_back(entry);
            cache.hits = cache.hits.saturating_add(1);
            return blocks;
        }

        cache.misses = cache.misses.saturating_add(1);
        let blocks: Arc<[MarkdownBlock]> = Arc::from(parse_markdown_blocks(input));
        let bytes = input
            .len()
            .saturating_mul(3)
            .saturating_add(std::mem::size_of_val(blocks.as_ref()));
        if bytes <= MARKDOWN_AST_CACHE_MAX_BYTES {
            while cache.entries.len() >= MARKDOWN_AST_CACHE_MAX_ENTRIES
                || cache.bytes.saturating_add(bytes) > MARKDOWN_AST_CACHE_MAX_BYTES
            {
                let Some(old) = cache.entries.pop_front() else {
                    break;
                };
                cache.bytes = cache.bytes.saturating_sub(old.bytes);
            }
            cache.bytes = cache.bytes.saturating_add(bytes);
            cache.entries.push_back(MarkdownAstEntry {
                hash,
                source: Arc::from(input),
                blocks: Arc::clone(&blocks),
                bytes,
            });
        }
        blocks
    })
}

#[cfg(test)]
fn markdown_ast_cache_stats() -> (u64, u64) {
    MARKDOWN_AST_CACHE.with(|cache| {
        let cache = cache.borrow();
        (cache.hits, cache.misses)
    })
}

#[cfg(test)]
fn clear_markdown_ast_cache() {
    MARKDOWN_AST_CACHE.with(|cache| *cache.borrow_mut() = MarkdownAstCache::default());
}

fn is_horizontal_rule(s: &str) -> bool {
    let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.len() < 3 {
        return false;
    }
    let first = clean.chars().next().unwrap_or(' ');
    matches!(first, '-' | '*' | '_') && clean.chars().all(|c| c == first)
}

fn parse_heading_line(s: &str) -> Option<(u8, &str)> {
    let hashes = s.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &s[hashes..];
        if rest.starts_with(' ') || rest.starts_with('\t') {
            return Some((hashes as u8, rest.trim()));
        }
    }
    None
}

fn parse_list_line(s: &str) -> Option<(bool, String, &str)> {
    if let Some(rest) = s
        .strip_prefix("- ")
        .or_else(|| s.strip_prefix("* "))
        .or_else(|| s.strip_prefix("+ "))
    {
        return Some((false, "-".to_string(), rest.trim()));
    }
    let digits_len = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits_len > 0 && digits_len <= 4 {
        let rest = &s[digits_len..];
        if let Some(body) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return Some((true, format!("{}.", &s[..digits_len]), body.trim()));
        }
    }
    None
}

fn split_table_row(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let stripped = trimmed
        .strip_prefix('|')
        .unwrap_or(trimmed)
        .strip_suffix('|')
        .unwrap_or(trimmed.strip_prefix('|').unwrap_or(trimmed));
    stripped
        .split('|')
        .map(|cell| cell.trim().to_string())
        .collect()
}

fn parse_table_separator(line: &str) -> Option<Vec<TableAlign>> {
    let trimmed = line.trim();
    if !trimmed.contains('|') && !trimmed.contains('-') {
        return None;
    }
    let cells = split_table_row(trimmed);
    if cells.is_empty() {
        return None;
    }
    let mut aligns = Vec::with_capacity(cells.len());
    for cell in cells {
        let c = cell.trim();
        if c.len() < 2 {
            return None;
        }
        let left_colon = c.starts_with(':');
        let right_colon = c.ends_with(':');
        let core = c.trim_start_matches(':').trim_end_matches(':');
        if core.len() < 2 || !core.chars().all(|ch| ch == '-') {
            return None;
        }
        aligns.push(match (left_colon, right_colon) {
            (true, true) => TableAlign::Center,
            (false, true) => TableAlign::Right,
            _ => TableAlign::Left,
        });
    }
    Some(aligns)
}

/// 对单行源码执行轻量多语言词法高亮切分。
pub fn highlight_code_line(lang: &str, line: &str) -> Vec<SyntaxSpan> {
    let l = lang.trim().to_ascii_lowercase();
    let hash_comment = matches!(
        l.as_str(),
        "py" | "python" | "sh" | "bash" | "zsh" | "ps1" | "powershell" | "toml" | "yaml" | "yml"
    );
    let sql_comment = matches!(l.as_str(), "sql" | "sqlite" | "postgres");
    let slash_comment = !hash_comment && !sql_comment;

    let keywords: &[&str] = match l.as_str() {
        "rs" | "rust" => &[
            "fn", "let", "mut", "pub", "struct", "enum", "impl", "trait", "for", "while", "loop",
            "if", "else", "match", "return", "use", "mod", "crate", "super", "self", "Self",
            "const", "static", "type", "where", "async", "await", "move", "ref", "in", "as",
            "true", "false", "unsafe", "dyn", "extern",
        ],
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "javascript" | "typescript" => &[
            "function",
            "const",
            "let",
            "var",
            "return",
            "if",
            "else",
            "for",
            "while",
            "switch",
            "case",
            "break",
            "continue",
            "class",
            "extends",
            "new",
            "import",
            "export",
            "from",
            "default",
            "async",
            "await",
            "try",
            "catch",
            "finally",
            "throw",
            "typeof",
            "interface",
            "type",
            "enum",
            "true",
            "false",
            "null",
            "undefined",
            "this",
        ],
        "py" | "python" => &[
            "def", "class", "return", "if", "elif", "else", "for", "while", "in", "not", "and",
            "or", "import", "from", "as", "with", "try", "except", "finally", "raise", "pass",
            "break", "continue", "lambda", "yield", "async", "await", "True", "False", "None",
        ],
        "sql" | "sqlite" | "postgres" => &[
            "SELECT", "FROM", "WHERE", "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE",
            "CREATE", "TABLE", "INDEX", "JOIN", "LEFT", "INNER", "ON", "GROUP", "BY", "ORDER",
            "LIMIT", "AS", "AND", "OR", "NOT", "NULL", "PRIMARY", "KEY", "select", "from", "where",
            "insert", "update", "delete", "create", "table", "join", "order", "group", "limit",
        ],
        "sh" | "bash" | "zsh" | "ps1" | "powershell" => &[
            "if", "then", "else", "elif", "fi", "for", "do", "done", "while", "case", "esac",
            "function", "export", "local", "return", "echo", "exit", "foreach", "param",
        ],
        "json" => &["true", "false", "null"],
        _ => &[
            "fn", "let", "const", "var", "function", "return", "if", "else", "for", "while",
            "class", "struct", "import", "export", "true", "false", "null",
        ],
    };

    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut spans: Vec<SyntaxSpan> = Vec::new();
    let mut plain_buf = String::new();

    let flush_plain = |buf: &mut String, out: &mut Vec<SyntaxSpan>| {
        if !buf.is_empty() {
            out.push(SyntaxSpan {
                kind: SyntaxKind::Plain,
                text: std::mem::take(buf),
            });
        }
    };

    while i < len {
        let rest = &line[i..];

        // 行注释检测
        if (slash_comment && rest.starts_with("//"))
            || (hash_comment && rest.starts_with('#'))
            || (sql_comment && rest.starts_with("--"))
        {
            flush_plain(&mut plain_buf, &mut spans);
            spans.push(SyntaxSpan {
                kind: SyntaxKind::Comment,
                text: rest.to_string(),
            });
            break;
        }

        // 字符串字面量 ("..." 或 '...')
        let b = bytes[i];
        if b == b'"' || b == b'\'' || b == b'`' {
            flush_plain(&mut plain_buf, &mut spans);
            let quote = b;
            let start = i;
            i += 1;
            let mut escaped = false;
            while i < len {
                let c = bytes[i];
                i += 1;
                if escaped {
                    escaped = false;
                } else if c == b'\\' {
                    escaped = true;
                } else if c == quote {
                    break;
                }
            }
            let lit = &line[start..i];
            // JSON 键高亮（后面紧跟 `:`）
            let is_json_key =
                l == "json" && quote == b'"' && line[i..].trim_start().starts_with(':');
            spans.push(SyntaxSpan {
                kind: if is_json_key {
                    SyntaxKind::Key
                } else {
                    SyntaxKind::StringLit
                },
                text: lit.to_string(),
            });
            continue;
        }

        // 数字字面量
        if b.is_ascii_digit()
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'_')
        {
            flush_plain(&mut plain_buf, &mut spans);
            let start = i;
            while i < len
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'_')
            {
                i += 1;
            }
            spans.push(SyntaxSpan {
                kind: SyntaxKind::Number,
                text: line[start..i].to_string(),
            });
            continue;
        }

        // 标识符 / 关键字 / 类型或宏
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &line[start..i];
            let next_is_bang = i < len && bytes[i] == b'!';
            let kind = if keywords.contains(&word) {
                Some(SyntaxKind::Keyword)
            } else if next_is_bang {
                i += 1;
                Some(SyntaxKind::TypeOrMacro)
            } else if word.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                && word.chars().any(|c| c.is_ascii_lowercase())
            {
                Some(SyntaxKind::TypeOrMacro)
            } else {
                None
            };
            if let Some(k) = kind {
                flush_plain(&mut plain_buf, &mut spans);
                spans.push(SyntaxSpan {
                    kind: k,
                    text: line[start..i].to_string(),
                });
            } else {
                plain_buf.push_str(word);
            }
            continue;
        }

        // 按 UTF-8 字符安全推进，绝不切坏中文字符边界
        if let Some(ch) = rest.chars().next() {
            plain_buf.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    flush_plain(&mut plain_buf, &mut spans);
    spans
}

fn syntax_color(kind: SyntaxKind) -> Color32 {
    let tp = active_palette();
    match kind {
        SyntaxKind::Plain => tp.text_primary,
        SyntaxKind::Keyword => tp.accent_primary,
        SyntaxKind::StringLit => tp.semantic_ok,
        SyntaxKind::Comment => tp.text_muted,
        SyntaxKind::Number => tp.semantic_warn,
        SyntaxKind::TypeOrMacro => tp.accent_highlight,
        SyntaxKind::Key => tp.accent_secondary,
    }
}

/// 构造包含 **真粗体**、`*斜体*`、`~~删除线~~`、`` `行内代码` `` 与 `[文本](url)` 的富文本 `LayoutJob`。
#[allow(dead_code)]
pub fn build_inline_layout_job(
    text: &str,
    size: f32,
    base_color: Color32,
) -> (LayoutJob, Vec<(String, String)>) {
    build_inline_layout_job_with_family(text, size, base_color, font_family_bold())
}

/// 绑定 `egui::Context` 安全解析真 Bold 字体族的富文本 `LayoutJob`（无头上下文安全回退零 panic）。
pub fn build_inline_layout_job_for_ctx(
    ctx: &egui::Context,
    text: &str,
    size: f32,
    base_color: Color32,
) -> (LayoutJob, Vec<(String, String)>) {
    build_inline_layout_job_with_family(text, size, base_color, bold_family_for(ctx))
}

fn build_inline_layout_job_with_family(
    text: &str,
    size: f32,
    base_color: Color32,
    bold_fam: FontFamily,
) -> (LayoutJob, Vec<(String, String)>) {
    let tp = active_palette();
    let mut job = LayoutJob::default();
    let mut links: Vec<(String, String)> = Vec::new();
    let regular = FontId::proportional(size);
    let bold_font = FontId::new(size, bold_fam);
    let mono_font = FontId::monospace((size - 0.8).max(type_scale::MICRO));
    let code_bg = palette::mix_color(tp.surface_2, tp.accent_secondary, 0.08, 220);

    let mut rest = text;
    let mut buf = String::new();
    let flush = |job: &mut LayoutJob, buf: &mut String, fmt: TextFormat| {
        if !buf.is_empty() {
            job.append(buf, 0.0, fmt);
            buf.clear();
        }
    };
    let normal_fmt = || TextFormat {
        font_id: regular.clone(),
        color: base_color,
        ..Default::default()
    };

    while !rest.is_empty() {
        // 1. 行内代码 `code`
        if let Some(after) = rest.strip_prefix('`') {
            if let Some(end) = after.find('`') {
                flush(&mut job, &mut buf, normal_fmt());
                let code = &after[..end];
                job.append(
                    &format!(" {code} "),
                    0.0,
                    TextFormat {
                        font_id: mono_font.clone(),
                        color: tp.accent_secondary,
                        background: code_bg,
                        ..Default::default()
                    },
                );
                rest = &after[end + 1..];
                continue;
            }
        }

        // 2. 真粗体 **bold**
        if let Some(after) = rest.strip_prefix("**") {
            if let Some(end) = after.find("**") {
                flush(&mut job, &mut buf, normal_fmt());
                job.append(
                    &after[..end],
                    0.0,
                    TextFormat {
                        font_id: bold_font.clone(),
                        color: tp.text_primary,
                        ..Default::default()
                    },
                );
                rest = &after[end + 2..];
                continue;
            }
        }

        // 3. 删除线 ~~strike~~
        if let Some(after) = rest.strip_prefix("~~") {
            if let Some(end) = after.find("~~") {
                flush(&mut job, &mut buf, normal_fmt());
                job.append(
                    &after[..end],
                    0.0,
                    TextFormat {
                        font_id: regular.clone(),
                        color: tp.text_muted,
                        strikethrough: Stroke::new(1.0_f32, tp.text_muted),
                        ..Default::default()
                    },
                );
                rest = &after[end + 2..];
                continue;
            }
        }

        // 4. 斜体 *italic*（非 ** 开头）
        if rest.starts_with('*') && !rest.starts_with("**") {
            let after = &rest[1..];
            if let Some(end) = after.find('*') {
                if end > 0 {
                    flush(&mut job, &mut buf, normal_fmt());
                    job.append(
                        &after[..end],
                        0.0,
                        TextFormat {
                            font_id: regular.clone(),
                            color: palette::mix_color(base_color, tp.accent_highlight, 0.25, 255),
                            italics: true,
                            ..Default::default()
                        },
                    );
                    rest = &after[end + 1..];
                    continue;
                }
            }
        }

        // 5. Markdown 链接 [label](url)
        if let Some(after_lb) = rest.strip_prefix('[') {
            if let Some(rb) = after_lb.find("](") {
                let label = &after_lb[..rb];
                let after_lp = &after_lb[rb + 2..];
                if let Some(rp) = after_lp.find(')') {
                    let url = &after_lp[..rp];
                    if !label.is_empty() && !url.is_empty() {
                        flush(&mut job, &mut buf, normal_fmt());
                        job.append(
                            label,
                            0.0,
                            TextFormat {
                                font_id: bold_font.clone(),
                                color: tp.accent_primary,
                                underline: Stroke::new(1.0_f32, tp.accent_primary),
                                ..Default::default()
                            },
                        );
                        links.push((label.to_string(), url.to_string()));
                        rest = &after_lp[rp + 1..];
                        continue;
                    }
                }
            }
        }

        if let Some(ch) = rest.chars().next() {
            buf.push(ch);
            rest = &rest[ch.len_utf8()..];
        } else {
            break;
        }
    }

    flush(&mut job, &mut buf, normal_fmt());
    (job, links)
}

/// 渲染单段富文本行，并在存在链接时呈现可点击外链微芯片。
pub fn render_inline_markdown(ui: &mut Ui, text: &str, size: f32, base_color: Color32) {
    let (mut job, links) = build_inline_layout_job_for_ctx(ui.ctx(), text, size, base_color);
    job.wrap.max_width = ui.available_width().max(120.0);
    ui.label(job);
    if !links.is_empty() {
        let tp = active_palette();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            for (label, url) in links {
                let resp = ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("链接: {label}"))
                                .size(type_scale::MICRO)
                                .color(tp.accent_primary),
                        )
                        .fill(palette::mix_color(
                            tp.surface_2,
                            tp.accent_primary,
                            0.08,
                            215,
                        ))
                        .stroke(Stroke::new(
                            1.0_f32,
                            palette::with_alpha(tp.accent_primary, 110),
                        ))
                        .corner_radius(CornerRadius::same(7)),
                    )
                    .on_hover_text(url.clone());
                if resp.clicked() {
                    if url.starts_with("http://") || url.starts_with("https://") {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                    } else {
                        ui.ctx().copy_text(url);
                    }
                }
            }
        });
    }
}

/// 渲染完整 Markdown 正文（含 GFM 表格、多语言词法高亮代码块、连续合并引用块、真粗体与列表）。
pub fn render_markdown_body(ui: &mut Ui, id_salt: &str, content: &str, elapsed: f32) {
    let tp = active_palette();
    let blocks = parse_markdown_blocks_cached(content);
    for (idx, block) in blocks.iter().enumerate() {
        match block {
            MarkdownBlock::Heading { level, text } => {
                let sz = match level {
                    1 => type_scale::TITLE,
                    2 => type_scale::SUBTITLE,
                    3 => type_scale::SUBTITLE,
                    _ => type_scale::BODY,
                };
                let cur_theme = active_theme();
                let is_editorial = matches!(
                    cur_theme,
                    ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
                );
                ui.add_space(if *level <= 2 { 7.0 } else { 4.0 });
                if is_editorial && *level <= 3 {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (dr, _) = ui.allocate_exact_size(vec2(12.0, sz), Sense::hover());
                        let c = dr.center();
                        let r_out = 5.2_f32;
                        let r_in = 2.0_f32;
                        let pts = vec![
                            pos2(c.x, c.y - r_out),
                            pos2(c.x + r_in, c.y - r_in),
                            pos2(c.x + r_out, c.y),
                            pos2(c.x + r_in, c.y + r_in),
                            pos2(c.x, c.y + r_out),
                            pos2(c.x - r_in, c.y + r_in),
                            pos2(c.x - r_out, c.y),
                            pos2(c.x - r_in, c.y - r_in),
                        ];
                        // 用 2 个正交拉长菱形组合出精准无凹陷四芒青瓷星菱标
                        ui.painter().add(Shape::convex_polygon(
                            vec![pts[0], pts[1], pts[4], pts[7]],
                            tp.accent_primary,
                            Stroke::NONE,
                        ));
                        ui.painter().add(Shape::convex_polygon(
                            vec![pts[2], pts[3], pts[6], pts[5]],
                            tp.accent_primary,
                            Stroke::NONE,
                        ));
                        if *level <= 2 {
                            ui.label(serif_heading(text, sz, tp.text_primary));
                        } else {
                            ui.label(bold_text(text, sz, tp.text_primary));
                        }
                    });
                } else {
                    ui.label(bold_text(text, sz, tp.text_primary));
                }
                if *level == 1 {
                    let y = ui.cursor().top() + 2.0;
                    ui.painter().line_segment(
                        [
                            pos2(ui.max_rect().left(), y),
                            pos2(ui.max_rect().right(), y),
                        ],
                        Stroke::new(
                            if is_editorial { 0.65_f32 } else { 1.0_f32 },
                            palette::with_alpha(tp.hairline, 155),
                        ),
                    );
                    ui.add_space(5.0);
                } else {
                    ui.add_space(3.0);
                }
            }

            MarkdownBlock::Paragraph { text } => {
                render_inline_markdown(ui, text, type_scale::BODY, tp.text_primary);
                ui.add_space(5.0);
            }

            MarkdownBlock::ListItem {
                ordered,
                marker,
                text,
            } => {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if *ordered {
                        ui.label(mono_meta(marker, type_scale::CAPTION, tp.accent_primary));
                    } else {
                        let (r, _) = ui.allocate_exact_size(vec2(10.0, 18.0), Sense::hover());
                        ui.painter().circle_filled(
                            pos2(r.center().x, r.center().y),
                            2.5,
                            tp.accent_primary,
                        );
                    }
                    ui.vertical(|ui| {
                        render_inline_markdown(ui, text, type_scale::BODY, tp.text_primary);
                    });
                });
                ui.add_space(2.0);
            }

            MarkdownBlock::Blockquote { lines } => {
                let quote_bg = palette::mix_color(
                    tp.surface_1,
                    tp.accent_secondary,
                    if tp.is_light { 0.04 } else { 0.07 },
                    if tp.is_light { 232 } else { 202 },
                );
                let q_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin {
                        left: 15,
                        right: 12,
                        top: 8,
                        bottom: 8,
                    })
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            for ql in lines {
                                render_inline_markdown(
                                    ui,
                                    ql,
                                    type_scale::BODY - 0.5,
                                    tp.text_secondary,
                                );
                            }
                        });
                    });
                let mut qst = SdfSurfaceStyle::from_theme(
                    &tp,
                    Some(if tp.is_light { 4.0 } else { 8.0 }),
                    Some(quote_bg),
                    Some(tp.accent_secondary),
                    Some(tp.accent_secondary),
                    false,
                    None,
                );
                qst.left_bar_width = 3.0;
                qst.shadow_blur = 0.0;
                qst.shadow_color = Color32::TRANSPARENT;
                qst.blur_layer = BlurSourceLayer::None;
                soul_gfx::paint_sdf_surface_into_slot(
                    ui.painter(),
                    q_slot,
                    inner.response.rect,
                    &qst,
                );
                ui.add_space(6.0);
            }

            MarkdownBlock::Rule => {
                ui.add_space(4.0);
                let (rr, _) = ui
                    .allocate_exact_size(vec2(ui.available_width().max(40.0), 6.0), Sense::hover());
                ui.painter().line_segment(
                    [
                        pos2(rr.left(), rr.center().y),
                        pos2(rr.right(), rr.center().y),
                    ],
                    Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 160)),
                );
                ui.add_space(4.0);
            }

            MarkdownBlock::CodeBlock { lang, code } => {
                render_highlighted_code_block(
                    ui,
                    &format!("{id_salt}_code_{idx}"),
                    lang,
                    code,
                    elapsed,
                );
                ui.add_space(6.0);
            }

            MarkdownBlock::Table {
                headers,
                aligns,
                rows,
            } => {
                render_gfm_table(ui, &format!("{id_salt}_tbl_{idx}"), headers, aligns, rows);
                ui.add_space(6.0);
            }
        }
    }
}

fn render_highlighted_code_block(ui: &mut Ui, id_salt: &str, lang: &str, code: &str, elapsed: f32) {
    let tp = active_palette();
    let cur_theme = active_theme();
    let is_editorial = matches!(
        cur_theme,
        ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
    );
    let code_bg = if tp.is_light {
        palette::mix_color(tp.surface_2, tp.bg_void, 0.28, 242)
    } else {
        palette::mix_color(tp.bg_deep, tp.surface_1, 0.30, 232)
    };
    let head_bg = palette::mix_color(
        code_bg,
        tp.accent_primary,
        if tp.is_light { 0.03 } else { 0.06 },
        if tp.is_light { 160 } else { 180 },
    );

    let code_slot = ui.painter().add(Shape::Noop);
    let code_inner = Frame::NONE.inner_margin(Margin::same(0)).show(ui, |ui| {
        // 代码块顶条：语言徽章 + 行数 + 主题化一键复制按钮
        let line_count = code.lines().count().max(1);
        let head_inner = Frame::NONE
            .fill(head_bg)
            .inner_margin(Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let lang_lbl = if lang.trim().is_empty() {
                        "text"
                    } else {
                        lang.trim()
                    };
                    semantic_badge(ui, &tp, lang_lbl, tp.accent_secondary);
                    ui.label(mono_meta(
                        format!("{line_count} 行"),
                        type_scale::MICRO,
                        tp.text_muted,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let copy_id = Id::new(id_salt).with("copied_at");
                        let copied_until: f32 =
                            ui.ctx().data(|d| d.get_temp(copy_id).unwrap_or(0.0));
                        let just_copied = copied_until > elapsed;
                        let btn_lbl = if just_copied {
                            "已复制"
                        } else {
                            "复制代码"
                        };
                        let btn_col = if just_copied {
                            tp.semantic_ok
                        } else {
                            tp.text_secondary
                        };
                        let font = FontId::proportional(type_scale::MICRO);
                        let g = ui
                            .painter()
                            .layout_no_wrap(btn_lbl.to_string(), font, btn_col);
                        let bw = (g.size().x + 14.0).max(52.0).ceil();
                        let (brect, resp) = ui.allocate_exact_size(vec2(bw, 22.0), Sense::click());
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if ui.is_rect_visible(brect) {
                            paint_themed_control_surface(
                                ui.painter(),
                                brect,
                                &tp,
                                ControlRole::Standard,
                                btn_col,
                                just_copied,
                                resp.hovered(),
                                None,
                            );
                            ui.painter().text(
                                brect.center(),
                                Align2::CENTER_CENTER,
                                btn_lbl,
                                FontId::proportional(type_scale::MICRO),
                                if resp.hovered() || just_copied {
                                    if just_copied {
                                        tp.semantic_ok
                                    } else {
                                        tp.text_primary
                                    }
                                } else {
                                    btn_col
                                },
                            );
                        }
                        if resp.clicked() {
                            ui.ctx().copy_text(code.to_string());
                            ui.ctx().data_mut(|d| d.insert_temp(copy_id, elapsed + 1.6));
                        }
                    });
                });
            });
        let hr = head_inner.response.rect;
        ui.painter().line_segment(
            [hr.left_bottom(), hr.right_bottom()],
            Stroke::new(
                if is_editorial { 0.65_f32 } else { 1.0_f32 },
                palette::with_alpha(tp.hairline, 165),
            ),
        );

        // 代码正文：左侧行号 + 词法高亮 + 水平滚动
        Frame::NONE
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ScrollArea::horizontal()
                    .id_salt(id_salt)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let mut job = LayoutJob::default();
                        job.wrap.max_width = f32::INFINITY;
                        let mono = FontId::new(type_scale::CAPTION + 0.5, FontFamily::Monospace);
                        let gutter_width = line_count.to_string().len().max(2);

                        for (ln, raw_line) in code.lines().enumerate() {
                            if ln > 0 {
                                job.append(
                                    "\n",
                                    0.0,
                                    TextFormat {
                                        font_id: mono.clone(),
                                        color: tp.text_muted,
                                        ..Default::default()
                                    },
                                );
                            }
                            let num_str = format!("{:>w$}  ", ln + 1, w = gutter_width);
                            job.append(
                                &num_str,
                                0.0,
                                TextFormat {
                                    font_id: mono.clone(),
                                    color: palette::with_alpha(tp.text_muted, 175),
                                    ..Default::default()
                                },
                            );
                            for span in highlight_code_line(lang, raw_line) {
                                job.append(
                                    &span.text,
                                    0.0,
                                    TextFormat {
                                        font_id: mono.clone(),
                                        color: syntax_color(span.kind),
                                        italics: span.kind == SyntaxKind::Comment,
                                        ..Default::default()
                                    },
                                );
                            }
                        }
                        ui.label(job);
                    });
            });
    });

    let mut code_st = SdfSurfaceStyle::from_theme(
        &tp,
        Some(if tp.use_chamfer {
            0.0
        } else if is_editorial {
            4.0
        } else {
            10.0
        }),
        Some(code_bg),
        Some(tp.accent_secondary),
        None,
        false,
        None,
    );
    code_st.shadow_blur = if is_editorial { 0.0 } else { 8.0 };
    if is_editorial {
        code_st.shadow_color = Color32::TRANSPARENT;
        code_st.border_width = 0.65;
    }
    if !is_editorial && tp.glass_refraction > 0.02 {
        code_st.blur_layer = BlurSourceLayer::L1StageBackdrop;
    }
    soul_gfx::paint_sdf_surface_into_slot(
        ui.painter(),
        code_slot,
        code_inner.response.rect,
        &code_st,
    );
}

fn render_gfm_table(
    ui: &mut Ui,
    id_salt: &str,
    headers: &[String],
    aligns: &[TableAlign],
    rows: &[Vec<String>],
) {
    let tp = active_palette();
    let cur_theme = active_theme();
    let is_editorial = matches!(
        cur_theme,
        ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
    );
    let header_bg = palette::mix_color(tp.surface_2, tp.accent_primary, 0.08, 240);
    let stripe_bg = palette::mix_color(tp.surface_1, tp.surface_2, 0.45, 210);

    let tbl_slot = ui.painter().add(Shape::Noop);
    let tbl_inner = Frame::NONE.inner_margin(Margin::same(6)).show(ui, |ui| {
        ScrollArea::horizontal()
            .id_salt(id_salt)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Grid::new(id_salt)
                    .num_columns(headers.len().max(1))
                    .spacing(vec2(14.0, 4.0))
                    .striped(false)
                    .show(ui, |ui| {
                        // 表头行
                        for (c_idx, h) in headers.iter().enumerate() {
                            let align = aligns.get(c_idx).copied().unwrap_or(TableAlign::Left);
                            Frame::NONE
                                .fill(header_bg)
                                .corner_radius(CornerRadius::same(
                                    if is_editorial || tp.use_chamfer { 2 } else { 5 },
                                ))
                                .inner_margin(Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    let layout = match align {
                                        TableAlign::Left => Layout::left_to_right(Align::Center),
                                        TableAlign::Center => Layout::centered_and_justified(
                                            egui::Direction::LeftToRight,
                                        ),
                                        TableAlign::Right => Layout::right_to_left(Align::Center),
                                    };
                                    ui.with_layout(layout, |ui| {
                                        ui.label(bold_text(
                                            h,
                                            type_scale::CAPTION,
                                            tp.text_primary,
                                        ));
                                    });
                                });
                        }
                        ui.end_row();

                        // 数据行（柔和斑马纹）
                        for (r_idx, row) in rows.iter().enumerate() {
                            let row_fill = if r_idx % 2 == 1 {
                                stripe_bg
                            } else {
                                Color32::TRANSPARENT
                            };
                            for (c_idx, cell) in row.iter().enumerate() {
                                let align = aligns.get(c_idx).copied().unwrap_or(TableAlign::Left);
                                Frame::NONE
                                    .fill(row_fill)
                                    .corner_radius(CornerRadius::same(
                                        if is_editorial || tp.use_chamfer { 2 } else { 4 },
                                    ))
                                    .inner_margin(Margin::symmetric(8, 4))
                                    .show(ui, |ui| {
                                        let layout = match align {
                                            TableAlign::Left => {
                                                Layout::left_to_right(Align::Center)
                                            }
                                            TableAlign::Center => Layout::centered_and_justified(
                                                egui::Direction::LeftToRight,
                                            ),
                                            TableAlign::Right => {
                                                Layout::right_to_left(Align::Center)
                                            }
                                        };
                                        ui.with_layout(layout, |ui| {
                                            let (job, _) = build_inline_layout_job(
                                                cell,
                                                type_scale::CAPTION,
                                                tp.text_secondary,
                                            );
                                            ui.label(job);
                                        });
                                    });
                            }
                            ui.end_row();
                        }
                    });
            });
    });
    let mut tbl_st = SdfSurfaceStyle::from_theme(
        &tp,
        Some(if tp.use_chamfer {
            0.0
        } else if is_editorial {
            4.0
        } else {
            9.0
        }),
        Some(tp.surface_1),
        None,
        None,
        false,
        None,
    );
    if is_editorial {
        tbl_st.border_width = 0.65;
        tbl_st.shadow_blur = 0.0;
        tbl_st.shadow_color = Color32::TRANSPARENT;
    }
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), tbl_slot, tbl_inner.response.rect, &tbl_st);
}

/// 渲染深度思考折叠区块（配备 `paint_chevron_rotated` 矢量箭头 0°->90° 平滑旋转）。
pub fn render_reasoning_collapsible(
    ui: &mut Ui,
    id_salt: &str,
    reasoning: &str,
    open: &mut bool,
    streaming: bool,
    elapsed: f32,
) {
    if reasoning.trim().is_empty() {
        return;
    }
    let tp = active_palette();
    let chars_n = reasoning.chars().count();
    let header_id = Id::new(id_salt).with("reasoning_open_t");
    let open_t = crate::ui_motion::animate_bool(ui.ctx(), header_id, *open, 0.16);

    let bg = palette::mix_color(
        tp.surface_1,
        tp.accent_primary,
        if tp.is_light { 0.04 } else { 0.07 },
        if tp.is_light { 232 } else { 208 },
    );
    let r_slot = ui.painter().add(Shape::Noop);
    let r_inner = Frame::NONE
        .inner_margin(Margin {
            left: 14,
            right: 10,
            top: 6,
            bottom: 6,
        })
        .show(ui, |ui| {
            let (hdr_rect, hdr_resp) =
                ui.allocate_exact_size(vec2(ui.available_width().max(120.0), 22.0), Sense::click());
            if hdr_resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if hdr_resp.clicked() {
                *open = !*open;
            }
            paint_chevron_rotated(
                ui.painter(),
                pos2(hdr_rect.left() + 8.0, hdr_rect.center().y),
                11.0,
                open_t,
                tp.accent_primary,
            );
            paint_icon(
                ui.painter(),
                pos2(hdr_rect.left() + 24.0, hdr_rect.center().y),
                12.5,
                IconKind::Sparkles,
                tp.accent_primary,
                elapsed,
            );
            let title = if streaming {
                format!("深度思考 / 推理中 ({chars_n} 字)")
            } else {
                format!("深度思考 / 推理过程 ({chars_n} 字)")
            };
            ui.painter().text(
                pos2(hdr_rect.left() + 36.0, hdr_rect.center().y),
                Align2::LEFT_CENTER,
                title,
                FontId::proportional(type_scale::CAPTION),
                tp.text_secondary,
            );

            if open_t > 0.04 {
                ui.add_space(5.0);
                let mut job = LayoutJob::default();
                job.wrap.max_width = ui.available_width().max(100.0);
                job.append(
                    reasoning.trim(),
                    0.0,
                    TextFormat {
                        font_id: FontId::proportional(type_scale::CAPTION),
                        color: tp.text_secondary,
                        ..Default::default()
                    },
                );
                ui.label(job);
            }
        });
    let mut rst = SdfSurfaceStyle::from_theme(
        &tp,
        Some(if tp.is_light { 4.0 } else { 9.0 }),
        Some(bg),
        Some(tp.accent_primary),
        Some(tp.accent_primary),
        *open,
        None,
    );
    rst.left_bar_width = 2.5;
    rst.shadow_blur = 0.0;
    rst.shadow_color = Color32::TRANSPARENT;
    rst.blur_layer = BlurSourceLayer::None;
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), r_slot, r_inner.response.rect, &rst);
}

/// 消息悬停操作栏动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageHoverAction {
    Copy,
    Quote,
    Speak,
    Remember,
}

/// 判断鼠标指针是否落在「消息气泡 + 间隙 + 底部操作条」的统一连续热区内（零断层防捉迷藏）。
#[inline]
pub fn is_message_hover_zone_hit(
    bubble_rect: Rect,
    bar_rect: Option<Rect>,
    pointer_pos: Option<Pos2>,
) -> bool {
    let Some(pos) = pointer_pos else {
        return false;
    };
    let unified = match bar_rect {
        Some(br) => bubble_rect.union(br),
        None => bubble_rect,
    };
    unified.expand(6.0).contains(pos)
}

/// 渲染消息轻量操作条（向后兼容默认左对齐入口，委托至 `render_message_hover_actions_aligned`）。
#[allow(dead_code)]
pub fn render_message_hover_actions(
    ui: &mut Ui,
    id_salt: &str,
    visible: bool,
    allow_speak: bool,
    elapsed: f32,
) -> Option<MessageHoverAction> {
    render_message_hover_actions_aligned(ui, id_salt, visible, allow_speak, false, elapsed).0
}

/// 渲染紧贴消息气泡下方的统一操作条（支持左对齐 AI 消息 / 右对齐用户消息）：
/// - 常态保持 0.38 低不透明度克制微显，悬停至气泡或操作条统一连续热区时平滑亮至 1.0，彻底消除“鼠标移过去按钮就消失”的捉迷藏体验；
/// - 始终预留固定 24px 高度，防止布局跳动与 `stick_to_bottom` 抽搐；
/// - 返回 `(点击动作, 操作条本帧矩形)`，便于外层构建连续热区。
pub fn render_message_hover_actions_aligned(
    ui: &mut Ui,
    id_salt: &str,
    visible: bool,
    allow_speak: bool,
    align_right: bool,
    elapsed: f32,
) -> (Option<MessageHoverAction>, Rect) {
    let bar_id = Id::new(id_salt).with("msg_hov_bar");
    let prev_bar_hovered = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(bar_id.with("hovered")).unwrap_or(false));
    let effective_visible = visible || prev_bar_hovered;
    let alpha_t = crate::ui_motion::animate_bool(ui.ctx(), bar_id, effective_visible, 0.12);
    let effective_opacity = (0.38 + 0.62 * alpha_t).clamp(0.38, 1.0);
    let layout = if align_right {
        Layout::right_to_left(Align::Center)
    } else {
        Layout::left_to_right(Align::Center)
    };
    let mut act = None;
    let bar_resp =
        ui.allocate_ui_with_layout(vec2(ui.available_width().max(120.0), 24.0), layout, |ui| {
            let tp = active_palette();
            ui.scope(|ui| {
                ui.multiply_opacity(effective_opacity);
                ui.spacing_mut().item_spacing.x = 5.0;
                let btn = |ui: &mut Ui, label: &str| {
                    let resp = ui.add(
                        egui::Button::new(RichText::new(label).size(type_scale::MICRO).color(
                            if effective_visible {
                                tp.text_primary
                            } else {
                                tp.text_secondary
                            },
                        ))
                        .fill(palette::with_alpha(
                            tp.surface_2,
                            if effective_visible { 232 } else { 196 },
                        ))
                        .stroke(Stroke::new(
                            1.0_f32,
                            palette::with_alpha(
                                if effective_visible {
                                    tp.accent_primary
                                } else {
                                    tp.hairline
                                },
                                if effective_visible { 140 } else { 150 },
                            ),
                        ))
                        .corner_radius(CornerRadius::same(6)),
                    );
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    resp
                };
                if align_right {
                    // right_to_left 布局下从左到右呈现为 [复制] [引用] [记住这条]
                    if btn(ui, "记住这条").clicked() {
                        act = Some(MessageHoverAction::Remember);
                    }
                    if allow_speak && btn(ui, "朗读").clicked() {
                        act = Some(MessageHoverAction::Speak);
                    }
                    if btn(ui, "引用").clicked() {
                        act = Some(MessageHoverAction::Quote);
                    }
                    if btn(ui, "复制").clicked() {
                        act = Some(MessageHoverAction::Copy);
                    }
                } else {
                    if btn(ui, "复制").clicked() {
                        act = Some(MessageHoverAction::Copy);
                    }
                    if btn(ui, "引用").clicked() {
                        act = Some(MessageHoverAction::Quote);
                    }
                    if allow_speak && btn(ui, "朗读").clicked() {
                        act = Some(MessageHoverAction::Speak);
                    }
                    if btn(ui, "记住这条").clicked() {
                        act = Some(MessageHoverAction::Remember);
                    }
                }
                let _ = elapsed;
            });
        });
    let bar_rect = bar_resp.response.rect;
    let now_bar_hovered =
        bar_resp.response.hovered() || ui.rect_contains_pointer(bar_rect.expand(4.0));
    ui.ctx()
        .data_mut(|d| d.insert_temp(bar_id.with("hovered"), now_bar_hovered));
    (act, bar_rect)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_ast_cache_hits_above_ninety_five_percent_for_stable_content() {
        clear_markdown_ast_cache();
        let markdown = "# Stable\n\nA paragraph with **formatting** and a list.\n\n- one\n- two";
        for _ in 0..200 {
            let blocks = parse_markdown_blocks_cached(markdown);
            assert!(!blocks.is_empty());
        }
        let (hits, misses) = markdown_ast_cache_stats();
        assert_eq!(misses, 1);
        assert!(hits as f32 / (hits + misses) as f32 > 0.95);
    }

    #[test]
    fn test_markdown_gfm_table_syntax_highlight_and_merged_blockquote() {
        let md = concat!(
            "# 标题一\n\n",
            "> 第一行引用\n",
            "> 第二行引用\n",
            "> 第三行引用\n\n",
            "| 模块 | 状态 | 耗时 |\n",
            "|:---|:---:|---:|\n",
            "| Kernel | **就绪** | `12ms` |\n",
            "| UI | 正常 | 8ms |\n\n",
            "```rust\n",
            "pub fn run(n: usize) -> bool {\n",
            "    // 检查阈值\n",
            "    let msg = \"ok\";\n",
            "    n > 42 && !msg.is_empty()\n",
            "}\n",
            "```\n"
        );

        let blocks = parse_markdown_blocks(md);
        assert!(
            matches!(&blocks[0], MarkdownBlock::Heading { level: 1, text } if text == "标题一")
        );

        // 连续 3 行引用必须合并为单个 Blockquote 块
        match &blocks[1] {
            MarkdownBlock::Blockquote { lines } => {
                assert_eq!(lines.len(), 3);
                assert_eq!(lines[0], "第一行引用");
                assert_eq!(lines[2], "第三行引用");
            }
            other => panic!("expected merged Blockquote, got {other:?}"),
        }

        // GFM 表格正确识别表头、对齐与数据行
        match &blocks[2] {
            MarkdownBlock::Table {
                headers,
                aligns,
                rows,
            } => {
                assert_eq!(headers, &["模块", "状态", "耗时"]);
                assert_eq!(
                    aligns,
                    &[TableAlign::Left, TableAlign::Center, TableAlign::Right]
                );
                assert_eq!(rows.len(), 2);
                assert_eq!(rows[0][0], "Kernel");
            }
            other => panic!("expected GFM Table, got {other:?}"),
        }

        // Rust 词法高亮覆盖关键字、注释、字符串与数字
        match &blocks[3] {
            MarkdownBlock::CodeBlock { lang, code } => {
                assert_eq!(lang, "rust");
                let l0 = highlight_code_line(lang, code.lines().next().unwrap());
                assert!(l0
                    .iter()
                    .any(|s| s.kind == SyntaxKind::Keyword && s.text == "pub"));
                assert!(l0
                    .iter()
                    .any(|s| s.kind == SyntaxKind::Keyword && s.text == "fn"));

                let l1 = highlight_code_line(lang, code.lines().nth(1).unwrap());
                assert!(l1.iter().any(|s| s.kind == SyntaxKind::Comment));

                let l2 = highlight_code_line(lang, code.lines().nth(2).unwrap());
                assert!(l2
                    .iter()
                    .any(|s| s.kind == SyntaxKind::StringLit && s.text == "\"ok\""));

                let l3 = highlight_code_line(lang, code.lines().nth(3).unwrap());
                assert!(l3
                    .iter()
                    .any(|s| s.kind == SyntaxKind::Number && s.text == "42"));
            }
            other => panic!("expected CodeBlock, got {other:?}"),
        }
    }

    #[test]
    fn message_hover_zone_is_continuous_across_bubble_gap_and_action_bar() {
        let bubble = Rect::from_min_max(pos2(360.0, 100.0), pos2(720.0, 148.0));
        let bar = Rect::from_min_max(pos2(580.0, 151.0), pos2(720.0, 175.0));

        // 1. 悬停在气泡上 -> 命中
        assert!(is_message_hover_zone_hit(
            bubble,
            Some(bar),
            Some(pos2(500.0, 120.0))
        ));
        // 2. 悬停在气泡与下方操作条的 3px 间隙上 -> 无断层命中
        assert!(is_message_hover_zone_hit(
            bubble,
            Some(bar),
            Some(pos2(660.0, 149.5))
        ));
        // 3. 悬停在操作条上 -> 命中
        assert!(is_message_hover_zone_hit(
            bubble,
            Some(bar),
            Some(pos2(640.0, 162.0))
        ));
        // 4. 远离气泡与操作条 -> 未命中
        assert!(!is_message_hover_zone_hit(
            bubble,
            Some(bar),
            Some(pos2(40.0, 120.0))
        ));
        assert!(!is_message_hover_zone_hit(bubble, Some(bar), None));
    }
}
