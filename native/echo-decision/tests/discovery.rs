use echo_decision::{discovery::*, Stamp};
fn win(unit: &str, changed: &[&str]) -> Window {
    Window {
        unit: unit.into(),
        context: "zone.a".into(),
        exposure: Exposure::Silent,
        complete: true,
        changed: changed.iter().map(|s| String::from(*s)).collect(),
    }
}
fn panel(n: usize) -> Screen {
    Screen {
        stamp: Stamp {
            scope: "scope".into(),
            policy: "p".into(),
            epoch: 1,
        },
        discovery: vec![win("past", &["a", "b"])],
        watch: vec![],
        swap_justified: true,
        holdout: (0..n)
            .map(|i| {
                [
                    win(&format!("l{i}"), &["a", "b"]),
                    win(&format!("r{i}"), &[]),
                ]
            })
            .collect(),
    }
}
#[test]
fn discovery_does_not_use_holdout_to_select_or_promote() {
    let mut s = panel(25);
    s.discovery.clear();
    assert!(screen(&s).unwrap().links.is_empty());
    s.watch = vec![["b".into(), "a".into()]];
    let f = screen(&s).unwrap();
    assert!(f.screen_only);
    assert_eq!(f.links[0].status, "review-dependence");
    s.swap_justified = false;
    let f = screen(&s).unwrap();
    assert!(f.links[0].max_log_e.is_none());
    assert_eq!(f.links[0].status, "descriptive-only");
}
#[test]
fn distinguish_negative_null_and_context_only() {
    let mut s = panel(24);
    // High co-occurrence in the pooled population; no within-stratum contrast.
    for (i, [a, b]) in s.holdout.iter_mut().enumerate() {
        if i % 2 == 0 {
            a.changed.clear();
            a.context = "other".into();
            b.context = a.context.clone();
        }
        b.changed = a.changed.clone()
    }
    let f = screen(&s).unwrap();
    assert_eq!((f.links[0].ties, f.links[0].status), (24, "unresolved"));
    for [a, b] in &mut s.holdout {
        a.changed = vec!["a".into()];
        b.changed = vec!["b".into()];
    }
    let f = screen(&s).unwrap();
    assert_eq!(
        (f.links[0].discordant, f.links[0].status),
        (24, "review-dependence")
    );
    for (i, [a, b]) in s.holdout.iter_mut().enumerate() {
        if i % 2 == 0 {
            a.changed.push("b".into());
            b.changed.clear()
        }
    }
    let f = screen(&s).unwrap();
    assert_eq!(f.links[0].status, "unresolved");
}
#[test]
fn exposure_duplicates_unknown_and_degenerate_samples() {
    let mut s = panel(0);
    s.discovery[0].exposure = Exposure::Exposed;
    s.discovery.push(s.discovery[0].clone());
    let mut unknown = win("unknown", &["c", "d"]);
    unknown.exposure = Exposure::Unknown;
    let mut incomplete = win("partial", &["a", "d"]);
    incomplete.complete = false;
    s.discovery
        .extend([unknown, incomplete, win("silent", &[])]);
    let f = screen(&s).unwrap();
    assert_eq!(
        (f.signals, f.duplicates, f.excluded, f.exposed),
        (2, 1, 2, 1)
    );
    assert_eq!(f.links[0].status, "exposure-only");
    assert_eq!(f.links[0].silent_11_10_01_00, [0, 0, 0, 1]);
    s.discovery[1].changed.clear();
    assert_eq!(screen(&s).unwrap_err(), "AMBIGUOUS_UNIT");
}
#[test]
fn tied_silent_pairs_still_rule_out_exposure_only() {
    let mut q = panel(1);
    q.discovery[0].exposure = Exposure::Exposed;
    q.holdout[0][1].changed = vec!["a".into(), "b".into()];
    let f = screen(&q).unwrap();
    assert_eq!(
        (f.links[0].ties, f.links[0].holdout_joint, f.links[0].status),
        (1, 2, "unresolved")
    );
}

#[test]
fn a_broken_pair_invalidates_the_whole_test() {
    let mut s = panel(24);
    s.holdout[23][1].exposure = Exposure::Unknown;
    assert_eq!(screen(&s).unwrap_err(), "INVALID_HOLDOUT");
    s.holdout[23][1] = win("past", &[]);
    assert_eq!(screen(&s).unwrap_err(), "REUSED_UNIT");
    s.holdout[23][1] = win("l0", &["a", "b"]);
    assert_eq!(screen(&s).unwrap_err(), "REUSED_UNIT");
    s.holdout[23][1].context = "different".into();
    assert_eq!(screen(&s).unwrap_err(), "INVALID_HOLDOUT");
}
#[test]
fn capped_family_is_explicit_and_never_inflates_one_pair_into_a_group() {
    let mut s = panel(0);
    for i in 0..100 {
        s.discovery
            .push(win(&format!("d{i}"), &[&format!("x{i}"), &format!("y{i}")]))
    }
    let f = screen(&s).unwrap();
    assert!(f.truncated);
    assert_eq!(f.links.len(), 96);
    assert_eq!(f.repeated_groups.len(), 32);
    let mut one = panel(0);
    one.discovery[0].changed = (0..50_000).map(|i| format!("h{i}")).collect();
    let g = screen(&one).unwrap();
    assert_eq!(
        (
            g.signature_groups,
            g.links.len(),
            g.repeated_groups[0].members
        ),
        (1, 1, 50_000)
    );
}
#[test]
fn exact_fair_sign_crossing_all_prefixes() {
    // All 2^12 fair sign paths. Compare running log e against *integer* products.
    let n = 12;
    let mut count = 0;
    let mut s = panel(n);
    for path in 0..(1 << n) {
        let (mut x, mut y, mut d) = (1, 1, 2);
        let mut crosses = false;
        for (i, [a, b]) in s.holdout.iter_mut().enumerate() {
            a.changed = vec!["a".into()];
            b.changed.clear();
            if path & (1 << i) == 0 {
                a.changed.push("b".into());
                x *= 3
            } else {
                b.changed.push("b".into());
                y *= 3
            }
            d *= 2;
            crosses |= x + y > 20 * d;
        }
        let f = screen(&s).unwrap();
        assert_eq!(f.links[0].status == "review-dependence", crosses);
        count += usize::from(crosses);
    }
    println!("exact fair sign first passages: {count}/{}", 1 << n);
    assert!(count > 0 && count * 20 <= (1 << n));
}
