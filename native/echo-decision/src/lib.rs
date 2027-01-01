//! ECHO evidence decision model v1. Pure, bounded review of caller-owned snapshots.
//! This crate cannot grant permissions, persist claims, submit jobs or contact users.
//! All identifiers must be opaque local handles. No free-form source material is needed.
#![forbid(unsafe_code)]
pub mod bounds;
pub mod discovery;
pub mod evidence;
pub mod planning;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};

pub const SCHEMA: &str = "echo-decision/1";
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_REPLY: usize = 512 * 1024;
pub type Checked<T> = Result<T, &'static str>;
pub(crate) const SAFE_INT: u64 = 9_007_199_254_740_991;

pub(crate) fn handle(id: &str) -> Checked<()> {
    if id.is_empty()
        || id.len() > 80
        || !id
            .bytes()
            .all(|x| x.is_ascii_alphanumeric() || b"_.:-".contains(&x))
    {
        return Err("INVALID_HANDLE");
    }
    Ok(())
}

/// Any change to authority, watermark, semantics or pricing requires a fresh epoch.
/// The host issues these opaque values; a matching tag is not proof of authority.
#[derive(Debug, Clone, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stamp {
    pub scope: String,
    pub epoch: u64,
    pub policy: String,
}
impl Stamp {
    pub(crate) fn check(&self) -> Checked<()> {
        handle(&self.scope)?;
        handle(&self.policy)?;
        if self.epoch == 0 || self.epoch > SAFE_INT {
            return Err("INVALID_EPOCH");
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    schema: String,
    request: Request,
}
#[derive(Deserialize)]
#[serde(
    tag = "op",
    content = "input",
    rename_all = "camelCase",
    deny_unknown_fields
)]
enum Request {
    Screen(discovery::Screen),
    Impact(evidence::Impact),
    Gaps(evidence::gaps::Inquiry),
    Plan(planning::Problem),
    Bounds(bounds::Comparison),
}
fn fail(code: &'static str) -> Value {
    json!({"schema":SCHEMA,"ok":false,"error":code,"shadow":true,
           "grantsPermission":false,"automaticDelivery":false,"applied":false})
}
fn checked(bytes: &[u8]) -> Checked<Value> {
    if bytes.len() > MAX_BYTES {
        return Err("BYTE_LIMIT");
    }
    let env: Envelope = serde_json::from_slice(bytes).map_err(|_| "INVALID_REQUEST")?;
    if env.schema != SCHEMA {
        return Err("SCHEMA_MISMATCH");
    }
    let (op, stamp, report) = match &env.request {
        Request::Screen(s) => (
            "screen",
            &s.stamp,
            serde_json::to_value(discovery::screen(s)?),
        ),
        Request::Impact(i) => (
            "impact",
            &i.stamp,
            serde_json::to_value(evidence::impact(i)?),
        ),
        Request::Gaps(g) => (
            "gaps",
            &g.stamp,
            serde_json::to_value(evidence::gaps::gaps(g)?),
        ),
        Request::Bounds(b) => ("bounds", &b.stamp, serde_json::to_value(bounds::bounds(b)?)),
        Request::Plan(p) => ("plan", &p.stamp, serde_json::to_value(planning::plan(p)?)),
    };
    Ok(json!({"schema":SCHEMA,"ok":true,"op":op,"stamp":stamp,
        "shadow":true,"grantsPermission":false,"automaticDelivery":false,"applied":false,
        "report":report.map_err(|_|"INVALID_OUTPUT")?}))
}
/// Input and output use only one bounded JSON envelope. Reject unrecognised fields.
pub fn review_json(bytes: &[u8]) -> Vec<u8> {
    let result = checked(bytes).unwrap_or_else(fail);
    match serde_json::to_vec(&result) {
        Ok(b) if b.len() <= MAX_REPLY => b,
        _ => fail("REPLY_LIMIT").to_string().into_bytes(),
    }
}
/// A single local request. Deliberately does not open the host DB, HTTP or configuration.
pub fn review_stream<R: Read, W: Write>(input: R, mut output: W) -> std::io::Result<()> {
    let mut buf = Vec::new();
    input.take(MAX_BYTES as u64 + 1).read_to_end(&mut buf)?;
    output.write_all(&review_json(&buf))?;
    output.write_all(b"\n")
}
