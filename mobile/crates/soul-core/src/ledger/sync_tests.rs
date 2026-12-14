//! 记忆同步（账本这一侧）的单测：`MEMSYNC-PROTOCOL.md` 第 2–4 节逐条对照。

use std::path::Path;

use super::*;
use crate::ledger::AppendRequest;
use crate::memsync::{KIND_MOBILE, SyncRow};

const A: &str = "11111111-1111-4111-8111-111111111111";
/// 假 key（带 FAKE / EXAMPLE 字样）。
const CONFIGURED: &str = "fake-configured-key-EXAMPLE-42";

fn ids() -> (String, String, String) {
    // 32 位十六进制，运行时拼，不写成长串数字字面量
    ("a".repeat(32), "b".repeat(32), "c".repeat(32))
}

fn open(dir: &Path) -> Ledger {
    Ledger::open(&dir.join("02-墨"), &dir.join("import-batches.jsonl")).unwrap()
}

fn add(l: &mut Ledger, ty: &str, text: &str, f: impl FnOnce(&mut AppendRequest)) -> u64 {
    let mut r = AppendRequest { entry_type: ty.into(), text: text.into(), session_id: Some(A.into()), ..Default::default() };
    f(&mut r);
    l.append(r).unwrap().row_id
}

fn origin(id: &str) -> SyncOrigin {
    SyncOrigin { instance_id: id.into(), kind: KIND_MOBILE.into(), label: Some("测试机".into()), first_row_hash: String::new() }
}

fn row(n: u64, ty: &str, text: &str) -> SyncRow {
    let mut r = SyncRow {
        row: n,
        t: "2026-12-10T10:00:00+08:00".into(),
        entry_type: ty.into(),
        text: text.into(),
        reference: None,
        feel: None,
        by: Some("1a2b3c4d".into()),
        audience: "self".into(),
        scene: "direct".into(),
        hash: String::new(),
    };
    r.hash = r.computed_hash();
    r
}

/// 测试页默认的对端首行指纹（纪元）。
fn epoch_a() -> String {
    "e".repeat(64)
}

fn page_of(from: &str, after: u64, rows: Vec<SyncRow>) -> (Vec<u8>, SyncPage) {
    page_in(from, &epoch_a(), after, rows)
}

fn page_in(from: &str, frh: &str, after: u64, rows: Vec<SyncRow>) -> (Vec<u8>, SyncPage) {
    let next = rows.iter().map(|r| r.row).max().unwrap_or(after);
    let p = SyncPage {
        format: FORMAT.into(),
        origin: SyncOrigin { kind: "desktop".into(), first_row_hash: frh.into(), ..origin(from) },
        after,
        next,
        has_more: false,
        rows,
        skipped: vec![],
        filtered: 0,
    };
    (serde_json::to_vec(&p).unwrap(), p)
}

fn reasons(skipped: &[SyncSkip]) -> Vec<(u64, &str)> {
    skipped.iter().map(|s| (s.row, s.reason.as_str())).collect()
}

