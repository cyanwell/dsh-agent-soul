//! 实网测试：用手机端真正的客户端（[`LanLink`]）去连一个**真的**电脑端「手机通道」（`src/chat/mobile.mjs`）。
//! 平时不跑，只在本机手动跑，用来确认和某个电脑端版本（比如 2.6.0）的协议还对得上。
//!
//! ```text
//! # 1. 在一个临时目录里单独起电脑端的手机通道（不要用 8898，不要碰真实数据目录）：
//! #    $env:AGENT_SOUL_HOME = '<临时目录>'; node src/chat/mobile.mjs --port 18898
//! #    控制台会打印 6 位配对码
//! # 2. 本测试：
//! $env:SOUL_TEST_DESKTOP_ADDR = '192.168.x.x:18898'   # 局域网私有地址；127.0.0.1 也行（测试允许回环）
//! $env:SOUL_TEST_DESKTOP_CODE = '123456'
//! cargo test -p soul-llm --test live_desktop_link -- --ignored --nocapture
//! ```
//!
//! 走完：配对 → 状态（已配对）→ 读最近消息 → 发一条 → 再读能看到它 → 带假凭证访问被拒。凭证不打印。

use soul_llm::link::{DesktopLink, LanLink, parse_lan_address};
use tokio_util::sync::CancellationToken;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("先设置环境变量 {name}")).trim().to_string()
}

#[tokio::test]
#[ignore = "实网测试：需要本机起一个电脑端手机通道，见文件头"]
async fn live_desktop_link_roundtrip() {
    let addr = parse_lan_address(&env("SOUL_TEST_DESKTOP_ADDR"), true).expect("地址要是局域网 IP:端口");
    let code = env("SOUL_TEST_DESKTOP_CODE");
    let link = LanLink::new(addr).unwrap();
    let cancel = CancellationToken::new();

    // 配对前：连得上，但不算配对
    let h0 = link.health(None, &cancel).await.expect("连得上电脑端");
    println!("配对前 /api/status：service={:?} paired={}", h0.service, h0.paired);
    assert!(!h0.paired);

    // 配对
    let paired = link.pair(&code, "AgentSoul 手机 · 实网联调", &cancel).await.expect("配对成功");
    println!("配对成功：device_id={:?} label={:?}（凭证 {} 字节，不打印）", paired.device_id, paired.device_label, paired.token.len());
    assert!(!paired.token.is_empty());
    let token = paired.token.as_str();

    let h1 = link.health(Some(token), &cancel).await.unwrap();
    println!("配对后 /api/status：paired={}", h1.paired);
    assert!(h1.paired, "带上凭证后电脑端应认这台设备");

    // 读最近消息
    let before = link.recent(token, None, None, 20, &cancel).await.expect("读最近消息");
    let n0 = before.get("items").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
    println!("最近消息 {n0} 条；返回的键：{:?}", before.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()));

    // 发一条，再读
    let text = format!("手机端实网联调 {}", std::process::id());
    let sent = link.send(token, &text, &cancel).await.expect("发送");
    println!("发送返回的键：{:?}", sent.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()));
    let mut seen = false;
    for _ in 0..20 {
        let page = link.recent(token, None, None, 50, &cancel).await.unwrap();
        if page.to_string().contains(&text) {
            seen = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    assert!(seen, "发出去的那条应该能在最近消息里读到");

    // 假凭证：必须被拒
    let bad = link.recent("test-FAKE-EXAMPLE-token", None, None, 5, &cancel).await;
    println!("假凭证读最近消息：{}", if bad.is_err() { "被拒（对）" } else { "居然放行了" });
    assert!(bad.is_err(), "假凭证不该读到东西");
}
