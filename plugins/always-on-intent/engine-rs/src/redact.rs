//! Deterministic PII redactor, anti-prompt-injection sanitizer (ASCII + fullwidth angle
//! brackets + Unicode Bidi/zero-width stripping + per-turn 128-bit Nonce envelope),
//! and zero-privacy closed-set public anchor extractor.

use crate::safe_fs::{now_epoch_ms, safe_truncate_chars};
use crate::sha256::sha256_hex;
use std::sync::atomic::{AtomicU64, Ordering};

static NONCE_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Generate a fresh per-turn 128-bit hex nonce for `<untrusted_app_data_<nonce>>`.
pub fn generate_turn_nonce() -> String {
    let seq = NONCE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let seed = format!(
        "nonce|{}|{}|{}",
        std::process::id(),
        now_epoch_ms(),
        seq
    );
    sha256_hex(seed.as_bytes())[..32].to_string()
}

/// Strip Unicode Bidi override / isolate controls and zero-width characters,
/// and escape both ASCII `<` `>` and fullwidth `＜` `＞` to block envelope breakout.
pub fn sanitize_untrusted_text(raw: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(max_chars * 4));
    let mut count = 0usize;
    for ch in raw.chars() {
        if count >= max_chars {
            break;
        }
        let cp = ch as u32;
        // Strip Unicode Bidi controls (U+202A..U+202E, U+2066..U+2069, U+200E, U+200F, U+061C)
        // and zero-width / C0 control chars except space.
        let is_bidi_or_zw = matches!(
            cp,
            0x061C
                | 0x200B..=0x200F
                | 0x202A..=0x202E
                | 0x2060..=0x2069
                | 0xFEFF
        );
        if is_bidi_or_zw || (ch.is_control() && ch != '\n' && ch != '\t') {
            continue;
        }
        match ch {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '＜' => out.push_str("&lt;"),
            '＞' => out.push_str("&gt;"),
            '\n' | '\t' => out.push(' '),
            _ => out.push(ch),
        }
        count += 1;
    }
    out.trim().to_string()
}

/// Wrap untrusted external application text in a sanitized dynamic nonce envelope.
pub fn wrap_untrusted_envelope(raw: &str, nonce: &str, max_chars: usize) -> String {
    let pii_clean = redact_pii_and_paths(raw);
    let escaped = sanitize_untrusted_text(&pii_clean, max_chars);
    format!("<untrusted_app_data_{nonce}>{escaped}</untrusted_app_data_{nonce}>")
}

/// Validate Chinese 18-digit Resident ID number via ISO 7064 MOD 11-2 checksum.
pub fn is_valid_cn_id18(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 18 {
        return false;
    }
    if !bytes[..17].iter().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let last = bytes[17];
    if !(last.is_ascii_digit() || last == b'X' || last == b'x') {
        return false;
    }
    // Sanity check birth year (1900..=2099), month (01..=12), day (01..=31)
    let year: u32 = s[6..10].parse().unwrap_or(0);
    let month: u32 = s[10..12].parse().unwrap_or(0);
    let day: u32 = s[12..14].parse().unwrap_or(0);
    if !(1900..=2099).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return false;
    }
    const WEIGHTS: [u32; 17] = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
    const CHECK: [u8; 11] = *b"10X98765432";
    let mut sum = 0u32;
    for i in 0..17 {
        sum += ((bytes[i] - b'0') as u32) * WEIGHTS[i];
    }
    let expected = CHECK[(sum % 11) as usize];
    last.to_ascii_uppercase() == expected
}

