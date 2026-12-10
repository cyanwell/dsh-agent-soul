//! FFI 17「导出与还原」的合同测试（主机上跑，UI-CONTRACT §1.17 E）：
//! 导出带清单且 sha256 对得上；按内容认三种文件（改了扩展名也认得）；篡改、路径穿越、白名单外、超大文件、假密钥都被拒；
//! 预演一个字节都不写；方舟 jsonl 导两次第二次 0 行、导入行不算主导；导出包完整还原一遍；换根中途失败能退回；
//! 整体只读时不准还原、换根暂缓。

mod common;

use std::path::{Path, PathBuf};

use common::*;
use soul_core::ledger::sha256_hex;
use soul_ffi::ark::{ArkVerifyReport, BundleKind};
use soul_ffi::*;

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// App 把用户选的文件复制到这里（`<cacheDir>/agentsoul/ark-import/`，测试里缓存根就是 `<dir>/cache`）。
fn inbox(dir: &Path) -> PathBuf {
    let p = dir.join("cache").join("ark-import");
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn pending_of(root: &Path) -> PathBuf {
    root.with_file_name("agentsoul.restore-pending")
}

// —— 测试自己的 tar 读写（不借内核的实现）——

/// 包里的一个条目：路径（认 PAX 长路径）、头的偏移（有 PAX 头时是 PAX 头的偏移）、正文偏移、大小。
struct Entry {
    path: String,
    header: usize,
    body: usize,
    size: usize,
}

fn entries(tar: &[u8]) -> Vec<Entry> {
    let cstr = |b: &[u8]| String::from_utf8(b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())].to_vec()).unwrap();
    let mut out = Vec::new();
    let mut at = 0;
    let mut pax: Option<(String, usize)> = None;
    while at + 512 <= tar.len() && tar[at..at + 512].iter().any(|b| *b != 0) {
        let h = &tar[at..at + 512];
        let size = usize::from_str_radix(std::str::from_utf8(&h[124..135]).unwrap(), 8).unwrap();
        let body = at + 512;
        if h[156] == b'x' {
            let rec = String::from_utf8(tar[body..body + size].to_vec()).unwrap();
            pax = Some((rec.split_once("path=").unwrap().1.trim_end_matches('\n').to_string(), at));
        } else {
            let (name, prefix) = (cstr(&h[..100]), cstr(&h[345..500]));
            let (path, header) = match pax.take() {
                Some(p) => p,
                None => (if prefix.is_empty() { name } else { format!("{prefix}/{name}") }, at),
            };
            out.push(Entry { path, header, body, size });
        }
        at = body + size.div_ceil(512) * 512;
    }
    out
}

/// 去掉清单和结尾零块，剩下的条目原样（可以接着往后拼）。
fn without_manifest(tar: &[u8]) -> Vec<u8> {
    let es = entries(tar);
    let m = es.iter().find(|e| e.path == "agentsoul/manifest.json").expect("应有清单");
    tar[..m.header].to_vec()
}

fn tar_end(mut v: Vec<u8>) -> Vec<u8> {
    v.extend_from_slice(&[0u8; 1024]);
    v
}

