//! 实网联调：手机端记忆同步（FFI 15）对接一个**真的**电脑端手机通道（`feat/v26-memory-sync` 的 `src/chat/memsync*.mjs`）。
//! 平时不跑，只在本机手动跑。
//!
//! ```text
//! # 1. 在临时目录里用电脑端源码起一个手机通道（accept=both，账本里先放几条），拿到端口和 6 位配对码；
//! # 2. 本测试：
//! $env:SOUL_TEST_DESKTOP_ADDR = '192.168.x.x:18899'
//! $env:SOUL_TEST_DESKTOP_CODE = '123456'
//! cargo test -p soul-ffi --test live_memsync_desktop -- --ignored --nocapture
//! ```

mod common;

use common::*;
use soul_ffi::*;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("先设置环境变量 {name}")).trim().to_string()
}

fn draft(text: &str, audience: Option<&str>) -> LedgerDraft {
    LedgerDraft {
        entry_type: "fact".into(),
        text: text.into(),
        ledger_ref: None,
        feel: None,
        actor_uuid: "33333333-3333-4333-8333-333333333333".into(),
        audience: audience.map(str::to_string),
        scene: None,
    }
}

#[test]
#[ignore = "实网联调：需要本机起一个电脑端手机通道，见文件头"]
fn live_memsync_roundtrip_with_real_desktop() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let addr = env("SOUL_TEST_DESKTOP_ADDR");
    let code = env("SOUL_TEST_DESKTOP_CODE");
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    println!("手机实例：{}", engine.memory_sync_status().instance_id);

    // 配对 + 手机自己的两条（一条群里说的，不该推）
    let st = rt.block_on(engine.link_pair(LinkTarget { kind: LinkKind::Lan, address: addr, url: None, pin: None }, code)).expect("配对");
    assert!(st.paired);
    let tag = format!("{:x}", std::process::id());
    engine.ledger_append(draft(&format!("手机联调记下：明天带伞 #{tag}"), None)).unwrap();
    engine.ledger_append(draft(&format!("手机群里说的 #{tag}"), Some("group:test-group"))).unwrap();

    // 默认关 → 打开双向
    assert_eq!(engine.memory_sync_status().mode, MemorySyncMode::Off);
    engine.set_memory_sync_mode(MemorySyncMode::Both).unwrap();

    // 预览：不写
    let p = rt.block_on(engine.memory_sync_preview()).expect("预览");
    println!("预览：电脑允许 {:?}；拉 {:?}；推 {:?}", p.desktop_accept, p.pull.as_ref().map(|x| (x.rows, x.filtered, x.skipped.iter().map(|s| s.reason.clone()).collect::<Vec<_>>())), p.push.as_ref().map(|x| (x.rows, x.filtered)));
    assert_eq!(p.desktop_accept, MemorySyncMode::Both);
    let pull = p.pull.expect("应该有拉的方向");
    assert!(pull.rows >= 3, "电脑上至少 3 条能拉（fact、gain、loss）");
    // 带 key 的那条：真实电脑端写账本时就已脱敏成 sk-***，导出里不会有明文；手机这边的 SECRET 拦截在 p10 用模拟电脑测（这里只断言明文不进手机）
    let push = p.push.expect("应该有推的方向");
    assert!(push.rows >= 1 && push.filtered >= 1, "群里那条被过滤");

    // 执行
    let r = rt.block_on(engine.memory_sync_run(10)).expect("同步");
    println!("第一次同步：{r:?}");
    let s = engine.memory_sync_status();
    println!("状态：拉进 {} 推出 {}，对端 {:?}", s.pulled_total, s.pushed_total, s.peer_instance_id);
    assert!(s.pulled_total >= 3 && s.pushed_total >= 1);

    // 再来一次：幂等，什么都不新增
    let r2 = rt.block_on(engine.memory_sync_run(10)).expect("第二次同步");
    println!("第二次同步：{r2:?}");
    let s2 = engine.memory_sync_status();
    assert_eq!((s2.pulled_total, s2.pushed_total), (s.pulled_total, s.pushed_total), "重跑不应新增");

    // 手机账本里拉进来的行带来源
    let page = engine.ledger_page(LedgerQuery { after_row: 0, limit: 500, entry_type: None, keyword: None }).unwrap();
    let imported: Vec<_> = page.entries.iter().filter(|e| e.imported).collect();
    println!("手机账本：共 {} 行，其中导入 {} 行；导入样例：{:?}", page.entries.len(), imported.len(), imported.iter().take(2).map(|e| (&e.text, &e.origin)).collect::<Vec<_>>());
    assert!(imported.len() >= 3);
    assert!(imported.iter().all(|e| e.origin.is_some()), "导入的行要标来源");
    assert!(!page.entries.iter().any(|e| e.text.contains("sk-test-FAKE-EXAMPLE")), "带 key 的那条不能进手机");

    // 电脑端收到的行由联调脚本另外核对（读电脑端账本）
}
