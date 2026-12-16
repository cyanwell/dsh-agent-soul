//! FFI 15 记忆同步与独立的合同测试。契约见 `UI-CONTRACT.md` §1.15，协议见 `MEMSYNC-PROTOCOL.md`。
//!
//! 对面是本机随机端口上的**模拟电脑端**：配对照 p8 的模拟，`/api/memory/status|export|import` 照协议第 5 节，
//! 账本这一侧直接用 soul-core 的 `export_sync_page` / `import_sync_page` 跑在另一个临时数据根上。
//! 不连 7310 / 7311 / 8898，不启动电脑端；凭证、key 都是带 FAKE / test / EXAMPLE 字样的假值。

mod common;
#[path = "../../soul-llm/tests/mock/mod.rs"]
mod mock;

use std::sync::{Arc, Mutex};

use common::*;
use mock::{Captured, Reply, json_reply};
use serde_json::{Value, json};
use soul_core::ledger::{AppendRequest, Ledger, parse_sync_page};
use soul_core::memsync::{FORMAT, SyncOrigin, SyncPage};
use soul_ffi::*;

const TOKEN: &str = "FAKE-test-device-token-memsync-0001";
/// 手机密钥柜里的一个 key：电脑端的某行带着它，手机收的时候要拦下（SECRET）。
const KEY: &str = "fake-EXAMPLE-provider-key-for-test-0002";
const WRITER: &str = "22222222-2222-4222-8222-222222222222";
/// 模拟电脑一页最多扫几行（协议允许电脑端按字节提前结束一页，这里用小页把分页走出来）。
const DESK_PAGE: usize = 4;

fn gate_code<T: std::fmt::Debug>(r: Result<T, SoulError>) -> String {
    match r {
        Err(SoulError::Gate { code, .. }) => code,
        other => panic!("应当是 Gate：{other:?}"),
    }
}

/// 模拟电脑端的状态。
struct Desk {
    ledger: Mutex<Ledger>,
    id: Mutex<String>,
    accept: Mutex<&'static str>,
    /// 模拟账本被替换（重装、还原）：status 和页头报这个首行指纹。
    frh_override: Mutex<Option<String>>,
    /// 收到的进度：(手机实例 ID, lastRow, rows, firstRowHash)。
    received: Mutex<Option<(String, u64, u64, String)>>,
    /// 推送时电脑端认为手机的账本换了。
    refuse_origin: Mutex<bool>,
}

impl Desk {
    /// 空账本的模拟电脑。
    fn at(dir: &std::path::Path, accept: &'static str) -> Arc<Self> {
        Arc::new(Desk {
            ledger: Mutex::new(Ledger::open(&dir.join("02-墨"), &dir.join("import-batches.jsonl")).unwrap()),
            id: Mutex::new("d".repeat(32)),
            accept: Mutex::new(accept),
            frh_override: Mutex::new(None),
            received: Mutex::new(None),
            refuse_origin: Mutex::new(false),
        })
    }

    fn frh(&self) -> String {
        self.frh_override.lock().unwrap().clone().unwrap_or_else(|| self.ledger.lock().unwrap().first_row_hash())
    }

    fn add(&self, ty: &str, text: &str, f: impl FnOnce(&mut AppendRequest)) -> u64 {
        let mut r = AppendRequest { entry_type: ty.into(), text: text.into(), session_id: Some(WRITER.into()), ..Default::default() };
        f(&mut r);
        self.ledger.lock().unwrap().append(r).unwrap().row_id
    }
}

fn query(path: &str, key: &str) -> Option<String> {
    let q = path.split_once('?')?.1;
    q.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v.to_string()))
}

fn err_reply(status: u16, code: &str) -> Reply {
    json_reply(status, json!({"ok": false, "error": code, "hint": format!("模拟电脑端：{code}")}))
}