/// 一个 ustar 条目头（名字不超过 100 字节）。
fn header(name: &str, size: usize, flag: u8) -> Vec<u8> {
    let mut h = [0u8; 512];
    h[..name.len()].copy_from_slice(name.as_bytes());
    h[100..107].copy_from_slice(b"0000644");
    h[108..115].copy_from_slice(b"0000000");
    h[116..123].copy_from_slice(b"0000000");
    h[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
    h[136..147].copy_from_slice(b"00000000000");
    h[156] = flag;
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    h[148..156].copy_from_slice(b"        ");
    let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    h.to_vec()
}

fn tar_entry(name: &str, flag: u8, body: &[u8]) -> Vec<u8> {
    let mut v = header(name, body.len(), flag);
    v.extend_from_slice(body);
    v.extend(std::iter::repeat_n(0u8, (512 - body.len() % 512) % 512));
    v
}

// —— 电脑端方舟的 mo-ledger.jsonl（SQLite `SELECT * FROM mo_ledger` 的列名）——

fn desktop_row(row: u64, ty: &str, text: &str, by_user: u8, reference: &str) -> String {
    format!(
        r#"{{"row_id":{row},"t":"2026-01-01T10:00:0{row}+08:00","type":"{ty}","text":"{text}","by":"bbbbbbbb","actor_session":"bbbbbbbb-2222-4222-8222-222222222222","ref":{reference},"feel":null,"by_user":{by_user},"legacy_line":null,"legacy_raw":null,"import_batch_id":null}}"#
    )
}

fn desktop_jsonl() -> String {
    [
        desktop_row(1, "container", "电脑端容器登记", 0, "null"),
        desktop_row(2, "lead", "第 7 代主导：电脑端", 0, r#""墨:1""#),
        desktop_row(3, "promise", "电脑上答应过的事", 0, "null"),
        desktop_row(4, "fact", "人确认过的事实", 1, "null"),
    ]
    .join("\n")
        + "\n"
}

/// 开一个引擎，建一个会话、记一条账本，导出成包；返回包的路径（在这个目录的缓存里）。
fn exported(rt: &tokio::runtime::Runtime, dir: &Path, title: &str, label: Option<&str>) -> (PathBuf, ExportReport) {
    let (engine, _e) = open(dir, true);
    let s = engine.create_session(Some(title.into())).unwrap();
    engine
        .ledger_append(LedgerDraft {
            entry_type: "fact".into(),
            text: format!("{title}：记下的事实"),
            ledger_ref: None,
            feel: None,
            actor_uuid: s.actor_uuid,
            audience: None,
            scene: None,
        })
        .unwrap();
    let r = rt.block_on(engine.export_bundle_labeled(label.map(Into::into))).unwrap();
    assert!(r.blocked.is_empty() && !r.path.is_empty(), "{r:?}");
    (PathBuf::from(&r.path), r)
}

fn verify(rt: &tokio::runtime::Runtime, engine: &SoulEngine, p: &Path) -> ArkVerifyReport {
    rt.block_on(engine.ark_verify(path_str(p))).unwrap()
}

fn titles(engine: &SoulEngine) -> Vec<String> {
    engine.list_sessions(SessionFilter { archived: false }).into_iter().filter_map(|s| s.title).collect()
}

fn ledger_texts(engine: &SoulEngine) -> Vec<String> {
    engine.ledger_page(LedgerQuery { after_row: 0, limit: 500, entry_type: None, keyword: None }).unwrap().entries.into_iter().map(|e| e.text).collect()
}

/// 一个目录下全部文件的 (相对路径, 内容)。
fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    soul_core::authority::list_files(dir).unwrap().into_iter().map(|rel| (rel.clone(), std::fs::read(dir.join(&rel)).unwrap())).collect()
}

fn backups_of(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("agentsoul.before-restore-"))
        .collect()
}

