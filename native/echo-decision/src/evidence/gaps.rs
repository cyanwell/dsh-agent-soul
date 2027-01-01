//! Conditional *possibility* of completing signed proofs for a small, explicit
//! menu of pending original handles. No observation is added or made true.
//! The same outcome has one predeclared weight even when multiple tasks name it.
use super::{Book, Index, Ref, RootState, State};
use crate::{handle, Checked, Stamp};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub claim: String,
    pub outcome: String,
    pub weight: u32,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inquiry {
    pub stamp: Stamp,
    pub book: Book,
    pub available: Vec<Ref>,
    pub targets: Vec<Target>,
    pub tokens: u32,
    pub slots: u32,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gap {
    pub claim: String,
    pub outcome: String,
    pub current: State,
    pub status: &'static str,
    /// Inclusion-minimal masks into the ordered 'available' list; not instructions.
    pub masks: Vec<usize>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Possibility {
    pub available: Vec<Ref>,
    pub gaps: Vec<Gap>,
    pub feasible_subsets: usize,
    pub possible_mask: usize,
    pub tokens: u32,
    pub possible_gain: u64,
    pub singleton_sum: u64,
    pub conditional_only: bool,
}

impl Index {
    fn residual(&self, t: &Target, bits: &BTreeMap<Ref, usize>) -> Checked<Gap> {
        let c = self.claims.get(&t.claim).ok_or("UNKNOWN_CLAIM")?;
        let current = self.states[&t.claim];
        let mut g = Gap {
            claim: t.claim.clone(),
            outcome: t.outcome.clone(),
            current,
            status: "needs-other-input",
            masks: vec![],
        };
        if current == State::Supported {
            g.status = "already-supported";
            return Ok(g);
        }
        if !c.closed {
            g.status = "open-coverage";
            return Ok(g);
        }
        let n = self.signs(&c.negative);
        if n.yes || n.maybe {
            g.status = "resolve-opposition";
            return Ok(g);
        }
        let mut all = BTreeSet::new();
        'ways: for p in &c.positive {
            let mut mask = 0;
            for v in p {
                let r = &self.roots[&v.id];
                if v.revision != r.revision {
                    continue 'ways;
                }
                match r.state {
                    RootState::Live => (),
                    RootState::Pending => {
                        let Some(bit) = bits.get(v) else {
                            continue 'ways;
                        };
                        mask |= *bit;
                    }
                    _ => continue 'ways,
                }
            }
            if mask != 0 {
                all.insert(mask);
            }
        }
        // A strict subset is numerically smaller. A dominated path never adds a new outcome.
        for m in all {
            if !g.masks.iter().any(|&k| k & m == k) {
                g.masks.push(m);
            }
        }
        if !g.masks.is_empty() {
            g.status = "conditional-gap"
        }
        Ok(g)
    }
}
pub fn gaps(q: &Inquiry) -> Checked<Possibility> {
    q.stamp.check()?;
    if q.available.len() > 12 || q.targets.len() > 64 || q.targets.is_empty() {
        return Err("FRONTIER_LIMIT");
    }
    let idx = Index::new(&q.book)?;
    let mut bits = BTreeMap::new();
    let mut prices = vec![];
    for (i, item) in q.available.iter().enumerate() {
        let r = idx.roots.get(&item.id).ok_or("MISSING_OFFER")?;
        if r.state != RootState::Pending
            || r.revision != item.revision
            || r.tokens == 0
            || bits.insert(item.clone(), 1usize << i).is_some()
        {
            return Err("INVALID_OFFER");
        }
        prices.push(r.tokens);
    }
    let mut seen = BTreeSet::new();
    let size = 1usize << bits.len();
    let mut outcomes = BTreeMap::new();
    let mut gaps = vec![];
    for t in &q.targets {
        handle(&t.outcome)?;
        if !seen.insert(&t.claim) || t.weight == 0 || t.weight > 1_000_000 {
            return Err("INVALID_TARGET");
        }
        let g = idx.residual(t, &bits)?;
        let (price, satisfied, cover) = outcomes
            .entry(&t.outcome)
            .or_insert_with(|| (t.weight, false, vec![false; size]));
        if *price != t.weight {
            return Err("OUTCOME_WEIGHT_MISMATCH");
        }
        *satisfied |= g.current == State::Supported;
        for m in &g.masks {
            cover[*m] = true;
        }
        gaps.push(g);
    }
    // Boolean upward closure of residual sets. Summing *after* closure
    // deduplicates alternative proofs and aliases in each outcome.
    let mut gain = vec![0_u64; size];
    for (_, (weight, satisfied, mut covered)) in outcomes {
        if satisfied {
            continue;
        }
        for i in 0..bits.len() {
            let bit = 1usize << i;
            for mask in 0..size {
                if mask & bit != 0 {
                    covered[mask] |= covered[mask ^ bit];
                }
            }
        }
        for (v, done) in gain.iter_mut().zip(covered) {
            if done {
                *v += u64::from(weight)
            }
        }
    }
    let mut cost = vec![0_u32; size];
    let mut best = 0;
    let mut feasible_subsets = 0;
    for mask in 0..size {
        if mask != 0 {
            let i = mask.trailing_zeros() as usize;
            cost[mask] = cost[mask & (mask - 1)] + prices[i];
        }
        if cost[mask] > q.tokens || mask.count_ones() > q.slots {
            continue;
        }
        feasible_subsets += 1;
        if gain[mask] > gain[best]
            || (gain[mask] == gain[best]
                && (cost[mask], mask.count_ones()) < (cost[best], best.count_ones()))
        {
            best = mask
        }
    }
    let singleton_sum = (0..bits.len())
        .filter(|i| best & (1 << i) != 0)
        .map(|i| gain[1 << i])
        .sum();
    Ok(Possibility {
        available: q.available.clone(),
        gaps,
        feasible_subsets,
        possible_mask: best,
        tokens: cost[best],
        possible_gain: gain[best],
        singleton_sum,
        conditional_only: true,
    })
}
