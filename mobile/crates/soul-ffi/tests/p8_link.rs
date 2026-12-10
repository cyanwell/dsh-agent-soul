//! FFI 13 连接电脑的合同测试。契约见 `UI-CONTRACT.md` §1.13。
//!
//! 对面是本机随机端口上的模拟服务器，照电脑端 `src/chat/mobile.mjs` 的行为回应：
//! 配对码换 `Set-Cookie: as_chat=…`，凭证走 `X-Chat-Token`，未配对 401，排队满 429。
//! 不连 7310 / 7311 / 8898，不启动电脑端；凭证是带 FAKE/test 字样的假值。

mod common;
#[path = "../../soul-llm/tests/mock/mod.rs"]
mod mock;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use common::*;
use mock::{Captured, Reply, json_reply};
use serde_json::json;
use soul_ffi::*;

const TOKEN: &str = "FAKE-test-device-token-0123456789";

fn gate_code<T: std::fmt::Debug>(r: Result<T, SoulError>) -> String {
    match r {
        Err(SoulError::Gate { code, .. }) => code,
        other => panic!("应当是 Gate：{other:?}"),
    }
}

fn invalid_code<T: std::fmt::Debug>(r: Result<T, SoulError>) -> (String, String) {
    match r {
        Err(SoulError::Invalid { code, field, .. }) => (code, field),
        other => panic!("应当是 Invalid：{other:?}"),
    }
}

/// 模拟电脑端手机通道。
fn desktop(revoked: Arc<AtomicBool>) -> impl Fn(&Captured, usize) -> Reply + Send + Sync + 'static {
    move |c: &Captured, _| {
        let authed = c.header("x-chat-token") == Some(TOKEN) && !revoked.load(Ordering::SeqCst);
        let path = c.path.split('?').next().unwrap_or("");
        match (c.method.as_str(), path) {
            ("POST", "/api/pair") => {
                if c.json()["code"] == "123456" {
                    Reply::Status {
                        status: 200,
                        content_type: "application/json",
                        body: json!({"ok": true, "device": {"id": "a1b2c3d4e5f6", "label": c.json()["label"], "createdAt": "2026-12-09T00:00:00Z"}}).to_string().into_bytes(),
                        extra: vec![("Set-Cookie", format!("as_chat={TOKEN}; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000"))],
                    }
                } else {
                    json_reply(403, json!({"ok": false, "error": "PAIRING_FAILED", "hint": "配对失败：配对码不对、已过期或已用过。"}))
                }
            }
            (_, "/api/recent" | "/api/send") if !authed => json_reply(401, json!({"ok": false, "error": "PAIRING_REQUIRED", "hint": "这台设备还没配对。"})),
            ("GET", "/api/recent") => json_reply(200, json!({
                "ok": true, "session": "s_desktop0001", "via": "recent", "count": 2, "hasMore": true,
                "items": [
                    {"seq": 41, "t": 1796700000000u64, "type": "user", "text": "电脑上说的话", "truncated": false, "mine": true},
                    {"seq": 42, "t": 1796700001000u64, "type": "assistant", "text": "我在。", "truncated": false}
                ],
                "tail": {"truncatedHead": false, "badLines": 0, "bytes": 524288}
            })),
            ("POST", "/api/send") => {
                if c.json()["text"] == "队列满" {
                    json_reply(429, json!({"ok": false, "error": "QUEUE_FULL", "pending": 8, "limit": 8, "hint": "这条没有存"}))
                } else {
                    json_reply(200, json!({"ok": true, "stored": true, "turned": true, "turn": "queued", "pending": 1, "seq": 43, "session": "s_desktop0001"}))
                }
            }
            ("GET", "/api/status") => json_reply(200, json!({"ok": true, "service": "agent-soul mobile chat", "auth": {"mode": "pairing", "paired": authed}})),
            _ => json_reply(404, json!({"ok": false, "error": "NOT_FOUND"})),
        }
    }
}