/// 导出：包的最后一个条目是 manifest.json，逐个文件的大小和 sha256 都对，`manifest_sha256` 是清单本身的；
/// 原来不带参数的 `export_bundle()` 照旧；标签不合规报 Invalid。
#[test]
fn export_writes_manifest_with_sha() {
    let rt = rt();
    let dir = tempfile::tempdir().unwrap();
    let (path, r) = exported(&rt, dir.path(), "清单测试", Some("  换机前  "));
    let tar = std::fs::read(&path).unwrap();
    let es = entries(&tar);
    let last = es.last().unwrap();
    assert_eq!(last.path, "agentsoul/manifest.json", "清单放在包的最后");
    let body = &tar[last.body..last.body + last.size];
    assert_eq!(r.manifest_sha256, sha256_hex(body));
    let m: serde_json::Value = serde_json::from_slice(body).unwrap();
    assert_eq!(m["format"], "agentsoul-mobile-export/1");
    assert_eq!(m["label"], "换机前", "标签去掉首尾空白");
    assert_eq!(m["appVersion"], "0.1.0-test");
    assert!(m["createdAt"].as_str().is_some_and(|t| t.contains('T')));
    let files = m["files"].as_array().unwrap();
    assert_eq!((files.len(), r.files as usize), (es.len() - 1, es.len() - 1), "files 不算清单本身");
    for (f, e) in files.iter().zip(&es) {
        assert_eq!(format!("agentsoul/{}", f["path"].as_str().unwrap()), e.path, "顺序和包里一致");
        assert_eq!(f["bytes"].as_u64().unwrap() as usize, e.size);
        assert_eq!(f["sha256"].as_str().unwrap(), sha256_hex(&tar[e.body..e.body + e.size]), "{}", e.path);
    }
    assert!(!files.iter().any(|f| f["path"].as_str().unwrap().starts_with("config/")), "config/ 不出包");

    let (engine, _e) = open(dir.path(), true);
    let plain = rt.block_on(engine.export_bundle()).unwrap();
    assert!(!plain.path.is_empty() && plain.manifest_sha256.len() == 64);
    let err = rt.block_on(engine.export_bundle_labeled(Some("第一行\n第二行".into()))).unwrap_err();
    assert!(matches!(err, SoulError::Invalid { ref field, .. } if field == "label"), "{err:?}");
    let err = rt.block_on(engine.export_bundle_labeled(Some("长".repeat(81)))).unwrap_err();
    assert!(matches!(err, SoulError::Invalid { .. }), "{err:?}");
}

/// 认文件只看内容：导出包改名成 .jsonl 仍是 MobileExport，mo-ledger.jsonl 改名成 .zip 仍是 DesktopLedgerJsonl；
/// 没有清单的老包照样认（manifest_ok 为空）；别的都是 Unknown。内核不删调用方给的文件。
#[test]
fn verify_recognizes_kinds_by_content() {
    let rt = rt();
    let src = tempfile::tempdir().unwrap();
    let (bundle, r) = exported(&rt, src.path(), "会话一", Some("标签"));
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let inbox = inbox(dir.path());

    let renamed = inbox.join("bundle.jsonl");
    std::fs::copy(&bundle, &renamed).unwrap();
    let v = verify(&rt, &engine, &renamed);
    assert_eq!((v.kind, v.ok, v.manifest_ok), (BundleKind::MobileExport, true, Some(true)), "{:?}", v.problems);
    assert_eq!((v.files, v.bytes, v.label.as_deref()), (r.files, r.bytes, Some("标签")));
    assert_eq!(v.sessions, 1);
    assert!(v.ledger_rows >= 3, "首装种子两行加一条事实：{}", v.ledger_rows);
    assert!(v.created_at.is_some() && v.blocked.is_empty() && v.problems.is_empty());

    let old = inbox.join("old.tar");
    std::fs::write(&old, tar_end(without_manifest(&std::fs::read(&bundle).unwrap()))).unwrap();
    let v = verify(&rt, &engine, &old);
    assert_eq!((v.kind, v.ok, v.manifest_ok, v.label.clone()), (BundleKind::MobileExport, true, None, None), "{:?}", v.problems);
    assert_eq!(v.files, r.files);

    let ark = inbox.join("mo-ledger.zip");
    std::fs::write(&ark, desktop_jsonl()).unwrap();
    let v = verify(&rt, &engine, &ark);
    assert_eq!((v.kind, v.ok, v.ledger_rows, v.files, v.manifest_ok), (BundleKind::DesktopLedgerJsonl, true, 4, 1, None), "{:?}", v.problems);

    for (name, body) in [("notes.tar", "只是一段文字\n".to_string()), ("rows.jsonl", "{\"type\":\"fact\",\"text\":\"没有 row_id\"}\n".into())] {
        let other = inbox.join(name);
        std::fs::write(&other, body).unwrap();
        let v = verify(&rt, &engine, &other);
        assert_eq!((v.kind, v.ok), (BundleKind::Unknown, false), "{name}");
        assert!(!v.problems.is_empty());
        let rr = rt.block_on(engine.ark_restore(path_str(&other), false)).unwrap();
        assert_eq!((rr.kind, rr.restart_required, rr.imported_rows), (BundleKind::Unknown, false, 0));
        assert!(!rr.problems.is_empty());
    }

    assert!(matches!(rt.block_on(engine.ark_verify(path_str(&inbox.join("nope.tar")))), Err(SoulError::NotFound { .. })));
    assert!(matches!(rt.block_on(engine.ark_verify(path_str(&inbox))), Err(SoulError::Invalid { .. })), "目录不行");
    assert!(renamed.exists() && old.exists() && ark.exists(), "内核不删调用方给的文件");
}

