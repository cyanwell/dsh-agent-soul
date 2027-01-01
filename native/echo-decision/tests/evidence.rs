use echo_decision::evidence::*;
use echo_decision::*;
use serde_json::{json, Value};

fn root(id: &str, revision: u64, state: RootState) -> Root {
    Root {
        id: id.into(),
        revision,
        state,
        tokens: 4,
    }
}
fn r(id: &str) -> Ref {
    Ref {
        id: id.into(),
        revision: 1,
    }
}
fn book() -> Book {
    Book {
        roots: ["x", "y", "z", "v"]
            .into_iter()
            .map(|k| root(k, 1, RootState::Live))
            .collect(),
        claims: vec![
            Claim {
                id: "a".into(),
                closed: true,
                positive: vec![vec![r("x"), r("y")]],
                negative: vec![],
            },
            Claim {
                id: "b".into(),
                closed: true,
                positive: vec![vec![r("x")], vec![r("z")]],
                negative: vec![],
            },
            Claim {
                id: "c".into(),
                closed: true,
                positive: vec![vec![r("v")]],
                negative: vec![],
            },
            Claim {
                id: "d".into(),
                closed: true,
                positive: vec![vec![r("x"), r("v")]],
                negative: vec![],
            },
        ],
    }
}
#[test]
fn shared_is_required_only_on_every_current_path() {
    let mut idx = Index::new(&book()).unwrap();
    let pair = |a: &str, b: &str| [a.into(), b.into()];
    let x = idx.shared(&pair("a", "d")).unwrap();
    assert_eq!(
        (x.status, x.necessary_for_both, x.examples),
        ("shared-required-root", 1, vec![r("x")])
    );
    let y = idx.shared(&pair("a", "b")).unwrap();
    assert_eq!(
        (y.status, y.common, y.necessary_for_both),
        ("shared-optional-root", 1, 0)
    );
    assert_eq!(
        idx.shared(&pair("c", "b")).unwrap().status,
        "no-shared-live-root-in-snapshot"
    );
    let diff = idx.change(&[root("z", 2, RootState::Retired)]).unwrap();
    assert_eq!(
        (diff.recheck, diff.state_changes, diff.same_state_recost),
        (1, 0, 1)
    );
    assert_eq!(idx.shared(&pair("a", "b")).unwrap().necessary_for_both, 1);
    let diff = idx.change(&[root("x", 2, RootState::Live)]).unwrap();
    assert_eq!(
        (diff.recheck, diff.state_changes, diff.same_state_recost),
        (3, 3, 0)
    );
    assert_eq!(idx.shared(&pair("a", "b")).unwrap().status, "unresolved");
    assert_eq!(idx.state("c"), Some(State::Supported));
}
#[test]
fn atomic_revisions_and_no_revival() {
    let mut idx = Index::new(&book()).unwrap();
    for bad in [
        root("y", 1, RootState::Pending),
        root("w", 2, RootState::Live),
        root("x", 3, RootState::Pending),
    ] {
        assert!(idx
            .change(&[root("x", 2, RootState::Pending), bad])
            .is_err());
        assert_eq!(idx.state("a"), Some(State::Supported));
    }
    idx.change(&[root("x", 2, RootState::Retired)]).unwrap();
    assert_eq!(
        idx.change(&[root("x", 3, RootState::Live)]).unwrap_err(),
        "RETIRED_ID"
    );
    for v in 2..102 {
        idx.change(&[root("v", v, RootState::Live)]).unwrap();
        assert_eq!(idx.state("a"), Some(State::Unknown));
        assert_eq!(idx.state("b"), Some(State::Supported));
    }
}
#[test]
fn signed_support_all_status_and_revision_combinations() {
    // Independent oracle: live sets are guaranteed, everything but retired is possible.
    let codes = [
        (RootState::Live, 1),
        (RootState::Pending, 1),
        (RootState::Retired, 1),
        (RootState::Denied, 1),
        (RootState::Live, 2),
    ];
    for seed in 0..625 {
        let mut b = book();
        for (i, x) in b.roots.iter_mut().enumerate() {
            (x.state, x.revision) = codes[(seed / 5_usize.pow(i as u32)) % 5];
        }
        for closed in [true, false] {
            b.claims[0] = Claim {
                id: "a".into(),
                closed,
                positive: vec![vec![r("x"), r("y")], vec![r("z")]],
                negative: vec![vec![r("x"), r("v")]],
            };
            let yes = |i: usize| b.roots[i].state == RootState::Live && b.roots[i].revision == 1;
            let maybe = |i: usize| b.roots[i].state != RootState::Retired;
            let p = (yes(0) && yes(1)) || yes(2);
            let n = yes(0) && yes(3);
            let result = if p && n {
                State::Conflict
            } else if closed && p && !(maybe(0) && maybe(3)) {
                State::Supported
            } else if closed && n && !((maybe(0) && maybe(1)) || maybe(2)) {
                State::Refuted
            } else {
                State::Unknown
            };
            assert_eq!(
                Index::new(&b).unwrap().state("a"),
                Some(result),
                "case {seed}, {closed}"
            );
        }
    }
}
#[test]
fn delta_and_full_rebuild_agree() {
    let choices = [
        RootState::Live,
        RootState::Pending,
        RootState::Retired,
        RootState::Denied,
    ];
    for mask in 0..625 {
        let mut b = book();
        let mut idx = Index::new(&b).unwrap();
        let mut edits = vec![];
        for (pos, x) in b.roots.iter_mut().enumerate() {
            let digit = mask / 5_usize.pow(pos as u32) % 5;
            if digit == 0 {
                continue;
            }
            x.state = choices[digit - 1];
            x.revision = 2;
            edits.push(x.clone());
        }
        let d = idx.change(&edits).unwrap();
        assert_eq!(d.invalidate_plan, !edits.is_empty());
        let all = Index::new(&b).unwrap();
        for claim in &b.claims {
            assert_eq!(idx.state(&claim.id), all.state(&claim.id))
        }
    }
}
fn call(input: &Value) -> Value {
    let req = json!({"schema":SCHEMA,"request":{"op":"impact","input":input}});
    let out: Value =
        serde_json::from_slice(&review_json(&serde_json::to_vec(&req).unwrap())).unwrap();
    for k in ["grantsPermission", "automaticDelivery", "applied"] {
        assert_eq!(out[k], false)
    }
    assert_eq!(out["shadow"], true);
    out
}
#[test]
fn boundary_checks_are_fail_closed() {
    let mut input = json!({"stamp":{"scope":"s","epoch":2,"policy":"p1"},"book":book(),
        "changes":[],"inspect":[["a","b"]],"structureChanged":false});
    assert_eq!(
        call(&input)["report"]["lineage"][0]["status"],
        "shared-optional-root"
    );
    input["structureChanged"] = json!(true);
    assert_eq!(call(&input)["error"], "REBUILD_REQUIRED");
    input["structureChanged"] = json!(false);
    for (loc, value) in [
        ("/stamp/epoch", json!(9_007_199_254_740_992_u64)),
        ("/stamp/epoch", json!(0)),
        ("/stamp/policy", json!("private text")),
        ("/book/roots/1/id", json!("x")),
        ("/book/claims/1/positive/0", json!([])),
        ("/book/claims/0/positive/0/0/revision", json!(2)),
        ("/book/roots/0/tokens", json!(0)),
        ("/book/claims/0/positive/0/0/id", json!("missing")),
    ] {
        let mut mutated = input.clone();
        *mutated.pointer_mut(loc).unwrap() = value;
        assert_eq!(call(&mutated)["ok"], false, "{loc}");
    }
    input["text"] = json!("no-private-echo");
    assert_eq!(call(&input)["error"], "INVALID_REQUEST");
    assert!(!call(&input).to_string().contains("no-private-echo"));
    let buf = vec![b' '; MAX_BYTES + 2];
    let mut out = vec![];
    review_stream(&buf[..], &mut out).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&out).unwrap()["error"],
        "BYTE_LIMIT"
    );
}
