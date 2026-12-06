//! 源码检查（DESIGN.md §7.2 判据「工具不许编造」：不许硬编码零件名列表）。
//!
//! 洞八的病根是手写了一份零件名单，名单上的东西根本不存在。手机端的对策是：组件的实现名只从真函数取
//! （`type_name_of_val`），槽位名只从登记表的常量取。这里检查非测试代码有没有绕开这两条：
//! - 字符串字面量里不许出现 `soul_core::`、`soul_ffi::`、`soul_llm::`：那是手写的实现名；
//! - 每一处 `Component::new(` 的第一个参数必须是 `slot::` 常量，第二个必须是 `name(&…)` 或 `type_name_of_val(&…)`。
//!
//! 「非测试代码」按本仓库的约定认：跳过 `tests.rs`，每个文件只看第一行 `#[cfg(test)]` 之前的部分。

use std::fs;
use std::path::{Path, PathBuf};

struct Lexed {
    /// (行号, 字面量内容)
    strings: Vec<(usize, String)>,
    /// 去掉注释、字符串内容换成 `_` 之后的代码，行号不变。
    masked: String,
}

fn lex(src: &str) -> Lexed {
    let c: Vec<char> = src.chars().collect();
    let mut strings = Vec::new();
    let mut masked = String::with_capacity(src.len());
    let mut line = 1;
    let mut i = 0;
    let ident = |ch: char| ch.is_alphanumeric() || ch == '_';
    while i < c.len() {
        let ch = c[i];
        // 行注释
        if ch == '/' && c.get(i + 1) == Some(&'/') {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
            continue;
        }
        // 块注释（可嵌套）
        if ch == '/' && c.get(i + 1) == Some(&'*') {
            let mut depth = 0;
            while i < c.len() {
                if c[i] == '/' && c.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if c[i] == '*' && c.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    if c[i] == '\n' {
                        line += 1;
                        masked.push('\n');
                    }
                    i += 1;
                }
            }
            continue;
        }
        // 原始字符串 r"…"、r#"…"#、br#"…"#
        let prev_is_ident = i > 0 && ident(c[i - 1]);
        let raw_start = if ch == 'r' && !prev_is_ident {
            Some(i + 1)
        } else if ch == 'b' && c.get(i + 1) == Some(&'r') && !prev_is_ident {
            Some(i + 2)
        } else {
            None
        };
        if let Some(mut j) = raw_start {
            let mut hashes = 0;
            while c.get(j) == Some(&'#') {
                hashes += 1;
                j += 1;
            }
            if c.get(j) == Some(&'"') {
                let start_line = line;
                let mut k = j + 1;
                let mut body = String::new();
                loop {
                    if k >= c.len() {
                        break;
                    }
                    if c[k] == '"' && (0..hashes).all(|h| c.get(k + 1 + h) == Some(&'#')) {
                        break;
                    }
                    if c[k] == '\n' {
                        line += 1;
                    }
                    body.push(c[k]);
                    k += 1;
                }
                strings.push((start_line, body.clone()));
                masked.push_str("\"_\"");
                masked.extend(body.chars().filter(|&x| x == '\n'));
                i = k + 1 + hashes;
                continue;
            }
        }
        // 普通字符串（含 b"…"）
        if ch == '"' {
            let start_line = line;
            let mut k = i + 1;
            let mut body = String::new();
            while k < c.len() && c[k] != '"' {
                if c[k] == '\\' {
                    body.push(c[k]);
                    k += 1;
                }
                if k < c.len() {
                    if c[k] == '\n' {
                        line += 1;
                    }
                    body.push(c[k]);
                }
                k += 1;
            }
            strings.push((start_line, body.clone()));
            masked.push_str("\"_\"");
            masked.extend(body.chars().filter(|&x| x == '\n'));
            i = k + 1;
            continue;
        }
        // 字符字面量与生命周期
        if ch == '\'' {
            if c.get(i + 1) == Some(&'\\') {
                let mut k = i + 2;
                while k < c.len() && c[k] != '\'' {
                    k += 1;
                }
                masked.push_str("'_'");
                i = k + 1;
                continue;
            }
            if c.get(i + 2) == Some(&'\'') {
                masked.push_str("'_'");
                i += 3;
                continue;
            }
        }
        if ch == '\n' {
            line += 1;
        }
        masked.push(ch);
        i += 1;
    }
    Lexed { strings, masked }
}