/// 篡改包里一个文件（大小不变）：manifest_ok = false，不准还原，什么都不写。
#[test]
fn tampered_file_fails_manifest() {
    let rt = rt();
    let src = tempfile::tempdir().unwrap();
    let (bundle, _r) = exported(&rt, src.path(), "原样", None);
    let mut tar = std::fs::read(&bundle).unwrap();
    let es = entries(&tar);
    let victim = es.iter().find(|e| e.path.starts_with("agentsoul/soul/") && e.size > 0).expect("包里应有书房文件");
    let rel = victim.path.strip_prefix("agentsoul/").unwrap().to_string();
    tar[victim.body] ^= 0x01;
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let file = inbox(dir.path()).join("tampered.tar");
    std::fs::write(&file, &tar).unwrap();
    let v = verify(&rt, &engine, &file);
    assert_eq!((v.kind, v.ok, v.manifest_ok), (BundleKind::MobileExport, false, Some(false)));
    assert!(v.problems.iter().any(|p| p.contains("对不上") && p.contains(&rel)), "{:?}", v.problems);

    let root = data_root(dir.path());
    let before = snapshot(&root);
    let r = rt.block_on(engine.ark_restore(path_str(&file), false)).unwrap();
    assert!(!r.problems.is_empty() && !r.restart_required && r.restored_files == 0 && r.backup_path.is_none());
    assert_eq!(snapshot(&root), before);
    assert!(!pending_of(&root).exists(), "不准还原：暂存区都不建");
}

/// 路径穿越、绝对路径、白名单外、符号链接、超大文件都被拒；还原时一个字节都不写，包外也没有东西冒出来。
#[test]
fn traversal_outside_whitelist_and_oversize_rejected() {
    let rt = rt();
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let mut raw = [
        tar_entry("agentsoul/soul/ok.md", b'0', b"fine\n"),
        tar_entry("agentsoul/../evil.txt", b'0', b"evil\n"),
        tar_entry("agentsoul/soul/../../evil2.txt", b'0', b"evil\n"),
        tar_entry("/agentsoul/soul/abs.md", b'0', b"evil\n"),
        tar_entry("agentsoul/config/providers.json", b'0', b"{}\n"),
        tar_entry("agentsoul/workspace/x.txt", b'0', b"x\n"),
        tar_entry("agentsoul/soul/link", b'2', b""),
    ]
    .concat();
    // 最后一个条目声称 2 GiB、后面什么都没有：先按上限拒，再报包被截断
    raw.extend(header("agentsoul/hub/huge.bin", 2 << 30, b'0'));
    let file = inbox(dir.path()).join("evil.tar");
    std::fs::write(&file, &raw).unwrap();
    let v = verify(&rt, &engine, &file);
    assert_eq!((v.kind, v.ok), (BundleKind::MobileExport, false));
    let all = v.problems.join("\n");
    for want in ["agentsoul/../evil.txt", "agentsoul/soul/../../evil2.txt", "/agentsoul/soul/abs.md", "config/providers.json", "workspace/x.txt", "不允许链接", "超过上限 1024 MiB"] {
        assert!(all.contains(want), "缺 {want}：\n{all}");
    }

    let root = data_root(dir.path());
    let before = snapshot(&root);
    let r = rt.block_on(engine.ark_restore(path_str(&file), false)).unwrap();
    assert!(!r.problems.is_empty() && !r.restart_required);
    assert_eq!(snapshot(&root), before);
    assert!(!pending_of(&root).exists());
    for stray in ["evil.txt", "evil2.txt"] {
        assert!(!dir.path().join(stray).exists() && !dir.path().join("cache").join(stray).exists(), "{stray}");
    }
}

