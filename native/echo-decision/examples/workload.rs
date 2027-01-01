//! Reproducible operation counts. Times are host-local descriptive observations.
//! Run with cargo run --release --example workload --locked
use echo_decision::{discovery::*, evidence::*, Stamp};
use serde_json::{json, Value};
use std::time::Instant;

fn live(s: &str) -> Root {
    Root {
        id: s.into(),
        revision: 1,
        state: RootState::Live,
        tokens: 12,
    }
}
fn r(s: &str) -> Ref {
    Ref {
        id: s.into(),
        revision: 1,
    }
}
fn retire(s: &str) -> Root {
    Root {
        id: s.into(),
        revision: 2,
        state: RootState::Retired,
        tokens: 0,
    }
}
fn timed<T>(job: impl FnOnce() -> T) -> (T, u64) {
    let t = Instant::now();
    let result = job();
    (result, t.elapsed().as_micros() as u64)
}
fn work(n: usize) -> Value {
    let mut b = Book {
        roots: vec![live("global"), live("sector")],
        claims: vec![],
    };
    for i in 0..n {
        let key = format!("leaf.{i}");
        b.roots.push(live(&key));
        let mut p = vec![r("global"), r(&key)];
        if i < 500 {
            p.push(r("sector"))
        }
        let mut positive = vec![p];
        if (250..500).contains(&i) {
            positive.push(vec![r(&key), r("global")])
        }
        b.claims.push(Claim {
            id: format!("task.{i}"),
            closed: true,
            positive,
            negative: vec![],
        });
    }
    let (mut idx, init) = timed(|| Index::new(&b).unwrap());
    // 101 different leaves outside sector, first timed after construction.
    let mut latencies = vec![];
    for k in 1000..1101 {
        let change = retire(&format!("leaf.{k}"));
        let (result, time) = timed(|| idx.change(std::slice::from_ref(&change)).unwrap());
        assert_eq!((result.recheck, result.state_changes), (1, 1));
        b.roots[k + 2] = change;
        latencies.push(time)
    }
    latencies.sort();
    let patch = [retire("sector")];
    let (sector, mid) = timed(|| idx.change(&patch).unwrap());
    assert_eq!(
        (
            sector.recheck,
            sector.state_changes,
            sector.same_state_recost
        ),
        (500, 250, 250)
    );
    b.roots[1] = patch[0].clone();
    let (full, full_time) = timed(|| Index::new(&b).unwrap());
    for c in &b.claims {
        assert_eq!(idx.state(&c.id), full.state(&c.id))
    }
    drop(full);
    let (all, high) = timed(|| idx.change(&[retire("global")]).unwrap());
    assert_eq!((all.recheck, all.state_changes), (n, n - 351));
    for c in &b.claims {
        assert_eq!(idx.state(&c.id), Some(State::Unknown))
    }
    json!({"tasks":n,"roots":b.roots.len(),"buildUs":init,
      "leaves":{"changes":101,"visitedPerUpdate":1,"medianUs":latencies[50],"p95Us":latencies[95]},
      "sector":{"visited":sector.recheck,"changed":sector.state_changes,"recost":sector.same_state_recost,"microseconds":mid},
      "fullRebuildUs":full_time,"statesEqual":n,
      "global":{"visited":all.recheck,"changed":all.state_changes,"recost":all.same_state_recost,"microseconds":high}})
}
fn screen_size(n: usize) -> Value {
    let w = Window {
        unit: "u".into(),
        context: "c".into(),
        exposure: Exposure::Silent,
        complete: true,
        changed: (0..n).map(|x| format!("signal.{x}")).collect(),
    };
    let s = Screen {
        stamp: Stamp {
            scope: "synthetic".into(),
            epoch: 4,
            policy: "frozen".into(),
        },
        watch: vec![],
        discovery: vec![w],
        holdout: vec![],
        swap_justified: false,
    };
    let (f, t) = timed(|| screen(&s).unwrap());
    assert_eq!(f.signature_groups, 1);
    assert_eq!(f.links.len(), 1);
    assert_eq!(f.links[0].status, "descriptive-only");
    json!({"signals":n,"naivePairs":(n as u64)*(n as u64-1)/2,
           "signatures":f.signature_groups,"representatives":f.links.len(),"microseconds":t})
}
fn main() {
    let runs: Vec<_> = (0..3).map(|_| work(50_000)).collect();
    let signals = screen_size(50_000);
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "profile":if cfg!(debug_assertions){"debug"}else{"release"},
            "arch":std::env::consts::ARCH,"os":std::env::consts::OS,
            "runs":runs,"oneIdenticalHistory":signals
        }))
        .unwrap()
    );
}