fn desktop(d: Arc<Desk>) -> impl Fn(&Captured, usize) -> Reply + Send + Sync + 'static {
    move |c: &Captured, _| {
        let path = c.path.split('?').next().unwrap_or("");
        if (c.method.as_str(), path) == ("POST", "/api/pair") {
            return if c.json()["code"] == "123456" {
                Reply::Status {
                    status: 200,
                    content_type: "application/json",
                    body: json!({"ok": true, "device": {"id": "a1b2c3d4e5f6", "label": c.json()["label"]}}).to_string().into_bytes(),
                    extra: vec![("Set-Cookie", format!("as_chat={TOKEN}; Path=/; HttpOnly; SameSite=Strict"))],
                }
            } else {
                err_reply(403, "PAIRING_FAILED")
            };
        }
        if c.header("x-chat-token") != Some(TOKEN) {
            return err_reply(401, "PAIRING_REQUIRED");
        }
        let accept = *d.accept.lock().unwrap();
        let id = d.id.lock().unwrap().clone();
        match (c.method.as_str(), path) {
            ("GET", "/api/memory/status") => {
                let phone = query(&c.path, "instance").unwrap_or_default();
                let received = d.received.lock().unwrap().clone().filter(|r| r.0 == phone).map(|r| json!({"lastRow": r.1, "rows": r.2, "firstRowHash": r.3}));
                json_reply(200, json!({"ok": true, "format": FORMAT, "instanceId": id, "label": "测试电脑", "accept": accept, "firstRowHash": d.frh(), "received": received}))
            }
            ("GET", "/api/memory/export") => {
                if !matches!(accept, "pull" | "both") {
                    return err_reply(403, "MEMSYNC_DISABLED");
                }
                let after: u64 = query(&c.path, "after").and_then(|v| v.parse().ok()).unwrap_or(0);
                let limit: usize = query(&c.path, "limit").and_then(|v| v.parse().ok()).unwrap_or(200);
                let origin = SyncOrigin { instance_id: id, kind: "desktop".into(), label: Some("测试电脑".into()), first_row_hash: String::new() };
                let mut page = d.ledger.lock().unwrap().export_sync_page(after, limit.min(DESK_PAGE), 0, &[], &origin);
                page.origin.first_row_hash = d.frh();
                Reply::Status { status: 200, content_type: "application/json", body: serde_json::to_vec(&page).unwrap(), extra: vec![] }
            }
            ("POST", "/api/memory/import") => {
                if !matches!(accept, "push" | "both") {
                    return err_reply(403, "MEMSYNC_DISABLED");
                }
                if c.header("origin").is_some() {
                    return err_reply(403, "CROSS_ORIGIN");
                }
                if *d.refuse_origin.lock().unwrap() {
                    return err_reply(409, "MEMSYNC_ORIGIN_CHANGED");
                }
                let page: SyncPage = match parse_sync_page(&c.body) {
                    Ok(p) => p,
                    Err(_) => return err_reply(400, "MEMSYNC_BAD_PAGE"),
                };
                let mut rec = d.received.lock().unwrap();
                if rec.as_ref().is_some_and(|r| r.0 != page.origin.instance_id) {
                    return err_reply(403, "MEMSYNC_INSTANCE_MISMATCH");
                }
                let rep = match d.ledger.lock().unwrap().import_sync_page(&c.body, &page, &id, &[]) {
                    Ok(r) => r,
                    Err(e) if e.code == "MEMSYNC_SELF_LOOP" => return err_reply(409, e.code),
                    Err(e) => return err_reply(400, e.code),
                };
                let prev = rec.as_ref().map(|r| (r.1, r.2)).unwrap_or((0, 0));
                *rec = Some((page.origin.instance_id.clone(), prev.0.max(page.next), prev.1 + rep.imported, page.origin.first_row_hash.clone()));
                json_reply(200, serde_json::to_value(&rep).unwrap())
            }
            _ => err_reply(404, "NOT_FOUND"),
        }
    }
}

fn imports(srv: &mock::Mock) -> Vec<Value> {
    srv.captured().into_iter().filter(|c| c.path == "/api/memory/import").map(|c| c.json()).collect()
}

