//! 守卫：导出给 UniFFI 的方法、顶层函数、回调接口，参数名不能撞上 UniFFI 生成代码自己要用的名字。
//!
//! FFI 17 的 `echoOpen(ptr, context)` 就撞过：UniFFI 生成的底层声明里，对象句柄参数也叫 `ptr`，
//! 同一个签名里出现两个 `ptr`，Kotlin 的 JNA 声明报 REDECLARATION，C 头文件重复定义参数。
//! 主机上的 `cargo test` 测不出来，只有生成绑定再编译才会暴露，所以在这里扫源码拦住。
//! 记录（Record）的字段叫 `ptr` 没关系，那是数据类的属性，不进底层函数签名。

use std::fs;
use std::path::Path;

/// UniFFI 0.33 生成的底层函数签名里自己用的参数名：
/// - 对象方法的句柄 `ptr`、每个函数最后的 `uniffi_out_err`；
/// - 回调接口方法的 `uniffi_handle`、`uniffi_out_return`、`uniffi_future_callback`、`uniffi_callback_data`。
const RESERVED: &[&str] = &["ptr", "uniffi_out_err", "uniffi_handle", "uniffi_out_return", "uniffi_future_callback", "uniffi_callback_data"];

/// ArkTS（TS 严格模式）不能当参数名的保留字。鸿蒙的绑定生成器不转义参数名，原样生成到 `soul-ffi-napi.ets`：
/// FFI 21 的 `set_emotion_public_scene(public)` 就撞过（「The keyword 'public' is reserved」）。
/// 单个词的参数名转成驼峰后不变，所以直接比 Rust 里的名字。
const TS_STRICT_RESERVED: &[&str] = &["public", "private", "protected", "static", "package", "interface", "implements", "let", "yield", "arguments", "eval"];

/// 去掉一行里的字符串字面量、字符字面量 `'{'` / `'}'` 和行尾注释，免得里面的花括号干扰深度计数。
fn code_only(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    let mut in_str = false;
    while let Some(c) = chars.next() {
        if in_str {
            match c {
                '\\' => {
                    chars.next();
                }
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => {
                in_str = true;
                out.push_str("\"\"");
            }
            '/' if chars.peek() == Some(&'/') => break,
            '\'' => {
                // 只处理 '{' '}' 这类单字符字面量；生命周期 'a 原样保留
                let rest: String = chars.clone().take(2).collect();
                if rest.len() == 2 && rest.ends_with('\'') {
                    chars.next();
                    chars.next();
                    out.push_str("' '");
                } else {
                    out.push(c);
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// 签名里括号中的参数名（跳过 self）。
fn param_names(sig: &str) -> Vec<String> {
    let Some(start) = sig.find('(') else { return vec![] };
    let mut depth = 0i32;
    let mut cur = String::new();
    let mut params = Vec::new();
    for c in sig[start + 1..].chars() {
        match c {
            '(' | '<' | '[' => {
                depth += 1;
                cur.push(c);
            }
            ')' if depth == 0 => {
                params.push(cur.clone());
                break;
            }
            ')' | '>' | ']' => {
                depth -= 1;
                cur.push(c);
            }
            ',' if depth == 0 => {
                params.push(std::mem::take(&mut cur));
            }
            _ => cur.push(c),
        }
    }
    params
        .iter()
        .filter_map(|p| {
            let p = p.trim();
            let (name, _) = p.split_once(':')?;
            let name = name.trim().trim_start_matches("mut ").trim();
            (!name.is_empty() && !name.ends_with("self")).then(|| name.to_string())
        })
        .collect()
}

fn is_fn_start(t: &str) -> bool {
    ["pub fn ", "pub async fn ", "fn ", "async fn ", "pub(crate) fn "].iter().any(|p| t.starts_with(p))
}

#[test]
fn exported_fn_params_avoid_uniffi_reserved_names() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files: Vec<_> = fs::read_dir(&src).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "rs")).collect();
    files.sort();
    let mut checked = 0usize;
    let mut bad = Vec::new();
    for path in files {
        let text = fs::read_to_string(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let mut depth = 0i32;
        let mut pending_export = false;
        let mut block: Option<i32> = None; // 导出的 impl / trait 块开始处的深度
        let mut sig: Option<(usize, String)> = None;
        for (i, raw) in text.lines().enumerate() {
            let code = code_only(raw);
            let t = code.trim();
            if t.starts_with("#[uniffi::export") {
                pending_export = true;
            } else if pending_export && !t.is_empty() && !t.starts_with("#[") {
                if t.starts_with("impl ") || t.starts_with("pub trait ") || t.starts_with("trait ") {
                    block = Some(depth);
                } else if is_fn_start(t) {
                    sig = Some((i + 1, String::new())); // 顶层导出函数
                }
                pending_export = false;
            }
            if sig.is_none() && block.is_some_and(|b| depth == b + 1) && is_fn_start(t) {
                sig = Some((i + 1, String::new()));
            }
            if let Some((at, s)) = sig.as_mut() {
                s.push_str(&code);
                s.push(' ');
                if code.contains('{') || t.ends_with(';') {
                    checked += 1;
                    for p in param_names(s) {
                        if RESERVED.contains(&p.as_str()) {
                            bad.push(format!("{name}:{at} 参数 `{p}`：{}", s.split_whitespace().collect::<Vec<_>>().join(" ")));
                        }
                        if TS_STRICT_RESERVED.contains(&p.as_str()) {
                            bad.push(format!("{name}:{at} 参数 `{p}` 是 ArkTS 保留字（鸿蒙绑定编不过）：{}", s.split_whitespace().collect::<Vec<_>>().join(" ")));
                        }
                    }
                    sig = None;
                }
            }
            depth += code.matches('{').count() as i32 - code.matches('}').count() as i32;
            if block.is_some_and(|b| depth <= b) {
                block = None;
            }
        }
    }
    // 防止解析出错时什么都没扫到却算通过：SoulEngine 一个就有一百多个导出方法
    assert!(checked >= 120, "只扫到 {checked} 个导出函数，解析可能出错了");
    assert!(bad.is_empty(), "这些导出函数的参数名撞上了 UniFFI 生成代码自己用的名字或目标语言的保留字，生成绑定后会编译失败：\n{}", bad.join("\n"));
}

/// 守卫自己的自测：撞名能被认出来，记录字段和普通参数不误报。
#[test]
fn reserved_name_check_self_test() {
    assert_eq!(param_names("pub fn echo_open(&self, ptr: String, context: u32) -> Result<X, E> {"), ["ptr", "context"]);
    assert_eq!(param_names("fn on_text(&self, turn_id: String, chunk: TextChunk) -> Result<(), E>;"), ["turn_id", "chunk"]);
    assert_eq!(param_names("pub fn f(&self, m: HashMap<String, Vec<u8>>, mut n: u32) {"), ["m", "n"]);
    assert_eq!(code_only(r#"let s = "{ptr}"; // {"#), r#"let s = ""; "#);
    assert_eq!(code_only("if c == '{' { x('}') }"), "if c == ' ' { x(' ') }");
}