#[test]
fn lan_pair_recent_send_revoke_unpair() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let revoked = Arc::new(AtomicBool::new(false));
    let srv = rt.block_on(mock::start(desktop(revoked.clone())));
    let addr = format!("127.0.0.1:{}", srv.port);
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true); // debug 构建：允许回环地址
    assert!(engine.info().ffi_api_version >= 13);

    // 没配对
    let s = engine.link_status();
    assert!(!s.paired && !s.needs_repair && s.kind.is_none());
    assert!(matches!(rt.block_on(engine.link_recent(None, None, 20)), Err(SoulError::NotConfigured { code, .. }) if code == "LINK_NOT_PAIRED"));

    // 参数：远程未实现、外网地址、坏地址、坏配对码
    let lan = |a: &str| LinkTarget { kind: LinkKind::Lan, address: a.into(), url: None, pin: None };
    assert_eq!(invalid_code(rt.block_on(engine.link_pair(LinkTarget { kind: LinkKind::Remote, address: addr.clone(), url: None, pin: None }, "123456".into()))).0, "LINK_REMOTE_NOT_IMPLEMENTED");
    assert_eq!(invalid_code(rt.block_on(engine.link_pair(lan("8.8.8.8:8898"), "123456".into()))), ("LINK_ADDRESS_NOT_LAN".into(), "address".into()));
    assert_eq!(invalid_code(rt.block_on(engine.link_pair(lan("pc.local:8898"), "123456".into()))).0, "LINK_ADDRESS_INVALID");
    assert_eq!(invalid_code(rt.block_on(engine.link_pair(lan(&addr), "12ab56".into()))).1, "code");
    assert_eq!(srv.count(), 0, "参数不对时一个请求都不发");

    // 配对码不对
    assert_eq!(gate_code(rt.block_on(engine.link_pair(lan(&addr), "000000".into()))), "PAIRING_FAILED");
    assert!(!engine.link_status().paired);

    // 配对成功
    let s = rt.block_on(engine.link_pair(lan(&addr), "123456".into())).unwrap();
    assert!(s.paired && s.plaintext && !s.needs_repair);
    assert_eq!((s.kind, s.address.as_deref(), s.device_id.as_deref()), (Some(LinkKind::Lan), Some(addr.as_str()), Some("a1b2c3d4e5f6")));
    let pair_req = srv.captured().into_iter().rfind(|c| c.path == "/api/pair").unwrap();
    assert!(pair_req.json()["label"].as_str().unwrap().contains("host-test"), "带上设备名");
    // 凭证不落明文：link.json 没有，secrets.bin 里只有密文
    let root = data_root(dir.path());
    let link_json = std::fs::read_to_string(root.join("config/link.json")).unwrap();
    assert!(!link_json.contains(TOKEN) && link_json.contains("a1b2c3d4e5f6"), "{link_json}");
    let secrets = std::fs::read_to_string(root.join("config/secrets.bin")).unwrap();
    assert!(secrets.contains("link:desktop") && !secrets.contains(TOKEN));
    assert!(!format!("{s:?}").contains(TOKEN), "状态里绝不带凭证");

    // 读、发
    let r = rt.block_on(engine.link_recent(Some(40), None, 20)).unwrap();
    assert_eq!((r.session.as_deref(), r.items.len(), r.has_more, r.truncated_head), (Some("s_desktop0001"), 2, true, false));
    assert_eq!((r.items[0].kind.as_str(), r.items[0].mine, r.items[1].text.as_str()), ("user", true, "我在。"));
    let recent_req = srv.captured().into_iter().rfind(|c| c.path.starts_with("/api/recent")).unwrap();
    assert!(recent_req.path.contains("limit=20") && recent_req.path.contains("after=40"), "{}", recent_req.path);
    assert_eq!(recent_req.header("x-chat-token"), Some(TOKEN), "凭证走 X-Chat-Token");
    assert_eq!(recent_req.header("origin"), None, "不带 Origin（电脑端的 CSRF 检查只拦带 Origin 的）");
    assert_eq!(recent_req.header("host"), Some(addr.as_str()), "Host 就是 IP:端口");
    let sent = rt.block_on(engine.link_send("  手机上说一句  ".into())).unwrap();
    assert_eq!((sent.stored, sent.turned, sent.turn.as_deref(), sent.seq, sent.pending), (true, true, Some("queued"), Some(43), Some(1)));
    assert_eq!(srv.captured().into_iter().rfind(|c| c.path == "/api/send").unwrap().json()["text"], "手机上说一句", "去掉首尾空白");
    assert_eq!(gate_code(rt.block_on(engine.link_send("队列满".into()))), "LINK_QUEUE_FULL");
    assert_eq!(invalid_code(rt.block_on(engine.link_send("   ".into()))).1, "text");
    let c = rt.block_on(engine.link_check()).unwrap();
    assert_eq!((c.reachable, c.service.as_deref(), c.paired), (true, Some("agent-soul mobile chat"), true));
    assert!(engine.link_status().last_ok_at.is_some());

    // 电脑端撤销了这台设备
    revoked.store(true, Ordering::SeqCst);
    assert_eq!(gate_code(rt.block_on(engine.link_recent(None, None, 20))), "LINK_UNPAIRED");
    let s = engine.link_status();
    assert!(s.paired && s.needs_repair, "{s:?}");
    assert!(std::fs::read_to_string(root.join("config/link.json")).unwrap().contains("\"needsRepair\": true"), "能写盘就把「要重配」落盘");

    // 取消配对：凭证和记录都清掉
    engine.link_unpair().unwrap();
    let s = engine.link_status();
    assert!(!s.paired && !s.needs_repair && s.last_error.is_none());
    assert!(!root.join("config/link.json").exists());
    assert!(!std::fs::read_to_string(root.join("config/secrets.bin")).unwrap().contains("link:desktop"));
    engine.link_unpair().unwrap();

    // 连不上：配对时报网络错误；已配对时 check 报 reachable=false
    let closed = format!("127.0.0.1:{}", mock::closed_port());
    assert!(matches!(rt.block_on(engine.link_pair(lan(&closed), "123456".into())), Err(SoulError::Network { .. })));
}

/// 整体只读：配对、取消配对拒绝；本地记录照读。
#[test]
fn read_only_rejects_pair_and_unpair() {
    let dir = tempfile::tempdir().unwrap();
    drop(open(dir.path(), true));
    let root = data_root(dir.path());
    let _other = soul_core::fsx::SingleWriterLock::acquire(&root.join(".lock"), "另一个进程", "t").unwrap();
    let (ro, _e) = open(dir.path(), true);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let t = LinkTarget { kind: LinkKind::Lan, address: "192.168.1.20:8898".into(), url: None, pin: None };
    assert!(matches!(rt.block_on(ro.link_pair(t, "123456".into())), Err(SoulError::ReadOnly { .. })));
    assert!(matches!(ro.link_unpair(), Err(SoulError::ReadOnly { .. })));
    assert!(!ro.link_status().paired);
}
