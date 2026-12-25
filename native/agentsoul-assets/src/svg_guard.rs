//! Static SVG XSS & dangerous-directive blocklist absorbed from JOUSKA 4.6.1
//! `.soultheme` package import auditing.

use serde::{Deserialize, Serialize};
use std::fmt;

const SVG_FORBIDDEN_SUBSTRINGS: [&str; 13] = [
    "<!doctype",
    "<!entity",
    "<![cdata[",
    "<script",
    "<foreignobject",
    "<image",
    "<style",
    "<animate",
    "javascript:",
    "vbscript:",
    "data:",
    "xlink:href",
    "onerror=",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SvgGuardError {
    pub matched_pattern: String,
    pub message: String,
}

impl fmt::Display for SvgGuardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SvgGuardError ({}): {}", self.matched_pattern, self.message)
    }
}

impl std::error::Error for SvgGuardError {}

/// Reject dangerous SVG tags, DTD/entity expansions, script handlers, and external data URIs.
pub fn validate_svg_safe(svg: &str) -> Result<(), SvgGuardError> {
    let lower = svg.to_ascii_lowercase();
    for pattern in SVG_FORBIDDEN_SUBSTRINGS {
        if lower.contains(pattern) {
            return Err(SvgGuardError {
                matched_pattern: pattern.to_string(),
                message: format!("SVG asset contains forbidden construct `{pattern}`"),
            });
        }
    }
    Ok(())
}
