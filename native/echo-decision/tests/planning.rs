use echo_decision::{evidence::*, planning::*, Stamp};

fn zero() -> Budget {
    Budget {
        compute: 0,
        tokens: 0,
        slots: 0,
        attention: 0,
    }
}
fn act(name: &str, values: Gains) -> Action {
    Action {
        id: name.into(),
        allowed: true,
        budget: zero(),
        values,
        requires: vec![],
        marginals: None,
    }
}
fn problem() -> Problem {
    Problem {
        stamp: Stamp {
            scope: "s".into(),
            policy: "p".into(),
            epoch: 11,
        },
        book: Book::default(),
        law: Law::Shared {
            marginals: [200_000, 200_000],
        },
        budget: zero(),
        actions: vec![act("both", [0, 0, 0, 100]), act("guarantee", [8; 4])],
        probes: vec![],
    }
}
fn first(c: &Option<Choice>) -> &str {
    match c.as_ref().unwrap() {
        Choice::Read { probe, .. } => probe,
        Choice::Terminal { action, .. } => action,
    }
}
fn probe(id: &str, signals: [u8; 4]) -> Probe {
    Probe {
        id: id.into(),
        signals,
        allowed: true,
        price: 1,
        budget: Budget {
            compute: 1,
            ..zero()
        },
    }
}
#[test]
fn independence_can_change_the_decision_and_ratio_is_exact() {
    let d = plan(&problem()).unwrap();
    assert_eq!(d.worst_regret, Some(8.0));
    assert!(!d.uniform_dominance);
    assert_eq!(first(&d.independence_reference), "guarantee");
    assert_eq!(first(&d.best_floor), "guarantee");
    assert_eq!(first(&d.minimax_regret), "both");
    let r = d.optimal_region.unwrap();
    assert_eq!(
        (
            r.from_ppm.numerator,
            r.from_ppm.denominator,
            r.through_ppm.numerator
        ),
        (80_000, 1, 200_000)
    );
    let mut p = problem();
    p.actions[0].values = [0, 0, 0, 120];
    let r = plan(&p).unwrap().optimal_region.unwrap().from_ppm;
    assert_eq!((r.numerator, r.denominator), (200_000, 3));
}
#[test]
fn minimax_need_not_win_at_any_law() {
    let mut p = problem();
    p.law = Law::Shared {
        marginals: [500_000, 500_000],
    };
    p.actions = vec![
        act("same", [10, 0, 0, 10]),
        act("different", [0, 10, 10, 0]),
        act("hedge", [4; 4]),
    ];
    let d = plan(&p).unwrap();
    assert_eq!(first(&d.minimax_regret), "hedge");
    assert_eq!(d.worst_regret, Some(6.0));
    assert!(d.optimal_region.is_none());
}
#[test]
fn parallel_gain_lines_only_cancel_in_the_same_law() {
    let mut p = problem();
    p.actions[1].values = [2, 2, 2, 102];
    let d = plan(&p).unwrap();
    assert!(d.uniform_dominance);
    assert_eq!(first(&d.minimax_regret), "guarantee");
    p.law = Law::PerAction;
    for a in &mut p.actions {
        a.marginals = Some([200_000; 2])
    }
    let d = plan(&p).unwrap();
    assert_eq!(d.worst_regret, Some(18.0));
    assert!(!d.uniform_dominance);
    assert!(d.optimal_region.is_none());
    p.actions.pop();
    assert_eq!(plan(&p).unwrap().worst_regret, Some(0.0));
    p.probes.push(probe("read", [0, 0, 1, 1]));
    assert_eq!(plan(&p).unwrap_err(), "INTERVENTION_REQUIRES_NEW_MODEL");
}
#[test]
fn two_reads_are_complementary_and_each_path_is_charged() {
    let mut p = problem();
    p.actions = vec![
        act("same", [10, 0, 0, 10]),
        act("different", [0, 10, 10, 0]),
    ];
    p.law = Law::Shared {
        marginals: [500_000; 2],
    };
    p.probes = vec![probe("x", [0, 0, 1, 1]), probe("y", [0, 1, 0, 1])];
    let d = plan(&p).unwrap();
    assert_eq!(d.policy_count, 2);
    for k in 1..=2 {
        p.budget.compute = k;
        let d = plan(&p).unwrap();
        let r = d.candidates.iter().find(|i| i.first == "x").unwrap();
        let v = if k == 1 { 4.0 } else { 8.0 };
        assert_eq!((r.at_lower, r.at_upper, r.independent), (v, v, v));
        if k == 1 {
            assert_eq!(d.policy_count, 10);
            assert_eq!(d.worst_regret, Some(6.0))
        } else {
            assert_eq!(d.policy_count, 74);
            assert_eq!(d.worst_regret, Some(2.0))
        }
    }
    p.probes[0].budget.attention = 1;
    assert_eq!(plan(&p).unwrap_err(), "INVALID_SILENT_PROBE");
}
fn root(id: &str, tokens: u32) -> Root {
    Root {
        id: id.into(),
        revision: 1,
        state: RootState::Live,
        tokens,
    }
}
fn r(id: &str) -> Ref {
    Ref {
        id: id.into(),
        revision: 1,
    }
}
fn c(id: &str, p: Vec<Vec<Ref>>) -> Claim {
    Claim {
        id: id.into(),
        closed: true,
        positive: p,
        negative: vec![],
    }
}
#[test]
fn frontier_retains_the_expensive_short_proof_after_spending_a_slot() {
    let mut p = problem();
    p.book = Book {
        roots: vec![root("x", 2), root("y", 2), root("z", 9)],
        claims: vec![c("need", vec![vec![r("x"), r("y")], vec![r("z")]])],
    };
    p.budget = Budget {
        slots: 2,
        tokens: 9,
        compute: 1,
        attention: 0,
    };
    p.actions[0].requires = vec!["need".into()];
    let d = plan(&p).unwrap();
    if let Some(Choice::Terminal { proof, .. }) = d.minimax_regret {
        assert_eq!(proof.tokens, 4)
    } else {
        panic!()
    }
    let mut read = probe("check", [0, 0, 0, 1]);
    read.budget.slots = 1;
    p.probes.push(read);
    let d = plan(&p).unwrap();
    let Some(Choice::Read { branches, .. }) = d.minimax_regret else {
        panic!()
    };
    let Choice::Terminal { proof, .. } = &branches[&1] else {
        panic!()
    };
    assert_eq!((proof.tokens, &proof.roots), (9, &vec![r("z")]));
    p.budget.tokens = 8;
    assert_eq!(first(&plan(&p).unwrap().minimax_regret), "both");
}
#[test]
fn one_source_is_charged_once_and_opposition_cannot_be_omitted() {
    let mut p = problem();
    p.actions.truncate(1);
    p.book = Book {
        roots: vec![root("x", 30), root("y", 31), root("z", 50)],
        claims: vec![
            c("a", vec![vec![r("x")], vec![r("z")]]),
            c("b", vec![vec![r("y")], vec![r("z")]]),
        ],
    };
    p.actions[0].requires = vec!["a".into(), "b".into()];
    p.budget = Budget {
        slots: 2,
        tokens: 60,
        ..zero()
    };
    let d = plan(&p).unwrap();
    if let Some(Choice::Terminal { proof, .. }) = d.minimax_regret {
        assert_eq!(proof.tokens, 50)
    } else {
        panic!()
    }
    p.book.claims[1].negative.push(vec![r("x")]);
    assert_eq!(plan(&p).unwrap().status, "no-admissible-action");
    p.book.roots[0].state = RootState::Pending;
    assert_eq!(plan(&p).unwrap().status, "no-admissible-action");
    p.book.roots[0].state = RootState::Retired;
    assert_eq!(plan(&p).unwrap().policy_count, 1);
    p.actions[0].allowed = false;
    assert_eq!(plan(&p).unwrap().policy_count, 0);
}
#[test]
fn same_signal_must_share_an_action_and_all_caps_fail_closed() {
    let mut p = problem();
    p.budget.compute = 10;
    p.probes = vec![probe("constant", [7; 4])];
    assert_eq!(plan(&p).unwrap().policy_count, 2);
    p.probes[0].signals = [0, 1, 2, 3];
    p.actions = (0..25)
        .map(|i| act(&format!("choice{i}"), [i; 4]))
        .collect();
    assert_eq!(plan(&p).unwrap_err(), "POLICY_LIMIT");
    p.probes.clear();
    let mut q = problem();
    q.budget = Budget {
        tokens: 999,
        slots: 99,
        ..zero()
    };
    for i in 0..10 {
        let name = format!("c{i}");
        q.actions[0].requires.push(name.clone());
        let mut choices = vec![];
        for k in 0..4 {
            let id = format!("r{i}.{k}");
            q.book.roots.push(root(&id, 1));
            choices.push(vec![r(&id)]);
        }
        q.book.claims.push(c(&name, choices))
    }
    assert_eq!(plan(&q).unwrap_err(), "PROOF_SEARCH_LIMIT");
}
