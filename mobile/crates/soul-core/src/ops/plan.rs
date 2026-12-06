//! 引导器：只给出下一件该做的事（移植 v3 `kit/echo/plan.mjs`，DESIGN.md §2.7）。
//!
//! 一次只给一件，并说清为什么是这件：按依赖顺序找到第一件没做完的就停，后面的不提。
//!
//! 和 v3 不同的两处，都出自 SANDBOX 判据「工具不许编造」（洞八：`install.js` 写死了根本不存在的脚本）：
//! - 「骨架」这一步的判据从骨架清单推出来。v3 在这里写死了两个目录名。
//! - 这个构建里还没有的功能，不当成下一步推给用户。每一步登记它依赖哪个组件槽位，
//!   组件表里没有这个槽位就跳过，并在 `skipped` 里写明（例如 P1 还没有检索索引和首启向导）。

use std::fs;

use serde::Serialize;

use crate::components::{has, slot, Component};
use crate::doctor;
use crate::install_marker::InstallMarker;
use crate::ledger::{Ledger, SYSTEM_SEED_SESSION_ID};
use crate::paths::Paths;
use crate::placeholder::find_placeholders;
use crate::skeleton::SkeletonManifest;

/// 引导器看到的东西。清单和组件表都由调用方给，测试里可以换掉。
pub struct PlanInput<'a> {
    pub paths: &'a Paths,
    pub ledger: &'a Ledger,
    pub skeleton: &'a SkeletonManifest<'a>,
    pub components: &'a [Component],
}

