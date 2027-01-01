//! Exact finite review of two binary conditions under unknown dependence.
//! All scores are compared as integers; floating-point fields are for display.
use crate::{
    evidence::{Book, Index, Pack},
    handle, Checked, Stamp,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

const D: i128 = 1_000_000;
const MAX_WORK: usize = 80_000;
const VALUE_LIMIT: i64 = 1_000_000;
pub type Marginal = [u32; 2];
pub type Gains = [i64; 4]; // 00, 01, 10, 11. Larger is better.

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    pub compute: u32,
    pub tokens: u32,
    pub slots: u32,
    pub attention: u32,
}
impl Budget {
    fn after(self, b: Self) -> Option<Self> {
        Some(Self {
            compute: self.compute.checked_sub(b.compute)?,
            tokens: self.tokens.checked_sub(b.tokens)?,
            slots: self.slots.checked_sub(b.slots)?,
            attention: self.attention.checked_sub(b.attention)?,
        })
    }
    fn fits(self, b: Self) -> bool {
        self.after(b).is_some()
    }
    fn pack(mut self, p: &Pack) -> Checked<Self> {
        self.tokens = self.tokens.checked_add(p.tokens).ok_or("COST_OVERFLOW")?;
        self.slots = self
            .slots
            .checked_add(p.roots.len() as u32)
            .ok_or("COST_OVERFLOW")?;
        Ok(self)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, tag = "mode", rename_all = "camelCase")]
