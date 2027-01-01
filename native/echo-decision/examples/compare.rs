//! Sparse work model. Plans are already feasible and depend on shared events.
//! Time excludes coefficient construction. No records or answers used.
use echo_decision::{
    bounds::{bounds, Comparison, Event, Payoff, Term},
    Stamp,
};
use serde_json::json;
use std::time::Instant;

fn main() {
    let n = 50_000usize;
    let term = |i: usize| Term {
        events: vec![format!("e{i}")],
        coefficient: 1,
    };
    let mut q = Comparison {
        stamp: Stamp {
            scope: "synthetic".into(),
            epoch: 1,
            policy: "common".into(),
        },
        shared_exogenous: true,
        comparable_menu: true,
        events: (0..n)
            .map(|i| Event {
                id: format!("e{i}"),
                low_ppm: 0,
                high_ppm: 1_000_000,
            })
            .collect(),
        proposed: Payoff {
            id: "all".into(),
            constant: 1,
            terms: (0..n).map(term).collect(),
        },
        alternatives: (0..n)
            .map(|i| Payoff {
                id: format!("p{i}"),
                constant: 0,
                terms: vec![term(i)],
            })
            .collect(),
    };
    let start = Instant::now();
    let base = bounds(&q).unwrap();
    let elapsed = start.elapsed().as_micros() as u64;
    assert_eq!(base.regret_upper, 0.0);
    assert_eq!(base.adjusted_terms, n);
    // One alternative now earns two additional units, so the previous guarantee fails.
    q.alternatives[n - 1].constant = 2;
    let altered = bounds(&q).unwrap();
    assert_eq!(altered.status, "unresolved");
    assert_eq!(altered.regret_upper, 1.0);
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "profile":if cfg!(debug_assertions){"debug"}else{"release"},
            "alternatives":n,"referenceTerms":n,
            "naiveReferenceTermVisits":n as u64*n as u64,"initial":base,
            "oneAlternativeChanged":altered,"initialUs":elapsed,
            "transport":"typed-rust-only"
        }))
        .unwrap()
    );
}
