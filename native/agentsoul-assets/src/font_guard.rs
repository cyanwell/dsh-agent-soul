//! Font license & `fvar` variable-font guard (Constitution Rule 5).
//!
//! Blocks:
//! - `*-VF.ttf` / `*-VF.otf` / variable-font filenames that default to thin axes
//! - Any TTF/OTF binary containing an OpenType `fvar` table
//! - `Aa不凡星爵` (`5d26daa43b46a1562827428.ttf`, SHA-256
//!   `B3FBFD3D6E55E4394550AB0D36017DE55F8B441A704777964DBEC7F80C97BB4A`)
//! - Non-commercial / no-redistribution font markers and absolute host paths in hints.

use crate::manifest::is_forbidden_absolute_path;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

/// Blocked SHA-256 hash for `Aa不凡星爵` (`5d26daa43b46a1562827428.ttf`).
pub const AA_BUFAN_XINGJUE_SHA256: &str =
    "B3FBFD3D6E55E4394550AB0D36017DE55F8B441A704777964DBEC7F80C97BB4A";

const BLOCKED_HASHES: [&str; 1] = [AA_BUFAN_XINGJUE_SHA256];

const BLOCKED_NAME_KEYWORDS: [&str; 4] = [
    "aa不凡星爵",
    "5d26daa43b46a1562827428",
    "aabufanxingjue",
    "aa-bufan-xingjue",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FontGuardErrorCode {
    /// Filename matches `*-VF.ttf` / `*-VF.otf` / `*-VF.woff2` pattern.
    VariableFontFilenameBlocked,
    /// OpenType binary contains an `fvar` variable-font table.
    VariableFontFvarTableBlocked,
    /// SHA-256 matches a prohibited non-commercial / non-redistributable font.
    BlockedCopyrightHash,
    /// Filename or metadata matches a known blocked non-commercial font name.
    BlockedCopyrightName,
    /// `.soultheme` local font hint contains an absolute host filesystem path.
    AbsolutePathInHintBlocked,
    /// Font binary cannot be parsed cleanly (fail-closed per G-040).
    UnparseableFontBinary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FontGuardError {
    pub code: FontGuardErrorCode,
    pub message: String,
    pub sha256: Option<String>,
}

impl fmt::Display for FontGuardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for FontGuardError {}

/// Successful inspection record for a vetted font file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FontInspection {
    pub filename: String,
    pub sha256: String,
    pub is_variable_font: bool,
    pub has_fvar_table: bool,
}

/// Compute uppercase hex SHA-256 digest of `bytes`.
pub fn sha256_hex_upper(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02X}"));
    }
    out
}

/// Check a font filename before reading or packaging.
pub fn check_font_filename(filename: &str) -> Result<(), FontGuardError> {
    let lower = filename.trim().to_ascii_lowercase();
    let raw_lower = filename.trim().to_lowercase();

    for kw in BLOCKED_NAME_KEYWORDS {
        if raw_lower.contains(kw) {
            return Err(FontGuardError {
                code: FontGuardErrorCode::BlockedCopyrightName,
                message: format!("font `{filename}` is blocked due to non-commercial / no-redistribution license"),
                sha256: None,
            });
        }
    }

    let is_vf_suffix = lower.ends_with("-vf.ttf")
        || lower.ends_with("-vf.otf")
        || lower.ends_with("-vf.woff")
        || lower.ends_with("-vf.woff2")
        || lower.ends_with("_vf.ttf")
        || lower.ends_with("_vf.otf")
        || lower.contains("[wght]");

    if is_vf_suffix {
        return Err(FontGuardError {
            code: FontGuardErrorCode::VariableFontFilenameBlocked,
            message: format!(
                "variable font `{filename}` is blocked (default thin axis causes hairline text)"
            ),
            sha256: None,
        });
    }

    Ok(())
}

/// Inspect font bytes for blocked copyright hashes and OpenType `fvar` tables.
pub fn check_font_bytes(filename: &str, bytes: &[u8]) -> Result<FontInspection, FontGuardError> {
    let digest = sha256_hex_upper(bytes);

    if BLOCKED_HASHES.iter().any(|&h| h == digest) {
        return Err(FontGuardError {
            code: FontGuardErrorCode::BlockedCopyrightHash,
            message: format!(
                "font `{filename}` matches blocked copyright SHA-256 (Aa不凡星爵 / no redistribution)"
            ),
            sha256: Some(digest),
        });
    }

    check_font_filename(filename).map_err(|mut err| {
        err.sha256 = Some(digest.clone());
        err
    })?;

    // Raw SFNT table directory scan for `fvar` (handles fonts even before full shaping).
    let has_raw_fvar = sfnt_has_table(bytes, b"fvar");
    if has_raw_fvar {
        return Err(FontGuardError {
            code: FontGuardErrorCode::VariableFontFvarTableBlocked,
            message: format!(
                "font `{filename}` contains an OpenType `fvar` variable-font table and is blocked"
            ),
            sha256: Some(digest),
        });
    }

    let face = ttf_parser::Face::parse(bytes, 0).map_err(|e| FontGuardError {
        code: FontGuardErrorCode::UnparseableFontBinary,
        message: format!("failed to parse font `{filename}`: {e}"),
        sha256: Some(digest.clone()),
    })?;

    if face.is_variable() {
        return Err(FontGuardError {
            code: FontGuardErrorCode::VariableFontFvarTableBlocked,
            message: format!(
                "font `{filename}` contains an OpenType `fvar` variable-font table and is blocked"
            ),
            sha256: Some(digest),
        });
    }

    if face.units_per_em() == 0 {
        return Err(FontGuardError {
            code: FontGuardErrorCode::UnparseableFontBinary,
            message: format!("font `{filename}` declares invalid units_per_em == 0"),
            sha256: Some(digest),
        });
    }

    Ok(FontInspection {
        filename: filename.to_string(),
        sha256: digest,
        is_variable_font: false,
        has_fvar_table: false,
    })
}

/// Reject absolute host paths or blocked font identifiers inside `.soultheme` `localFontHints`.
pub fn check_local_font_hint(hint: &str) -> Result<(), FontGuardError> {
    if is_forbidden_absolute_path(hint) {
        return Err(FontGuardError {
            code: FontGuardErrorCode::AbsolutePathInHintBlocked,
            message: "localFontHints must not embed absolute host filesystem paths".to_string(),
            sha256: None,
        });
    }
    check_font_filename(hint)
}

/// Inspect an SFNT/TTF/OTF table directory for a 4-byte tag such as `b"fvar"`.
fn sfnt_has_table(bytes: &[u8], tag: &[u8; 4]) -> bool {
    if bytes.len() < 12 {
        return false;
    }
    let num_tables = u16::from_be_bytes([bytes[4], bytes[5]]) as usize;
    let table_dir_end = 12usize.saturating_add(num_tables.saturating_mul(16));
    if bytes.len() < table_dir_end {
        return false;
    }
    for i in 0..num_tables {
        let off = 12 + i * 16;
        if &bytes[off..off + 4] == tag {
            return true;
        }
    }
    false
}
