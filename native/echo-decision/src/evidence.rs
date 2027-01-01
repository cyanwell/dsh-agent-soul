//! A snapshot of sealed, typed proof alternatives. A retrieval score is never a root.
//! DNF is compiled upstream. Each conjunction uses a single, already-checked binding.
pub mod gaps;
use super::{handle, Checked, Stamp, SAFE_INT};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RootState {
    Live,
    Pending,
    Retired,
    Denied,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Root {
    pub id: String,
    pub revision: u64,
    pub state: RootState,
    pub tokens: u32,
}
impl Root {
    fn check(&self) -> Checked<()> {
        handle(&self.id)?;
        if self.revision == 0
            || self.revision > SAFE_INT
            || self.tokens > 1_000_000
            || (self.state == RootState::Live && self.tokens == 0)
        {
            return Err("INVALID_ROOT");
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Ord, PartialOrd)]
#[serde(deny_unknown_fields)]
pub struct Ref {
    pub id: String,
    pub revision: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    pub id: String,
    /// True only when the host has verified revision and adverse-evidence coverage.
    pub closed: bool,
    pub positive: Vec<Vec<Ref>>,
    #[serde(default)]
    pub negative: Vec<Vec<Ref>>,
}
#[derive(Clone, Debug, Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Book {
    pub roots: Vec<Root>,
    pub claims: Vec<Claim>,
}

#[derive(Clone, Copy, Debug, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Supported,
    Refuted,
    Conflict,
    Unknown,
}

#[derive(Default)]
struct Signs {
    yes: bool,
    maybe: bool,
}
#[derive(Clone, Copy, PartialEq)]
enum Valid {
    Yes,
    Maybe,
    No,
}

pub struct Index {
    roots: BTreeMap<String, Root>,
    claims: BTreeMap<String, Claim>,
    users: BTreeMap<String, BTreeSet<String>>,
    states: BTreeMap<String, State>,
}

impl Index {
    pub fn new(book: &Book) -> Checked<Self> {
        if book.roots.len() > 100_000 || book.claims.len() > 100_000 {
            return Err("BOOK_LIMIT");
        }
        let mut index = Self {
            roots: BTreeMap::new(),
            claims: BTreeMap::new(),
            users: BTreeMap::new(),
            states: BTreeMap::new(),
        };
        for r in &book.roots {
            r.check()?;
            if index.roots.insert(r.id.clone(), r.clone()).is_some() {
                return Err("DUPLICATE_ROOT");
            }
        }
        let mut refs = 0;
        for c in &book.claims {
            handle(&c.id)?;
            if index.claims.contains_key(&c.id) || index.roots.contains_key(&c.id) {
                return Err("DUPLICATE_CLAIM");
            }
            if c.positive.len() + c.negative.len() > 128 {
                return Err("CLAIM_LIMIT");
            }
            for part in c.positive.iter().chain(&c.negative) {
                if part.is_empty() || part.len() > 128 {
                    return Err("INVALID_PROOF");
                }
                refs += part.len();
                if refs > 1_000_000 {
                    return Err("EDGE_LIMIT");
                }
                let mut seen = BTreeSet::new();
                for leaf in part {
                    let r = index.roots.get(&leaf.id).ok_or("UNBOUND_ROOT")?;
                    if !seen.insert(&leaf.id) || leaf.revision == 0 || leaf.revision > r.revision {
                        return Err("INVALID_REFERENCE");
                    }
                    index
                        .users
                        .entry(leaf.id.clone())
                        .or_default()
                        .insert(c.id.clone());
                }
            }
            index.states.insert(c.id.clone(), index.evaluate(c));
            index.claims.insert(c.id.clone(), c.clone());
        }
        Ok(index)
    }
    fn valid(&self, p: &[Ref]) -> Valid {
        let mut result = Valid::Yes;
        for item in p {
            let r = &self.roots[&item.id];
            if r.state == RootState::Retired {
                return Valid::No;
            }
            if r.revision != item.revision || r.state != RootState::Live {
                result = Valid::Maybe
            }
        }
        result
    }
    fn signs(&self, paths: &[Vec<Ref>]) -> Signs {
        let mut s = Signs::default();
        for p in paths {
            match self.valid(p) {
                Valid::Yes => s.yes = true,
                Valid::Maybe => s.maybe = true,
                Valid::No => (),
            }
        }
        s
    }
    fn evaluate(&self, c: &Claim) -> State {
        let p = self.signs(&c.positive);
        let n = self.signs(&c.negative);
        if p.yes && n.yes {
            State::Conflict
        } else if !c.closed {
            State::Unknown
        } else if p.yes && !n.maybe {
            State::Supported
        } else if n.yes && !p.maybe {
            State::Refuted
        } else {
            State::Unknown
        }
    }
    pub fn state(&self, id: &str) -> Option<State> {
        self.states.get(id).copied()
    }

