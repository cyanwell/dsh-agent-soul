use echo_decision::{
    evidence::{gaps::*, *},
    Stamp,
};
fn r(id: &str) -> Ref {
    Ref {
        id: id.into(),
        revision: 1,
    }
}
fn candidate() -> Inquiry {
    let names = ["a", "b", "c", "d"];
    let book = Book {
        roots: names
            .map(|s| Root {
                id: s.into(),
                revision: 1,
                tokens: 5,
                state: RootState::Pending,
            })
            .to_vec(),
        claims: vec![
            Claim {
                id: "x".into(),
                closed: true,
                positive: vec![vec![r("a"), r("b")], vec![r("a"), r("b"), r("c")]],
                negative: vec![],
            },
            Claim {
                id: "y".into(),
                closed: true,
                positive: vec![vec![r("c")], vec![r("d")]],
                negative: vec![],
            },
            Claim {
                id: "z".into(),
                closed: true,
                positive: vec![vec![r("d")]],
                negative: vec![],
            },
        ],
    };
    let goal = |s: &str, o: &str, w| Target {
        claim: s.into(),
        outcome: o.into(),
        weight: w,
    };
    Inquiry {
        stamp: Stamp {
            scope: "s".into(),
            policy: "p".into(),
            epoch: 1,
        },
        book,
        available: names.map(r).to_vec(),
        targets: vec![goal("x", "t1", 8), goal("y", "t2", 5), goal("z", "t2", 5)],
        tokens: 10,
        slots: 2,
    }
}
#[test]
fn synergy_and_no_alias_inflation() {
    let mut q = candidate();
    let a = gaps(&q).unwrap();
    assert_eq!(
        (
            a.possible_mask,
            a.possible_gain,
            a.singleton_sum,
            a.feasible_subsets
        ),
        (3, 8, 0, 11)
    );
    assert_eq!(a.gaps[0].masks, vec![3]);
    assert!(a.conditional_only);
    q.slots = 1;
    let b = gaps(&q).unwrap();
    assert_eq!((b.possible_mask, b.possible_gain), (4, 5));
    q.slots = 4;
    q.tokens = 20;
    let c = gaps(&q).unwrap();
    assert_eq!((c.possible_mask, c.possible_gain), (7, 13));
    q.book.roots[3].state = RootState::Live;
    q.available.pop();
    assert_eq!(gaps(&q).unwrap().possible_gain, 8);
}
#[test]
fn pending_opposition_or_incomplete_authority_freezes_the_gap() {
    let mut q = candidate();
    q.book.claims[0].negative.push(vec![r("d")]);
    q.book.claims[1].closed = false;
    q.book.roots[3].state = RootState::Denied;
    assert_eq!(gaps(&q).unwrap_err(), "INVALID_OFFER");
    q.available.pop();
    let a = gaps(&q).unwrap();
    assert_eq!(a.possible_gain, 0);
    assert_eq!(a.gaps[0].status, "resolve-opposition");
    assert_eq!(a.gaps[1].status, "open-coverage");
    assert_eq!(a.gaps[2].status, "needs-other-input");
    q.book.roots[3].state = RootState::Retired;
    assert_eq!(gaps(&q).unwrap().possible_gain, 8);
    q.targets[2].weight = 1;
    assert_eq!(gaps(&q).unwrap_err(), "OUTCOME_WEIGHT_MISMATCH");
}
#[test]
fn all_cold_slices_match_direct_completion() {
    let mut cases = 0;
    for live in 0_u32..16 {
        for slots in 0_u32..5 {
            for limit in [0, 5, 10, 15, 20] {
                let mut q = candidate();
                q.tokens = limit;
                q.slots = slots;
                q.available.clear();
                for (i, root) in q.book.roots.iter_mut().enumerate() {
                    if live & (1 << i) != 0 {
                        root.state = RootState::Live
                    } else {
                        q.available.push(r(&root.id))
                    }
                }
                let g = |bits: u32| 8 * u64::from(bits & 3 == 3) + 5 * u64::from(bits & 12 != 0);
                let brute = (0_u32..16)
                    .filter(|b| b.count_ones() <= slots && b.count_ones() * 5 <= limit)
                    .map(|b| g(b | live) - g(live))
                    .max()
                    .unwrap();
                assert_eq!(gaps(&q).unwrap().possible_gain, brute);
                cases += 1;
            }
        }
    }
    println!("gap oracle: {cases} menus");
    assert_eq!(cases, 400);
}