/// 包里带假 key（常见格式）或本机已配置 key 的原文：blocked 列出位置、不含内容，不准还原。
#[test]
fn bundle_with_fake_key_is_blocked() {
    let rt = rt();
    let src = tempfile::tempdir().unwrap();
    let (bundle, _r) = exported(&rt, src.path(), "干净", None);
    let base = without_manifest(&std::fs::read(&bundle).unwrap());
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    // 运行时拼出来：扫描规则能命中，仓库的隐私检查看不到整串
    let fake = format!("{}{}", "sk-", "fake0123456789abcdefEXAMPLE");
    let configured = format!("{}-{}", "fake-configured-key", "EXAMPLE-0042");
    engine.set_api_key("deepseek".into(), configured.clone()).unwrap();

    let leaky = inbox(dir.path()).join("leaky.tar");
    let diary = tar_entry("agentsoul/soul/50-日记/泄露.md", b'0', format!("# 日记\nkey 是 {fake}\n").as_bytes());
    std::fs::write(&leaky, tar_end([base.clone(), diary].concat())).unwrap();
    let v = verify(&rt, &engine, &leaky);
    assert_eq!((v.kind, v.ok, v.manifest_ok), (BundleKind::MobileExport, false, None));
    assert!(v.blocked.iter().any(|b| b.location == "soul/50-日记/泄露.md:2" && b.kind.contains("sk-")), "{:?}", v.blocked);
    assert!(!format!("{v:?}").contains(&fake), "报告里不带 key 原文");

    let mine = inbox(dir.path()).join("mine.tar");
    let note = tar_entry("agentsoul/soul/50-日记/备注.md", b'0', format!("备注\n{configured}\n").as_bytes());
    std::fs::write(&mine, tar_end([base, note].concat())).unwrap();
    let v = verify(&rt, &engine, &mine);
    assert!(!v.ok && v.blocked.iter().any(|b| b.location == "soul/50-日记/备注.md:2" && b.kind == "已配置的 API Key 原文"), "{:?}", v.blocked);
    assert!(!format!("{v:?}").contains(&configured));

    let root = data_root(dir.path());
    let before = snapshot(&root);
    for f in [&leaky, &mine] {
        let r = rt.block_on(engine.ark_restore(path_str(f), false)).unwrap();
        assert!(r.problems.iter().any(|p| p.contains("密钥")) && !r.restart_required, "{:?}", r.problems);
    }
    assert_eq!(snapshot(&root), before);
    assert!(!pending_of(&root).exists());
}