/// 导出过滤：导入行不出站、只发四类、受众 / 场景白名单、密钥行进 skipped、ref 处理、hash 可复算、filtered 计数。
#[test]
fn export_filters_rows() {
    let dir = tempfile::tempdir().unwrap();
    let (me, _, _) = ids();
    let mut l = open(dir.path());
    let fact = add(&mut l, "fact", "今天学会了骑车", |_| {}); // 1
    add(&mut l, "lead", "第 1 代主导", |r| r.reference = Some("session:s_0123456789abcdef".into())); // 2 lead
    add(&mut l, "persona", "人格条目", |_| {}); // 3
    add(&mut l, "container", "容器登记", |_| {}); // 4
    let gain = add(&mut l, "gain", "收获", |r| r.reference = Some(format!("墨:{fact}"))); // 5
    let loss = add(&mut l, "loss", "损失", |r| {
        r.reference = Some("file:docs/a.md:3".into());
        r.audience = Some("owner".into());
    }); // 6
    let shelved = add(&mut l, "shelved", "搁置", |r| {
        r.reference = Some("session:s_0123456789abcdef".into());
        r.audience = Some("public".into());
        r.scene = Some("system".into());
        r.feel = Some("有点累".into());
    }); // 7
    add(&mut l, "fact", "群里说的", |r| r.group_id = Some("group:test-group".into())); // 8 group:*
    add(&mut l, "fact", "对端说的", |r| r.audience = Some("peer:test-peer".into())); // 9 peer:*
    add(&mut l, "fact", "联邦场景", |r| r.scene = Some("federation".into())); // 10
    let secret = add(&mut l, "fact", &format!("我的 key 是 {CONFIGURED}"), |_| {}); // 11
    // 一行导入行（老桌面 JSONL）：不出站
    l.import_legacy_jsonl("desktop/02-墨.jsonl", r#"{"type":"fact","text":"导入的旧事实","by":"zz"}"#.as_bytes(), "t").unwrap(); // 12

    let p = l.export_sync_page(0, 200, 0, &[CONFIGURED], &origin(&me));
    assert_eq!(p.format, FORMAT);
    assert_eq!(p.origin.instance_id, me);
    assert_eq!(p.origin.first_row_hash, l.first_row_hash());
    let sent: Vec<u64> = p.rows.iter().map(|r| r.row).collect();
    assert_eq!(sent, [fact, gain, loss, shelved]);
    assert_eq!(reasons(&p.skipped), [(secret, "SECRET")]);
    assert_eq!(p.filtered, 7, "lead/persona/container + group/peer/federation + 导入行");
    assert_eq!((p.after, p.next, p.has_more), (0, 12, false));
    // ref：墨:k 原样，其他前缀置空
    assert_eq!(p.rows[1].reference.as_deref(), Some("墨:1"));
    assert_eq!(p.rows[2].reference, None);
    assert_eq!(p.rows[3].reference, None);
    assert_eq!((p.rows[3].audience.as_str(), p.rows[3].scene.as_str(), p.rows[3].feel.as_deref()), ("public", "system", Some("有点累")));
    assert_eq!(p.rows[0].by.as_deref(), Some("11111111"));
    // hash 可复算：按协议原文自己拼 canonical
    for r in &p.rows {
        let c = serde_json::json!({"audience": r.audience, "feel": r.feel, "ref": r.reference, "scene": r.scene, "t": r.t, "text": r.text, "type": r.entry_type});
        assert_eq!(r.hash, sha256_hex(crate::agent::context::canonical_json(&c).as_bytes()));
    }
    // 序列化：camelCase、ref/feel 为 null 时写 null
    let v: serde_json::Value = serde_json::to_value(&p).unwrap();
    assert_eq!(v["hasMore"], false);
    assert!(v["rows"][0]["ref"].is_null() && v["rows"][0].get("feel").is_some());
    assert!(!serde_json::to_string(&p).unwrap().contains(CONFIGURED), "密钥行一个字都不发");
}

/// 首装种子（container + 「账本初始化完成」fact）不出站：手机端只有首装种子用 SYSTEM_SEED_SESSION_ID 写。
#[test]
fn export_skips_first_install_seed() {
    let dir = tempfile::tempdir().unwrap();
    let (me, _, _) = ids();
    let mut l = open(dir.path());
    let info = crate::ledger::SeedInfo { device_model: "test".into(), platform: "android/x86_64".into(), android_api: 35, app_version: "0.1.0".into() };
    assert!(l.ensure_first_install_seed(&info).unwrap().seeded);
    let fact = add(&mut l, "fact", "装好以后写的第一条", |_| {});
    let p = l.export_sync_page(0, 200, 0, &[], &origin(&me));
    assert_eq!(p.rows.iter().map(|r| r.row).collect::<Vec<_>>(), [fact]);
    assert!(!p.rows.iter().any(|r| r.text.contains("初始化完成")), "种子 fact 不出站");
    assert_eq!(p.filtered, 2, "种子 container（类型）+ 种子 fact（写入者）");
    // 首行指纹仍按种子行算（种子不出站，但账本换没换照样看得出来）
    assert_eq!(p.origin.first_row_hash, l.first_row_hash());
}

/// next / hasMore：next 是扫描到的最后一行（被过滤的也算）；limit 截断时 hasMore；没有行时 next = after。
#[test]
fn export_next_and_has_more() {
    let dir = tempfile::tempdir().unwrap();
    let (me, _, _) = ids();
    let mut l = open(dir.path());
    for i in 0..5 {
        add(&mut l, "fact", &format!("第 {i} 条"), |_| {});
    }
    add(&mut l, "persona", "不发", |_| {});
    let p = l.export_sync_page(0, 2, 0, &[], &origin(&me));
    assert_eq!((p.rows.len(), p.next, p.has_more), (2, 2, true));
    let p = l.export_sync_page(4, 2, 0, &[], &origin(&me));
    assert_eq!((p.rows.len(), p.filtered, p.next, p.has_more), (1, 1, 6, false), "最后扫描的是被过滤的第 6 行");
    let p = l.export_sync_page(6, 200, 0, &[], &origin(&me));
    assert_eq!((p.rows.len(), p.next, p.has_more), (0, 6, false));
    let p = l.export_sync_page(99, 200, 0, &[], &origin(&me));
    assert_eq!((p.next, p.has_more), (99, false));
    // limit 夹在 1..=500
    assert_eq!(l.export_sync_page(0, 0, 0, &[], &origin(&me)).rows.len(), 1);
}

/// 48 KB：快超时提前结束这一页，next 停在已放进去的最后一行；单独一行就超限的报 TOO_LARGE 并越过。
#[test]
fn export_truncates_at_48kb() {
    let dir = tempfile::tempdir().unwrap();
    let (me, _, _) = ids();
    let mut l = open(dir.path());
    for i in 0..40 {
        add(&mut l, "fact", &format!("第 {i} 条：{}", "长".repeat(1500)), |_| {});
    }
    let p = l.export_sync_page(0, 200, 0, &[], &origin(&me));
    let bytes = serde_json::to_vec(&p).unwrap().len();
    assert!(bytes <= PAGE_MAX_BYTES, "{bytes}");
    assert!(p.rows.len() < 40 && !p.rows.is_empty());
    assert_eq!(p.next, p.rows.last().unwrap().row, "放不下的行不算扫描过");
    assert!(p.has_more);
    // 续上：不丢不重
    let mut seen: Vec<u64> = p.rows.iter().map(|r| r.row).collect();
    let mut after = p.next;
    loop {
        let q = l.export_sync_page(after, 200, 0, &[], &origin(&me));
        assert!(serde_json::to_vec(&q).unwrap().len() <= PAGE_MAX_BYTES);
        seen.extend(q.rows.iter().map(|r| r.row));
        after = q.next;
        if !q.has_more {
            break;
        }
    }
    assert_eq!(seen, (1..=40).collect::<Vec<u64>>());
    // 自定义更小的上限，单独一行就放不下
    let p = l.export_sync_page(0, 200, 1000, &[], &origin(&me));
    assert_eq!((reasons(&p.skipped), p.next), (vec![(1, "TOO_LARGE")], 1));
}

/// 导入：落成导入行、一页一个批次、墨:k 改写、整页幂等、DUP、DUP_CONTENT（跨来源）、各种再校验、SELF_LOOP / BAD_PAGE。
#[test]
fn import_rules() {
    let dir = tempfile::tempdir().unwrap();
    let (me, pc, other) = ids();
    let mut l = open(dir.path());
    let local = add(&mut l, "fact", "本机自己的", |_| {});

    let mut r3 = row(3, "gain", "引用第一行");
    r3.reference = Some("墨:1".into());
    r3.hash = r3.computed_hash();
    let mut r4 = row(4, "fact", "引用没导入的");
    r4.reference = Some("墨:2".into());
    r4.hash = r4.computed_hash();
    let (raw, p) = page_of(&pc, 0, vec![row(1, "fact", "电脑上的事实"), r3, r4]);
    let rep = l.import_sync_page(&raw, &p, &me, &[]).unwrap();
    assert_eq!((rep.ok, rep.imported, rep.replayed, rep.last_row), (true, 3, false, 4));
    assert!(rep.skipped.is_empty());
    let imported: Vec<&LedgerEntry> = l.entries().iter().filter(|e| !e.is_local()).collect();
    assert_eq!(imported.len(), 3);
    assert!(imported.iter().all(|e| e.actor_session.is_none() && !e.by_user && e.by == "1a2b3c4d"));
    assert_eq!(imported.iter().map(|e| e.legacy_line.unwrap()).collect::<Vec<_>>(), [1, 3, 4]);
    let first_local = imported[0].row_id;
    assert_eq!(imported[1].reference.as_deref(), Some(format!("墨:{first_local}").as_str()), "墨:1 改写成本机门牌");
    assert_eq!(imported[2].reference, None, "对端第 2 行没导入过：置空");
    let raw_json: serde_json::Value = serde_json::from_str(imported[1].legacy_raw.as_deref().unwrap()).unwrap();
    assert_eq!((raw_json["ref"].as_str(), raw_json["by"].as_str()), (Some("墨:1"), Some("1a2b3c4d")), "原值留在 legacy_raw");
    assert_eq!(raw_json["hash"].as_str().unwrap().len(), 64);
    let b = l.batches().iter().rfind(|b| b.state == "done").unwrap();
    assert_eq!((b.source_path.as_str(), b.importer.as_str(), b.rows_imported), (format!("sync:{pc}#{}", "e".repeat(12)).as_str(), "memsync/1", 3));
    assert_eq!(b.source_sha256, sha256_hex(&raw));
    assert_eq!(l.sync_source(imported[0]), Some(pc.as_str()));
    assert_eq!(l.sync_source(l.get(local).unwrap()), None);

    // 整页重放：replayed，不写任何东西
    let n = l.len();
    let again = l.import_sync_page(&raw, &p, &me, &[]).unwrap();
    assert_eq!((again.imported, again.replayed), (0, true));
    assert_eq!(l.len(), n);

    // 换一种分页（字节不同）重发同一行：DUP；同一来源里内容相同的新行：DUP_CONTENT
    let mut bad_hash = row(7, "fact", "被改过");
    bad_hash.text = "被改过了".into();
    let mut with_secret = row(8, "fact", &format!("带着 {CONFIGURED}"));
    with_secret.hash = with_secret.computed_hash();
    let sk = row(9, "fact", &format!("密钥sk-{}", "abcdefgh12345678")); // 写前脱敏会改动它
    let mut group = row(10, "fact", "群里的");
    group.audience = "group:test-group".into();
    group.hash = group.computed_hash();
    let mut fed = row(11, "fact", "联邦场景");
    fed.scene = "federation".into();
    fed.hash = fed.computed_hash();
    let (raw2, p2) = page_of(
        &pc,
        4,
        vec![row(1, "fact", "电脑上的事实"), row(5, "fact", "电脑上的事实"), row(6, "lead", "第 9 代"), bad_hash, with_secret, sk, group, fed, row(12, "loss", "新的一条")],
    );
    let rep = l.import_sync_page(&raw2, &p2, &me, &[CONFIGURED]).unwrap();
    assert_eq!(
        reasons(&rep.skipped),
        [(1, "DUP"), (5, "DUP_CONTENT"), (6, "TYPE"), (7, "HASH_MISMATCH"), (8, "SECRET"), (9, "SECRET"), (10, "AUDIENCE"), (11, "AUDIENCE")]
    );
    assert_eq!(rep.imported, 1);
    assert!(!l.entries().iter().any(|e| e.text.contains(CONFIGURED) || e.legacy_raw.as_deref().is_some_and(|r| r.contains("abcdefgh12345678"))));

    // DUP_CONTENT 跨来源：另一台电脑（或重装后换了实例 ID）发来同样的 type + text
    let (raw3, p3) = page_of(&other, 0, vec![row(1, "fact", "电脑上的事实"), row(2, "fact", "另一台的新事实")]);
    let rep = l.import_sync_page(&raw3, &p3, &me, &[]).unwrap();
    assert_eq!((reasons(&rep.skipped), rep.imported), (vec![(1, "DUP_CONTENT")], 1));
    // 本机自己写过的同样内容不算 DUP_CONTENT（只比同步来源的导入行）
    let (raw4, p4) = page_of(&other, 2, vec![row(3, "fact", "本机自己的")]);
    assert_eq!(l.import_sync_page(&raw4, &p4, &me, &[]).unwrap().imported, 1);

    // 自己发出的页、格式不对
    let (raw5, p5) = page_of(&me, 0, vec![row(1, "fact", "回声")]);
    assert_eq!(l.import_sync_page(&raw5, &p5, &me, &[]).unwrap_err().code, "MEMSYNC_SELF_LOOP");
    let mut bad = p5.clone();
    bad.format = "agent-soul-memsync/v0".into();
    assert_eq!(l.import_sync_page(&raw5, &bad, &pc, &[]).unwrap_err().code, "MEMSYNC_BAD_PAGE");
    assert_eq!(parse_sync_page(b"{not json").unwrap_err().code, "MEMSYNC_BAD_PAGE");
    let mut short = serde_json::to_value(&p5).unwrap();
    short["origin"]["instanceId"] = serde_json::json!("abc");
    assert_eq!(parse_sync_page(&serde_json::to_vec(&short).unwrap()).unwrap_err().code, "MEMSYNC_BAD_PAGE");
    assert_eq!(parse_sync_page(&raw).unwrap(), p);

    // 只读：拒绝导入，计划照算（预演用）
    let n = l.len();
    l.set_read_only("测试");
    let (raw6, p6) = page_of(&pc, 12, vec![row(13, "fact", "只读时来的")]);
    assert_eq!(l.import_sync_page(&raw6, &p6, &me, &[]).unwrap_err().code, "READONLY");
    assert_eq!(l.plan_sync_import(&raw6, &p6, &me, &[]).unwrap().rows.len(), 1);
    assert_eq!(l.len(), n);
}

/// 来源带纪元：同一个实例 ID 换了账本（首行指纹变了），行号相同、内容不同的行照样导入（不误判 DUP），
/// 内容完全相同的行由 DUP_CONTENT 挡住；墨:<k> 只在同一纪元里改写。页头的首行指纹也要校验。
#[test]
fn epoch_scopes_dup_and_ref_rewrite() {
    let dir = tempfile::tempdir().unwrap();
    let (me, pc, _) = ids();
    let mut l = open(dir.path());
    let (raw, p) = page_of(&pc, 0, vec![row(1, "fact", "旧纪元第一行"), row(2, "fact", "两个纪元都有的一行")]);
    assert_eq!(l.import_sync_page(&raw, &p, &me, &[]).unwrap().imported, 2);

    // 同一台电脑从备份还原：实例 ID 不变，首行指纹变了
    let epoch_b = "f".repeat(64);
    let mut r3 = row(3, "gain", "新纪元引用第一行");
    r3.reference = Some("墨:1".into());
    r3.hash = r3.computed_hash();
    let mut r4 = row(4, "gain", "新纪元引用第二行");
    r4.reference = Some("墨:2".into());
    r4.hash = r4.computed_hash();
    let (raw, p) = page_in(&pc, &epoch_b, 0, vec![row(1, "fact", "新纪元第一行"), row(2, "fact", "两个纪元都有的一行"), r3, r4]);
    let rep = l.import_sync_page(&raw, &p, &me, &[]).unwrap();
    assert_eq!(reasons(&rep.skipped), [(2, "DUP_CONTENT")], "同一行号、内容不同不是 DUP；内容相同跨纪元挡住");
    assert_eq!(rep.imported, 3);
    let new1 = l.entries().iter().find(|e| e.text == "新纪元第一行").unwrap().row_id;
    let get = |t: &str| l.entries().iter().find(|e| e.text == t).unwrap().clone();
    assert_eq!(get("新纪元引用第一行").reference, Some(format!("墨:{new1}")), "改写到新纪元那一行，不是旧纪元的");
    assert_eq!(get("新纪元引用第二行").reference, None, "新纪元第 2 行没导入（DUP_CONTENT）：置空，不跨纪元找");
    let sources: Vec<&str> = l.batches().iter().filter(|b| b.state == "done").map(|b| b.source_path.as_str()).collect();
    assert_eq!(sources, [format!("sync:{pc}#{}", "e".repeat(12)), format!("sync:{pc}#{}", "f".repeat(12))]);
    assert!(l.entries().iter().filter(|e| !e.is_local()).all(|e| l.sync_source(e) == Some(pc.as_str())), "来源解析去掉 #纪元");
    // 同一纪元里照旧按 (来源, 行号) 判 DUP
    let (raw, p) = page_in(&pc, &epoch_b, 0, vec![row(1, "fact", "新纪元第一行换了说法")]);
    assert_eq!(reasons(&l.import_sync_page(&raw, &p, &me, &[]).unwrap().skipped), [(1, "DUP")]);

    // 页头校验：首行指纹是空串或 64 位小写十六进制；有行却没有指纹报 BAD_PAGE
    for bad in ["E".repeat(64), "e".repeat(63), "xyz".into()] {
        let (raw, p) = page_in(&pc, &bad, 0, vec![row(9, "fact", "x")]);
        assert_eq!(l.import_sync_page(&raw, &p, &me, &[]).unwrap_err().code, "MEMSYNC_BAD_PAGE", "{bad}");
    }
    let (raw, p) = page_in(&pc, "", 0, vec![row(9, "fact", "x")]);
    assert_eq!(l.import_sync_page(&raw, &p, &me, &[]).unwrap_err().code, "MEMSYNC_BAD_PAGE");
    assert_eq!(parse_sync_page(&raw).unwrap_err().code, "MEMSYNC_BAD_PAGE");
    let (raw, p) = page_in(&pc, "", 0, vec![]);
    assert_eq!(l.import_sync_page(&raw, &p, &me, &[]).unwrap().imported, 0, "空账本的空页是合法的");
}

/// 导入行不影响 current lead 和 promise 闸门；重开后批次和来源都还在。
#[test]
fn imported_rows_never_lead_or_gate_promise() {
    let dir = tempfile::tempdir().unwrap();
    let (me, pc, _) = ids();
    {
        let mut l = open(dir.path());
        let (raw, p) = page_of(&pc, 0, vec![row(1, "fact", "事实一"), row(2, "gain", "收获一")]);
        l.import_sync_page(&raw, &p, &me, &[]).unwrap();
        assert!(l.current_lead().is_none());
        let mut pr = AppendRequest { entry_type: "promise".into(), text: "答应你".into(), session_id: Some(A.into()), ..Default::default() };
        pr.by_user = true;
        pr.allow_promise = true;
        assert_eq!(l.append(pr).unwrap_err().code, "MO_NO_LEAD");
        let lead = add(&mut l, "lead", "第 2 代主导", |r| r.reference = Some("session:s_0123456789abcdef".into()));
        let (raw, p) = page_of(&pc, 2, vec![row(3, "fact", "事实二")]);
        l.import_sync_page(&raw, &p, &me, &[]).unwrap();
        assert_eq!(l.current_lead().map(|e| e.row_id), Some(lead), "导入之后当前主导仍是本机那条 lead");
    }
    let l = open(dir.path());
    assert!(l.read_only().is_none(), "重开后哈希链校验通过");
    assert_eq!(l.entries().iter().filter(|e| l.sync_source(e) == Some(pc.as_str())).count(), 3);
    // 整体只读打开也能认出来源
    let ro = Ledger::open_read_only(&dir.path().join("02-墨"), &dir.path().join("import-batches.jsonl"), "整体只读").unwrap();
    assert_eq!(ro.entries().iter().filter(|e| ro.sync_source(e).is_some()).count(), 3);
}

/// 往返：A 导出 → B 导入 → B 再导出不含这些行（防回声）；B 的本机行照常出站。
#[test]
fn round_trip_has_no_echo() {
    let (da, db) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (ia, ib, _) = ids();
    let mut a = open(da.path());
    let mut b = open(db.path());
    let fa = add(&mut a, "fact", "A 记下的事", |_| {});
    add(&mut a, "gain", "A 的收获", |r| r.reference = Some(format!("墨:{fa}")));
    let own = add(&mut b, "fact", "B 自己的事", |_| {});

    let pa = a.export_sync_page(0, 200, 0, &[], &origin(&ia));
    let raw = serde_json::to_vec(&pa).unwrap();
    let parsed = parse_sync_page(&raw).unwrap();
    let rep = b.import_sync_page(&raw, &parsed, &ib, &[]).unwrap();
    assert_eq!(rep.imported, 2);
    let gain = b.entries().iter().find(|e| e.text == "A 的收获").unwrap();
    assert_eq!(gain.reference.as_deref(), Some(format!("墨:{}", own + 1).as_str()), "引用改写成 B 上那一行");

    let pb = b.export_sync_page(0, 200, 0, &[], &origin(&ib));
    assert_eq!(pb.rows.iter().map(|r| r.row).collect::<Vec<_>>(), [own], "导入行不再外传");
    assert_eq!(pb.filtered, 2);
    // A 收到 B 的页：自己的东西一条都不会回来
    let raw = serde_json::to_vec(&pb).unwrap();
    let rep = a.import_sync_page(&raw, &parse_sync_page(&raw).unwrap(), &ia, &[]).unwrap();
    assert_eq!(rep.imported, 1);
    assert_eq!(a.entries().iter().filter(|e| e.text.starts_with("A ")).count(), 2);
    // 首行指纹：空账本是空串，否则按协议公式
    assert_eq!(open(tempfile::tempdir().unwrap().path()).first_row_hash(), "");
    let r1 = a.get(1).unwrap();
    assert_eq!(a.first_row_hash(), sha256_hex(format!("{}\n{}\n{}", r1.t, r1.entry_type, r1.text).as_bytes()));
}