#[test]
fn memsync_pull_push_resume_origin_and_labels() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    // —— 模拟电脑：8 行，其中 persona、group 过滤，第 4 行带着手机密钥柜里的 key ——
    let ddir = tempfile::tempdir().unwrap();
    let d = Desk::at(ddir.path(), "off");
    d.add("fact", "电脑记下：周末去爬山", |_| {}); // 1
    d.add("gain", "电脑的收获：学会了番茄炒蛋", |r| r.reference = Some("墨:1".into())); // 2
    d.add("persona", "电脑的人格条目", |_| {}); // 3 过滤
    d.add("fact", &format!("电脑上贴过一个 key：{KEY}"), |_| {}); // 4 手机收时拦下
    d.add("fact", "电脑上的第五条", |_| {}); // 5
    d.add("loss", "电脑上的损失", |_| {}); // 6
    d.add("fact", "群里说的", |r| r.group_id = Some("group:test-group".into())); // 7 过滤
    d.add("fact", "电脑上的第八条", |_| {}); // 8
    let srv = rt.block_on(mock::start(desktop(d.clone())));
    let addr = format!("127.0.0.1:{}", srv.port);

    let dir = tempfile::tempdir().unwrap();
    let root = data_root(dir.path());
    let (engine, _e) = open(dir.path(), true);
    assert!(engine.info().ffi_api_version >= 15);

    // —— 本地状态：默认关；实例 ID 32 位十六进制，落在 config/instance.json ——
    let s = engine.memory_sync_status();
    assert_eq!((s.mode, s.pulled_total, s.pushed_total, s.peer_instance_id.as_deref()), (MemorySyncMode::Off, 0, 0, None));
    let me = s.instance_id.clone();
    assert!(me.len() == 32 && me.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()), "{me}");
    assert!(std::fs::read_to_string(root.join("config/instance.json")).unwrap().contains(&me));
    assert_eq!(engine.memory_sync_status().instance_id, me, "实例 ID 不变");

    // —— 模式 Off：执行、预演都报 MEMSYNC_DISABLED（一个请求都不发）；没配对报 LINK_NOT_PAIRED ——
    assert_eq!(gate_code(rt.block_on(engine.memory_sync_run(5))), "MEMSYNC_DISABLED");
    assert_eq!(gate_code(rt.block_on(engine.memory_sync_preview())), "MEMSYNC_DISABLED");
    assert_eq!(engine.set_memory_sync_mode(MemorySyncMode::Both).unwrap().mode, MemorySyncMode::Both);
    assert!(matches!(rt.block_on(engine.memory_sync_run(5)), Err(SoulError::NotConfigured { code, .. }) if code == "LINK_NOT_PAIRED"));
    assert!(matches!(rt.block_on(engine.memory_sync_run(0)), Err(SoulError::Invalid { .. })), "maxPages 1..=50");
    assert!(matches!(rt.block_on(engine.memory_sync_run(51)), Err(SoulError::Invalid { .. })));
    assert_eq!(srv.count(), 0);

    // —— 配对（同 p8），密钥柜里放一个 key ——
    let lan = LinkTarget { kind: LinkKind::Lan, address: addr.clone(), url: None, pin: None };
    assert!(rt.block_on(engine.link_pair(lan, "123456".into())).unwrap().paired);
    engine.set_api_key("deepseek".into(), KEY.into()).unwrap();
    // 手机自己的几行：seed 的 container（过滤）和 fact，再加一条 fact、一条群里的（过滤）
    let draft = |text: &str, audience: Option<&str>| LedgerDraft {
        entry_type: "fact".into(),
        text: text.into(),
        ledger_ref: None,
        feel: None,
        actor_uuid: "33333333-3333-4333-8333-333333333333".into(),
        audience: audience.map(str::to_string),
        scene: None,
    };
    engine.ledger_append(draft("手机记下：明天带伞", None)).unwrap();
    engine.ledger_append(draft("手机群里说的", Some("group:test-group"))).unwrap();

    // —— 电脑端没开：执行报 MEMSYNC_DESKTOP_DISABLED；预演不报，交出 desktopAccept ——
    assert_eq!(gate_code(rt.block_on(engine.memory_sync_run(5))), "MEMSYNC_DESKTOP_DISABLED");
    let p = rt.block_on(engine.memory_sync_preview()).unwrap();
    assert_eq!((p.desktop_accept, p.pull.is_none(), p.push.is_none()), (MemorySyncMode::Off, true, true));
    *d.accept.lock().unwrap() = "pull";
    let p = rt.block_on(engine.memory_sync_preview()).unwrap();
    assert_eq!((p.desktop_accept, p.pull.is_some(), p.push.is_none()), (MemorySyncMode::Pull, true, true), "只走两端都允许的方向");
    *d.accept.lock().unwrap() = "both";
    let status_req = srv.captured().into_iter().rfind(|c| c.path.starts_with("/api/memory/status")).unwrap();
    assert_eq!(status_req.path, format!("/api/memory/status?instance={me}"));
    assert_eq!((status_req.header("x-chat-token"), status_req.header("origin")), (Some(TOKEN), None), "凭证走 X-Chat-Token，不带 Origin");

    // —— 预演：不写盘，不发 import ——
    let before = snapshot(&root);
    let desk_rows = d.ledger.lock().unwrap().len();
    let p = rt.block_on(engine.memory_sync_preview()).unwrap();
    assert_eq!(snapshot(&root), before, "预演一个字节都不写");
    assert_eq!(d.ledger.lock().unwrap().len(), desk_rows);
    assert!(imports(&srv).is_empty(), "预演不发送");
    let pull = p.pull.unwrap();
    assert_eq!((pull.rows, pull.filtered, pull.has_more), (2, 1, true));
    assert_eq!(pull.samples.iter().map(|s| (s.row, s.entry_type.as_str())).collect::<Vec<_>>(), [(1, "fact"), (2, "gain")]);
    assert_eq!(pull.skipped.iter().map(|s| (s.row, s.reason.as_str())).collect::<Vec<_>>(), [(4, "SECRET")], "手机按密钥柜里的明文再扫一遍");
    let push = p.push.unwrap();
    assert_eq!(push.rows, 1, "只有手机记下的一条，首装种子的 fact 不出站：{push:?}");
    assert!(push.samples.iter().any(|s| s.text == "手机记下：明天带伞"));
    assert!(!push.samples.iter().any(|s| s.text.contains("初始化完成")));
    assert_eq!(push.filtered, 3, "种子 container、种子 fact 和群里的");

    // —— 拉：maxPages=1 分两次，断点续传 ——
    engine.set_memory_sync_mode(MemorySyncMode::Pull).unwrap();
    let r = rt.block_on(engine.memory_sync_run(1)).unwrap();
    assert_eq!((r.pulled, r.pull_done, r.push_done, r.desktop_accept), (2, false, true, MemorySyncMode::Both));
    assert!(r.skipped.iter().any(|s| s.row == 4 && s.reason == "SECRET"));
    let s = engine.memory_sync_status();
    assert_eq!((s.peer_instance_id.as_deref(), s.peer_label.as_deref(), s.pull_after, s.pulled_total), (Some("d".repeat(32).as_str()), Some("测试电脑"), Some(4), 2));
    assert!(s.last_run_at.is_some() && s.last_error.is_none());
    let r = rt.block_on(engine.memory_sync_run(1)).unwrap();
    assert_eq!((r.pulled, r.pull_done), (3, true));
    assert_eq!(engine.memory_sync_status().pull_after, Some(8));
    let r = rt.block_on(engine.memory_sync_run(50)).unwrap();
    assert_eq!((r.pulled, r.pull_done), (0, true), "追平之后再拉是空的");
    let exports: Vec<String> = srv.captured().into_iter().filter(|c| c.path.starts_with("/api/memory/export")).map(|c| c.path).collect();
    assert!(exports.iter().any(|p| p.contains("after=4")) && exports.iter().any(|p| p.contains("after=8")), "{exports:?}");

    // —— 账本页：同步进来的行 imported、origin「来自 测试电脑」、legacyLine 是电脑端行号 ——
    let page = engine.ledger_page(LedgerQuery { after_row: 0, limit: 500, entry_type: None, keyword: None }).unwrap();
    let synced: Vec<&LedgerEntryView> = page.entries.iter().filter(|e| e.imported).collect();
    assert_eq!(synced.iter().map(|e| e.legacy_line.unwrap()).collect::<Vec<_>>(), [1, 2, 5, 6, 8]);
    assert!(synced.iter().all(|e| e.origin.as_deref() == Some("来自 测试电脑") && e.actor_session.is_none()));
    assert!(page.entries.iter().filter(|e| !e.imported).all(|e| e.origin.is_none()));
    let gain = synced.iter().find(|e| e.entry_type == "gain").unwrap();
    assert_eq!(gain.ledger_ref, Some(format!("墨:{}", synced[0].row_id)), "墨:1 改写成本机门牌");
    assert!(!page.entries.iter().any(|e| e.text.contains(KEY)));
    assert!(engine.status().current_lead.is_none(), "导入行不参与主导判定");

    // —— soul_echo_search：命中同步进来的行时带来源和原始门牌 ——
    {
        use soul_core::tools::{ToolCtx, ToolEnv, ToolRegistry};
        let paths = soul_core::paths::Paths::existing(root.clone(), dir.path().join("cache"));
        let sessions = Arc::new(soul_core::session::SessionStore::new(paths.clone()));
        soul_core::echo::ngram::update(&paths, &sessions).unwrap();
        let ro = Ledger::open_read_only(&paths.ledger_dir(), &paths.import_batches(), "测试只读副本").unwrap();
        let env = ToolEnv { paths, sessions, ledger: Arc::new(Mutex::new(ro)), whole_read_only: true, charter_judge: None, post_turn: Default::default(), remote_recall: None };
        let (io, notes, cancel) = (soul_core::agent::io::NullIo, soul_core::agent::tail::NoteSink::default(), tokio_util::sync::CancellationToken::new());
        let ctx = ToolCtx { session_id: "s_0123456789abcdef", call_id: "c", env: &env, io: &io, notes: &notes, cancel: &cancel, approved: false };
        let reg = ToolRegistry::standard();
        let out = rt.block_on(reg.get("soul_echo_search").unwrap().run(&json!({"query": "番茄炒蛋", "surface": "ledger"}), &ctx));
        assert!(out.ok, "{out:?}");
        let v: Value = serde_json::from_str(&out.content).unwrap();
        let hit = v["results"].as_array().unwrap().iter().find(|r| r["snippet"].as_str().unwrap_or("").contains("番茄炒蛋")).cloned().unwrap();
        assert_eq!((hit["origin"].as_str(), hit["originPtr"].as_str()), (Some("来自 测试电脑"), Some("墨@测试电脑:2")), "{v}");
    }

    // —— 推：游标以电脑端的 received.lastRow 为准；导入行（从电脑拉来的）不回传 ——
    engine.set_memory_sync_mode(MemorySyncMode::Push).unwrap();
    let r = rt.block_on(engine.memory_sync_run(1)).unwrap();
    assert_eq!((r.pushed, r.push_done, r.pull_done), (1, true, true));
    let sent = imports(&srv);
    assert_eq!(sent.len(), 1);
    assert_eq!((sent[0]["format"].as_str(), sent[0]["after"].as_u64(), sent[0]["origin"]["instanceId"].as_str(), sent[0]["origin"]["kind"].as_str()), (Some(FORMAT), Some(0), Some(me.as_str()), Some("mobile")));
    let texts: Vec<&str> = sent[0]["rows"].as_array().unwrap().iter().map(|r| r["text"].as_str().unwrap()).collect();
    assert!(texts.contains(&"手机记下：明天带伞") && !texts.iter().any(|t| t.starts_with("电脑")), "防回声：{texts:?}");
    assert!(!texts.iter().any(|t| t.contains("初始化完成")), "首装种子不出站：{texts:?}");
    let last_row = d.received.lock().unwrap().as_ref().unwrap().1;
    {
        let l = d.ledger.lock().unwrap();
        let got: Vec<&str> = l.entries().iter().filter(|e| !e.is_local()).map(|e| e.text.as_str()).collect();
        assert_eq!(got, ["手机记下：明天带伞"]);
        assert!(l.entries().iter().filter(|e| !e.is_local()).all(|e| l.sync_source(e) == Some(me.as_str())));
    }
    assert_eq!(engine.memory_sync_status().pushed_total, 1);
    engine.ledger_append(draft("手机又记下：周五交报告", None)).unwrap();
    let r = rt.block_on(engine.memory_sync_run(5)).unwrap();
    assert_eq!((r.pushed, r.push_done), (1, true));
    let sent = imports(&srv);
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1]["after"].as_u64(), Some(last_row), "从电脑端报的 received.lastRow 续推");
    assert_eq!(sent[1]["rows"].as_array().unwrap().len(), 1);
    // 电脑端认为手机的账本换了（推送时回 409 MEMSYNC_ORIGIN_CHANGED）：手机端改报 MEMSYNC_DESKTOP_EPOCH，
    // 和拉取时自己发现的 ORIGIN_CHANGED 区分开（处理方式相反：要去电脑上重置纪元），记进 lastError
    *d.refuse_origin.lock().unwrap() = true;
    engine.ledger_append(draft("手机第三条", None)).unwrap();
    assert_eq!(gate_code(rt.block_on(engine.memory_sync_run(5))), "MEMSYNC_DESKTOP_EPOCH");
    assert!(engine.memory_sync_status().last_error.unwrap().contains("MEMSYNC_DESKTOP_EPOCH"));
    *d.refuse_origin.lock().unwrap() = false;

    // —— 拉时电脑换了（重装：新实例 ID、新首行）：ORIGIN_CHANGED，不写入；重置后从头拉，重复的行跳过 ——
    engine.set_memory_sync_mode(MemorySyncMode::Pull).unwrap();
    *d.id.lock().unwrap() = "e".repeat(32);
    *d.frh_override.lock().unwrap() = Some("f".repeat(64));
    let n = engine.status().ledger_rows;
    assert_eq!(gate_code(rt.block_on(engine.memory_sync_run(5))), "MEMSYNC_ORIGIN_CHANGED");
    assert_eq!(engine.status().ledger_rows, n, "不写入任何东西");
    assert_eq!(engine.memory_sync_status().pull_after, Some(8), "游标不动");
    let s = engine.memory_sync_reset_peer().unwrap();
    assert_eq!((s.peer_instance_id, s.pull_after, s.last_error), (None, None, None));
    d.add("fact", "重装后电脑新记的一条", |_| {});
    let r = rt.block_on(engine.memory_sync_run(50)).unwrap();
    assert!(r.pull_done);
    assert_eq!(r.pulled, 1, "只有新的一条进来：{r:?}");
    let dup: Vec<u64> = r.skipped.iter().filter(|s| s.reason == "DUP_CONTENT").map(|s| s.row).collect();
    assert_eq!(dup, [1, 2, 5, 6, 8], "跨来源按内容去重");
    let s = engine.memory_sync_status();
    assert_eq!((s.peer_instance_id.as_deref(), s.pull_after), (Some("e".repeat(32).as_str()), Some(d.ledger.lock().unwrap().len())));
    // 老来源的行照样标得出电脑名（重置不清电脑名）
    let page = engine.ledger_page(LedgerQuery { after_row: 0, limit: 500, entry_type: None, keyword: None }).unwrap();
    assert!(page.entries.iter().filter(|e| e.imported).all(|e| e.origin.as_deref() == Some("来自 测试电脑")));
    // 同步状态不进导出包
    let r = rt.block_on(engine.export_bundle()).unwrap();
    assert!(r.blocked.is_empty(), "{:?}", r.blocked);
    let tar = std::fs::read(&r.path).unwrap();
    assert!(!tar.windows(me.len()).any(|w| w == me.as_bytes()), "导出包里不能有本机实例 ID");
}