/// 预演（dry_run）：只校验、只统计，数据根和旁边一个字节都不写。
#[test]
fn dry_run_writes_nothing() {
    let rt = rt();
    let src = tempfile::tempdir().unwrap();
    let (bundle, r) = exported(&rt, src.path(), "来自旧手机", None);
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    engine.create_session(Some("本机会话".into())).unwrap();
    let ark = inbox(dir.path()).join("mo-ledger.jsonl");
    std::fs::write(&ark, desktop_jsonl()).unwrap();
    let root = data_root(dir.path());
    let before = snapshot(&root);
    let siblings = std::fs::read_dir(dir.path()).unwrap().count();

    let d = rt.block_on(engine.ark_restore(path_str(&bundle), true)).unwrap();
    assert_eq!((d.kind, d.dry_run, d.restored_files, d.restart_required, d.backup_path.clone()), (BundleKind::MobileExport, true, r.files, false, None));
    assert!(d.problems.is_empty(), "{:?}", d.problems);
    let d = rt.block_on(engine.ark_restore(path_str(&ark), true)).unwrap();
    assert_eq!((d.kind, d.imported_rows, d.skipped_rows, d.restart_required), (BundleKind::DesktopLedgerJsonl, 4, 0, false));
    verify(&rt, &engine, &bundle);
    verify(&rt, &engine, &ark);

    assert_eq!(snapshot(&root), before, "预演一个字节都不写");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), siblings, "数据根旁边也不建暂存区");
    assert_eq!(titles(&engine), ["本机会话"]);
}

/// 方舟 jsonl：当场并进账本（人签带过来、不带写入者），导两次第二次 0 行且一个字节都不写；
/// 导入的 lead 不算当前主导，也不能拿来给承诺开门。
#[test]
fn desktop_jsonl_imports_once_and_never_leads() {
    let rt = rt();
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let total0 = engine.ledger_page(LedgerQuery { after_row: 0, limit: 1, entry_type: None, keyword: None }).unwrap().total;
    let ark = inbox(dir.path()).join("mo-ledger.jsonl");
    std::fs::write(&ark, desktop_jsonl()).unwrap();

    let r = rt.block_on(engine.ark_restore(path_str(&ark), false)).unwrap();
    assert_eq!((r.kind, r.dry_run, r.imported_rows, r.skipped_rows, r.restart_required), (BundleKind::DesktopLedgerJsonl, false, 4, 0, false));
    assert!(r.problems.is_empty() && r.backup_path.is_none());
    let page = engine.ledger_page(LedgerQuery { after_row: 0, limit: 500, entry_type: None, keyword: None }).unwrap();
    assert_eq!(page.total, total0 + 4);
    let imported: Vec<&LedgerEntryView> = page.entries.iter().filter(|e| e.imported).collect();
    assert_eq!(imported.len(), 4);
    assert!(imported.iter().all(|e| e.actor_session.is_none() && e.audience == "self"));
    assert_eq!(imported.iter().filter(|e| e.by_user).map(|e| e.text.as_str()).collect::<Vec<_>>(), ["人确认过的事实"]);
    assert_eq!(imported.iter().find(|e| e.entry_type == "lead").map(|e| e.legacy_line), Some(Some(2)));
    assert!(engine.status().current_lead.is_none(), "导入的 lead 不算当前主导");
    let s = engine.create_session(None).unwrap();
    let draft = |ty: &str, text: &str, r: Option<&str>| LedgerDraft {
        entry_type: ty.into(),
        text: text.into(),
        ledger_ref: r.map(Into::into),
        feel: None,
        actor_uuid: s.actor_uuid.clone(),
        audience: None,
        scene: None,
    };
    let err = engine.ledger_append(draft("promise", "想借导入的 lead 写承诺", None)).unwrap_err();
    assert!(matches!(err, SoulError::Gate { ref code, .. } if code == "MO_NO_LEAD"), "{err:?}");

    let root = data_root(dir.path());
    let before = snapshot(&root);
    let again = rt.block_on(engine.ark_restore(path_str(&ark), false)).unwrap();
    assert_eq!((again.imported_rows, again.skipped_rows), (0, 0));
    assert_eq!(snapshot(&root), before, "同一个文件第二次一个字节都不写");
    let d = rt.block_on(engine.ark_restore(path_str(&ark), true)).unwrap();
    assert_eq!(d.imported_rows, 0, "预演也知道导过了");

    let lead = engine.ledger_append(draft("lead", "第 1 代主导：本机", Some("墨:1"))).unwrap();
    assert_eq!(engine.status().current_lead.map(|e| e.row_id), Some(lead.row_id), "本机写的 lead 才是当前主导");
}

