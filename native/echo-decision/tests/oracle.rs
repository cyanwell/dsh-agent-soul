//! Independent finite oracles. No S2 tables, learned weights or external providers.
use echo_decision::{evidence::*, planning::*, Stamp};

fn blank() -> Budget {
    Budget {
        tokens: 0,
        slots: 0,
        compute: 0,
        attention: 0,
    }
}
fn action(i: usize, values: Gains) -> Action {
    Action {
        id: format!("a{i}"),
        allowed: true,
        budget: blank(),
        values,
        requires: vec![],
        marginals: None,
    }
}
fn input() -> Problem {
    Problem {
        stamp: Stamp {
            scope: "s".into(),
            epoch: 1,
            policy: "offline".into(),
        },
        law: Law::Shared { marginals: [0; 2] },
        book: Book::default(),
        budget: blank(),
        actions: vec![],
        probes: vec![],
    }
}
fn next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state >> 25
}
fn winner(d: &Decision) -> usize {
    if let Some(Choice::Terminal { action, .. }) = &d.minimax_regret {
        action[1..].parse().unwrap()
    } else {
        panic!()
    }
}
#[test]
fn brute_force_bags_and_first_order_grid() {
    // All bags of four equally probable atoms, grouped by first moments.
    let mut seed = 1701;
    let mut oracle = [
        [Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()],
        [Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()],
        [Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()],
        [Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()],
        [Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()],
    ];
    for code in 0..256 {
        let bag: [usize; 4] = std::array::from_fn(|i| (code >> (2 * i)) & 3_usize);
        let x: usize = bag.iter().map(|w| w >> 1).sum();
        let y: usize = bag.iter().map(|w| w & 1).sum();
        oracle[x][y].push(bag);
    }
    let mut cases = 0;
    for _ in 0..80 {
        let mut req = input();
        req.actions = (0..5)
            .map(|i| {
                action(
                    i,
                    std::array::from_fn(|_| (next(&mut seed) % 201) as i64 - 100),
                )
            })
            .collect();
        for (x, line) in oracle.iter().enumerate() {
            for (y, bags) in line.iter().enumerate() {
                req.law = Law::Shared {
                    marginals: [x as u32 * 250000, y as u32 * 250000],
                };
                let d = plan(&req).unwrap();
                let mut risk = [0; 5];
                for b in bags {
                    let values: [i64; 5] = std::array::from_fn(|i| {
                        b.iter().map(|&pos| req.actions[i].values[pos]).sum()
                    });
                    let top = *values.iter().max().unwrap();
                    for i in 0..5 {
                        risk[i] = risk[i].max(top - values[i]);
                    }
                    let t = b.iter().filter(|&&w| w == 3).count() as i64 * 250_000;
                    let in_opt = d.optimal_region.as_ref().is_some_and(|w| {
                        w.from_ppm.numerator <= w.from_ppm.denominator * t
                            && w.through_ppm.numerator >= w.through_ppm.denominator * t
                    });
                    assert_eq!(in_opt, values[winner(&d)] == top);
                }
                let best = *risk.iter().min().unwrap();
                assert_eq!(risk[winner(&d)], best);
                assert_eq!(Some(best as f64 / 4.0), d.worst_regret);
                assert_eq!(d.uniform_dominance, best == 0);
                for (s, r) in d.candidates.iter().zip(risk) {
                    assert_eq!(s.worst_regret, r as f64 / 4.0)
                }
                cases += 1;
            }
        }
    }
    println!("bag oracle: {cases} menus, 20480 labelled worlds, 10000 terminal regrets");
    assert_eq!(cases, 2000);
}
#[test]
fn intervention_oracle_uses_competitor_not_self() {
    let mut state = 88_u64;
    for _ in 0..400 {
        let mut q = input();
        q.law = Law::PerAction;
        q.actions = (0..3)
            .map(|i| {
                let mut a = action(
                    i,
                    std::array::from_fn(|_| (next(&mut state) % 101) as i64 - 50),
                );
                a.marginals = Some([500_000; 2]);
                a
            })
            .collect();
        let d = plan(&q).unwrap();
        let mut risk = [0; 3];
        for product in 0..8 {
            let payoff: [i64; 3] = std::array::from_fn(|i| {
                let k = (product >> i) & 1_usize;
                let g = q.actions[i].values;
                g[k] + g[3 - k]
            });
            for i in 0..3 {
                risk[i] = risk[i].max(payoff.iter().max().unwrap() - payoff[i]);
            }
        }
        assert_eq!(risk[winner(&d)], *risk.iter().min().unwrap());
        for (s, r) in d.candidates.iter().zip(risk) {
            assert_eq!(s.worst_regret, r as f64 / 2.0)
        }
    }
    println!("separate laws: 400 menus, 3200 product worlds, 1200 terminal regrets");
}
#[test]
fn proof_cost_against_all_subsets() {
    let mut state = 7701;
    for _ in 0..600 {
        let mut p = input();
        p.actions.push(action(0, [7; 4]));
        p.budget.tokens = (next(&mut state) % 30) as u32;
        p.budget.slots = (next(&mut state) % 8) as u32;
        p.book.roots = (0..7)
            .map(|i| Root {
                id: format!("r{i}"),
                revision: 1,
                state: RootState::Live,
                tokens: (1 + next(&mut state) % 10) as u32,
            })
            .collect();
        let masks: [[u32; 3]; 3] =
            std::array::from_fn(|_| std::array::from_fn(|_| 1 + (next(&mut state) % 127) as u32));
        for (i, options) in masks.iter().enumerate() {
            let id = format!("g{i}");
            p.book.claims.push(Claim {
                id: id.clone(),
                closed: true,
                negative: vec![],
                positive: options
                    .iter()
                    .map(|&bits| {
                        (0..7)
                            .filter(|i| bits & (1 << i) != 0)
                            .map(|i| Ref {
                                id: format!("r{i}"),
                                revision: 1,
                            })
                            .collect()
                    })
                    .collect(),
            });
            p.actions[0].requires.push(id);
        }
        let oracle = (0u32..128)
            .filter(|&bits| {
                bits.count_ones() <= p.budget.slots
                    && masks
                        .iter()
                        .all(|group| group.iter().any(|&part| bits & part == part))
            })
            .map(|bits| {
                (
                    (0..7)
                        .filter(|i| bits & (1 << i) != 0)
                        .map(|i| p.book.roots[i].tokens)
                        .sum::<u32>(),
                    bits.count_ones(),
                )
            })
            .filter(|&(cost, _)| cost <= p.budget.tokens)
            .min();
        let result = match plan(&p).unwrap().minimax_regret {
            Some(Choice::Terminal { proof, .. }) => Some((proof.tokens, proof.roots.len() as u32)),
            None => None,
            _ => panic!(),
        };
        assert_eq!(result, oracle);
    }
    println!("proof oracle: 600 books, 76800 root subsets");
}
