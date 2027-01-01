//! Conditional comparison in a larger shared event model. A declared policy has
//! already passed the host's hard checks. This module has no authority to run it.
//! Coefficients are the values of entire non-anticipating plans, not of an oracle
//! that sees future realisations. Unknown joint moments keep their full bounds.
use crate::{handle, Checked, Stamp};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const D: i128 = 1_000_000;
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Event {
    pub id: String,
    pub low_ppm: u32,
    pub high_ppm: u32,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Term {
    pub events: Vec<String>,
    pub coefficient: i64,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Payoff {
    pub id: String,
    pub constant: i64,
    pub terms: Vec<Term>,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Comparison {
    pub stamp: Stamp,
    pub shared_exogenous: bool,
    pub comparable_menu: bool,
    pub events: Vec<Event>,
    pub proposed: Payoff,
    pub alternatives: Vec<Payoff>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub status: &'static str,
    pub alternative_count: usize,
    pub input_terms: usize,
    pub adjusted_terms: usize,
    pub regret_lower: f64,
    pub regret_upper: f64,
    pub limiting_alternative: Option<String>,
    pub conditional_only: bool,
}
#[derive(Clone, Copy)]
struct Span(i128, i128);
impl Span {
    fn value(self, d: i128) -> Self {
        if d >= 0 {
            Self(self.0 * d, self.1 * d)
        } else {
            Self(self.1 * d, self.0 * d)
        }
    }
    fn add(self, other: Self) -> Self {
        Self(self.0 + other.0, self.1 + other.1)
    }
    // Replace a summand of a running sum. It is the exact same summand,
    // not subtraction of two unknown quantities.
    fn remove(self, old: Self) -> Self {
        Self(self.0 - old.0, self.1 - old.1)
    }
}
type Map = BTreeMap<Vec<u32>, (i128, Span)>;

fn terms(
    plan: &Payoff,
    events: &BTreeMap<&str, (u32, Span)>,
    units: &mut usize,
    entries: &mut usize,
) -> Checked<Map> {
    if plan.constant.unsigned_abs() > D as u64 {
        return Err("VALUE_LIMIT");
    }
    *entries += plan.terms.len();
    if *entries > 100_000 {
        return Err("TERM_LIMIT");
    }
    let mut out = Map::new();
    for t in &plan.terms {
        if t.events.is_empty() || t.events.len() > 32 {
            return Err("TERM_SIZE");
        }
        *units += t.events.len();
        if *units > 500_000 {
            return Err("INCIDENCE_LIMIT");
        }
        if t.coefficient == 0 || t.coefficient.unsigned_abs() > D as u64 {
            return Err("VALUE_LIMIT");
        }
        let mut ids = vec![];
        let (mut loss, mut hi) = (0, D);
        for k in &t.events {
            let (n, x) = events.get(k.as_str()).ok_or("UNKNOWN_EVENT")?;
            loss += D - x.0;
            hi = hi.min(x.1);
            ids.push(*n);
        }
        ids.sort_unstable();
        if ids.windows(2).any(|w| w[0] == w[1]) {
            return Err("REPEATED_EVENT");
        }
        if out
            .insert(
                ids,
                (i128::from(t.coefficient), Span((D - loss).max(0), hi)),
            )
            .is_some()
        {
            return Err("DUPLICATE_TERM");
        }
    }
    Ok(out)
}
/// Compare the proposed plan with every listed alternative. Reuse a running
/// sum over its sparse polynomial. Each challenger only needs to adjust its
/// own monomials. Dependent moments may make these bounds conservative.
pub fn bounds(q: &Comparison) -> Checked<Review> {
    q.stamp.check()?;
    if !q.shared_exogenous || !q.comparable_menu {
        return Err("INCOMPARABLE_MODELS");
    }
    if q.events.len() > 50_000 || q.alternatives.is_empty() || q.alternatives.len() > 50_000 {
        return Err("MODEL_LIMIT");
    }
    let mut events = BTreeMap::new();
    for (i, e) in q.events.iter().enumerate() {
        handle(&e.id)?;
        if e.high_ppm > D as u32 || e.low_ppm > e.high_ppm {
            return Err("INVALID_MARGINAL");
        }
        if events
            .insert(
                e.id.as_str(),
                (
                    i as u32,
                    Span(i128::from(e.low_ppm), i128::from(e.high_ppm)),
                ),
            )
            .is_some()
        {
            return Err("DUPLICATE_EVENT");
        }
    }
    let mut names = BTreeSet::new();
    handle(&q.proposed.id)?;
    names.insert(&q.proposed.id);
    let (mut units, mut entries) = (0, 0);
    let base = terms(&q.proposed, &events, &mut units, &mut entries)?;
    let fixed = |v: i64| Span(D * i128::from(v), D * i128::from(v));
    let mut reference = fixed(q.proposed.constant);
    for &(c, b) in base.values() {
        reference = reference.add(b.value(c));
    }
    let mut limiting = None;
    let (mut low, mut high) = (0, 0);
    for alt in &q.alternatives {
        handle(&alt.id)?;
        if !names.insert(&alt.id) {
            return Err("DUPLICATE_ACTION");
        }
        let other = terms(alt, &events, &mut units, &mut entries)?;
        let mut gap = reference.remove(fixed(alt.constant));
        for (ids, (v, w)) in other {
            let u = base.get(&ids).map_or(0, |x| x.0);
            gap = gap.remove(w.value(u)).add(w.value(u - v));
        }
        if -gap.0 > high {
            high = -gap.0;
            limiting = Some(alt.id.clone())
        }
        low = low.max(-gap.1);
    }
    let status = if high == 0 {
        "common-optimum-in-menu"
    } else if low > 0 {
        "dominated-in-menu"
    } else {
        "unresolved"
    };
    Ok(Review {
        status,
        alternative_count: q.alternatives.len(),
        input_terms: entries,
        adjusted_terms: entries - base.len(),
        regret_lower: low as f64 / D as f64,
        regret_upper: high as f64 / D as f64,
        limiting_alternative: limiting,
        conditional_only: true,
    })
}
