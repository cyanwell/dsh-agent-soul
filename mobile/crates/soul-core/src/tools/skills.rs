//! `soul_skill`：技能库（列出 / 读取技能正文），照电脑端 AgentSoul `src/skills/index.mjs`（SkillLibrary）与
//! `src/adapters/mcp-tools.mjs` 的 `soul_skill`。
//!
//! 工具决定「能调什么」，技能决定「这类活该怎么做」，两者不是一回事。判据同电脑端：
//! 1. **一个技能 = 一个目录**。正文优先级 `SKILL.md` > `README.md` > 目录里按名字排序的第一个 `.md`（大小写不敏感），保证确定性；
//! 2. **只读**：不写、不改、不建目录；
//! 3. **frontmatter 是元信息的唯一来源**：`---` 之间取 `name` / `description` / `tags`，手写极小子集（支持 `|` / `>` 多行块）。
//!
//! 手机端只有一个技能根目录 `soul/skills/`（数据根下）。技能内容从哪来（随包、导入、记忆同步）还没定，
//! 目录不存在时照电脑端的口径如实报 `missingRoots`，不当错误。缓存 5 秒，`refresh: true` 强制重扫。
//!
//! 与电脑端的偏离（都是往严里收）：
//! - 输出里的根目录写相对路径 `soul/skills`，不暴露设备上的绝对路径；
//! - 符号链接（目录或正文文件）一律跳过，技能只能是数据根里的真实文件；
//! - 名字排序按 Unicode 码点（电脑端是 `localeCompare`），只影响列表顺序。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

use futures_util::future::BoxFuture;
use regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value, json};

use super::{Tool, ToolCtx, ToolOutput, arg_str};
use crate::capability::Level;
use crate::paths::Paths;

/// 缓存有效期（同电脑端 5 秒）。
pub const SKILL_TTL: Duration = Duration::from_secs(5);
/// 单份技能正文上限（同电脑端 400KB）。
pub const SKILL_BODY_MAX: u64 = 400 * 1024;
/// 技能根目录（相对数据根）。
pub const SKILLS_REL: &str = "soul/skills";

static FRONTMATTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^---\r?\n([\s\S]*?)\r?\n---\r?\n?").expect("合法正则"));
static KV: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([A-Za-z_][\w-]*):\s*(.*)$").expect("合法正则"));
static INDENTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s+\S").expect("合法正则"));

/// 解析 frontmatter：返回（元信息、正文、有没有 frontmatter）。
pub fn parse_frontmatter(text: &str) -> (Map<String, Value>, String, bool) {
    let Some(m) = FRONTMATTER.captures(text) else { return (Map::new(), text.trim().to_string(), false) };
    let mut meta = Map::new();
    let mut key: Option<String> = None;
    let mut block: Option<Vec<String>> = None;
    for line in m[1].split('\n').map(|l| l.trim_end_matches('\r')) {
        if let Some(b) = block.as_mut() {
            if INDENTED.is_match(line) || line.trim().is_empty() {
                b.push(line.trim().to_string());
                continue;
            }
            let joined = b.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" ");
            if let Some(k) = key.take() {
                meta.insert(k, Value::String(joined.trim().to_string()));
            }
            block = None;
        }
        let Some(kv) = KV.captures(line) else { continue };
        let (k, v) = (kv[1].to_string(), kv[2].trim().to_string());
        if v == "|" || v == ">" || v == "|-" {
            key = Some(k);
            block = Some(Vec::new());
            continue;
        }
        meta.insert(k, Value::String(v));
    }
    if let (Some(b), Some(k)) = (block, key) {
        meta.insert(k, Value::String(b.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ").trim().to_string()));
    }
    let whole = m.get(0).map(|x| x.end()).unwrap_or(0);
    (meta, text[whole..].trim().to_string(), true)
}

/// 一个目录里的正文文件：`SKILL.md` > `README.md` > 按名字排序的第一个 `.md`。
fn pick_body_file(dir: &Path) -> Option<String> {
    let mut md: Vec<String> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.to_lowercase().ends_with(".md"))
        .collect();
    md.sort();
    for prefer in ["skill.md", "readme.md"] {
        if let Some(hit) = md.iter().find(|n| n.to_lowercase() == prefer) {
            return Some(hit.clone());
        }
    }
    md.into_iter().next()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillItem {
    pub name: String,
    pub dir_name: String,
    pub description: String,
    pub tags: Vec<String>,
    pub file: String,
    pub bytes: u64,
    #[serde(skip)]
    pub dir: PathBuf,
}

#[derive(Debug, Clone)]
struct Scan {
    root: PathBuf,
    at: Instant,
    at_wall: SystemTime,
    items: Vec<SkillItem>,
    missing: bool,
}

static CACHE: Mutex<Option<Scan>> = Mutex::new(None);

fn meta_str(meta: &Map<String, Value>, key: &str) -> Option<String> {
    meta.get(key).and_then(Value::as_str).map(str::to_string).filter(|s| !s.is_empty())
}

fn scan_root(root: &Path) -> Scan {
    let mut items = Vec::new();
    let is_dir = fs::symlink_metadata(root).map(|m| m.is_dir()).unwrap_or(false);
    if is_dir {
        let mut names: Vec<String> = fs::read_dir(root).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        names.sort();
        for name in names {
            if name.starts_with('.') {
                continue;
            }
            let dir = root.join(&name);
            if !fs::symlink_metadata(&dir).map(|m| m.is_dir()).unwrap_or(false) {
                continue;
            }
            let Some(file) = pick_body_file(&dir) else { continue };
            let full = dir.join(&file);
            let Ok(fm) = fs::symlink_metadata(&full) else { continue };
            if !fm.is_file() || fm.len() > SKILL_BODY_MAX {
                continue;
            }
            let Ok(text) = fs::read_to_string(&full) else { continue };
            let (meta, _, _) = parse_frontmatter(&text);
            let tags = meta_str(&meta, "tags").map(|t| t.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).map(str::to_string).collect()).unwrap_or_default();
            items.push(SkillItem {
                name: meta_str(&meta, "name").unwrap_or_else(|| name.clone()),
                dir_name: name,
                description: meta_str(&meta, "description").unwrap_or_default(),
                tags,
                file,
                bytes: fm.len(),
                dir,
            });
        }
    }
    items.sort_by(|a, b| a.name.cmp(&b.name));
    Scan { root: root.to_path_buf(), at: Instant::now(), at_wall: SystemTime::now(), items, missing: !is_dir }
}