/// 导出包完整走一遍：A 导出 → B 还原（暂存）→ 关引擎 → 重开时换上：会话和账本是 A 的，config/ 还是 B 的，
/// B 原来的数据在 backup_path；标记和暂存区都不在了；再开一次什么都不做。
#[test]
fn mobile_export_full_restore() {
    let rt = rt();
    let a = tempfile::tempdir().unwrap();
    let key_a = format!("{}-{}", "fake-key-phone-a", "EXAMPLE-0001");
    let bundle = {
        let (engine, _e) = open(a.path(), true);
        engine.set_api_key("deepseek".into(), key_a.clone()).unwrap();
        drop(engine);
        exported(&rt, a.path(), "旅行计划", Some("换机")).0
    };
    let b = tempfile::tempdir().unwrap();
    let root = data_root(b.path());
    let picked = inbox(b.path()).join("用户选的.tar");
    std::fs::copy(&bundle, &picked).unwrap();
    let (engine, _e) = open(b.path(), true);
    engine.set_api_key("deepseek".into(), format!("{}-{}", "fake-key-phone-b", "EXAMPLE-0002")).unwrap();
    engine.create_session(Some("B 自己的会话".into())).unwrap();

    let r = rt.block_on(engine.ark_restore(path_str(&picked), false)).unwrap();
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!((r.kind, r.dry_run, r.restart_required, r.imported_rows), (BundleKind::MobileExport, false, true, 0));
    assert!(r.restored_files > 10);
    let backup = PathBuf::from(r.backup_path.clone().unwrap());
    assert_eq!(backup.parent(), root.parent(), "备份和数据根同级");
    assert!(backup.file_name().unwrap().to_string_lossy().starts_with("agentsoul.before-restore-"));
    assert!(!backup.exists(), "还没换");
    assert!(pending_of(&root).join(".restore-ready").is_file());
    assert_eq!(titles(&engine), ["B 自己的会话"], "重启之前现在的数据一点没动");
    let config_b = tree(&root.join("config"));
    assert!(!config_b.is_empty());
    drop(engine);

    let (engine, _e) = open(b.path(), true);
    let note = engine.bootstrap_report().restore_note.expect("应报换根结果");
    assert!(note.contains("已换上") && note.contains("换机"), "{note}");
    assert!(engine.read_only_state().is_none());
    assert_eq!(titles(&engine), ["旅行计划"], "会话回来了");
    assert!(ledger_texts(&engine).iter().any(|t| t == "旅行计划：记下的事实"), "账本回来了");
    assert_eq!(tree(&root.join("config")), config_b, "config/ 还是本机的");
    assert!(engine.providers().iter().any(|p| p.id.starts_with("deepseek") && p.key_state == KeyState::Stored), "本机的 key 还在、解得开");
    for (rel, bytes) in snapshot(&root) {
        assert!(!bytes.windows(key_a.len()).any(|w| w == key_a.as_bytes()), "A 的 key 不该出现：{rel}");
    }
    assert!(backup.is_dir(), "原来的数据在 backup_path");
    let old = soul_core::session::SessionStore::new(soul_core::paths::Paths::existing(&backup, b.path().join("cache")));
    assert_eq!(old.list().unwrap().into_iter().filter_map(|m| m.title).collect::<Vec<_>>(), ["B 自己的会话"]);
    assert!(!root.join(".restore-ready").exists() && !pending_of(&root).exists());
    assert!(picked.exists(), "内核不删调用方给的文件");
    drop(engine);

    let (engine, _e) = open(b.path(), true);
    assert_eq!(engine.bootstrap_report().restore_note, None, "换完就没有待换的了");
    assert_eq!(titles(&engine), ["旅行计划"]);
}

