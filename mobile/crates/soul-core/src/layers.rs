//! 六层登记（DESIGN.md §2.2、§2.3）：每层都必须把四条判据填齐。
//!
//! ① 管什么稀缺资源 ② 唯一权威源（Ⅲ 能力层不进权威源，必须写明理由） ③ 失败模式 + 检测法（每条指向一个
//! doctor 检查项）④ 接口。字段都不是可选项，漏填就编译不过；内容是否齐全由测试核对。

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LayerId {
    Echo,
    Vital,
    Capability,
    Archive,
    Ops,
    Event,
}

impl LayerId {
    pub fn roman(self) -> &'static str {
        match self {
            LayerId::Echo => "Ⅰ",
            LayerId::Vital => "Ⅱ",
            LayerId::Capability => "Ⅲ",
            LayerId::Archive => "Ⅳ",
            LayerId::Ops => "Ⅴ",
            LayerId::Event => "Ⅵ",
        }
    }
}

/// ② 唯一权威源。
#[derive(Debug, Clone, Copy)]
pub enum Authority {
    /// 数据根下的相对路径模式（与 `authority::RULES` 的模式逐字相同）。
    Decls(&'static [&'static str]),
    /// 不进权威源（只有能力层可以），必须写明理由。
    NotApplicable { why: &'static str },
}

/// ③ 一条失败模式，以及发现它的 doctor 检查项。
#[derive(Debug, Clone, Copy)]
pub struct FailureMode {
    pub looks_like: &'static str,
    pub check_id: &'static str,
}

/// ④ 接口：工具、事件、界面入口。
#[derive(Debug, Clone, Copy)]
pub struct Interface {
    pub tools: &'static [&'static str],
    pub events: &'static [&'static str],
    pub ui: &'static [&'static str],
}

#[derive(Debug, Clone, Copy)]
pub struct LayerSpec {
    pub id: LayerId,
    pub name: &'static str,
    /// ① 管的是哪种稀缺资源。
    pub resource: &'static str,
    pub authority: Authority,
    pub failure_modes: &'static [FailureMode],
    pub interface: Interface,
}