/// Validate payment card candidate (13-19 digits) via Luhn checksum.
pub fn is_valid_luhn_card(s: &str) -> bool {
    let bytes = s.as_bytes();
    if !(13..=19).contains(&bytes.len()) || !bytes.iter().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut sum = 0u32;
    let mut dbl = false;
    for &b in bytes.iter().rev() {
        let mut d = (b - b'0') as u32;
        if dbl {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
        dbl = !dbl;
    }
    sum.is_multiple_of(10)
}

fn is_cn_mobile11(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 11
        && b[0] == b'1'
        && matches!(b[1], b'3'..=b'9')
        && b.iter().all(|c| c.is_ascii_digit())
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

/// Deterministic PII, credential, and local user-path redactor (zero regex crate needed).
pub fn redact_pii_and_paths(input: &str) -> String {
    let mut s = input.to_string();

    // 1. Strip Windows multi-drive user paths (`C:\Users\<name>`, forward slashes, `\\?\C:\Users\`, 8.3 short names)
    s = redact_user_paths(&s);

    // 2. Strip URL credentials `://user:pass@`
    s = redact_url_creds(&s);

    // 3. Redact known API key prefixes (`sk-`, `ghp_`, `glpat-`, `AKIA`, `Bearer `)
    s = redact_known_tokens(&s);

    // 4. Redact emails
    s = redact_emails(&s);

    // 5. Redact CN 18-digit IDs, Luhn bank cards, and CN 11-digit mobile numbers on digit runs
    s = redact_numeric_pii(&s);

    s
}

fn redact_user_paths(input: &str) -> String {
    let bytes = input.as_bytes();
    let lower = input.to_ascii_lowercase();
    let lbytes = lower.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        // Look for `\users\` or `/users/`
        if i + 7 <= lbytes.len()
            && (lbytes[i..i + 7] == *b"\\users\\" || lbytes[i..i + 7] == *b"/users/")
        {
            out.push_str(&input[i..i + 7]);
            i += 7;
            // Consume username segment until slash, whitespace, quote, or end
            let start = i;
            while i < bytes.len()
                && !matches!(bytes[i], b'\\' | b'/' | b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'')
            {
                i += 1;
            }
            if i > start {
                out.push_str("<USER>");
            }
            continue;
        }
        // Advance one UTF-8 char
        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn redact_url_creds(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find("://") {
        out.push_str(&rest[..pos + 3]);
        rest = &rest[pos + 3..];
        // Find end of authority
        let auth_end = rest
            .find(['/', '?', '#', ' ', '\t', '\n', '"', '\''])
            .unwrap_or(rest.len());
        let auth = &rest[..auth_end];
        if let Some(at_pos) = auth.rfind('@') {
            out.push_str("***@");
            out.push_str(&auth[at_pos + 1..]);
        } else {
            out.push_str(auth);
        }
        rest = &rest[auth_end..];
    }
    out.push_str(rest);
    out
}

fn redact_known_tokens(input: &str) -> String {
    let prefixes = [
        "Bearer ", "bearer ", "sk-", "rk-", "pk-", "ghp_", "gho_", "ghu_", "ghs_", "glpat-",
        "AKIA",
    ];
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let mut matched = false;
        for pre in prefixes {
            if input[i..].starts_with(pre) {
                let mut j = i + pre.len();
                while j < bytes.len() && is_token_char(bytes[j]) {
                    j += 1;
                }
                if j >= i + pre.len() + 6 {
                    if pre.eq_ignore_ascii_case("Bearer ") {
                        out.push_str("Bearer ***");
                    } else {
                        out.push_str("key-***");
                    }
                    i = j;
                    matched = true;
                    break;
                }
            }
        }
        if !matched {
            if let Some(ch) = input[i..].chars().next() {
                out.push(ch);
                i += ch.len_utf8();
            } else {
                break;
            }
        }
    }
    out
}

fn redact_emails(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    let bytes = input.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'@' {
            // Walk back over local part in `out`
            let mut local_start = out.len();
            while local_start > 0 {
                let prev = out.as_bytes()[local_start - 1];
                if prev.is_ascii_alphanumeric() || matches!(prev, b'.' | b'_' | b'-' | b'+') {
                    local_start -= 1;
                } else {
                    break;
                }
            }
            // Walk forward over domain
            let mut dom_end = i + 1;
            let mut has_dot = false;
            while dom_end < bytes.len() {
                let b = bytes[dom_end];
                if b.is_ascii_alphanumeric() || b == b'-' || b == b'.' {
                    if b == b'.' {
                        has_dot = true;
                    }
                    dom_end += 1;
                } else {
                    break;
                }
            }
            if local_start < out.len() && has_dot && dom_end > i + 3 {
                out.truncate(local_start);
                out.push_str("<EMAIL>");
                i = dom_end;
                continue;
            }
        }
        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn redact_numeric_pii(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            // Allow trailing X/x for 18-digit CN ID
            if i - start == 17 && i < bytes.len() && matches!(bytes[i], b'X' | b'x') {
                i += 1;
            }
            let seg = &input[start..i];
            if is_valid_cn_id18(seg) {
                out.push_str("<CN_ID>");
            } else if is_valid_luhn_card(seg) {
                out.push_str("<CARD>");
            } else if is_cn_mobile11(seg) {
                out.push_str("<PHONE>");
            } else {
                out.push_str(seg);
            }
        } else if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

/// Zero-privacy closed-set public anchor extractor.
/// Models are FORBIDDEN from supplying freeform anchors; only this deterministic extractor may
/// produce public compiler error codes (`E0502`, `TS2322`, `CS0103`) or public Bilibili BV IDs.
pub fn extract_public_anchors(sanitized_signal_text: &str) -> Vec<String> {
    let mut anchors: Vec<String> = Vec::new();
    let bytes = sanitized_signal_text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        // Rust compiler error code: E + 4 digits (boundary delimited)
        if bytes[i] == b'E'
            && i + 5 <= bytes.len()
            && bytes[i + 1..i + 5].iter().all(|b| b.is_ascii_digit())
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && (i + 5 == bytes.len() || !bytes[i + 5].is_ascii_alphanumeric())
        {
            let code = sanitized_signal_text[i..i + 5].to_string();
            if !anchors.contains(&code) {
                anchors.push(code);
            }
            i += 5;
            continue;
        }
        // TypeScript error code: TS + 4 digits
        if i + 6 <= bytes.len()
            && &bytes[i..i + 2] == b"TS"
            && bytes[i + 2..i + 6].iter().all(|b| b.is_ascii_digit())
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && (i + 6 == bytes.len() || !bytes[i + 6].is_ascii_alphanumeric())
        {
            let code = sanitized_signal_text[i..i + 6].to_string();
            if !anchors.contains(&code) {
                anchors.push(code);
            }
            i += 6;
            continue;
        }
        // Public Bilibili BV ID: BV + 10 alnum
        if i + 12 <= bytes.len()
            && &bytes[i..i + 2] == b"BV"
            && bytes[i + 2..i + 12]
                .iter()
                .all(|b| b.is_ascii_alphanumeric())
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && (i + 12 == bytes.len() || !bytes[i + 12].is_ascii_alphanumeric())
        {
            let bv = sanitized_signal_text[i..i + 12].to_string();
            if !anchors.contains(&bv) {
                anchors.push(bv);
            }
            i += 12;
            continue;
        }
        i += 1;
    }
    anchors.truncate(4);
    anchors
}

/// Validate a filesystem path string against traversal, null bytes, UNC, and sealed directories.
pub fn is_safe_observed_path(raw_path: &str) -> bool {
    if raw_path.is_empty() || raw_path.contains('\0') {
        return false;
    }
    let trimmed = raw_path.trim();
    if trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        return false; // Block UNC remote paths (NTLM leak risk)
    }
    let lower = trimmed.replace('/', "\\").to_ascii_lowercase();
    if lower.split('\\').any(|seg| seg == "..") {
        return false;
    }
    const SEALED_NEEDLES: &[&str] = &[
        "\\.ssh\\",
        "\\.aws\\",
        "\\appdata\\roaming\\",
        "\\agentsoul\\data\\",
        "token.txt",
        "native-secret.key",
        ".env",
    ];
    for needle in SEALED_NEEDLES {
        if lower.contains(needle) {
            return false;
        }
    }
    true
}

/// Normalize a short app identifier for closed-set enum projection.
pub fn normalize_app_id(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    let stripped = lower.strip_suffix(".exe").unwrap_or(&lower);
    let cleaned: String = stripped
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .collect();
    let clipped = safe_truncate_chars(&cleaned, 32);
    if clipped.is_empty() {
        "unknown".to_string()
    } else {
        clipped
    }
}
