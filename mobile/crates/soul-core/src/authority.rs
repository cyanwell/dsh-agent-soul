//! 唯一权威源（DESIGN.md §2.4）：数据根下每一个文件都必须能归到一种身份。
//!
//! v3 的三种身份：权威（唯一、可写）、衍生（必须可丢弃、可重建）、沿革（只追加，一个字都不删）；
//! 手机端加第四种「运行时」：锁文件、临时文件这类不是数据的东西。
//! 归不进去的文件，doctor 的 `authority` 项报 warn：「未登记的落盘，可能成了第二个真源」。

use std::path::Path;

use crate::layers::LayerId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provenance {
    Authority,
    Derived,
    Chronicle,
    Runtime,
}

#[derive(Debug, Clone, Copy)]
pub struct Rule {
    /// 数据根下的相对路径模式：`*` 匹配一段里的任意字符，末尾 `/**` 匹配任意深度。
    pub pattern: &'static str,
    pub provenance: Provenance,
    pub layer: Option<LayerId>,
}

const fn r(pattern: &'static str, provenance: Provenance, layer: Option<LayerId>) -> Rule {
    Rule { pattern, provenance, layer }
}

use LayerId::*;
use Provenance::*;

/// 先具体后宽泛，第一个匹配的规则生效。
pub const RULES: &[Rule] = &[
    // 运行时（任何位置的原子写临时文件、损坏副本）
    r("**/*.tmp-*", Runtime, None),
    r("**/*.corrupt-*", Runtime, None),
    r(".lock", Runtime, None),
    // 体检的写探针：写完立刻删，只有在两步之间被杀才会留下
    r(".write-probe", Runtime, None),
    r(".atomic-probe", Runtime, None),
    // 还原（FFI 17）的完成标记：跟着暂存区换进数据根，打开引擎时拷完本机设置就删；只有换到一半被杀才会留下
    r(".restore-ready", Runtime, None),
    // Ⅴ 运维
    r("install.json", Authority, Some(Ops)),
    r("install.json.corrupt-*", Runtime, None),
    // 配置与密钥（P2 起写入）
    r("config/app.json", Authority, Some(Ops)),
    r("config/providers.json", Authority, Some(Ops)),
    r("config/secrets.bin", Authority, Some(Ops)),
    // 记忆同步（FFI 15）：本机实例 ID（只写一次）与同步状态；都在 config/ 下，不进导出包
    r("config/instance.json", Authority, Some(Ops)),
    r("config/memsync.json", Authority, Some(Ops)),
    // 用量与价格（FFI 17）：用户自定义价目（整表替换）；每次模型请求一行的用量记录（只追加，不含正文）
    r("config/pricing.json", Authority, Some(Ops)),
    r("hub/usage/requests-*.jsonl", Chronicle, Some(Vital)),
    // Ⅰ ECHO：账本、会话、热记忆、续接
    r("ledger/02-墨/seg-*.jsonl", Authority, Some(Echo)),
    r("ledger/02-墨/MANIFEST.json", Authority, Some(Echo)),
    r("ledger/import-batches.jsonl", Chronicle, Some(Echo)),
    r("sessions/*/frames.jsonl", Authority, Some(Echo)),
    r("sessions-archive/*/frames.jsonl", Authority, Some(Echo)),
    r("sessions/*/index.jsonl", Derived, Some(Echo)),
    // 每个会话自己的待办（todo_write 写，唯一一份）
    r("sessions/*/todo.json", Authority, Some(Echo)),
    r("sessions-archive/*/todo.json", Authority, Some(Echo)),
    // 会话级模型（FFI 17 `setSessionModel`）：跟着会话目录归档、删除
    r("sessions/*/model.json", Authority, Some(Echo)),
    r("sessions-archive/*/model.json", Authority, Some(Echo)),
    // 最近一次检查点回溯（FFI 19 时间旅行）：回溯事件帧的缓存，但读上下文只认它，所以按权威登记
    r("sessions/*/rewind.json", Authority, Some(Echo)),
    r("sessions-archive/*/rewind.json", Authority, Some(Echo)),
    // 会话权限档（FFI 19 H-02）：跟着会话目录归档、删除
    r("sessions/*/permission.json", Authority, Some(Echo)),
    r("sessions-archive/*/permission.json", Authority, Some(Echo)),
    // FocusState 当前任务聚焦态（K-04）：约束和活跃文件跨换气累积，只有这一份，跟着会话目录归档、删除
    r("sessions/*/focus.json", Authority, Some(Echo)),
    r("sessions-archive/*/focus.json", Authority, Some(Echo)),
    // 上下文编译清单（K-05）：零正文的诊断遥测，满 2 MB 滚动保留一份 .1；丢了不影响任何东西
    r("sessions/*/compile-manifests.jsonl", Runtime, None),
    r("sessions/*/compile-manifests.jsonl.1", Runtime, None),
    r("sessions-archive/*/compile-manifests.jsonl", Runtime, None),
    r("sessions-archive/*/compile-manifests.jsonl.1", Runtime, None),
    r("sessions-archive/*/index.jsonl", Derived, Some(Echo)),
    r("sessions/_meta.jsonl", Derived, Some(Echo)),
    r("sessions-trash/**", Runtime, None),
    r("hub/SELF.src.md", Authority, Some(Echo)),
    r("hub/USER.md", Authority, Some(Echo)),
    r("hub/MEMORY.md", Authority, Some(Echo)),
    r("hub/SELF.md", Derived, Some(Echo)),
    r("hub/index/**", Derived, Some(Echo)),
    // 可逆自净（K-15）的隔离 / 恢复日志：只追加，当前隔离集合由它重放
    r("hub/echo-hygiene.jsonl", Chronicle, Some(Echo)),
    // 情绪状态（K-21）：V/A、气质预设、时间线，只有这一份
    r("hub/emotion-state.json", Authority, Some(Echo)),
    // 元认知盲区地图（K-14）：弃权登记、解盲，只有这一份
    r("hub/echo-blindspots.json", Authority, Some(Echo)),
    // 索引的两阶段回执（只追加）
    r("hub/index-receipts.jsonl", Chronicle, Some(Echo)),
    r("hub/continuity/arm.json", Authority, Some(Echo)),
    r("hub/continuity/continuity.log.jsonl", Chronicle, Some(Echo)),
    // Ⅱ VITAL：方向与预算、心跳与自主
    r("soul/30-状态/VITAL.md", Authority, Some(Vital)),
    r("hub/heartbeat/state.json", Authority, Some(Vital)),
    r("hub/heartbeat/autonomy.json", Authority, Some(Vital)),
    // 运行时上报的「每个会话最后活动时间」（自主判定用户在不在的唯一依据，不看文件修改时间）
    r("hub/heartbeat/activity.json", Authority, Some(Vital)),
    r("hub/heartbeat/heartbeat.log.jsonl", Chronicle, Some(Vital)),
    r("hub/heartbeat/alarms.jsonl", Chronicle, Some(Vital)),
    r("hub/heartbeat/reports/**", Chronicle, Some(Vital)),
    // Ⅵ 事件层
    r("events/envelopes.jsonl", Authority, Some(Event)),
    r("events/events.jsonl", Derived, Some(Event)),
    r("events/cursor.json", Derived, Some(Event)),
    r("events/status.json", Derived, Some(Event)),
    r("events/errors.jsonl", Chronicle, Some(Event)),
    r("soul/30-状态/事件队列.jsonl", Authority, Some(Event)),
    r("soul/30-状态/待发.jsonl", Authority, Some(Event)),
    r("soul/30-状态/回执.jsonl", Authority, Some(Event)),
    r("soul/30-状态/待发已发.jsonl", Chronicle, Some(Event)),
    r("soul/30-状态/台账.json", Derived, Some(Event)),
    // Ⅳ 档案：宪章（沿革那份更具体，放前面）、档案、门面文件、书房里用户自己的内容
    r("soul/10-宪章/06-沿革-旧口径.md", Chronicle, Some(Archive)),
    r("soul/10-宪章/**", Authority, Some(Archive)),
    r("soul/20-档案/**", Authority, Some(Archive)),
    r("soul/00-*.md", Authority, Some(Archive)),
    r("soul/AGENTS.template.md", Authority, Some(Archive)),
    r("soul/GLOSSARY.md", Authority, Some(Archive)),
    r("soul/authority/**", Authority, Some(Archive)),
    r("soul/30-状态/**", Authority, Some(Archive)),
    r("soul/40-产物索引/**", Authority, Some(Archive)),
    r("soul/50-日记/**", Authority, Some(Archive)),
    r("soul/60-工具/**", Authority, Some(Archive)),
    r("soul/65-声音/**", Authority, Some(Archive)),
    r("soul/70-收到/**", Authority, Some(Archive)),
    r("soul/75-形象/**", Authority, Some(Archive)),
    r("soul/80-科普/**", Authority, Some(Archive)),
    r("soul/90-历代根会话/**", Authority, Some(Archive)),
    // 沿革：崩溃报告
    r("hub/crash/**", Chronicle, Some(Ops)),
    // Ⅲ 能力：工具沙盒里的东西不是灵魂数据（能力层不进权威源）
    r("workspace/**", Runtime, Some(Capability)),
];

