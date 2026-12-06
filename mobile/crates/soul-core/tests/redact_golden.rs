//! 写前脱敏与仓库原版逐字一致：标准答案由 `_audit/redact-golden.mjs` 用 node 直接跑
//! `src/security/audience-policy.mjs` 的 `redactBeforePersist` 生成（DESIGN.md §2.4）。

#[derive(serde::Deserialize)]
struct Case {
    input: String,
    output: String,
}

#[test]
fn matches_repo_js_exactly() {
    let cases: Vec<Case> = serde_json::from_str(include_str!("fixtures/redact_golden.json")).unwrap();
    assert!(cases.len() >= 30, "样例太少");
    let mut failures = Vec::new();
    for c in &cases {
        let got = soul_core::redact::redact_before_persist(&c.input);
        if got != c.output {
            failures.push(format!("输入 {:?}\n  期望 {:?}\n  实得 {:?}", c.input, c.output, got));
        }
    }
    assert!(failures.is_empty(), "{} 条与仓库不一致：\n{}", failures.len(), failures.join("\n"));
}
