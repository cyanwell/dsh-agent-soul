use super::*;

const A: &str = "11111111-1111-4111-8111-111111111111";
const B: &str = "22222222-2222-4222-8222-222222222222";

fn open(dir: &Path) -> Ledger {
    Ledger::open(&dir.join("02-墨"), &dir.join("import-batches.jsonl")).unwrap()
}

fn req(entry_type: &str, text: &str, session: Option<&str>) -> AppendRequest {
    AppendRequest {
        entry_type: entry_type.into(),
        text: text.into(),
        session_id: session.map(str::to_string),
        ..Default::default()
    }
}

fn code(r: Result<LedgerEntry, LedgerError>) -> &'static str {
    match r {
        Ok(_) => "OK",
        Err(e) => e.code,
    }
}

/// 每条样例都同时违反后面几道闸门，用来确认靠前的那一道先拦下（顺序与仓库 append() 一致）。
#[test]
fn gate_order_and_codes_match_repo() {
    let dir = tempfile::tempdir().unwrap();
    let mut l = open(dir.path());

    let mut r = req("note", "", None);
    r.audience = Some("everyone".into());
    assert_eq!(code(l.append(r)), "INVALID_AUDIENCE");

    let mut r = req("note", "", None);
    r.scene = Some("private".into());
    assert_eq!(code(l.append(r)), "INVALID_SCENE");

    assert_eq!(code(l.append(req("note", "", None))), "BAD_TYPE");

    let mut r = req("fact", "   ", None);
    r.reference = Some("idx:1".into());
    assert_eq!(code(l.append(r)), "EMPTY");

    let mut r = req("fact", "正文", None);
    r.reference = Some("idx:1".into());
    assert_eq!(code(l.append(r)), "INVALID_REF");

    assert_eq!(code(l.append(req("lead", "第1代", None))), "MO_LEAD_REF_REQUIRED");

    assert_eq!(code(l.append(req("promise", "答应你", None))), "LEDGER_IDENTITY_REQUIRED");
    assert_eq!(code(l.append(req("promise", "答应你", Some("s_0123456789abcdef")))), "INVALID_SESSION_ID");
    assert_eq!(code(l.append(req("promise", "答应你", Some(A)))), "PROMISE_HUMAN_REQUIRED");

    let signed = |session: &str, delegated: bool| AppendRequest {
        by_user: true,
        allow_promise: true,
        delegated,
        ..req("promise", "答应你", Some(session))
    };
    assert_eq!(code(l.append(signed(A, false))), "MO_NO_LEAD");

    let mut lead = req("lead", "交接给 A", Some(A));
    lead.reference = Some("session:s_0123456789abcdef".into());
    assert_eq!(code(l.append(lead.clone())), "MO_LEAD_GENERATION_REQUIRED");
    lead.text = "第 3 代主导：交接给 A".into();
    assert_eq!(code(l.append(lead)), "OK");

    assert_eq!(code(l.append(signed(B, false))), "MO_NOT_CURRENT_LEAD");
    assert_eq!(code(l.append(signed(A, true))), "MO_PROMISE_DELEGATED");
    let ok = l.append(signed(&format!("session-{}", A.to_uppercase()), false)).unwrap();
    assert!(!ok.by_user, "promise 落盘时 by_user 表示代写，应为 false");
    assert_eq!(ok.actor_session.as_deref(), Some(A), "去掉 session- 前缀并转小写");
    assert_eq!(ok.by, "11111111");

    l.set_read_only("测试");
    let mut r = req("note", "", None);
    r.audience = Some("everyone".into());
    assert_eq!(code(l.append(r)), "READONLY", "只读最先拦");
}

#[test]
fn promise_requires_human_signature() {
    let dir = tempfile::tempdir().unwrap();
    let mut l = open(dir.path());
    let mut r = req("promise", "答应你", Some(A));
    r.by_user = true;
    assert_eq!(code(l.append(r.clone())), "PROMISE_HUMAN_REQUIRED", "只有 by_user 不够");
    r.by_user = false;
    r.allow_promise = true;
    assert_eq!(code(l.append(r)), "PROMISE_HUMAN_REQUIRED", "只有 allow_promise 不够");
}

#[test]
fn redacted_before_persist_and_hashed_after() {
    let dir = tempfile::tempdir().unwrap();
    {
        let mut l = open(dir.path());
        let mut r = req("fact", "配置了密钥sk-abcdefgh12345678，别外传", Some(A));
        r.feel = Some("token=abcd1234efgh".into());
        let e = l.append(r).unwrap();
        assert_eq!(e.text, "配置了密钥sk-***，别外传");
        assert_eq!(e.feel.as_deref(), Some("token=***"));
    }
    let raw = fs::read_to_string(dir.path().join("02-墨").join("seg-000001.jsonl")).unwrap();
    assert!(!raw.contains("abcdefgh12345678") && !raw.contains("abcd1234efgh"), "明文密钥不能落盘");
    let l = open(dir.path());
    assert!(l.read_only().is_none(), "CRC 与哈希按脱敏后的内容算，重开后校验应通过");
    assert_eq!(l.len(), 1);
}