/// 空的首行指纹不算纪元：先拉一个空账本（firstRowHash 是空串，不记），电脑写了第一条后再拉，不报 ORIGIN_CHANGED，
/// 这时才记下纪元；之后电脑账本被清空（指纹又变回空串）才算变。
#[test]
fn memsync_empty_peer_is_not_an_epoch() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let ddir = tempfile::tempdir().unwrap();
    let d = Desk::at(ddir.path(), "pull");
    let srv = rt.block_on(mock::start(desktop(d.clone())));
    let dir = tempfile::tempdir().unwrap();
    let root = data_root(dir.path());
    let (engine, _e) = open(dir.path(), true);
    let lan = LinkTarget { kind: LinkKind::Lan, address: format!("127.0.0.1:{}", srv.port), url: None, pin: None };
    rt.block_on(engine.link_pair(lan, "123456".into())).unwrap();
    engine.set_memory_sync_mode(MemorySyncMode::Pull).unwrap();
    let id = "d".repeat(32);
    let pinned = || -> Value {
        let v: Value = serde_json::from_slice(&std::fs::read(root.join("config/memsync.json")).unwrap()).unwrap();
        v["peers"][&id]["firstRowHash"].clone()
    };

    let r = rt.block_on(engine.memory_sync_run(5)).unwrap();
    assert_eq!((r.pulled, r.pull_done), (0, true));
    assert_eq!(engine.memory_sync_status().peer_instance_id.as_deref(), Some(id.as_str()));
    assert!(pinned().is_null(), "空的首行指纹不记：{}", pinned());

    d.add("fact", "电脑写下的第一条", |_| {});
    d.add("gain", "电脑的第二条", |_| {});
    let r = rt.block_on(engine.memory_sync_run(5)).unwrap();
    assert_eq!((r.pulled, r.pull_done), (2, true), "对端写了第一条不算换了纪元");
    let frh = d.ledger.lock().unwrap().first_row_hash();
    assert_eq!(pinned().as_str(), Some(frh.as_str()), "这时才记下纪元");

    // 电脑账本被清空：记下的非空、这次为空串，也算变
    *d.frh_override.lock().unwrap() = Some(String::new());
    let n = engine.status().ledger_rows;
    assert_eq!(gate_code(rt.block_on(engine.memory_sync_run(5))), "MEMSYNC_ORIGIN_CHANGED");
    assert_eq!(engine.status().ledger_rows, n);
}

