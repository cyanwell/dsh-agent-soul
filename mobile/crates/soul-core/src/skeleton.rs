//! 内嵌的骨架模板与目录清单（DESIGN.md §3.2、§3.3）。来源见 `templates/SOURCES.md`。

/// 一份要写进数据根的模板：数据根下的相对路径（`/` 分隔）+ 原始内容。
#[derive(Debug, Clone, Copy)]
pub struct Template {
    pub path: &'static str,
    pub content: &'static str,
}

macro_rules! tpl {
    ($path:literal) => {
        Template { path: $path, content: include_str!(concat!("../templates/", $path)) }
    };
}

/// 首次启动时写进数据根的模板（已存在的一律不动）。
pub const TEMPLATES: &[Template] = &[
    tpl!("soul/00-即位.md"),
    tpl!("soul/00-灵魂.md"),
    tpl!("soul/00-书房地图.md"),
    tpl!("soul/AGENTS.template.md"),
    tpl!("soul/GLOSSARY.md"),
    tpl!("soul/10-宪章/约束体系.md"),
    tpl!("soul/10-宪章/00-怎么读宪章.md"),
    tpl!("soul/10-宪章/01-我是谁.md"),
    tpl!("soul/10-宪章/02-不做什么.md"),
    tpl!("soul/10-宪章/03-我和用户.md"),
    tpl!("soul/10-宪章/04-怎么判断.md"),
    tpl!("soul/10-宪章/05-权限与唯一性.md"),
    tpl!("soul/10-宪章/06-沿革-旧口径.md"),
    tpl!("soul/10-宪章/07-容器与并行.md"),
    tpl!("soul/10-宪章/不做清单.md"),
    tpl!("soul/30-状态/VITAL.md"),
    tpl!("soul/authority/00-authority.md"),
    tpl!("soul/authority/01-echo.md"),
    tpl!("soul/authority/02-vital.md"),
    tpl!("soul/authority/03-self.md"),
    tpl!("soul/authority/04-doctor.md"),
    tpl!("hub/SELF.src.md"),
];

/// 首次启动时建出的空文件（用户的热记忆必须是自己的）。
pub const EMPTY_FILES: &[&str] = &["hub/USER.md", "hub/MEMORY.md"];

/// 首次启动时建出的目录。
pub const DIRS: &[&str] = &[
    "soul/10-宪章",
    "soul/20-档案",
    "soul/30-状态",
    "soul/40-产物索引",
    "soul/50-日记",
    "soul/60-工具",
    "soul/65-声音",
    "soul/70-收到",
    "soul/75-形象",
    "soul/80-科普",
    "soul/90-历代根会话",
    "soul/authority",
    "ledger/02-墨",
    "hub/index",
    "hub/heartbeat",
    "hub/continuity",
    "hub/crash",
    "sessions",
    "sessions-archive",
    "sessions-trash",
    "events",
    "workspace",
    "config",
];

/// 骨架清单：首装要建的目录、模板和空文件。引导器按它判断「骨架搭好没有」，不另写目录名。
#[derive(Debug, Clone, Copy)]
pub struct SkeletonManifest<'a> {
    pub dirs: &'a [&'a str],
    pub templates: &'a [Template],
    pub empty_files: &'a [&'a str],
}

/// 内嵌的骨架清单。
pub const BUILTIN: SkeletonManifest<'static> = SkeletonManifest { dirs: DIRS, templates: TEMPLATES, empty_files: EMPTY_FILES };

impl SkeletonManifest<'_> {
    /// 数据根下缺了哪些（目录带 `/` 结尾）。
    pub fn missing(&self, root: &std::path::Path) -> Vec<String> {
        let mut out: Vec<String> = self.dirs.iter().filter(|d| !root.join(d).is_dir()).map(|d| format!("{d}/")).collect();
        out.extend(self.templates.iter().filter(|t| !root.join(t.path).is_file()).map(|t| t.path.to_string()));
        out.extend(self.empty_files.iter().filter(|f| !root.join(f).is_file()).map(|f| f.to_string()));
        out
    }
}

/// v3 的能力清单（6 层 14 格），只读，不写进设备。
pub const V3_MANIFEST_JSON: &str = include_str!("../templates/manifest/04-manifest.json");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_are_unique_and_lf_only() {
        let mut paths: Vec<_> = TEMPLATES.iter().map(|t| t.path).collect();
        paths.sort_unstable();
        paths.dedup();
        assert_eq!(paths.len(), TEMPLATES.len(), "模板路径不能重复");
        for t in TEMPLATES {
            assert!(!t.content.is_empty(), "{} 为空", t.path);
            assert!(!t.content.contains('\r'), "{} 含 CR：模板必须逐字节保真（见 .gitattributes）", t.path);
        }
    }

    #[test]
    fn every_template_lives_in_a_declared_dir() {
        for t in TEMPLATES {
            let parent = t.path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
            assert!(parent == "soul" || parent == "hub" || DIRS.contains(&parent), "{} 的目录没有登记", t.path);
        }
    }
}