#[test]
fn seed_container_fact_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let info = SeedInfo { device_model: "MuMu".into(), platform: "android/x86_64".into(), android_api: 35, app_version: "0.1.0".into() };
    let mut l = open(dir.path());
    let first = l.ensure_first_install_seed(&info).unwrap();
    assert_eq!(first, SeedOutcome { seeded: true, reason: None, rows: vec![1, 2] });
    let second = l.ensure_first_install_seed(&info).unwrap();
    assert_eq!(second.reason, Some("LEDGER_NOT_EMPTY"));
    let c = l.get(1).unwrap();
    assert_eq!((c.entry_type.as_str(), c.actor_session.as_deref()), ("container", Some(SYSTEM_SEED_SESSION_ID)));
    assert!(c.text.contains("host=MuMu") && c.text.contains("android=35") && c.text.contains("AgentSoul=0.1.0"));
    let f = l.get(2).unwrap();
    assert_eq!((f.entry_type.as_str(), f.reference.as_deref()), ("fact", Some("墨:1")));
    assert_eq!(l.resolve_mo(1).unwrap().entry_type, "container");
    drop(l);
    assert_eq!(open(dir.path()).len(), 2, "重开后仍是两条");
}

/// 不是安卓（iOS、鸿蒙 NEXT 传 android_api = 0）：容器登记不写「android=0」，只写平台名。
#[test]
fn seed_container_without_android_api() {
    let dir = tempfile::tempdir().unwrap();
    let info = SeedInfo { device_model: "iPhone15,2".into(), platform: "ios/aarch64".into(), android_api: 0, app_version: "0.1.0".into() };
    let mut l = open(dir.path());
    assert!(l.ensure_first_install_seed(&info).unwrap().seeded);
    let c = l.get(1).unwrap();
    assert_eq!(c.text, "首装容器登记：host=iPhone15,2 · platform=ios/aarch64 · AgentSoul=0.1.0");
}

fn write_n(l: &mut Ledger, n: usize) {
    for i in 0..n {
        l.append(req("fact", &format!("第 {i} 条事实，{}", "填充".repeat(40)), Some(A))).unwrap();
    }
}

#[test]
fn hash_chain_detects_tamper() {
    type Tamper = fn(&str) -> String;
    let seg = |d: &Path| d.join("02-墨").join("seg-000001.jsonl");
    let cases: [(&str, Tamper); 3] = [
        ("改一个字节", |s| s.replacen("第 2 条", "第 9 条", 1)),
        ("删一行", |s| {
            let lines: Vec<&str> = s.lines().collect();
            lines.iter().enumerate().filter(|(i, _)| *i != 1).map(|(_, l)| format!("{l}\n")).collect()
        }),
        ("调换两行", |s| {
            let mut lines: Vec<&str> = s.lines().collect();
            lines.swap(1, 2);
            lines.iter().map(|l| format!("{l}\n")).collect()
        }),
    ];
    for (name, tamper) in cases {
        let dir = tempfile::tempdir().unwrap();
        {
            let mut l = open(dir.path());
            write_n(&mut l, 5);
        }
        let original = fs::read_to_string(seg(dir.path())).unwrap();
        let tampered = tamper(&original);
        assert_ne!(original, tampered, "{name}：篡改没有生效");
        fs::write(seg(dir.path()), &tampered).unwrap();
        let l = open(dir.path());
        assert!(l.read_only().is_some(), "{name}：应被发现并转为只读");
        assert_eq!(fs::read_to_string(seg(dir.path())).unwrap(), tampered, "{name}：原文件不能被改动");
        let copies = fs::read_dir(dir.path().join("02-墨")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".corrupt-")).count();
        assert_eq!(copies, 1, "{name}：应另存一份副本");
    }
}

#[test]
fn segment_rollover_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    {
        let mut l = open(dir.path());
        write_n(&mut l, 300);
    }
    let m: Manifest = serde_json::from_slice(&fs::read(dir.path().join("02-墨").join("MANIFEST.json")).unwrap()).unwrap();
    assert!(m.segments.len() >= 2, "超过 64KB 应封存出至少两段");
    assert!(m.segments[0].sealed && m.segments[0].sha256.is_some());
    assert!(!m.segments.last().unwrap().sealed);
    let l = open(dir.path());
    assert!(l.read_only().is_none());
    assert_eq!(l.len(), 300);
}