/// 非测试部分：第一行 `#[cfg(test)]` 之前。
fn non_test_part(src: &str) -> &str {
    let mut offset = 0;
    for l in src.split_inclusive('\n') {
        if l.trim() == "#[cfg(test)]" {
            return &src[..offset];
        }
        offset += l.len();
    }
    src
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") && p.file_name().is_some_and(|n| n != "tests.rs") {
            out.push(p);
        }
    }
}

/// 从 `(` 之后切出前两个顶层参数。
fn first_two_args(s: &str) -> (String, String) {
    let mut depth = 0;
    let mut args = vec![String::new()];
    for ch in s.chars() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => break,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                if args.len() == 2 {
                    break;
                }
                args.push(String::new());
                continue;
            }
            _ => {}
        }
        if let Some(last) = args.last_mut() {
            last.push(ch);
        }
    }
    args.resize(2, String::new());
    (args[0].trim().to_string(), args[1].trim().to_string())
}

fn scan() -> Vec<String> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let mut files = Vec::new();
    for c in ["soul-core", "soul-ffi", "soul-llm"] {
        rust_files(&crates.join(c).join("src"), &mut files);
    }
    assert!(files.len() > 10, "源码目录没找到：{}", crates.display());
    let mut problems = Vec::new();
    for f in files {
        let src = fs::read_to_string(&f).unwrap();
        let lexed = lex(non_test_part(&src));
        let name = f.strip_prefix(&crates).unwrap().display().to_string();
        for (line, s) in &lexed.strings {
            if ["soul_core::", "soul_ffi::", "soul_llm::"].iter().any(|p| s.contains(p)) {
                problems.push(format!("{name}:{line} 手写了实现名 {s:?}"));
            }
        }
        for (idx, _) in lexed.masked.match_indices("Component::new(") {
            let line = lexed.masked[..idx].matches('\n').count() + 1;
            let (slot, implementation) = first_two_args(&lexed.masked[idx + "Component::new(".len()..]);
            if !slot.starts_with("slot::") {
                problems.push(format!("{name}:{line} 槽位名没有用 slot:: 常量：{slot}"));
            }
            let from_fn = ["name(&", "type_name_of_val(&", "std::any::type_name_of_val(&"].iter().any(|p| implementation.starts_with(p));
            if !from_fn {
                problems.push(format!("{name}:{line} 实现名不是从真函数取的：{implementation}"));
            }
        }
    }
    problems
}

#[test]
fn component_names_are_never_hand_written() {
    let problems = scan();
    assert!(problems.is_empty(), "发现手写的零件名：\n{}", problems.join("\n"));
}

/// 检查器本身也要先被验证（判据 ②）：拿一段故意写错的代码，必须被抓出来。
#[test]
fn checker_catches_known_bad_code() {
    let bad = r##"
        let a = Component::new("ledger", "soul_core::ledger::Ledger::open", "1");
        let b = Component::new(slot::LEDGER, name(&crate::ledger::Ledger::open), "1"); // 正确
        let c = '"'; let d = "含 // 不是注释"; /* "soul_ffi::x" 在注释里不算 */
        let e = r#"soul_llm::raw"#;
    "##;
    let lexed = lex(bad);
    let hand: Vec<_> = lexed.strings.iter().filter(|(_, s)| s.contains("soul_")).map(|(_, s)| s.as_str()).collect();
    assert_eq!(hand, ["soul_core::ledger::Ledger::open", "soul_llm::raw"]);
    let calls: Vec<_> = lexed
        .masked
        .match_indices("Component::new(")
        .map(|(i, _)| first_two_args(&lexed.masked[i + "Component::new(".len()..]))
        .collect();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].0, "\"_\"", "字面量槽位名要被认出来");
    assert_eq!(calls[1], ("slot::LEDGER".to_string(), "name(&crate::ledger::Ledger::open)".to_string()));
    assert_eq!(non_test_part("a\n#[cfg(test)]\nb"), "a\n");
}
