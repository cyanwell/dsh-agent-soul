//! 记忆的受众与场景标签（移植 v4 `security/audience-policy.mjs` 的校验与写侧推断，DESIGN.md §2.4）。
//!
//! - audience：`self` | `owner` | `public` | `group:<id>` | `peer:<id>`，缺省 `self`；
//! - scene：`direct` | `group` | `federation` | `system`，缺省 `direct`。
//!
//! 手机端单用户，App 里一律按 owner 视角读，所以 P1 只移植**校验**和**写侧推断**；
//! 非 owner 视角的读侧过滤与脱敏，等做分享或联邦时再移植（§2.4「可以不移植的部分」）。

use std::sync::LazyLock;

use regex::Regex;

pub const DEFAULT_AUDIENCE: &str = "self";
pub const DEFAULT_SCENE: &str = "direct";
pub const SCENES: [&str; 4] = ["direct", "group", "federation", "system"];

/// 与 JS 的 `/^[^\s\0\r\n]{1,128}$/` 一致（长度按字符计）。
fn scoped_id_ok(id: &str) -> bool {
    let n = id.chars().count();
    (1..=128).contains(&n) && !id.chars().any(|c| c.is_whitespace() || c == '\0')
}

fn extract_scoped_id(raw: Option<&str>, prefix: &str) -> Option<String> {
    let s = raw?.trim();
    if s.is_empty() {
        return None;
    }
    let head = format!("{prefix}:");
    let id = s.strip_prefix(&head).unwrap_or(s);
    if id.is_empty() || !scoped_id_ok(id) { None } else { Some(id.to_string()) }
}

pub fn is_valid_audience(audience: &str) -> bool {
    if audience.is_empty() {
        return false;
    }
    if matches!(audience, "self" | "owner" | "public") {
        return true;
    }
    if let Some(id) = audience.strip_prefix("group:") {
        return !id.is_empty() && scoped_id_ok(id);
    }
    if let Some(id) = audience.strip_prefix("peer:") {
        return !id.is_empty() && scoped_id_ok(id);
    }
    false
}

pub fn is_valid_scene(scene: &str) -> bool {
    SCENES.contains(&scene)
}

/// 一条记录的可见性标签。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Visibility {
    pub audience: String,
    pub scene: String,
}

/// 推断时可用的上下文（都可以缺省）。
#[derive(Debug, Clone, Copy, Default)]
pub struct VisibilityContext<'a> {
    pub source: Option<&'a str>,
    pub scene: Option<&'a str>,
    pub group_id: Option<&'a str>,
    pub peer_id: Option<&'a str>,
    pub audience: Option<&'a str>,
}

static SRC_GROUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:qq:)?group:([^\s\x00\r\n]{1,128})$").unwrap());
static SRC_PEER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:peer|federation):([^\s\x00\r\n]{1,128})$").unwrap());
static SRC_PUBLIC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^public(?:$|:)").unwrap());
static SRC_OWNER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:owner|private)(?:$|:)").unwrap());
static SRC_SYSTEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^system(?:$|:)").unwrap());

/// 写侧推断：显式 audience → groupId → peerId → source 前缀 → `self`。绝不自动降为 public。
pub fn infer_from_context(ctx: VisibilityContext<'_>) -> Visibility {
    let valid_scene = ctx.scene.filter(|s| is_valid_scene(s)).map(str::to_string);
    let vis = |audience: String, fallback_scene: &str| Visibility {
        audience,
        scene: valid_scene.clone().unwrap_or_else(|| fallback_scene.to_string()),
    };

    // 1. 显式 audience
    if let Some(a) = ctx.audience.filter(|a| !a.is_empty()) {
        if is_valid_audience(a) {
            let derived = if a.starts_with("group:") {
                "group"
            } else if a.starts_with("peer:") {
                "federation"
            } else {
                DEFAULT_SCENE
            };
            return vis(a.to_string(), derived);
        }
        // 显式但畸形：收敛到最严格的 self
        return vis(DEFAULT_AUDIENCE.to_string(), DEFAULT_SCENE);
    }
    // 2. groupId
    if let Some(gid) = extract_scoped_id(ctx.group_id, "group") {
        return vis(format!("group:{gid}"), "group");
    }
    // 3. peerId
    if let Some(pid) = extract_scoped_id(ctx.peer_id, "peer") {
        return vis(format!("peer:{pid}"), "federation");
    }
    // 4. source 字符串
    let src = ctx.source.map(str::trim).unwrap_or("");
    if !src.is_empty() {
        if let Some(c) = SRC_GROUP.captures(src) {
            return vis(format!("group:{}", &c[1]), "group");
        }
        if let Some(c) = SRC_PEER.captures(src) {
            return vis(format!("peer:{}", &c[1]), "federation");
        }
        if SRC_PUBLIC.is_match(src) {
            return vis("public".to_string(), DEFAULT_SCENE);
        }
        if SRC_OWNER.is_match(src) {
            return vis("owner".to_string(), DEFAULT_SCENE);
        }
        if SRC_SYSTEM.is_match(src) {
            return vis(DEFAULT_AUDIENCE.to_string(), "system");
        }
    }
    // 5. 回落到 self
    vis(DEFAULT_AUDIENCE.to_string(), DEFAULT_SCENE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_matches_repo() {
        for ok in ["self", "owner", "public", "group:123", "peer:abc"] {
            assert!(is_valid_audience(ok), "{ok}");
        }
        for bad in ["", "group:", "peer:", "group:a b", "everyone", "Self"] {
            assert!(!is_valid_audience(bad), "{bad}");
        }
        assert!(is_valid_scene("federation"));
        assert!(!is_valid_scene("private"));
    }

    #[test]
    fn inference_order_and_never_public_by_default() {
        let d = infer_from_context(VisibilityContext::default());
        assert_eq!((d.audience.as_str(), d.scene.as_str()), ("self", "direct"));
        let g = infer_from_context(VisibilityContext { group_id: Some("group:42"), ..Default::default() });
        assert_eq!((g.audience.as_str(), g.scene.as_str()), ("group:42", "group"));
        let bad = infer_from_context(VisibilityContext { audience: Some("everyone"), ..Default::default() });
        assert_eq!(bad.audience, "self");
        let s = infer_from_context(VisibilityContext { source: Some("system:boot"), ..Default::default() });
        assert_eq!((s.audience.as_str(), s.scene.as_str()), ("self", "system"));
        let q = infer_from_context(VisibilityContext { source: Some("qq:group:9"), ..Default::default() });
        assert_eq!(q.audience, "group:9");
    }
}