/// DESIGN.md §7.3：封存途中被杀，重开后记录一条不少、链条完整，超限的活动段补封存。
#[cfg(feature = "failpoints")]
#[test]
fn segment_rollover_survives_kill() {
    use crate::fsx::failpoint;
    for step in ["ledger.seal.before_manifest", "ledger.seal.after_manifest"] {
        let dir = tempfile::tempdir().unwrap();
        let written;
        {
            let mut l = open(dir.path());
            // 写到刚好要触发封存的前一条
            let mut n = 0;
            while l.active_bytes.len() < SEGMENT_SEAL_BYTES - 600 {
                write_n(&mut l, 1);
                n += 1;
            }
            failpoint::arm(step);
            let mut ok = 0;
            for i in 0..3 {
                if l.append(req("fact", &format!("越过阈值的第 {i} 条，{}", "填充".repeat(40)), Some(A))).is_ok() {
                    ok += 1;
                }
            }
            failpoint::disarm();
            assert!(ok >= 1, "{step}：越过阈值的那一条本身已经落盘");
            assert!(l.read_only().is_some(), "{step}：封存中断后这一实例必须转为只读");
            written = n + ok;
        }
        let l = open(dir.path());
        assert!(l.read_only().is_none(), "{step}：重开后应校验通过");
        assert_eq!(l.len(), written as u64, "{step}：记录一条不少");
        let m: Manifest = serde_json::from_slice(&fs::read(dir.path().join("02-墨").join("MANIFEST.json")).unwrap()).unwrap();
        assert!(m.segments[0].sealed, "{step}：第一段最终应已封存");
    }
}

/// 桌面版旧账本的正文字段有三种写法：`text`、`概要`、`summary`，都要读得出来。
#[test]
fn legacy_fields_text_gaiyao_summary_read() {
    let dir = tempfile::tempdir().unwrap();
    let mut l = open(dir.path());
    let src = concat!(
        r#"{"t":"2026-10-01T10:00:00+08:00","by":"abcd1234","type":"fact","text":"用的是 text 字段"}"#, "\n",
        r#"{"t":"2026-10-01T10:01:00+08:00","by":"abcd1234","type":"fact","概要":"用的是 概要 字段"}"#, "\n",
        r#"{"t":"2026-10-01T10:02:00+08:00","by":"abcd1234","type":"gain","summary":"用的是 summary 字段"}"#, "\n",
    );
    let rep = l.import_legacy_jsonl("desktop/02-墨.jsonl", src.as_bytes(), "test-importer").unwrap();
    assert_eq!(rep.rows_imported, 3);
    let texts: Vec<_> = l.entries().iter().filter(|e| !e.is_local()).map(|e| e.text.as_str()).collect();
    assert_eq!(texts, ["用的是 text 字段", "用的是 概要 字段", "用的是 summary 字段"]);
}

/// 导入批次的规则：物理行号、跳过坏行、导入行没有写入者、历史 lead 不算主导、同一份文件只导一次。
#[test]
fn import_batch_rules() {
    let dir = tempfile::tempdir().unwrap();
    let mut l = open(dir.path());
    let src = concat!(
        r#"{"t":"2026-10-01T10:00:00+08:00","by":"abcd1234","type":"lead","text":"第 1 代主导","ref":"session:old"}"#, "\n",
        "\n",
        r#"{"t":"2026-10-01T10:01:00+08:00","by":"abcd1234","type":"fact","概要":"用的是 概要 字段"}"#, "\n",
        r#"{"t":"2026-10-01T10:02:00+08:00","by":"abcd1234","type":"gain","summary":"用的是 summary 字段"}"#, "\n",
        "这一行不是 JSON\n",
        r#"{"type":"fact"}"#, "\n",
    );
    let rep = l.import_legacy_jsonl("desktop/02-墨.jsonl", src.as_bytes(), "test-importer").unwrap();
    assert_eq!((rep.rows_imported, rep.physical_lines, rep.blank_lines), (3, 6, 1));
    assert_eq!(rep.skipped.len(), 2);
    let imported: Vec<_> = l.entries().iter().filter(|e| !e.is_local()).collect();
    assert_eq!(imported.len(), 3);
    assert!(imported.iter().all(|e| e.actor_session.is_none() && e.legacy_line.is_some() && e.legacy_raw.is_some()));
    assert!(imported.iter().all(|e| e.import_batch_id.is_some()), "导入行必须挂在一个批次上");
    assert_eq!(imported[1].legacy_line, Some(3), "legacy_line 是物理行号");

    // 导入的历史 lead 不参与主导判定，也不让 promise 通过
    assert!(l.current_lead().is_none());
    let mut p = req("promise", "答应你", Some(A));
    p.by_user = true;
    p.allow_promise = true;
    assert_eq!(code(l.append(p)), "MO_NO_LEAD");

    // 同一份文件再导入一次：alreadyMigrated，不写任何东西
    let n = l.len();
    let again = l.import_legacy_jsonl("desktop/02-墨.jsonl", src.as_bytes(), "test-importer").unwrap();
    assert!(again.already_migrated);
    assert_eq!(l.len(), n);
    // 墨:<n> 先按行号，找不到再按 legacy_line
    assert_eq!(l.resolve_mo(3).unwrap().row_id, 3);
    assert!(l.resolve_mo(99).is_none());
}