/// 同一个电脑实例 ID 换了账本（从备份还原，首行指纹变了）：拉取报 ORIGIN_CHANGED → resetPeer → 再拉。
/// 来源带纪元，行号相同、内容不同的行能导入；内容完全相同的行判为 DUP_CONTENT；墨:<k> 改写到新纪元的行。
#[test]
fn memsync_restored_peer_same_instance() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let ddir = tempfile::tempdir().unwrap();
    let d = Desk::at(ddir.path(), "pull");
    d.add("fact", "电脑记下：周末去爬山", |_| {}); // 1
    d.add("gain", "电脑的收获：学会了番茄炒蛋", |r| r.reference = Some("墨:1".into())); // 2
    let srv = rt.block_on(mock::start(desktop(d.clone())));
    let dir = tempfile::tempdir().unwrap();
    let root = data_root(dir.path());
    let (engine, _e) = open(dir.path(), true);
    let lan = LinkTarget { kind: LinkKind::Lan, address: format!("127.0.0.1:{}", srv.port), url: None, pin: None };
    rt.block_on(engine.link_pair(lan, "123456".into())).unwrap();
    engine.set_memory_sync_mode(MemorySyncMode::Pull).unwrap();
    let r = rt.block_on(engine.memory_sync_run(5)).unwrap();
    assert_eq!((r.pulled, r.pull_done), (2, true));
    let old_frh = d.ledger.lock().unwrap().first_row_hash();

    // 电脑从备份还原：实例 ID 不变，账本换了一本（第 1、3 行是新内容，第 2 行和原来一字不差）
    let restored = tempfile::tempdir().unwrap();
    *d.ledger.lock().unwrap() = Ledger::open(&restored.path().join("02-墨"), &restored.path().join("import-batches.jsonl")).unwrap();
    d.add("fact", "还原后：周日去游泳", |_| {}); // 1：行号相同、内容不同
    d.add("gain", "电脑的收获：学会了番茄炒蛋", |_| {}); // 2：内容相同
    d.add("fact", "还原后第三条", |r| r.reference = Some("墨:1".into())); // 3
    let new_frh = d.ledger.lock().unwrap().first_row_hash();
    assert_ne!(old_frh, new_frh);

    let n = engine.status().ledger_rows;
    assert_eq!(gate_code(rt.block_on(engine.memory_sync_run(5))), "MEMSYNC_ORIGIN_CHANGED");
    assert_eq!(engine.status().ledger_rows, n, "不写入任何东西");
    let s = engine.memory_sync_reset_peer().unwrap();
    assert_eq!((s.peer_instance_id, s.pull_after), (None, None));
    let r = rt.block_on(engine.memory_sync_run(5)).unwrap();
    assert_eq!((r.pulled, r.pull_done), (2, true), "{r:?}");
    assert_eq!(r.skipped.iter().map(|s| (s.row, s.reason.as_str())).collect::<Vec<_>>(), [(2, "DUP_CONTENT")]);

    let page = engine.ledger_page(LedgerQuery { after_row: 0, limit: 500, entry_type: None, keyword: None }).unwrap();
    let synced: Vec<&LedgerEntryView> = page.entries.iter().filter(|e| e.imported).collect();
    assert_eq!(synced.iter().map(|e| (e.legacy_line.unwrap(), e.text.as_str())).collect::<Vec<_>>(), [
        (1, "电脑记下：周末去爬山"),
        (2, "电脑的收获：学会了番茄炒蛋"),
        (1, "还原后：周日去游泳"),
        (3, "还原后第三条"),
    ]);
    assert_eq!(synced[3].ledger_ref, Some(format!("墨:{}", synced[2].row_id)), "墨:1 改写到新纪元的第 1 行");
    assert!(synced.iter().all(|e| e.origin.as_deref() == Some("来自 测试电脑")), "两个纪元的行都标得出来源");
    // 导入批次的 source_path 带纪元
    let batches = std::fs::read_to_string(root.join("ledger/import-batches.jsonl")).unwrap();
    let id = "d".repeat(32);
    for frh in [&old_frh, &new_frh] {
        assert!(batches.contains(&format!("\"sync:{id}#{}\"", &frh[..12])), "{batches}");
    }
    // 新纪元记下来了，游标属于它
    let v: Value = serde_json::from_slice(&std::fs::read(root.join("config/memsync.json")).unwrap()).unwrap();
    assert_eq!((v["peers"][&id]["firstRowHash"].as_str(), v["peers"][&id]["pullAfter"].as_u64()), (Some(new_frh.as_str()), Some(3)));
}

/// 整体只读：改模式、重置、执行报 ReadOnly；状态照读，实例 ID 不在只读时生成。
#[test]
fn memsync_read_only() {
    let dir = tempfile::tempdir().unwrap();
    drop(open(dir.path(), true));
    let root = data_root(dir.path());
    let _other = soul_core::fsx::SingleWriterLock::acquire(&root.join(".lock"), "另一个进程", "t").unwrap();
    let (ro, _e) = open(dir.path(), true);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let before = snapshot(&root);
    let s = ro.memory_sync_status();
    assert_eq!((s.mode, s.instance_id.as_str()), (MemorySyncMode::Off, ""), "只读时不生成实例 ID");
    assert!(matches!(ro.set_memory_sync_mode(MemorySyncMode::Both), Err(SoulError::ReadOnly { .. })));
    assert!(matches!(ro.memory_sync_reset_peer(), Err(SoulError::ReadOnly { .. })));
    assert!(matches!(rt.block_on(ro.memory_sync_run(1)), Err(SoulError::ReadOnly { .. })));
    assert_eq!(gate_code(rt.block_on(ro.memory_sync_preview())), "MEMSYNC_DISABLED");
    assert_eq!(snapshot(&root), before);
}
