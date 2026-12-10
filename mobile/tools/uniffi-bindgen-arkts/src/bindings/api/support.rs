use heck::{ToLowerCamelCase, ToUpperCamelCase};
use uniffi_bindgen::interface::Type;

pub(crate) fn render_public_type(type_: &Type) -> String {
    match type_ {
        Type::UInt8
        | Type::Int8
        | Type::UInt16
        | Type::Int16
        | Type::UInt32
        | Type::Int32
        | Type::Float32
        | Type::Float64
        | Type::Duration => "number".to_string(),
        Type::UInt64 | Type::Int64 => "bigint".to_string(),
        Type::Boolean => "boolean".to_string(),
        Type::String => "string".to_string(),
        Type::Bytes => "Uint8Array".to_string(),
        Type::Timestamp => "Date".to_string(),
        Type::Object { name, .. }
        | Type::Record { name, .. }
        | Type::Enum { name, .. }
        | Type::CallbackInterface { name, .. }
        | Type::Custom { name, .. } => public_type_name(name),
        Type::Optional { inner_type } => format!("{} | undefined", render_public_type(inner_type)),
        // uniffi 0.33：Box<T> 在线上格式里透明，按 T 处理；Set<T> 和序列同格式，对外给 Array<T>
        Type::Box { inner_type } => render_public_type(inner_type),
        Type::Sequence { inner_type } | Type::Set { inner_type } => {
            format!("Array<{}>", render_public_type(inner_type))
        }
        Type::Map {
            key_type,
            value_type,
        } => format!(
            "Map<{}, {}>",
            render_public_type(key_type),
            render_public_type(value_type)
        ),
    }
}

pub(crate) fn render_return_type(return_type: Option<&Type>, is_async: bool) -> String {
    let inner = return_type
        .map(render_public_type)
        .unwrap_or_else(|| "void".to_string());
    if is_async {
        format!("Promise<{inner}>")
    } else {
        inner
    }
}

pub(crate) fn converter_suffix(type_: &Type) -> String {
    match type_ {
        Type::UInt8 => "UInt8".to_string(),
        Type::Int8 => "Int8".to_string(),
        Type::UInt16 => "UInt16".to_string(),
        Type::Int16 => "Int16".to_string(),
        Type::UInt32 => "UInt32".to_string(),
        Type::Int32 => "Int32".to_string(),
        Type::UInt64 => "UInt64".to_string(),
        Type::Int64 => "Int64".to_string(),
        Type::Float32 => "Float32".to_string(),
        Type::Float64 => "Float64".to_string(),
        Type::Boolean => "Boolean".to_string(),
        Type::String => "String".to_string(),
        Type::Bytes => "Bytes".to_string(),
        Type::Timestamp => "Timestamp".to_string(),
        Type::Duration => "Duration".to_string(),
        Type::Object { name, .. }
        | Type::Record { name, .. }
        | Type::Enum { name, .. }
        | Type::CallbackInterface { name, .. }
        | Type::Custom { name, .. } => public_type_name(name),
        Type::Optional { inner_type } => format!("Optional{}", converter_suffix(inner_type)),
        Type::Box { inner_type } => converter_suffix(inner_type),
        Type::Sequence { inner_type } => format!("Sequence{}", converter_suffix(inner_type)),
        Type::Set { inner_type } => format!("Set{}", converter_suffix(inner_type)),
        Type::Map {
            key_type,
            value_type,
        } => format!(
            "Map{}{}",
            converter_suffix(key_type),
            converter_suffix(value_type)
        ),
    }
}

pub(crate) fn public_type_name(name: &str) -> String {
    name.to_upper_camel_case()
}

pub(crate) fn public_variant_name(name: &str) -> String {
    name.to_upper_camel_case()
}

pub(crate) fn member_name(name: &str) -> String {
    let candidate = name.to_lower_camel_case();
    if candidate.is_empty() {
        "value".to_string()
    } else if is_reserved(&candidate) {
        format!("{candidate}_")
    } else {
        candidate
    }
}

pub(crate) fn symbol_identifier(symbol: &str) -> String {
    let mut out = String::new();
    for (index, ch) in symbol.chars().enumerate() {
        let valid = if index == 0 {
            ch == '_' || ch.is_ascii_alphabetic()
        } else {
            ch == '_' || ch.is_ascii_alphanumeric()
        };
        out.push(if valid { ch } else { '_' });
    }
    if out.is_empty() { "_".to_string() } else { out }
}

pub(crate) fn native_member_name(symbol: &str) -> String {
    symbol_identifier(symbol).to_lower_camel_case()
}

pub(crate) fn push_doc(out: &mut String, docstring: Option<&str>, indent: &str) {
    let Some(docstring) = docstring else {
        return;
    };
    out.push_str(indent);
    out.push_str("/**\n");
    for line in docstring.lines() {
        out.push_str(indent);
        out.push_str(" * ");
        out.push_str(&line.replace("*/", "*\\/"));
        out.push('\n');
    }
    out.push_str(indent);
    out.push_str(" */\n");
}

fn is_reserved(value: &str) -> bool {
    matches!(
        value,
        "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "constructor"
            | "continue"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "enum"
            | "export"
            | "extends"
            | "false"
            | "finally"
            | "for"
            | "function"
            | "if"
            | "import"
            | "in"
            | "instanceof"
            | "new"
            | "null"
            | "return"
            | "super"
            | "switch"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typeof"
            | "var"
            | "void"
            | "while"
            | "with"
    )
}
