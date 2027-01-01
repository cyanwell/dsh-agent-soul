//! Screening is hypothesis generation, never a causal edge or a fact.
//! The input population, horizon, matched contexts and exchangeability assumptions
//! are part of the caller's frozen design, not inferred from the observed successes.
use super::{handle, Checked, Stamp};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAX_PAIRS: usize = 96;
const WORK_CAP: usize = 100_000;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Exposure {
    Silent,
    Exposed,
    Unknown,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Window {
    /// Canonical independent block id (NOT an id per quote, copy or downstream goal).
    pub unit: String,
    pub context: String,
    pub exposure: Exposure,
    /// Closed observation of the eligible signal universe, including zeros.
    pub complete: bool,
    pub changed: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Screen {
    pub stamp: Stamp,
    pub discovery: Vec<Window>,
    pub holdout: Vec<[Window; 2]>,
    #[serde(default)]
    pub watch: Vec<[String; 2]>,
    /// Explicit design attestation. Defaults to descriptive output only.
    #[serde(default)]
    pub swap_justified: bool,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub pair: [String; 2],
    #[serde(rename = "silentCells")]
    pub silent_11_10_01_00: [usize; 4],
    pub exposed_joint: usize,
    pub holdout_joint: usize,
    pub concordant: usize,
    pub discordant: usize,
    pub ties: usize,
    pub max_log_e: Option<f64>,
    pub status: &'static str,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub example: String,
    pub members: usize,
    pub appearances: usize,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Findings {
    pub units: usize,
    pub duplicates: usize,
    pub excluded: usize,
    pub exposed: usize,
    pub signals: usize,
    pub signature_groups: usize,
    pub repeated_groups: Vec<Group>,
    pub matched_blocks: usize,
    pub truncated: bool,
    pub screen_only: bool,
    pub log_boundary: Option<f64>,
    pub links: Vec<Link>,
}

fn normalize(w: &Window, seen: &mut BTreeMap<String, Window>, size: &mut usize) -> Checked<bool> {
    handle(&w.unit)?;
    handle(&w.context)?;
    if w.changed.len() > 100_000 || *size > 500_000usize.saturating_sub(w.changed.len()) {
        return Err("INCIDENCE_LIMIT");
    }
    *size += w.changed.len();
    for id in &w.changed {
        handle(id)?
    }
    let mut row = w.clone();
    row.changed.sort();
    row.changed.dedup();
    if let Some(old) = seen.get(&w.unit) {
        if *old != row {
            return Err("AMBIGUOUS_UNIT");
        }
        return Ok(false);
    }
    seen.insert(w.unit.clone(), row);
    Ok(true)
}
fn pair(a: &str, b: &str) -> [String; 2] {
    if a < b {
        [a.into(), b.into()]
    } else {
        [b.into(), a.into()]
    }
}
fn has(w: &Window, x: &str) -> i32 {
    i32::from(w.changed.binary_search_by(|v| v.as_str().cmp(x)).is_ok())
}

/// Log of a symmetric mixture of two fixed sign bets. No exponentiation of large values.
fn log_e(plus: usize, minus: usize) -> f64 {
    let (p, m) = (plus as f64, minus as f64);
    let (a, b) = (1.5_f64.ln(), 0.5_f64.ln());
    let (x, y) = (p * a + m * b, p * b + m * a);
    x.max(y) + (-(x - y).abs()).exp().ln_1p() - 2_f64.ln()
}

pub fn screen(s: &Screen) -> Checked<Findings> {
    s.stamp.check()?;
    if s.discovery.len() > 8192 || s.holdout.len() > 2048 || s.watch.len() > MAX_PAIRS {
        return Err("SCREEN_LIMIT");
    }
    let mut size = 0;
    let mut source = BTreeMap::new();
    let mut duplicates = 0;
    for w in &s.discovery {
        if !normalize(w, &mut source, &mut size)? {
            duplicates += 1
        }
    }
    let mut excluded = 0;
    let mut train = vec![];
    for w in source.values() {
        if w.complete && w.exposure != Exposure::Unknown {
            train.push(w)
        } else {
            excluded += 1
        }
    }
    let exposed = train
        .iter()
        .filter(|w| w.exposure == Exposure::Exposed)
        .count();
    // Invert only the changes, then compress equal incidence histories. Both
    // absent and present positions must belong to the same closed panel.
    let mut postings: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, w) in train.iter().enumerate() {
        for id in &w.changed {
            postings.entry(id).or_default().push(i)
        }
    }
    let signals = postings.len();
    let mut by_sig: BTreeMap<Vec<usize>, Vec<&str>> = BTreeMap::new();
    for (id, list) in postings {
        by_sig.entry(list).or_default().push(id)
    }
    let mut pairs = BTreeSet::new();
    for [a, b] in &s.watch {
        handle(a)?;
        handle(b)?;
        if a == b {
            return Err("SELF_PAIR");
        }
        pairs.insert(pair(a, b));
    }
    let mut truncated = false;
    let mut repeated = vec![];
    let mut groups_at = vec![vec![]; train.len()];
    for (signature, members) in &by_sig {
        if members.len() > 1 {
            if repeated.len() < 32 {
                repeated.push(Group {
                    example: members[0].into(),
                    members: members.len(),
                    appearances: signature.len(),
                })
            } else {
                truncated = true
            }
            if pairs.len() < MAX_PAIRS {
                pairs.insert(pair(members[0], members[1]));
            } else {
                truncated = true
            }
        }
        for &i in signature {
            groups_at[i].push(members[0])
        }
    }
    let mut work = 0usize;
    'all: for grp in groups_at {
        for (k, a) in grp.iter().enumerate() {
            for b in &grp[k + 1..] {
                if work >= WORK_CAP || pairs.len() >= MAX_PAIRS {
                    truncated = true;
                    break 'all;
                }
                work += 1;
                pairs.insert(pair(a, b));
            }
        }
    }
    // No pre-selection from holdout. Require disjoint matched units. Do not
    // conditionally discard a bad block from an inferential stream.
    let mut held = BTreeMap::new();
    let mut blocks = vec![];
    for [a, b] in &s.holdout {
        if a.context != b.context
            || !a.complete
            || !b.complete
            || a.exposure != Exposure::Silent
            || b.exposure != Exposure::Silent
        {
            return Err("INVALID_HOLDOUT");
        }
        for w in [a, b] {
            if source.contains_key(&w.unit) || !normalize(w, &mut held, &mut size)? {
                return Err("REUSED_UNIT");
            }
        }
        blocks.push((&a.unit, &b.unit));
    }
    let log_boundary = (s.swap_justified && !pairs.is_empty() && !blocks.is_empty())
        .then(|| (20.0 * pairs.len() as f64).ln());
    let mut links = Vec::with_capacity(pairs.len());
    for [a, b] in pairs {
        let mut cells = [0; 4];
        let mut exposed_joint = 0;
        for w in &train {
            let idx = (3 - 2 * has(w, &a) - has(w, &b)) as usize;
            if w.exposure == Exposure::Exposed {
                exposed_joint += usize::from(idx == 0)
            } else {
                cells[idx] += 1
            }
        }
        let mut holdout_joint = 0;
        let (mut plus, mut minus, mut peak) = (0, 0, 0.0_f64);
        for (l, r) in &blocks {
            let (x, y) = (&held[*l], &held[*r]);
            let (xl, xr, yl, yr) = (has(x, &a), has(y, &a), has(x, &b), has(y, &b));
            holdout_joint += (xl * yl + xr * yr) as usize;
            let sign = (xl - xr) * (yl - yr);
            plus += usize::from(sign == 1);
            minus += usize::from(sign == -1);
            if log_boundary.is_some() {
                peak = peak.max(log_e(plus, minus))
            }
        }
        let status = if log_boundary.is_some_and(|t| peak > t + 1e-10) {
            "review-dependence"
        } else if cells[0] == 0 && exposed_joint > 0 && holdout_joint == 0 {
            "exposure-only"
        } else if log_boundary.is_none() {
            "descriptive-only"
        } else {
            "unresolved"
        };
        links.push(Link {
            pair: [a, b],
            silent_11_10_01_00: cells,
            exposed_joint,
            holdout_joint,
            concordant: plus,
            discordant: minus,
            ties: blocks.len() - plus - minus,
            max_log_e: log_boundary.map(|_| peak),
            status,
        });
    }
    Ok(Findings {
        units: train.len(),
        duplicates,
        excluded,
        exposed,
        signals,
        signature_groups: by_sig.len(),
        repeated_groups: repeated,
        matched_blocks: blocks.len(),
        truncated,
        screen_only: true,
        log_boundary,
        links,
    })
}