/// 换根中途失败（旧根已挪走、暂存区已换进来，拷本机设置时出错）：退回原来的数据，暂存区作废，不留备份目录。
/// 失败条件是构造的：暂存区里塞一个叫 config 的普通文件。
#[test]
fn swap_failure_rolls_back() {
    let rt = rt();
    let a = tempfile::tempdir().unwrap();
    let (bundle, _r) = exported(&rt, a.path(), "不该换上", None);
    let b = tempfile::tempdir().unwrap();
    let root = data_root(b.path());
    let (engine, _e) = open(b.path(), true);
    engine.set_api_key("deepseek".into(), format!("{}-{}", "fake-key-rollback", "EXAMPLE-0003")).unwrap();
    engine.create_session(Some("B 的会话".into())).unwrap();
    let rows = ledger_texts(&engine);
    let r = rt.block_on(engine.ark_restore(path_str(&bundle), false)).unwrap();
    assert!(r.restart_required, "{:?}", r.problems);
    std::fs::write(pending_of(&root).join("config"), "不是目录").unwrap();
    let config_b = tree(&root.join("config"));
    drop(engine);

    let (engine, _e) = open(b.path(), true);
    let note = engine.bootstrap_report().restore_note.expect("应报换根结果");
    assert!(note.contains("退回"), "{note}");
    assert_eq!(titles(&engine), ["B 的会话"]);
    assert_eq!(ledger_texts(&engine), rows);
    assert_eq!(tree(&root.join("config")), config_b);
    assert!(!pending_of(&root).exists(), "暂存区作废");
    assert!(backups_of(b.path()).is_empty(), "退回后不留备份目录：{:?}", backups_of(b.path()));
    drop(engine);
    let (engine, _e) = open(b.path(), true);
    assert_eq!(engine.bootstrap_report().restore_note, None, "作废了就不会再换");
}

/// 整体只读（别的进程拿着单写锁）：arkRestore 报 ReadOnly（预演照样能用），暂存好的还原暂缓、一个字节都不写；
/// 锁放开后再开就换上。
#[test]
fn read_only_rejects_restore_and_postpones_swap() {
    let rt = rt();
    let a = tempfile::tempdir().unwrap();
    let (bundle, _r) = exported(&rt, a.path(), "等锁放开", None);
    let b = tempfile::tempdir().unwrap();
    let root = data_root(b.path());
    let (engine, _e) = open(b.path(), true);
    let r = rt.block_on(engine.ark_restore(path_str(&bundle), false)).unwrap();
    assert!(r.restart_required, "{:?}", r.problems);
    drop(engine);

    let other = soul_core::fsx::SingleWriterLock::acquire(&root.join(".lock"), "另一个进程", "t").unwrap();
    let before = snapshot(&root);
    let (engine, _e) = open(b.path(), true);
    assert_eq!(engine.read_only_state().map(|s| s.level), Some(ReadOnlyLevel::Whole));
    let note = engine.bootstrap_report().restore_note.expect("应报暂缓");
    assert!(note.contains("暂缓"), "{note}");
    let err = rt.block_on(engine.ark_restore(path_str(&bundle), false)).unwrap_err();
    assert!(matches!(err, SoulError::ReadOnly { .. }), "{err:?}");
    let d = rt.block_on(engine.ark_restore(path_str(&bundle), true)).unwrap();
    assert!(d.problems.is_empty() && d.restored_files > 0);
    assert_eq!(snapshot(&root), before, "整体只读：一个字节都不写");
    assert!(pending_of(&root).join(".restore-ready").is_file(), "暂存区原样留着");
    drop(engine);
    drop(other);

    let (engine, _e) = open(b.path(), true);
    assert!(engine.bootstrap_report().restore_note.is_some_and(|n| n.contains("已换上")));
    assert_eq!(titles(&engine), ["等锁放开"]);
}
