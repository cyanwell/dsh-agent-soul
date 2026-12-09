//! FFI 14 反馈 / 提 Issue 的合同测试。契约见 `UI-CONTRACT.md` §1.14。

mod common;

use common::*;
use soul_ffi::*;

const KEY: &str = "fake-EXAMPLE-provider-key-for-test-0001";

#[test]
fn feedback_draft_scrubs_and_builds_prefill_url() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    engine.set_api_key("deepseek".into(), KEY.into()).unwrap();
    let root = data_root(dir.path()).to_string_lossy().into_owned();

    // 参数
    let input = |title: &str, body: &str, diag: bool| FeedbackInput { category: FeedbackCategory::Bug, title: title.into(), body: body.into(), include_diagnostics: diag };
    assert!(matches!(engine.feedback_draft(input("  ", "x", false)), Err(SoulError::Invalid { field, .. }) if field == "title"));
    assert!(matches!(engine.feedback_draft(input(&"长".repeat(201), "x", false)), Err(SoulError::Invalid { field, .. }) if field == "title"));

    // 用户把 key、数据根路径、邮箱贴进了正文
    let body = format!("调用失败，key 是 {KEY}，日志在 {root}/logs/app.log，联系 someone@example.com");
    let d = engine.feedback_draft(input("回合卡住", &body, true)).unwrap();
    assert_eq!(d.title, "[Bug] 回合卡住");
    assert_eq!(d.labels, ["bug", "community-report"]);
    for leaked in [KEY, root.as_str(), "someone@example.com"] {
        assert!(!d.body.contains(leaked) && !d.prefill_url.clone().unwrap_or_default().contains(leaked), "{leaked} 泄漏：{}", d.body);
    }
    assert!(d.blocked_secrets >= 1 && d.redacted_privacy >= 2, "{d:?}");
    assert!(d.verified_clean && !d.truncated);
    let diag = d.diagnostics_markdown.clone().unwrap();
    assert!(diag.contains(&format!("FFI {FFI_API_VERSION}")) && diag.contains("host-test") && diag.contains("deepseek-official"), "{diag}");
    assert!(!diag.contains("api.deepseek.com"), "诊断里不放供应商地址：{diag}");
    assert!(d.body.contains("诊断信息"), "勾选诊断时接在正文后面");
    let url = d.prefill_url.unwrap();
    assert!(url.starts_with("https://github.com/cyanwell/dsh-agent-soul/issues/new?title=%5BBug%5D%20") && url.contains("&labels=bug%2Ccommunity-report"), "{url}");
    assert!(url.chars().count() <= 7000);

    // 不勾诊断
    let d = engine.feedback_draft(FeedbackInput { category: FeedbackCategory::Theme, title: "新主题".into(), body: "看看".into(), include_diagnostics: false }).unwrap();
    assert_eq!((d.title.as_str(), d.diagnostics_markdown.is_none(), d.body.as_str()), ("[Theme] 新主题", true, "看看"));
    assert_eq!(d.labels, ["theme", "community-report"]);
}