/// 段内通配：只支持 `*`。
fn segment_matches(pat: &str, seg: &str) -> bool {
    let parts: Vec<&str> = pat.split('*').collect();
    if parts.len() == 1 {
        return pat == seg;
    }
    let mut rest = seg;
    for (i, p) in parts.iter().enumerate() {
        if i == 0 {
            match rest.strip_prefix(p) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return rest.ends_with(p) && rest.len() >= p.len();
        } else {
            match rest.find(p) {
                Some(idx) => rest = &rest[idx + p.len()..],
                None => return false,
            }
        }
    }
    true
}

/// 模式匹配：`/` 分段；开头的 `**/` 匹配任意前缀，末尾的 `/**` 匹配任意深度。
pub fn pattern_matches(pattern: &str, rel: &str) -> bool {
    if let Some(tail) = pattern.strip_prefix("**/") {
        let last = rel.rsplit('/').next().unwrap_or(rel);
        return segment_matches(tail, last);
    }
    let segs: Vec<&str> = rel.split('/').collect();
    if let Some(prefix) = pattern.strip_suffix("/**") {
        let pp: Vec<&str> = prefix.split('/').collect();
        return segs.len() > pp.len() && pp.iter().zip(&segs).all(|(p, s)| segment_matches(p, s));
    }
    let pp: Vec<&str> = pattern.split('/').collect();
    pp.len() == segs.len() && pp.iter().zip(&segs).all(|(p, s)| segment_matches(p, s))
}