    /// Intersection over *valid positive proofs*, never a causal diagnosis.
    /// None means the claim is currently not licensed for positive use.
    fn support_sets(&self, id: &str) -> Checked<Option<(BTreeSet<Ref>, BTreeSet<Ref>)>> {
        let claim = self.claims.get(id).ok_or("UNKNOWN_CLAIM")?;
        if self.states[id] != State::Supported {
            return Ok(None);
        }
        let mut all = BTreeSet::new();
        let mut required: Option<BTreeSet<Ref>> = None;
        for proof in &claim.positive {
            if self.valid(proof) != Valid::Yes {
                continue;
            }
            let now: BTreeSet<_> = proof.iter().cloned().collect();
            all.extend(now.iter().cloned());
            required = Some(match required {
                None => now,
                Some(prev) => prev.intersection(&now).cloned().collect(),
            });
        }
        Ok(required.map(|core| (all, core)))
    }
    pub fn shared(&self, pair: &[String; 2]) -> Checked<Lineage> {
        if pair[0] == pair[1] {
            return Err("SELF_PAIR");
        }
        let mut report = Lineage {
            pair: pair.clone(),
            status: "unresolved",
            common: 0,
            necessary_for_both: 0,
            examples: vec![],
        };
        let (a, b) = (self.support_sets(&pair[0])?, self.support_sets(&pair[1])?);
        if let (Some((x, m)), Some((y, n))) = (a, b) {
            report.common = x.intersection(&y).count();
            report.necessary_for_both = m.intersection(&n).count();
            report.examples = m.intersection(&n).take(8).cloned().collect();
            report.status = if report.necessary_for_both > 0 {
                "shared-required-root"
            } else if report.common > 0 {
                "shared-optional-root"
            } else {
                "no-shared-live-root-in-snapshot"
            };
        }
        Ok(report)
    }

    /// Updates one immutable lineage per id. New structure must be rebound explicitly.
    /// Check every edit before mutation; retiring an identity is terminal.
    pub fn change(&mut self, edits: &[Root]) -> Checked<ImpactReport> {
        let mut ids = BTreeSet::new();
        for edit in edits {
            edit.check()?;
            let prior = self.roots.get(&edit.id).ok_or("REBUILD_REQUIRED")?;
            if !ids.insert(&edit.id) || edit.revision <= prior.revision {
                return Err("NON_MONOTONE_UPDATE");
            }
            if prior.state == RootState::Retired && edit.state != RootState::Retired {
                return Err("RETIRED_ID");
            }
        }
        let mut affected = BTreeSet::new();
        for edit in edits {
            if let Some(used) = self.users.get(&edit.id) {
                affected.extend(used.iter().cloned())
            }
            self.roots.insert(edit.id.clone(), edit.clone());
        }
        let mut changed = 0;
        let mut sample = vec![];
        for k in &affected {
            let from = self.states[k];
            let to = self.evaluate(&self.claims[k]);
            if from != to {
                changed += 1;
            }
            if sample.len() < 32 {
                sample.push(Difference {
                    claim: k.clone(),
                    from,
                    to,
                })
            }
            self.states.insert(k.clone(), to);
        }
        Ok(ImpactReport {
            total: self.claims.len(),
            recheck: affected.len(),
            state_changes: changed,
            same_state_recost: affected.len() - changed,
            sample,
            truncated_sample: affected.len() > 32,
            // Full decision stamps are never silently reusable across an epoch.
            invalidate_plan: !edits.is_empty(),
            lineage: vec![],
        })
    }