/// 列出技能（走 5 秒缓存；根目录换了或 `refresh` 就重扫）。
fn library(paths: &Paths, refresh: bool) -> Scan {
    let root = paths.root().join(SKILLS_REL);
    let mut guard = CACHE.lock().unwrap_or_else(|p| p.into_inner());
    let fresh = guard.as_ref().is_some_and(|s| s.root == root && s.at.elapsed() < SKILL_TTL);
    if refresh || !fresh {
        *guard = Some(scan_root(&root));
    }
    guard.clone().expect("刚扫过")
}

fn iso(t: SystemTime) -> Option<String> {
    let ms = t.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_millis() as i64;
    chrono::DateTime::from_timestamp_millis(ms).map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

fn pretty(v: Value) -> String {
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

pub struct SoulSkill;
impl Tool for SoulSkill {
    fn name(&self) -> &'static str {
        "soul_skill"
    }
    fn description(&self) -> &'static str {
        "技能库（只读）：列出 / 读取「技能」正文。工具决定「能调什么」，技能决定「这类活该怎么做」，两者不是一回事。技能放在数据根的 soul/skills/<技能名>/ 里，正文是 SKILL.md（没有就 README.md，再没有就第一个 .md），frontmatter 写 name / description / tags。默认 list 只列元信息，get 才取正文。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "action": {"type": "string", "enum": ["list", "get"], "description": "默认 list"},
            "name": {"type": "string", "description": "技能名（get 必填；也认目录名）"},
            "refresh": {"type": "boolean", "description": "强制重扫目录（默认走 5 秒缓存）"}
        }})
    }
    fn level(&self) -> Level {
        Level::L1
    }
    fn parallel_safe(&self, _: &Value) -> bool {
        true
    }
    fn read_only_ok(&self, _: &Value) -> bool {
        true
    }
    fn run<'a>(&'a self, args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move {
            let action = arg_str(args, "action").map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).unwrap_or_else(|| "list".into());
            let refresh = args.get("refresh").and_then(Value::as_bool).unwrap_or(false);
            let lib = library(&ctx.env.paths, refresh);
            match action.as_str() {
                "get" => {
                    let want = arg_str(args, "name").map(str::trim).unwrap_or("");
                    let known: Vec<&str> = lib.items.iter().map(|x| x.name.as_str()).collect();
                    let Some(hit) = (!want.is_empty()).then(|| lib.items.iter().find(|x| x.name == want || x.dir_name == want)).flatten() else {
                        return ToolOutput::fail(pretty(json!({"ok": false, "error": format!("没有这个技能：{want}"), "已知": known})));
                    };
                    let Ok(text) = fs::read_to_string(hit.dir.join(&hit.file)) else {
                        return ToolOutput::fail(pretty(json!({"ok": false, "error": format!("技能 {} 的正文读不了（可能刚被删掉）", hit.name)})));
                    };
                    let (_, body, _) = parse_frontmatter(&text);
                    ToolOutput::ok(pretty(json!({
                        "ok": true,
                        "name": hit.name,
                        "description": hit.description,
                        "file": hit.file,
                        "bytes": hit.bytes,
                        "chars": body.chars().count(),
                        "body": body,
                    })))
                }
                "list" => {
                    let skills: Vec<Value> = lib
                        .items
                        .iter()
                        .map(|x| json!({"name": x.name, "file": x.file, "bytes": x.bytes, "description": x.description.chars().take(140).collect::<String>()}))
                        .collect();
                    let missing: Vec<&str> = if lib.missing { vec![SKILLS_REL] } else { Vec::new() };
                    let mut out = json!({
                        "ok": true,
                        "roots": [SKILLS_REL],
                        "missingRoots": missing,
                        "count": lib.items.len(),
                        "bytes": lib.items.iter().map(|x| x.bytes).sum::<u64>(),
                        "scannedAt": iso(lib.at_wall),
                        "skills": skills,
                    });
                    if lib.missing {
                        out["note"] = json!("技能目录 soul/skills 还不存在：手机端目前没有内置技能。这不是错误。");
                    }
                    ToolOutput::ok(pretty(out))
                }
                other => ToolOutput::fail(format!("不认识的 action：{other}（可用 list / get）")),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::agent::io::NullIo;
    use crate::agent::tail::NoteSink;
    use crate::tools::ToolEnv;
    use crate::tools::files::tests::env;

    async fn call(env: &ToolEnv, args: Value) -> ToolOutput {
        let (io, notes, cancel) = (NullIo, NoteSink::default(), CancellationToken::new());
        let ctx = ToolCtx { session_id: "s_0123456789abcdef", call_id: "c", env, io: &io, notes: &notes, cancel: &cancel, approved: false };
        SoulSkill.run(&args, &ctx).await
    }

    fn skill(env: &ToolEnv, dir: &str, file: &str, text: &str) {
        let d = env.paths.root().join(SKILLS_REL).join(dir);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join(file), text).unwrap();
    }

    #[test]
    fn frontmatter_minimal_subset() {
        let (meta, body, had) = parse_frontmatter("---\nname: 写周报\ndescription: |\n  第一行\n  第二行\ntags: a, b\n---\n正文\n");
        assert!(had);
        assert_eq!(meta["name"], json!("写周报"));
        assert_eq!(meta["description"], json!("第一行 第二行"));
        assert_eq!(meta["tags"], json!("a, b"));
        assert_eq!(body, "正文");
        let (meta, body, had) = parse_frontmatter("没有头\n");
        assert!(!had && meta.is_empty());
        assert_eq!(body, "没有头");
    }

    #[tokio::test]
    async fn missing_root_is_reported_not_an_error() {
        let (_d, env) = env();
        let out = call(&env, json!({"refresh": true})).await;
        assert!(out.ok, "{}", out.content);
        let v: Value = serde_json::from_str(&out.content).unwrap();
        assert_eq!(v["count"], json!(0));
        assert_eq!(v["missingRoots"], json!([SKILLS_REL]));
        assert_eq!(v["roots"], json!([SKILLS_REL]), "只给相对路径");
    }

    #[tokio::test]
    async fn lists_and_gets_with_body_priority() {
        let (_d, env) = env();
        skill(&env, "weekly", "SKILL.md", "---\nname: 写周报\ndescription: 怎么写周报\n---\n先列事实，再写感受。\n");
        skill(&env, "weekly", "README.md", "不该被选中");
        skill(&env, "notes", "README.md", "# 记笔记\n只有 README。\n");
        skill(&env, "zz", "b.md", "第二个");
        skill(&env, "zz", "a.md", "按名字第一个");
        fs::create_dir_all(env.paths.root().join(SKILLS_REL).join("empty")).unwrap();
        fs::create_dir_all(env.paths.root().join(SKILLS_REL).join(".hidden")).unwrap();
        let out = call(&env, json!({"refresh": true})).await;
        let v: Value = serde_json::from_str(&out.content).unwrap();
        assert_eq!(v["count"], json!(3), "{}", out.content);
        let names: Vec<&str> = v["skills"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"写周报") && names.contains(&"notes") && names.contains(&"zz"), "{names:?}");
        let files: Vec<&str> = v["skills"].as_array().unwrap().iter().map(|s| s["file"].as_str().unwrap()).collect();
        assert!(files.contains(&"SKILL.md") && files.contains(&"README.md") && files.contains(&"a.md"), "{files:?}");

        let got = call(&env, json!({"action": "get", "name": "写周报"})).await;
        let g: Value = serde_json::from_str(&got.content).unwrap();
        assert_eq!(g["body"], json!("先列事实，再写感受。"));
        assert_eq!(g["description"], json!("怎么写周报"));
        // 目录名也认
        assert!(call(&env, json!({"action": "get", "name": "weekly"})).await.ok);
        let miss = call(&env, json!({"action": "get", "name": "没有的"})).await;
        assert!(!miss.ok);
        assert!(miss.content.contains("已知"));
    }

    #[tokio::test]
    async fn oversized_body_is_skipped_and_bad_action_fails() {
        let (_d, env) = env();
        skill(&env, "big", "SKILL.md", &"字".repeat((SKILL_BODY_MAX / 3 + 10) as usize));
        let out = call(&env, json!({"refresh": true})).await;
        let v: Value = serde_json::from_str(&out.content).unwrap();
        assert_eq!(v["count"], json!(0), "超过 400KB 的正文不收");
        assert!(!call(&env, json!({"action": "delete"})).await.ok);
    }
}