/// 一个相对路径（`/` 分隔）归哪条规则。
pub fn classify(rel: &str) -> Option<&'static Rule> {
    RULES.iter().find(|r| pattern_matches(r.pattern, rel))
}

/// 按模式原文查规则（给六层登记的一致性测试用）。
pub fn rule_for_pattern(pattern: &str) -> Option<&'static Rule> {
    RULES.iter().find(|r| r.pattern == pattern)
}

/// 列出数据根下的全部文件（相对路径，`/` 分隔，排好序）。
pub fn list_files(root: &Path) -> std::io::Result<Vec<String>> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) -> std::io::Result<()> {
        for e in std::fs::read_dir(dir)? {
            let e = e?;
            let p = e.path();
            if e.file_type()?.is_dir() {
                walk(base, &p, out)?;
            } else {
                out.push(p.strip_prefix(base).unwrap_or(&p).to_string_lossy().replace('\\', "/"));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    if root.is_dir() {
        walk(root, root, &mut out)?;
    }
    out.sort();
    Ok(out)
}

/// 扫描数据根，返回没有登记的文件（相对路径）。
pub fn scan_unregistered(root: &Path) -> std::io::Result<Vec<String>> {
    Ok(list_files(root)?.into_iter().filter(|rel| classify(rel).is_none()).collect())
}

/// 从权威源重建一个衍生物：(数据根, 衍生物的相对路径)。
pub type Rebuild = fn(&crate::paths::Paths, &str) -> std::io::Result<()>;

/// 衍生物的重建器，按规则模式登记。
///
/// 哪个阶段开始写衍生物，就在这里登记重建器；不登记，`derived_rebuild_is_deterministic` 会失败。
/// P3：会话索引。P4 起：SELF.md、检索索引……
pub const REBUILDERS: &[(&str, Rebuild)] = &[
    ("sessions/*/index.jsonl", crate::session::store::rebuild_index_file),
    ("sessions-archive/*/index.jsonl", crate::session::store::rebuild_index_file),
    ("hub/index/**", crate::echo::ngram::rebuild_path),
    ("hub/SELF.md", crate::echo::self_asm::rebuild),
    ("events/events.jsonl", crate::events::rebuild),
    ("events/status.json", crate::events::rebuild),
    ("events/cursor.json", crate::events::rebuild),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_two_layers_share_authority() {
        // 1. 规则不重复
        let mut seen: Vec<&str> = Vec::new();
        for rule in RULES {
            assert!(!seen.contains(&rule.pattern), "模式重复：{}", rule.pattern);
            seen.push(rule.pattern);
        }
        // 2. 每个权威文件按「第一条匹配生效」只归一条权威规则，且归到声明它的那一层
        let probes = [
            ("ledger/02-墨/seg-000001.jsonl", LayerId::Echo),
            ("sessions/s_0123456789abcdef/frames.jsonl", LayerId::Echo),
            ("hub/SELF.src.md", LayerId::Echo),
            ("soul/30-状态/VITAL.md", LayerId::Vital),
            ("soul/30-状态/事件队列.jsonl", LayerId::Event),
            ("events/envelopes.jsonl", LayerId::Event),
            ("install.json", LayerId::Ops),
        ];
        for (p, layer) in probes {
            let first = classify(p).unwrap_or_else(|| panic!("{p} 没有规则"));
            assert_eq!(first.provenance, Provenance::Authority, "{p} 生效的规则应是权威");
            assert_eq!(first.layer, Some(layer), "{p} 归错了层");
        }
        // 3. 六层声明的权威源两两不重叠
        let mut declared: Vec<(&str, LayerId)> = Vec::new();
        for l in crate::layers::LAYERS {
            if let crate::layers::Authority::Decls(d) = l.authority {
                for p in d {
                    assert!(!declared.iter().any(|(q, _)| q == p), "{p} 被两层同时声明为权威源");
                    declared.push((p, l.id));
                }
            }
        }
    }

    /// v0.1 §2.4：删掉每一个衍生物，重建一遍，和原来逐字节比较。
    /// P1 的首装和账本都不写衍生物，这个测试目前是一道绊线：一旦哪段代码开始往数据根写衍生物，
    /// 就必须先在 REBUILDERS 登记重建器，并在这里真正走一遍「删掉、重建、逐字节比较」。
    #[test]
    fn derived_rebuild_is_deterministic() {
        use crate::ledger::{AppendRequest, Ledger, SeedInfo};
        use crate::paths::Paths;

        for (p, _) in REBUILDERS {
            assert_eq!(rule_for_pattern(p).map(|r| r.provenance), Some(Provenance::Derived), "{p} 不是衍生物规则");
        }

        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path().join("data"), dir.path().join("cache")).unwrap();
        let mut ledger = Ledger::open(&paths.ledger_dir(), &paths.import_batches()).unwrap();
        let seed = SeedInfo { device_model: "test".into(), platform: "test".into(), android_api: 35, app_version: "0.1.0".into() };
        crate::ops::ensure(&paths, &mut ledger, &seed, "0.1.0", "t").unwrap();
        for i in 0..3 {
            let req = AppendRequest {
                entry_type: "fact".into(),
                text: format!("第 {i} 条"),
                session_id: Some("11111111-1111-4111-8111-111111111111".into()),
                ..Default::default()
            };
            ledger.append(req).unwrap();
        }
        // P3：会话帧与索引（索引是衍生物）
        let sessions = crate::session::SessionStore::new(paths.clone());
        let sid = sessions.create(Some("重建测试")).unwrap().id;
        for i in 0..3 {
            let mut f = serde_json::Map::new();
            f.insert("text".into(), serde_json::json!(format!("第 {i} 句\n换行")));
            sessions.append(&sid, crate::session::FrameType::User, f).unwrap();
        }
        assert!(list_files(paths.root()).unwrap().iter().any(|r| r.ends_with("/index.jsonl")), "应该写出了会话索引");

        for rel in list_files(paths.root()).unwrap() {
            let Some(rule) = classify(&rel).filter(|r| r.provenance == Provenance::Derived) else { continue };
            let (_, rebuild) = REBUILDERS
                .iter()
                .find(|(p, _)| *p == rule.pattern)
                .unwrap_or_else(|| panic!("衍生物 {rel}（规则 {}）没有登记重建器", rule.pattern));
            let file = paths.root().join(&rel);
            let before = std::fs::read(&file).unwrap();
            std::fs::remove_file(&file).unwrap();
            rebuild(&paths, &rel).unwrap();
            assert_eq!(std::fs::read(&file).unwrap(), before, "{rel} 重建后与原来不一致");
        }
    }

    #[test]
    fn patterns_match_as_documented() {
        assert!(pattern_matches("ledger/02-墨/seg-*.jsonl", "ledger/02-墨/seg-000001.jsonl"));
        assert!(!pattern_matches("ledger/02-墨/seg-*.jsonl", "ledger/02-墨/MANIFEST.json"));
        assert!(pattern_matches("soul/10-宪章/**", "soul/10-宪章/01-我是谁.md"));
        assert!(!pattern_matches("soul/10-宪章/**", "soul/10-宪章"));
        assert!(pattern_matches("**/*.tmp-*", "soul/10-宪章/a.md.tmp-12-0"));
        assert!(pattern_matches("sessions/*/frames.jsonl", "sessions/s_1/frames.jsonl"));
        assert!(!pattern_matches("sessions/*/frames.jsonl", "sessions/s_1/x/frames.jsonl"));
        assert_eq!(classify("soul/10-宪章/06-沿革-旧口径.md").unwrap().provenance, Provenance::Chronicle);
        assert!(classify("hub/stray.txt").is_none());
    }
}
