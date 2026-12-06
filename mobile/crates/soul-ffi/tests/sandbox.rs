//! SANDBOX 判据测试（DESIGN.md §7.2）里要整体打开引擎的那几条。由 `cargo xtask sandbox` 运行。
//!
//! - 判据 ①「装了不等于生效，要验身份」：在全新的临时数据根上打开引擎，`info().components` 如实报出
//!   每个已落地槽位的实现和版本，并与能力清单的对照表一致。
//! - 判据 ④「真正整体跑一次」的主机部分：整体打开引擎、跑深检，全部干净。用模拟 LLM 跑回合的部分在 P3 补上。
#![cfg(feature = "sandbox-tests")]

mod common;

use common::*;
use soul_core::components::{slot, slot_def, Owner, BUILD_PHASE, SLOTS};
use soul_core::manifest::REQUIRED_SLOT_PLAN;
use soul_ffi::{CheckStatus, DoctorMode};

#[tokio::test]
async fn boot_full_engine_and_doctor_deep_clean() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, events) = open(dir.path(), false);
    let r = engine.run_doctor(DoctorMode::Deep).await;
    // net（LLM 连通）不计入总判定：全新数据根上还没填 key，它报 warn 是如实的
    let bad: Vec<_> = r
        .checks
        .iter()
        .filter(|c| !soul_core::doctor::NOT_IN_OVERALL.contains(&c.id.as_str()))
        .filter(|c| matches!(c.status, CheckStatus::Error | CheckStatus::Warn))
        .map(|c| format!("{} {:?}：{} {:?}", c.id, c.status, c.detail, c.evidence))
        .collect();
    assert!(bad.is_empty(), "全新数据根上深检不干净：\n{}", bad.join("\n"));
    assert_eq!(r.overall, CheckStatus::Ok);
    assert!(r.checks.iter().any(|c| c.id == "mo" && c.status == CheckStatus::Ok));
    assert_eq!(events.wait_reports(1)[0], r);
    // 关掉再开一次，深检依旧干净（首装是幂等的，没有残留的临时文件或未登记的落盘）
    drop(engine);
    let (engine, _events) = open(dir.path(), false);
    assert_eq!(engine.run_doctor(DoctorMode::Deep).await.overall, CheckStatus::Ok);
}

#[test]
fn fresh_root_reports_effective_components() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), false);
    let info = engine.info();
    let find = |name: &str| info.components.iter().find(|c| c.slot == name);

    // 1. 到了阶段的槽位（不论哪一层报告）都在，实现名来自真函数，版本不为空
    for d in SLOTS.iter().filter(|d| d.phase <= BUILD_PHASE) {
        let c = find(d.name).unwrap_or_else(|| panic!("{} 登记在 {:?}，引擎没有报", d.name, d.phase));
        assert!(c.implementation.contains("::"), "{} 的实现名不像函数路径：{}", d.name, c.implementation);
        assert!(!c.version.is_empty(), "{} 没有版本", d.name);
        if d.owner == Owner::Core {
            assert!(c.implementation.starts_with("soul_core::"), "{} 应由 soul-core 实现：{}", d.name, c.implementation);
        }
    }

    // 2. 报出来的每一项都登记过，且不重复：不许冒出登记表里没有的东西
    for c in &info.components {
        assert!(slot_def(&c.slot).is_some(), "{} 没有登记", c.slot);
    }
    let mut names: Vec<_> = info.components.iter().map(|c| c.slot.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), info.components.len(), "槽位重复");

    // 3. 设计点名要验的几项：账本、锁的实现指向真函数。包尾、压缩器、索引到了阶段才有，
    //    到阶段前由第 1 条兜住「该有的必须有」；没有真函数就报不出实现名，所以也冒报不了。
    assert!(find(slot::LEDGER).unwrap().implementation.starts_with("soul_core::ledger::"));
    assert!(find(slot::SINGLE_WRITER_LOCK).unwrap().implementation.starts_with("soul_core::fsx::"));
    for later in [slot::RUNTIME_TAIL, slot::ECHO_COMPACTOR, slot::ECHO_INDEX] {
        assert!(slot_def(later).is_some(), "{later} 应在登记表里");
    }

    // 4. 与清单一致：v3 能力清单里每个必需格，到了阶段的都有组件报到
    for p in REQUIRED_SLOT_PLAN {
        let d = slot_def(p.component).unwrap();
        if d.phase <= BUILD_PHASE {
            assert!(find(p.component).is_some(), "清单 {} #{} 由 {} 满足，引擎没有报", p.layer, p.index, p.component);
        }
    }
}