pub const LAYERS: &[LayerSpec] = &[
    LayerSpec {
        id: LayerId::Echo,
        name: "ECHO · 生命核心",
        resource: "上下文空间：会满，满了要丢，丢了还要能找回来",
        authority: Authority::Decls(&[
            "ledger/02-墨/seg-*.jsonl",
            "ledger/02-墨/MANIFEST.json",
            "sessions/*/frames.jsonl",
            "sessions-archive/*/frames.jsonl",
            "hub/SELF.src.md",
            "hub/USER.md",
            "hub/MEMORY.md",
            "hub/continuity/arm.json",
        ]),
        failure_modes: &[
            FailureMode { looks_like: "压缩后回取链断了：门牌指向的原文取不回来", check_id: "doorsign" },
            FailureMode { looks_like: "门牌解析器或抽样回取失败", check_id: "anchor" },
            FailureMode { looks_like: "索引过期，检索不到新内容", check_id: "index" },
            FailureMode { looks_like: "SELF 超预算或活体段过期", check_id: "self" },
            FailureMode { looks_like: "账本被改动、断链或写坏", check_id: "mo" },
        ],
        interface: Interface {
            tools: &[
                "soul_echo_search",
                "soul_echo_open",
                "soul_echo_stats",
                "soul_recall",
                "soul_frame",
                "soul_query",
                "soul_file",
                "soul_self",
                "soul_persona",
                "soul_ledger",
                "soul_ledger_append",
                "soul_ledger_trace",
            ],
            events: &[],
            ui: &["账本页", "对话页"],
        },
    },
    LayerSpec {
        id: LayerId::Vital,
        name: "VITAL · 稳态",
        resource: "时间与方向：预算会烧光，轮数有限",
        authority: Authority::Decls(&["soul/30-状态/VITAL.md", "hub/heartbeat/state.json", "hub/heartbeat/autonomy.json"]),
        failure_modes: &[
            FailureMode { looks_like: "预算烧穿、水位越线", check_id: "vital" },
            FailureMode { looks_like: "只想不做、重复输出、绕圈", check_id: "loop" },
            FailureMode { looks_like: "心跳长期没跑", check_id: "heartbeat" },
            FailureMode { looks_like: "时钟回拨或跳变", check_id: "clock" },
        ],
        interface: Interface { tools: &["todo_write", "todo_read", "goal", "soul_context", "soul_autonomy", "soul_compact"], events: &["heartbeat"], ui: &["设置页·心跳"] },
    },
    LayerSpec {
        id: LayerId::Capability,
        name: "能力",
        resource: "不管稀缺资源",
        authority: Authority::NotApplicable { why: "换一套能力，你还是你：能力不是身份的一部分，所以不进权威源（v3 00-layers.md）" },
        failure_modes: &[
            FailureMode { looks_like: "工具超时、被守卫否决", check_id: "tools" },
            FailureMode { looks_like: "工具越出沙盒", check_id: "sandbox" },
        ],
        interface: Interface { tools: &["read_file", "write_file", "web_fetch", "ask_user", "soul_skill"], events: &[], ui: &["审批弹窗"] },
    },
    LayerSpec {
        id: LayerId::Archive,
        name: "档案",
        resource: "对外可访问：唯一看得见的那一层",
        authority: Authority::Decls(&["soul/00-*.md", "soul/20-档案/**", "soul/10-宪章/**"]),
        failure_modes: &[FailureMode { looks_like: "门面文件缺失或为空（不能拿面板顶替）", check_id: "archive" }],
        interface: Interface { tools: &[], events: &[], ui: &["书房浏览", "导出"] },
    },
    LayerSpec {
        id: LayerId::Ops,
        name: "运维",
        resource: "让前四层持续跑下去",
        authority: Authority::Decls(&["install.json"]),
        failure_modes: &[
            FailureMode { looks_like: "骨架缺件、模板被删", check_id: "assets" },
            FailureMode { looks_like: "升级后的迁移没做", check_id: "migrate" },
        ],
        interface: Interface { tools: &["soul_health", "soul_diagnose", "soul_sessions"], events: &[], ui: &["首启向导", "体检页"] },
    },
    LayerSpec {
        id: LayerId::Event,
        name: "事件层",
        resource: "人的注意力：什么值得叫醒我、什么只记录、什么必须问你",
        authority: Authority::Decls(&[
            "events/envelopes.jsonl",
            "soul/30-状态/事件队列.jsonl",
            "soul/30-状态/待发.jsonl",
            "soul/30-状态/回执.jsonl",
        ]),
        failure_modes: &[FailureMode { looks_like: "上报丢失、重复投递、审计超时没人看、宪章拦截没留痕", check_id: "events" }],
        interface: Interface { tools: &["report_to_lead", "soul_guard", "soul_waker"], events: &["lead-relay"], ui: &["收件箱"] },
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authority::{Provenance, rule_for_pattern};
    use crate::doctor;

    #[test]
    fn every_layer_declares_four_criteria() {
        assert_eq!(LAYERS.len(), 6, "六层：Ⅰ–Ⅴ 加 Ⅵ 事件层");
        for l in LAYERS {
            assert!(!l.resource.trim().is_empty(), "{} 缺 ①", l.name);
            match l.authority {
                Authority::Decls(d) => assert!(!d.is_empty(), "{} 的 ② 为空", l.name),
                Authority::NotApplicable { why } => {
                    assert_eq!(l.id, LayerId::Capability, "只有能力层可以不进权威源");
                    assert!(!why.trim().is_empty(), "{} 不进权威源但没写理由", l.name);
                }
            }
            assert!(!l.failure_modes.is_empty(), "{} 缺 ③", l.name);
            let i = l.interface;
            assert!(!(i.tools.is_empty() && i.events.is_empty() && i.ui.is_empty()), "{} 缺 ④", l.name);
        }
    }

    #[test]
    fn every_failure_mode_has_a_registered_check() {
        for l in LAYERS {
            for f in l.failure_modes {
                assert!(doctor::REGISTRY.iter().any(|c| c.id == f.check_id), "{} 的失败模式指向未登记的检查项 {}", l.name, f.check_id);
            }
        }
    }

    #[test]
    fn declared_authorities_match_the_authority_table() {
        for l in LAYERS {
            if let Authority::Decls(decls) = l.authority {
                for d in decls {
                    let rule = rule_for_pattern(d).unwrap_or_else(|| panic!("{} 声明的权威源 {d} 不在权威源表里", l.name));
                    assert_eq!(rule.provenance, Provenance::Authority, "{d} 在表里不是 Authority");
                    assert_eq!(rule.layer, Some(l.id), "{d} 在表里归属的层不对");
                }
            }
        }
    }
}
