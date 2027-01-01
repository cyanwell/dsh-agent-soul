use echo_decision::{bounds::*, Stamp};
fn condition(id: &str) -> Event {
    Event {
        id: id.into(),
        low_ppm: 500_000,
        high_ppm: 500_000,
    }
}
fn plan(id: &str, constant: i64, coefficient: i64) -> Payoff {
    Payoff {
        id: id.into(),
        constant,
        terms: vec![Term {
            events: vec!["a".into(), "b".into(), "c".into()],
            coefficient,
        }],
    }
}
fn example() -> Comparison {
    Comparison {
        stamp: Stamp {
            scope: "s".into(),
            policy: "p".into(),
            epoch: 5,
        },
        shared_exogenous: true,
        comparable_menu: true,
        events: vec![condition("a"), condition("b"), condition("c")],
        proposed: plan("x", 2, 100),
        alternatives: vec![plan("y", 0, 100)],
    }
}
#[test]
fn equal_interactions_cancel_before_bounding_even_if_reordered() {
    let mut q = example();
    q.alternatives[0].terms[0].events.reverse();
    assert_eq!(bounds(&q).unwrap().status, "common-optimum-in-menu");
    q.alternatives[0].constant = 4;
    let r = bounds(&q).unwrap();
    assert_eq!(
        (r.status, r.regret_lower, r.regret_upper),
        ("dominated-in-menu", 2.0, 2.0)
    );
    q.shared_exogenous = false;
    assert_eq!(bounds(&q).unwrap_err(), "INCOMPARABLE_MODELS");
    q.shared_exogenous = true;
    q.comparable_menu = false;
    assert_eq!(bounds(&q).unwrap_err(), "INCOMPARABLE_MODELS");
}
#[test]
fn parity_has_no_pairwise_clue() {
    let mut q = example();
    q.proposed.constant = 0;
    q.alternatives[0].constant = 10;
    q.alternatives[0].terms.clear();
    let report = bounds(&q).unwrap();
    assert_eq!(
        (report.status, report.regret_lower, report.regret_upper),
        ("unresolved", 0.0, 10.0)
    );
    // Even vs odd parity: same marginals and pairs, sign of gain - 10 flips.
    for (states, advantage) in [([0, 3, 5, 6], -10), ([1, 2, 4, 7], 15)] {
        for subset in [1, 2, 4, 3, 5, 6] {
            let n = states.iter().filter(|&&s| s & subset == subset).count();
            assert_eq!(
                n,
                if subset == 1 || subset == 2 || subset == 4 {
                    2
                } else {
                    1
                }
            );
        }
        assert_eq!(
            25 * states.iter().filter(|&&s| s == 7).count() as i32 - 10,
            advantage
        )
    }
}
fn swap(g: &mut i64) -> i64 {
    *g = (*g * 48271) % 2147483647;
    *g
}
#[test]
fn interval_contains_exact_regret_every_empirical_world() {
    let mut seed = 1417_i64;
    let payoff = |id: &str, s: &mut i64| Payoff {
        id: id.into(),
        constant: swap(s) % 9 - 4,
        terms: (1..8)
            .filter_map(|set| {
                let c = swap(s) % 81 - 40;
                if c == 0 {
                    return None;
                }
                Some(Term {
                    coefficient: c,
                    events: ["a", "b", "c"]
                        .into_iter()
                        .enumerate()
                        .filter(|(i, _)| set & (1 << i) != 0)
                        .map(|(_, id)| id.to_owned())
                        .collect(),
                })
            })
            .collect(),
    };
    let mut checks = 0;
    for i in 0..24 {
        let mut q = example();
        q.proposed = payoff("proposal", &mut seed);
        q.alternatives = (0..4)
            .map(|k| payoff(&format!("ch{k}"), &mut seed))
            .collect();
        // All 8^4 labelled bags. Use exact or widened marginal intervals.
        let scores = |plan: &Payoff, w: usize| {
            plan.constant
                + plan
                    .terms
                    .iter()
                    .filter(|m| {
                        m.events
                            .iter()
                            .all(|name| w & (1 << (name.as_bytes()[0] - b'a')) != 0)
                    })
                    .map(|t| t.coefficient)
                    .sum::<i64>()
        };
        let table: Vec<[i64; 8]> = std::iter::once(&q.proposed)
            .chain(q.alternatives.iter())
            .map(|p| std::array::from_fn(|w| scores(p, w)))
            .collect();
        // Bounds depend only on marginals, so memoize their 125 possible tuples.
        let mut memo = std::collections::BTreeMap::new();
        for k in 0_usize..4096 {
            let w: [usize; 4] = std::array::from_fn(|j| (k >> (3 * j)) & 7);
            let margins: [u32; 3] = std::array::from_fn(|j| {
                250000 * w.iter().filter(|&&x| x & (1 << j) != 0).count() as u32
            });
            let bound = memo.entry(margins).or_insert_with(|| {
                for (v, n) in q.events.iter_mut().zip(margins) {
                    v.low_ppm = n.saturating_sub(25000 * (i % 2));
                    v.high_ppm = (n + 25000 * (i % 2)).min(1000000);
                }
                bounds(&q).unwrap()
            });
            let total = |t: &[i64; 8]| w.iter().map(|&x| t[x]).sum::<i64>();
            let actual = (table.iter().map(total).max().unwrap() - total(&table[0])) as f64 / 4.0;
            assert!(bound.regret_lower <= actual && actual <= bound.regret_upper);
            checks += 1;
        }
    }
    println!("high order: {checks} labelled distributions");
    assert_eq!(checks, 98_304);
}
