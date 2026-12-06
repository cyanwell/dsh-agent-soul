//! v3 能力清单（`soul/04-manifest.json`，6 层 14 格）与手机端的对照（DESIGN.md §2.6）。
//!
//! 清单本身只读、嵌在程序里，不写进设备。[`REQUIRED_SLOT_PLAN`] 说清楚每一个必需格在手机端由哪个
//! 组件槽位满足；槽位在哪个阶段落地、现在有没有实现，都查组件登记表，不在这里另写一份。

use serde::Deserialize;

use crate::components::slot;
use crate::skeleton::V3_MANIFEST_JSON;

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub version: String,
    pub layers: Vec<ManifestLayer>,
    pub assembly_order: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ManifestLayer {
    pub id: String,
    pub name: String,
    pub manages: String,
    pub slots: Vec<Slot>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Slot {
    pub what: String,
    pub required: bool,
    pub failure: String,
    pub check: String,
    #[serde(default)]
    pub examples: Vec<String>,
}

pub fn v3_manifest() -> Manifest {
    serde_json::from_str(V3_MANIFEST_JSON).expect("内嵌的 v3 能力清单一定能解析")
}

/// 一个必需格在手机端的落点。
#[derive(Debug, Clone, Copy)]
pub struct SlotPlan {
    /// 清单里的层 id。
    pub layer: &'static str,
    /// 这一层里的第几格（从 0 起）。
    pub index: usize,
    /// 由哪个组件槽位满足。
    pub component: &'static str,
    pub note: &'static str,
}

const fn plan(layer: &'static str, index: usize, component: &'static str, note: &'static str) -> SlotPlan {
    SlotPlan { layer, index, component, note }
}

/// 手机端怎么满足 v3 清单里的必需格。
pub const REQUIRED_SLOT_PLAN: &[SlotPlan] = &[
    plan("I-echo", 0, slot::ECHO_COMPACTOR, "带门牌的压缩与裁剪"),
    plan("I-echo", 1, slot::ECHO_INDEX, "2-gram 分片索引与 soul_echo_search / soul_echo_open"),
    plan("I-echo", 2, slot::DOCTOR, "检查项注册表"),
    plan("I-echo", 3, slot::SELF_ASSEMBLER, "SELF 装配进正文"),
    plan("II-vital", 0, slot::VITAL_BUDGET, "BudgetMeter 与 LoopGuard"),
    plan("II-vital", 1, slot::VITAL_GOAL, "goal / todo 工具与 VITAL.md"),
    plan("IV-archive", 0, slot::BOOTSTRAP, "书房门面文件（soul/00-书房地图.md 等）由首装写入"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::{components, has, slot_def, BUILD_PHASE};

    /// 清单能解析；每个必需格都有落点；落点到了阶段的，组件表里必须真有实现。
    #[test]
    fn v3_manifest_parses_and_required_slots_implemented() {
        let m = v3_manifest();
        assert_eq!(m.version, "3.0.0");
        assert_eq!(m.layers.len(), 6, "v3 是六层");
        let slots: usize = m.layers.iter().map(|l| l.slots.len()).sum();
        assert_eq!(slots, 14, "6 层 14 格");
        for l in &m.layers {
            for (i, s) in l.slots.iter().enumerate() {
                let planned = REQUIRED_SLOT_PLAN.iter().any(|p| p.layer == l.id && p.index == i);
                if s.required {
                    assert!(planned, "必需格 {} #{i}（{}）在手机端没有落点", l.id, s.what);
                }
                assert!(!s.failure.is_empty() && !s.check.is_empty(), "{} #{i} 缺失败模式或检测法", l.id);
            }
        }
        let implemented = components();
        for p in REQUIRED_SLOT_PLAN {
            let layer = m.layers.iter().find(|l| l.id == p.layer).expect("对照表里的层在清单里");
            assert!(
                layer.slots.get(p.index).is_some_and(|s| s.required),
                "{} #{} 不是必需格，不该出现在对照表里",
                p.layer,
                p.index
            );
            let d = slot_def(p.component).unwrap_or_else(|| panic!("{} 没有在组件登记表里", p.component));
            if d.phase <= BUILD_PHASE {
                assert!(
                    has(&implemented, p.component),
                    "{} #{} 计划在 {:?} 由 {} 满足，但 {:?} 构建里没有这个组件",
                    p.layer,
                    p.index,
                    d.phase,
                    p.component,
                    BUILD_PHASE
                );
            }
        }
        // 档案层的门面必须是文件，不能拿面板顶替（v3 manifest:95）
        assert!(crate::skeleton::TEMPLATES.iter().any(|t| t.path == "soul/00-书房地图.md"));
    }
}