/// 账本的 ref 门牌格式与仓库一致：同一张表经 append 走一遍闸门，合法的写得进，不合法的报 INVALID_REF。
/// 解析规则本身的细节见 `ptr::tests::ledger_ref_formats_match_repo`。
#[test]
fn ref_formats_match_v4() {
    let dir = tempfile::tempdir().unwrap();
    let mut l = open(dir.path());
    let ok = [
        "墨:1",
        "墨:123456789012",
        "log:session-abc#seq=3",
        "v4log:s_0123456789abcdef#seq=0",
        "file:docs/a.md:10",
        "file:C:/x/y.md:3-9",
        "session:s_0123456789abcdef",
        "echo:cmp_42#3",
    ];
    for r in ok {
        let mut q = req("fact", "带门牌的事实", Some(A));
        q.reference = Some(r.into());
        let e = l.append(q).unwrap_or_else(|e| panic!("{r} 应该写得进：{} {}", e.code, e.message));
        assert_eq!(e.reference.as_deref(), Some(r), "ref 原样保存");
    }
    let bad = ["墨:0", "墨:01", " 墨:1", "file:a.md:0", "file:a.md:5-3", "session:---", "idx:cmp_1", "v4log:s_1#seq=1-3", "   "];
    for r in bad {
        let mut q = req("fact", "带坏门牌的事实", Some(A));
        q.reference = Some(r.into());
        assert_eq!(code(l.append(q)), "INVALID_REF", "应拒绝：{r:?}");
    }
}

#[test]
fn import_pending_receipt_is_recovered() {
    let dir = tempfile::tempdir().unwrap();
    let batches = dir.path().join("import-batches.jsonl");
    {
        let mut l = open(dir.path());
        l.import_legacy_jsonl("x.jsonl", br#"{"type":"fact","text":"history","by":"zz"}"#, "t").unwrap();
    }
    // 模拟「行写完了、还没记 done 就被杀」：去掉 done 那一行
    let text = fs::read_to_string(&batches).unwrap();
    let pending_only: String = text.lines().filter(|l| l.contains("\"pending\"")).map(|l| format!("{l}\n")).collect();
    fs::write(&batches, pending_only).unwrap();
    let l = open(dir.path());
    assert!(l.read_only().is_none());
    assert!(l.batches().iter().any(|b| b.state == "done"), "应补记 done");
    assert!(l.health().recovered.iter().any(|r| r.contains("补记为 done")));
}

#[test]
fn local_row_cannot_pretend_to_be_imported() {
    let dir = tempfile::tempdir().unwrap();
    let l = open(dir.path());
    let mut e = LedgerEntry {
        row_id: 1,
        t: "t".into(),
        entry_type: "fact".into(),
        text: "x".into(),
        by: "abcd".into(),
        actor_session: Some(A.into()),
        reference: None,
        feel: None,
        by_user: false,
        audience: "self".into(),
        scene: "direct".into(),
        import_batch_id: None,
        legacy_line: Some(3),
        legacy_raw: None,
    };
    assert_eq!(l.check_triggers(&e).unwrap_err().code, "MO_IMPORT_BATCH_REQUIRED");
    e.import_batch_id = Some(1);
    assert_eq!(l.check_triggers(&e).unwrap_err().code, "MO_IMPORT_ACTOR_FORBIDDEN");
    e.actor_session = None;
    assert_eq!(l.check_triggers(&e).unwrap_err().code, "MO_IMPORT_ROW_INCOMPLETE");
}

#[test]
fn export_is_deterministic() {
    let dir = tempfile::tempdir().unwrap();
    let mut l = open(dir.path());
    write_n(&mut l, 5);
    let a = l.export_jsonl();
    drop(l);
    let b = open(dir.path()).export_jsonl();
    assert_eq!(a, b, "从权威源重建的导出必须逐字节一致");
    assert_eq!(a.iter().filter(|b| **b == b'\n').count(), 5);
}

#[test]
fn generation_rule_matches_like_pattern() {
    assert!(mentions_generation("第 3 代"));
    assert!(mentions_generation("我是第十二代主导"));
    assert!(!mentions_generation("代第"), "「代」必须在「第」之后");
    assert!(!mentions_generation("第三位"));
}