pub enum Law {
    /// The same two events are exogenous to every plan, including every probe.
    Shared { marginals: Marginal },
    /// Interventions may change the marginal law. Unknown couplings vary independently.
    PerAction,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Action {
    pub id: String,
    pub allowed: bool,
    pub budget: Budget,
    pub values: Gains,
    #[serde(default)]
    pub requires: Vec<String>,
    pub marginals: Option<Marginal>,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Probe {
    pub id: String,
    pub allowed: bool,
    pub budget: Budget,
    /// Deterministic observation codes. Equal codes MUST share a continuation.
    pub signals: [u8; 4],
    pub price: u32,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Problem {
    pub stamp: Stamp,
    pub book: Book,
    pub budget: Budget,
    pub law: Law,
    pub actions: Vec<Action>,
    #[serde(default)]
    pub probes: Vec<Probe>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Choice {
    Terminal {
        action: String,
        proof: Pack,
        charge: Budget,
    },
    Read {
        probe: String,
        charge: Budget,
        price: u32,
        branches: BTreeMap<u8, Choice>,
    },
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub first: String,
    pub interaction: i64,
    pub at_lower: f64,
    pub at_upper: f64,
    pub independent: f64,
    pub lower_ppm: u32,
    pub upper_ppm: u32,
    pub worst_regret: f64,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    /// For the recommended fixed tree, closed interval where it attains the
    /// menu optimum. Null if never optimal or laws are incomparable.
    pub optimal_region: Option<Region>,
    pub status: &'static str,
    pub complete: bool,
    pub policy_count: usize,
    pub candidates: Vec<Summary>,
    pub rejected: Vec<String>,
    pub minimax_regret: Option<Choice>,
    pub best_floor: Option<Choice>,
    pub independence_reference: Option<Choice>,
    pub worst_regret: Option<f64>,
    pub uniform_dominance: bool,
    pub requires_recheck: bool,
}

/// Exact rational boundary measured in parts per million, not a rounded probability.
/// input and price bounds, depth <= 3 imply abs(numerator) <= 24e12.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Ratio {
    pub numerator: i64,
    pub denominator: i64,
}
impl Ratio {
    fn new(n: i128, d: i64) -> Self {
        debug_assert!(d != 0);
        let mut a = n as i64 * d.signum();
        let mut b = d.abs();
        let (mut u, mut v) = (a.abs(), b);
        while v != 0 {
            (u, v) = (v, u % v)
        }
        a /= u;
        b /= u;
        Self {
            numerator: a,
            denominator: b,
        }
    }
    fn below(&self, other: &Self) -> bool {
        i128::from(self.numerator) * i128::from(other.denominator)
            < i128::from(other.numerator) * i128::from(self.denominator)
    }
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Region {
    pub from_ppm: Ratio,
    pub through_ppm: Ratio,
}

fn optimal_region(selected: &Values, menu: &[Values]) -> Option<Region> {
    let x = i128::from(selected.left);
    let mut low = Ratio::new(x, 1);
    let mut high = Ratio::new(i128::from(selected.right), 1);
    for alt in menu {
        let slope = selected.k - alt.k;
        let gap = alt.lo - selected.lo;
        if slope == 0 {
            if gap > 0 {
                return None;
            }
            continue;
        }
        let cut = Ratio::new(x * i128::from(slope) + gap, slope);
        if slope > 0 && low.below(&cut) {
            low = cut
        }
        if slope < 0 && cut.below(&high) {
            high = cut
        }
        if high.below(&low) {
            return None;
        }
    }
    Some(Region {
        from_ppm: low,
        through_ppm: high,
    })
}

fn check_probs(p: Marginal) -> Checked<()> {
    if p.iter().any(|&x| x > D as u32) {
        return Err("INVALID_MARGINAL");
    }
    Ok(())
}
#[derive(Debug)]
struct Values {
    lo: i128,
    hi: i128,
    ind: i128,
    left: u32,
    right: u32,
    k: i64,
}
impl Values {
    fn of(v: Gains, m: Marginal) -> Self {
        let (x, y) = (m[0] as i128, m[1] as i128);
        let left = (x + y - D).max(0);
        let right = x.min(y);
        let k = v[3] - v[2] - v[1] + v[0];
        let base = D * i128::from(v[0]) + x * i128::from(v[2] - v[0]) + y * i128::from(v[1] - v[0]);
        Self {
            lo: base + left * i128::from(k),
            hi: base + right * i128::from(k),
            ind: base * D + x * y * i128::from(k),
            left: left as u32,
            right: right as u32,
            k,
        }
    }
    fn floor(&self) -> i128 {
        self.lo.min(self.hi)
    }
    fn ceiling(&self) -> i128 {
        self.lo.max(self.hi)
    }
}
fn display(v: i128) -> f64 {
    v as f64 / D as f64
}

struct Ready<'a> {
    a: &'a Action,
    charge: Budget,
    pack: Pack,
}
struct Policy {
    v: Gains,
    kind: Step,
}
enum Step {
    Terminal(usize),
    Read(usize, Vec<(u8, Rc<Policy>)>),
}
impl Policy {
    fn name<'a>(&self, ready: &'a [Ready], probes: &'a [Probe]) -> &'a str {
        match self.kind {
            Step::Terminal(i) => &ready[i].a.id,
            Step::Read(i, _) => &probes[i].id,
        }
    }
    fn export(&self, ready: &[Ready], probes: &[Probe]) -> Choice {
        match &self.kind {
            Step::Terminal(i) => {
                let r = &ready[*i];
                Choice::Terminal {
                    action: r.a.id.clone(),
                    proof: r.pack.clone(),
                    charge: r.charge,
                }
            }
            Step::Read(i, branches) => {
                let a = &probes[*i];
                Choice::Read {
                    probe: a.id.clone(),
                    charge: a.budget,
                    price: a.price,
                    branches: branches
                        .iter()
                        .map(|(code, p)| (*code, p.export(ready, probes)))
                        .collect(),
                }
            }
        }
    }
}

// At most four possible observation states. Every read must split the
// current information set, so recursion depth is at most three.
fn policies(
    states: u8,
    budget: Budget,
    ready: &[Ready],
    tests: &[Probe],
    work: &mut usize,
) -> Checked<Vec<Rc<Policy>>> {
    let mut out = vec![];
    // Each terminal has the same gain for all of its admissible proof packs.
    // Its packs are sorted by increasing tokens, then slots.
    let mut last = None;
    for (i, r) in ready.iter().enumerate() {
        if last != Some(&r.a.id) && budget.fits(r.charge) {
            last = Some(&r.a.id);
            *work = work.checked_sub(1).ok_or("POLICY_LIMIT")?;
            out.push(Rc::new(Policy {
                v: r.a.values,
                kind: Step::Terminal(i),
            }));
        }
    }
    for (i, test) in tests.iter().enumerate() {
        if !test.allowed {
            continue;
        }
        let Some(rest) = budget.after(test.budget) else {
            continue;
        };
        let mut parts = BTreeMap::<u8, u8>::new();
        for (w, signal) in test.signals.iter().enumerate() {
            if states & (1 << w) != 0 {
                *parts.entry(*signal).or_default() |= 1 << w;
            }
        }
        if parts.len() < 2 {
            continue;
        }
        let mut combinations = vec![([0i64; 4], Vec::new())];
        for (code, mask) in parts {
            let children = policies(mask, rest, ready, tests, work)?;
            let mut next = Vec::new();
            for (values, path) in combinations {
                for child in &children {
                    *work = work.checked_sub(1).ok_or("POLICY_LIMIT")?;
                    let mut v = values;
                    for (w, val) in v.iter_mut().enumerate() {
                        if mask & (1 << w) != 0 {
                            *val = child.v[w] - i64::from(test.price)
                        }
                    }
                    let mut edges = path.clone();
                    edges.push((code, Rc::clone(child)));
                    next.push((v, edges));
                }
            }
            combinations = next;
            if combinations.is_empty() {
                break;
            }
        }
        for (v, branches) in combinations {
            out.push(Rc::new(Policy {
                v,
                kind: Step::Read(i, branches),
            }));
        }
    }
    Ok(out)
}

pub fn plan(p: &Problem) -> Checked<Decision> {
    p.stamp.check()?;
    if p.actions.is_empty() || p.actions.len() > 64 || p.probes.len() > 8 {
        return Err("ACTION_LIMIT");
    }
    let same = match p.law {
        Law::Shared { marginals } => {
            check_probs(marginals)?;
            Some(marginals)
        }
        Law::PerAction if !p.probes.is_empty() => return Err("INTERVENTION_REQUIRES_NEW_MODEL"),
        Law::PerAction => None,
    };
    let index = Index::new(&p.book)?;
    let mut handles = BTreeSet::new();
    let mut ready = vec![];
    let mut rejected = vec![];
    let mut work = MAX_WORK;
    for a in &p.actions {
        handle(&a.id)?;
        if !handles.insert(&a.id) {
            return Err("DUPLICATE_ACTION");
        }
        if a.values
            .iter()
            .any(|v| v.unsigned_abs() > VALUE_LIMIT as u64)
        {
            return Err("VALUE_LIMIT");
        }
        match (same, a.marginals) {
            (Some(_), None) => (),
            (None, Some(pair)) => check_probs(pair)?,
            _ => return Err("LAW_MISMATCH"),
        }
        if a.allowed {
            if let Some(rest) = p.budget.after(a.budget) {
                let packs = index.packs(&a.requires, rest.slots, rest.tokens, &mut work)?;
                if !packs.is_empty() {
                    for pack in packs {
                        ready.push(Ready {
                            a,
                            charge: a.budget.pack(&pack)?,
                            pack,
                        });
                    }
                    continue;
                }
            }
        }
        rejected.push(a.id.clone());
    }
    for test in &p.probes {
        handle(&test.id)?;
        if !handles.insert(&test.id) {
            return Err("DUPLICATE_ACTION");
        }
        if test.price > VALUE_LIMIT as u32 || test.budget.attention != 0 {
            return Err("INVALID_SILENT_PROBE");
        }
    }
    ready.sort_by_key(|r| &r.a.id);
    let mut out = Decision {
        optimal_region: None,
        status: "no-admissible-action",
        complete: true,
        policy_count: 0,
        candidates: vec![],
        rejected,
        minimax_regret: None,
        best_floor: None,
        independence_reference: None,
        worst_regret: None,
        uniform_dominance: false,
        requires_recheck: true,
    };
    if ready.is_empty() {
        return Ok(out);
    }
    let all = policies(15, p.budget, &ready, &p.probes, &mut work)?;
    let mut scores = Vec::with_capacity(all.len());
    for policy in &all {
        let marginals = match policy.kind {
            Step::Terminal(i) => same.or(ready[i].a.marginals),
            Step::Read(..) => same,
        }
        .ok_or("MISSING_MODEL")?;
        scores.push(Values::of(policy.v, marginals));
    }
    let hi0 = scores.iter().map(|v| v.lo).max().ok_or("EMPTY_MENU")?;
    let hi1 = scores.iter().map(|v| v.hi).max().ok_or("EMPTY_MENU")?;
    let regrets: Vec<i128> = scores
        .iter()
        .enumerate()
        .map(|(i, v)| {
            if same.is_some() {
                (hi0 - v.lo).max(hi1 - v.hi)
            } else {
                scores
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .map(|(_, w)| w.ceiling() - v.floor())
                    .max()
                    .unwrap_or(0)
                    .max(0)
            }
        })
        .collect();
    let min_key = |i: usize| (regrets[i], -scores[i].floor(), i);
    let indexes = 0..all.len();
    let m = indexes
        .clone()
        .min_by_key(|i| min_key(*i))
        .ok_or("EMPTY_MENU")?;
    let f = indexes
        .clone()
        .min_by_key(|&i| (-scores[i].floor(), regrets[i], i))
        .ok_or("EMPTY_MENU")?;
    let b = indexes
        .clone()
        .min_by_key(|&i| (-scores[i].ind, regrets[i], i))
        .ok_or("EMPTY_MENU")?;
    let choice = |i: usize| all[i].export(&ready, &p.probes);
    if same.is_some() {
        out.optimal_region = optimal_region(&scores[m], &scores);
    }
    out.minimax_regret = Some(choice(m));
    out.best_floor = Some(choice(f));
    out.independence_reference = Some(choice(b));
    out.worst_regret = Some(display(regrets[m]));
    out.uniform_dominance = regrets[m] == 0;
    out.status = if out.uniform_dominance {
        "common-optimum-in-menu"
    } else {
        "sensitive"
    };
    out.policy_count = all.len();
    // One representative per first action: minimax regret, then best floor.
    let mut by_first = BTreeMap::new();
    for i in indexes {
        let k = all[i].name(&ready, &p.probes);
        let idx = by_first.entry(k).or_insert(i);
        if min_key(i) < min_key(*idx) {
            *idx = i
        }
    }
    for (name, i) in by_first {
        let v = &scores[i];
        out.candidates.push(Summary {
            first: name.into(),
            interaction: v.k,
            at_lower: display(v.lo),
            at_upper: display(v.hi),
            lower_ppm: v.left,
            upper_ppm: v.right,
            independent: display(v.ind) / D as f64,
            worst_regret: display(regrets[i]),
        });
    }
    Ok(out)
}
