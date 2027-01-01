// Compile exactly these requests for both the standalone and the mobile host.
// Function signatures and result assertions support either locked serde version.
#[test]
fn seven_cross_host_receipts() {
    let cases: [(&str, &[u8]); 7] = [
        ("bounds", include_bytes!("../fixtures/bounds.json")),
        ("shared", include_bytes!("../fixtures/shared.json")),
        ("withdraw", include_bytes!("../fixtures/withdraw.json")),
        ("gaps", include_bytes!("../fixtures/gaps.json")),
        ("screen", include_bytes!("../fixtures/screen.json")),
        ("regret", include_bytes!("../fixtures/regret.json")),
        ("adaptive", include_bytes!("../fixtures/adaptive.json")),
    ];
    for (name, blob) in cases {
        let bytes = review_json(blob);
        let result: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(result["schema"], "echo-decision/1");
        assert_eq!(result["ok"], true, "{name} {result}");
        assert_eq!(result["shadow"], true);
        for k in ["applied", "automaticDelivery", "grantsPermission"] {
            assert_eq!(result[k], false);
        }
        let r = &result["report"];
        match name {
            "shared" => {
                assert_eq!(r["lineage"][0]["necessaryForBoth"], 1);
                assert_eq!(r["lineage"][1]["necessaryForBoth"], 0);
            }
            "withdraw" => {
                assert_eq!(r["stateChanges"], 2);
                assert_eq!(r["sameStateRecost"], 1);
                assert_eq!(r["invalidatePlan"], true);
            }
            "gaps" => {
                assert_eq!(r["possibleGain"], 8);
                assert_eq!(r["singletonSum"], 0);
                assert_eq!(r["conditionalOnly"], true);
            }
            "screen" => {
                assert_eq!(r["links"][0]["status"], "review-dependence");
                assert_eq!(r["screenOnly"], true);
            }
            "regret" => {
                assert_eq!(r["minimaxRegret"]["action"], "both");
                assert_eq!(r["optimalRegion"]["fromPpm"]["numerator"], 80000);
            }
            "adaptive" => {
                assert_eq!(r["minimaxRegret"]["kind"], "read");
                assert_eq!(r["policyCount"], 74);
            }
            "bounds" => {
                assert_eq!(r["status"], "common-optimum-in-menu");
                assert_eq!(r["regretUpper"], 0.0);
            }
            _ => unreachable!(),
        }
        println!("validated {name}");
    }
}