    /// Keep the non-dominated frontier for both slots and tokens. Never return a partial
    /// search as a proof of optimality. Search caps apply to the WHOLE request.
    pub(crate) fn packs(
        &self,
        ids: &[String],
        slots: u32,
        tokens: u32,
        remaining: &mut usize,
    ) -> Checked<Vec<Pack>> {
        if ids.len() > 16 {
            return Err("PLAN_CLAIM_LIMIT");
        }
        let mut unique = BTreeSet::new();
        let mut options: Vec<Vec<&[Ref]>> = vec![];
        for k in ids {
            if !unique.insert(k) {
                return Err("DUPLICATE_REQUIREMENT");
            }
            let c = self.claims.get(k).ok_or("UNKNOWN_CLAIM")?;
            if self.states[k] != State::Supported {
                return Ok(vec![]);
            }
            let ways: Vec<_> = c
                .positive
                .iter()
                .filter(|p| self.valid(p) == Valid::Yes)
                .map(Vec::as_slice)
                .collect();
            if ways.is_empty() {
                return Ok(vec![]);
            }
            options.push(ways);
        }
        options.sort_by_key(Vec::len);
        struct Search<'a> {
            index: &'a Index,
            slots: u32,
            tokens: u32,
            left: &'a mut usize,
            best: BTreeMap<usize, Pack>,
        }
        impl Search<'_> {
            fn visit(
                &mut self,
                choices: &[Vec<&[Ref]>],
                used: &BTreeSet<Ref>,
                cost: u32,
            ) -> Checked<()> {
                if cost > self.tokens
                    || used.len() > self.slots as usize
                    || self.best.range(..=used.len()).any(|(_, x)| cost > x.tokens)
                {
                    return Ok(());
                }
                if let Some((head, tail)) = choices.split_first() {
                    for p in head {
                        *self.left = self
                            .left
                            .checked_sub(1 + p.len() + used.len())
                            .ok_or("PROOF_SEARCH_LIMIT")?;
                        let mut next = used.clone();
                        let mut charge = cost;
                        for r in *p {
                            if next.insert(r.clone()) {
                                charge = charge
                                    .checked_add(self.index.roots[&r.id].tokens)
                                    .ok_or("COST_OVERFLOW")?
                            }
                        }
                        self.visit(tail, &next, charge)?;
                    }
                } else {
                    let pack = Pack {
                        tokens: cost,
                        roots: used.iter().cloned().collect(),
                    };
                    if self
                        .best
                        .get(&used.len())
                        .is_none_or(|old| (cost, &pack.roots) < (old.tokens, &old.roots))
                    {
                        self.best.insert(used.len(), pack);
                    }
                }
                Ok(())
            }
        }
        let mut search = Search {
            index: self,
            slots,
            tokens,
            left: remaining,
            best: BTreeMap::new(),
        };
        search.visit(&options, &BTreeSet::new(), 0)?;
        let mut picks = Vec::new();
        let mut min = None;
        for candidate in search.best.into_values() {
            if min.is_none_or(|n| candidate.tokens < n) {
                min = Some(candidate.tokens);
                picks.push(candidate)
            }
        }
        picks.reverse();
        Ok(picks)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Pack {
    pub tokens: u32,
    pub roots: Vec<Ref>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Impact {
    pub stamp: Stamp,
    pub book: Book,
    pub changes: Vec<Root>,
    /// A newly discovered edge/source, revocation of permission or scope change.
    pub structure_changed: bool,
    /// Pairs of claim handles to inspect after applying changes to the local copy.
    #[serde(default)]
    pub inspect: Vec<[String; 2]>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lineage {
    pub pair: [String; 2],
    pub status: &'static str,
    pub common: usize,
    pub necessary_for_both: usize,
    pub examples: Vec<Ref>,
}
#[derive(Debug, Serialize)]
pub struct Difference {
    pub claim: String,
    pub from: State,
    pub to: State,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImpactReport {
    pub total: usize,
    pub recheck: usize,
    pub state_changes: usize,
    pub same_state_recost: usize,
    pub sample: Vec<Difference>,
    pub truncated_sample: bool,
    pub invalidate_plan: bool,
    pub lineage: Vec<Lineage>,
}
pub fn impact(i: &Impact) -> Checked<ImpactReport> {
    i.stamp.check()?;
    if i.structure_changed {
        return Err("REBUILD_REQUIRED");
    }
    if i.inspect.len() > 32 {
        return Err("LINEAGE_LIMIT");
    }
    let mut idx = Index::new(&i.book)?;
    let mut report = idx.change(&i.changes)?;
    for pair in &i.inspect {
        report.lineage.push(idx.shared(pair)?);
    }
    Ok(report)
}