type Check = fn(&PlanInput<'_>) -> Result<(), Vec<String>>;

/// 一步：做没做完由 `check` 判断；`needs` 指向组件槽位，组件表里没有就跳过这一步。
pub struct Step {
    pub id: &'static str,
    pub title: &'static str,
    pub why: &'static str,
    pub needs: &'static str,
    check: Check,
}

/// 步骤表：按依赖顺序，前面的没做完，后面的没意义（同 v3）。
pub const STEPS: &[Step] = &[
    Step {
        id: "config",
        title: "数据根就位",
        why: "书房和记忆中枢都在数据根里。它不在，后面每一步都会失败。",
        needs: slot::INSTALL_MARKER,
        check: check_config,
    },
    Step {
        id: "dirs",
        title: "把骨架搭起来",
        why: "每个目录各有各的用途，混在一起之后，所有东西都会变成一堆文件。",
        needs: slot::BOOTSTRAP,
        check: check_dirs,
    },
    Step {
        id: "self-src",
        title: "填你的自我层",
        why: "这一页每一轮都会被读到。它决定「你是谁」，所以只能你自己写，装配器不会替你编。",
        needs: slot::ONBOARDING,
        check: check_self_src,
    },
    Step {
        id: "ledger",
        title: "写下你自己的第一条账",
        why: "账本只追加、什么都不删。只有首装种子的时候，那还不算你的。",
        needs: slot::LEDGER,
        check: check_ledger,
    },
    Step {
        id: "index",
        title: "建索引",
        why: "索引是「搜索」那层的底。没有它，只能扫原文。",
        needs: slot::ECHO_INDEX,
        check: check_index,
    },
    Step {
        id: "doctor",
        title: "做一次体检",
        why: "体检是「坏了会有人告诉你」的那层保险。它报 error 的时候，别往上加东西。",
        needs: slot::DOCTOR,
        check: check_doctor,
    },
];

/// 因为这个构建里还没有对应功能而跳过的一步。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skipped {
    pub id: &'static str,
    /// 缺的组件槽位。
    pub needs: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NextStep {
    pub done: bool,
    /// 第几步（从 1 起）；全部做完时等于 `total`。
    pub step: usize,
    pub total: usize,
    /// 全部做完时为 None。
    pub id: Option<&'static str>,
    pub title: &'static str,
    pub why: Option<&'static str>,
    /// 挡住这一步的是什么。
    pub detail: Vec<String>,
    pub skipped: Vec<Skipped>,
}

/// 找到第一件没做完的事。
pub fn next_step(input: &PlanInput<'_>) -> NextStep {
    let total = STEPS.len();
    let mut skipped = Vec::new();
    for (i, s) in STEPS.iter().enumerate() {
        if !has(input.components, s.needs) {
            skipped.push(Skipped { id: s.id, needs: s.needs });
            continue;
        }
        if let Err(detail) = (s.check)(input) {
            return NextStep { done: false, step: i + 1, total, id: Some(s.id), title: s.title, why: Some(s.why), detail, skipped };
        }
    }
    NextStep { done: true, step: total, total, id: None, title: "骨架立起来了", why: None, detail: vec![], skipped }
}

fn check_config(i: &PlanInput<'_>) -> Result<(), Vec<String>> {
    if !i.paths.root().is_dir() {
        return Err(vec!["数据根不存在".into()]);
    }
    match fs::read(i.paths.install_marker()) {
        Err(_) => Err(vec!["install.json 不存在：首装没有完成，重新打开 App 会自动补齐".into()]),
        Ok(bytes) => match serde_json::from_slice::<InstallMarker>(&bytes) {
            Ok(_) => Ok(()),
            Err(e) => Err(vec![format!("install.json 解析不了：{e}")]),
        },
    }
}

fn check_dirs(i: &PlanInput<'_>) -> Result<(), Vec<String>> {
    let missing = i.skeleton.missing(i.paths.root());
    if missing.is_empty() {
        return Ok(());
    }
    let n = missing.len();
    let mut detail: Vec<String> = missing.into_iter().take(20).map(|m| format!("缺 {m}")).collect();
    if n > 20 {
        detail.push(format!("……还有 {} 项", n - 20));
    }
    Err(detail)
}

fn check_self_src(i: &PlanInput<'_>) -> Result<(), Vec<String>> {
    match fs::read_to_string(i.paths.hub().join("SELF.src.md")) {
        Err(_) => Err(vec!["SELF.src.md 不存在".into()]),
        Ok(text) => {
            let ph = find_placeholders(&text);
            if ph.is_empty() { Ok(()) } else { Err(ph.into_iter().map(|p| format!("还差 {p}")).collect()) }
        }
    }
}

fn check_ledger(i: &PlanInput<'_>) -> Result<(), Vec<String>> {
    // 首装种子是教材，不算「你写过」；导入的历史行是你自己的，算
    let seeds = i.ledger.entries().iter().filter(|e| e.actor_session.as_deref() == Some(SYSTEM_SEED_SESSION_ID)).count();
    if (i.ledger.len() as usize) > seeds {
        Ok(())
    } else {
        Err(vec![format!("账本里只有 {seeds} 条首装种子")])
    }
}

fn check_index(i: &PlanInput<'_>) -> Result<(), Vec<String>> {
    // 索引的提交点是原子替换 hub/index/meta.json（DESIGN.md「2-gram 索引增量分片」）
    if i.paths.hub().join("index").join("meta.json").is_file() { Ok(()) } else { Err(vec!["还没有索引".into()]) }
}

fn check_doctor(i: &PlanInput<'_>) -> Result<(), Vec<String>> {
    let r = doctor::run(&doctor::Context::new(i.paths, Some(i.ledger)), doctor::Mode::Fast);
    let errors: Vec<String> = r
        .checks
        .iter()
        .filter(|c| c.status == doctor::Status::Error)
        .map(|c| format!("{}：{}", c.label, c.detail))
        .collect();
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::components;
    use crate::ledger::{AppendRequest, SeedInfo};
    use crate::skeleton::{Template, BUILTIN, DIRS, EMPTY_FILES, TEMPLATES};

    const USER: &str = "11111111-1111-4111-8111-111111111111";

    fn fresh() -> (tempfile::TempDir, Paths, Ledger) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path().join("data"), dir.path().join("cache")).unwrap();
        let mut ledger = Ledger::open(&paths.ledger_dir(), &paths.import_batches()).unwrap();
        let seed = SeedInfo { device_model: "test".into(), platform: "test".into(), android_api: 35, app_version: "0.1.0".into() };
        crate::ops::ensure(&paths, &mut ledger, &seed, "0.1.0", "t").unwrap();
        (dir, paths, ledger)
    }

    fn next(paths: &Paths, ledger: &Ledger, skeleton: &SkeletonManifest<'_>, components: &[Component]) -> NextStep {
        next_step(&PlanInput { paths, ledger, skeleton, components })
    }

    fn without(slot: &str) -> Vec<Component> {
        components().into_iter().filter(|c| c.slot != slot).collect()
    }

    /// 首启向导做的事：填掉自我层的占位符，再重新装配 SELF（同 soul-ffi 的 complete_onboarding）。
    fn onboard(paths: &Paths) {
        let p = paths.hub().join("SELF.src.md");
        let (filled, n) = crate::placeholder::fill(&fs::read_to_string(&p).unwrap(), &[("{助手名称}", "小墨"), ("{用户称呼}", "你")]);
        assert!(n >= 2, "{n}");
        crate::fsx::atomic_write(&p, filled.as_bytes()).unwrap();
        crate::echo::self_asm::assemble(paths).unwrap();
    }

    /// SANDBOX 判据「工具不许编造」：改动清单或组件表（探测结果）后，输出跟着变。
    #[test]
    fn steps_derived_from_manifest() {
        let (_d, paths, mut ledger) = fresh();
        let real = components();

        // 1. 首装完：这一版有首启向导（P5 起），下一件是填自我层，并点名两个没填的占位符
        let n = next(&paths, &ledger, &BUILTIN, &real);
        assert_eq!(n.id, Some("self-src"), "{n:?}");
        assert_eq!(n.step, 3);
        assert_eq!(n.detail, ["还差 {助手名称}", "还差 {用户称呼}"]);
        assert!(n.skipped.is_empty(), "{n:?}");

        // 2. 清单里多一个目录、多一份模板：下一件立刻变成搭骨架，并点名缺的是什么
        let dirs: Vec<&str> = DIRS.iter().copied().chain(["soul/99-新增目录"]).collect();
        let templates: Vec<Template> =
            TEMPLATES.iter().copied().chain([Template { path: "soul/99-新增.md", content: "x" }]).collect();
        let changed = SkeletonManifest { dirs: &dirs, templates: &templates, empty_files: EMPTY_FILES };
        let n = next(&paths, &ledger, &changed, &real);
        assert_eq!(n.id, Some("dirs"));
        assert_eq!(n.detail, ["缺 soul/99-新增目录/", "缺 soul/99-新增.md"]);

        // 3. 组件表里拿掉首启向导：自我层这一步跳过而不是卡住，下一件是写第一条账
        let n = next(&paths, &ledger, &BUILTIN, &without(slot::ONBOARDING));
        assert_eq!(n.id, Some("ledger"), "{n:?}");
        assert_eq!(n.step, 4);
        let skipped: Vec<_> = n.skipped.iter().map(|s| s.id).collect();
        assert_eq!(skipped, ["self-src"], "第 4 步之前只跳过了自我层");

        // 4. 做完首启向导、写下自己的第一条账：这两步都过了；这一版有索引组件（P4 起），下一件是建索引
        onboard(&paths);
        ledger
            .append(AppendRequest { entry_type: "fact".into(), text: "第一条".into(), session_id: Some(USER.into()), ..Default::default() })
            .unwrap();
        let n = next(&paths, &ledger, &BUILTIN, &real);
        assert_eq!(n.id, Some("index"), "{n:?}");
        assert!(n.skipped.is_empty(), "{n:?}");

        // 5. 建好索引：体检通过，全部做完；组件表里拿掉索引、索引也不在：这一步跳过而不是卡住
        crate::echo::ngram::update(&paths, &crate::session::SessionStore::new(paths.clone())).unwrap();
        let n = next(&paths, &ledger, &BUILTIN, &real);
        assert!(n.done, "{n:?}");
        fs::remove_file(paths.hub().join("index").join("meta.json")).unwrap();
        let n = next(&paths, &ledger, &BUILTIN, &without(slot::ECHO_INDEX));
        assert!(n.done, "{n:?}");
        let skipped: Vec<_> = n.skipped.iter().map(|s| s.id).collect();
        assert_eq!(skipped, ["index"]);
        let n = next(&paths, &ledger, &BUILTIN, &real);
        assert_eq!(n.id, Some("index"), "组件表里有索引、磁盘上没有：下一件是建索引");

        // 6. 磁盘上删掉一个骨架目录：下一件回到搭骨架
        fs::remove_dir_all(paths.root().join("soul/90-历代根会话")).unwrap();
        let n = next(&paths, &ledger, &BUILTIN, &real);
        assert_eq!((n.id, n.detail.as_slice()), (Some("dirs"), ["缺 soul/90-历代根会话/".to_string()].as_slice()));
    }

    #[test]
    fn doctor_errors_block_the_last_step() {
        let (_d, paths, mut ledger) = fresh();
        onboard(&paths);
        ledger
            .append(AppendRequest { entry_type: "fact".into(), text: "x".into(), session_id: Some(USER.into()), ..Default::default() })
            .unwrap();
        crate::echo::ngram::update(&paths, &crate::session::SessionStore::new(paths.clone())).unwrap();
        fs::remove_file(paths.install_marker()).unwrap();
        // install.json 没了：第 1 步就挡住
        let n = next(&paths, &ledger, &BUILTIN, &components());
        assert_eq!(n.id, Some("config"));
        // 去掉首装组件，模拟只剩体检能判断：体检把 install 的 error 报出来
        let n = next(&paths, &ledger, &BUILTIN, &without(slot::INSTALL_MARKER));
        assert_eq!(n.id, Some("doctor"));
        assert!(n.detail.iter().any(|d| d.starts_with("安装标记")), "{:?}", n.detail);
    }
}
