//! 4 档会话权限（电脑端 `src/harness/permission-policy.mjs`；差距清单 H-02，原增量-2 B-03）。
//!
//! 电脑端把工具分成读 / 编辑 / 执行三类，按会话的档位决定放行、拒绝还是问人：
//!
//! | 档位 | 读 | 编辑 | 执行 |
//! |---|---|---|---|
//! | `default` 默认审批 | 放行 | 问 | 问 |
//! | `accept-edits` 自动允许编辑 | 放行 | 放行 | 问 |
//! | `auto` 全自动 | 放行 | 放行 | 放行 |
//! | `plan` 只读规划 | 放行 | **拒绝** | **拒绝** |
//!
//! 「问」的时候，用户可以选「本会话允许同类」：这个会话之后同一类的调用不再问（只在内存里，换档清空）。
//!
//! 手机端的对应：工具本来就显式登记了等级（[`crate::capability`]），这里直接按等级分类：
//! L1 = 读、L2 = 编辑（沙盒写文件、写账本、待办……）、L3 = 执行（特权操作）。整体只读、折叠占位守卫、
//! 票据核销都照旧在前面或后面，档位只决定「放行 / 问 / 拒绝」。
//!
//! 只管有人在场的回合（用户、续跑）。自主回合照旧只放行到 L1、超过直接拒绝（后台没人能批），和档位无关。
//!
//! 默认档：电脑端是 `default`；手机这一版以前的行为相当于 `accept-edits`（用户回合放行到 L2），
//! 为了不改老用户的体验，内核默认仍是 `accept-edits`（[`DEFAULT_MOBILE_MODE`]），要不要改成 `default` 由主会话定。

use std::collections::HashSet;

use crate::capability::{Level, Origin, Verdict, evaluate};

/// 会话的权限档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PermissionMode {
    Default,
    AcceptEdits,
    Auto,
    Plan,
}

/// 手机端的默认档（以前的行为）。
pub const DEFAULT_MOBILE_MODE: PermissionMode = PermissionMode::AcceptEdits;

impl PermissionMode {
    pub const ALL: [PermissionMode; 4] = [PermissionMode::Default, PermissionMode::AcceptEdits, PermissionMode::Auto, PermissionMode::Plan];

    /// 存盘、FFI 用的名字（同电脑端）。
    pub fn as_str(&self) -> &'static str {
        match self {
            PermissionMode::Default => "default",
            PermissionMode::AcceptEdits => "accept-edits",
            PermissionMode::Auto => "auto",
            PermissionMode::Plan => "plan",
        }
    }

    /// 解析，认电脑端的全部别名（`ask` / `confirm`、`accept_edits`、`yolo` / `full`、`readonly` / `read-only`），
    /// 不分大小写；认不出返回 `None`（同电脑端 normalizePermissionMode 的 fallback）。
    pub fn parse(raw: &str) -> Option<Self> {
        Some(match raw.trim().to_ascii_lowercase().as_str() {
            "default" | "ask" | "confirm" => PermissionMode::Default,
            "accept-edits" | "accept_edits" | "acceptedits" => PermissionMode::AcceptEdits,
            "auto" | "yolo" | "full" => PermissionMode::Auto,
            "plan" | "readonly" | "read-only" => PermissionMode::Plan,
            _ => return None,
        })
    }

    /// 界面用的名字（同电脑端 PERMISSION_MODE_META）。
    pub fn label(&self) -> &'static str {
        match self {
            PermissionMode::Default => "默认审批",
            PermissionMode::AcceptEdits => "自动允许编辑",
            PermissionMode::Auto => "全自动",
            PermissionMode::Plan => "只读规划",
        }
    }

    pub fn short_label(&self) -> &'static str {
        match self {
            PermissionMode::Default => "默认审批",
            PermissionMode::AcceptEdits => "自动编辑",
            PermissionMode::Auto => "全自动",
            PermissionMode::Plan => "只读规划",
        }
    }

    /// 一句话说明（手机端措辞：没有命令执行，执行类对应特权操作）。
    pub fn description(&self) -> &'static str {
        match self {
            PermissionMode::Default => "写文件、记账本这类改动和特权操作，做之前都先问你，最稳妥。",
            PermissionMode::AcceptEdits => "改动自动放行，特权操作仍要你确认。",
            PermissionMode::Auto => "改动和特权操作都自动放行；整体只读和沙盒边界照旧。",
            PermissionMode::Plan => "只读和检索，拒绝一切改动和特权操作。",
        }
    }
}

/// 动作类别（电脑端 classifyToolAction 的 read / edit / execute），手机按等级分。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActionCategory {
    Read,
    Edit,
    Execute,
}

impl ActionCategory {
    pub fn of(level: Level) -> Self {
        match level {
            Level::L1 => ActionCategory::Read,
            Level::L2 => ActionCategory::Edit,
            Level::L3 => ActionCategory::Execute,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ActionCategory::Read => "read",
            ActionCategory::Edit => "edit",
            ActionCategory::Execute => "execute",
        }
    }

    /// 能不能「本会话允许同类」：只有改动能。特权操作（L3，比如写 promise）是要人每次签的动作，
    /// 账本闸门要求每次人签，所以选了也只当「允许一次」（和电脑端不同：电脑端执行类也能授权）。
    pub fn grantable(&self) -> bool {
        matches!(self, ActionCategory::Edit)
    }

    pub fn label(&self) -> &'static str {
        match self {
            ActionCategory::Read => "读取",
            ActionCategory::Edit => "改动",
            ActionCategory::Execute => "特权操作",
        }
    }
}

/// 按档位判定一次调用。`grants` 是这个会话已经「本会话允许同类」过的类别。
///
/// - 自主回合：照旧走 [`evaluate`]（只放行到 L1，超过就拒绝），档位不起作用；
/// - 读：放行；
/// - `plan`：编辑 / 执行一律拒绝（`PERMISSION_PLAN_READONLY`），不问；
/// - `auto`：放行；`accept-edits`：编辑放行；
/// - 其余：本会话允许过同类就放行，不然问人。
pub fn evaluate_mode(registered: Option<Level>, call_level: Level, origin: Origin, mode: PermissionMode, grants: &HashSet<ActionCategory>) -> Verdict {
    if !origin.interactive() {
        return evaluate(registered, call_level, origin);
    }
    let level = registered.unwrap_or(Level::L3).max(call_level);
    let category = ActionCategory::of(level);
    if category == ActionCategory::Read {
        return Verdict::Allow { level };
    }
    match mode {
        PermissionMode::Plan => Verdict::Deny {
            level,
            code: "PERMISSION_PLAN_READONLY",
            reason: format!("当前会话是「只读规划」档，已拦下这次{}", category.label()),
        },
        PermissionMode::Auto => Verdict::Allow { level },
        PermissionMode::AcceptEdits if category == ActionCategory::Edit => Verdict::Allow { level },
        _ if grants.contains(&category) => Verdict::Allow { level },
        _ => Verdict::NeedsApproval { level },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(level: Level, origin: Origin, mode: PermissionMode, grants: &[ActionCategory]) -> &'static str {
        let g: HashSet<ActionCategory> = grants.iter().copied().collect();
        match evaluate_mode(Some(level), Level::L1, origin, mode, &g) {
            Verdict::Allow { .. } => "allow",
            Verdict::NeedsApproval { .. } => "ask",
            Verdict::Deny { code, .. } => code,
        }
    }

    #[test]
    fn table_matches_desktop() {
        use Level::*;
        use PermissionMode::*;
        let u = Origin::User;
        // 读：哪一档都放行
        for m in PermissionMode::ALL {
            assert_eq!(v(L1, u, m, &[]), "allow", "{m:?}");
        }
        assert_eq!([v(L2, u, Default, &[]), v(L3, u, Default, &[])], ["ask", "ask"]);
        assert_eq!([v(L2, u, AcceptEdits, &[]), v(L3, u, AcceptEdits, &[])], ["allow", "ask"]);
        assert_eq!([v(L2, u, Auto, &[]), v(L3, u, Auto, &[])], ["allow", "allow"]);
        assert_eq!([v(L2, u, Plan, &[]), v(L3, u, Plan, &[])], ["PERMISSION_PLAN_READONLY", "PERMISSION_PLAN_READONLY"]);
        // 续跑同用户回合
        assert_eq!(v(L2, Origin::Resume, Default, &[]), "ask");
    }

    #[test]
    fn session_grants_skip_asking_for_that_category_only() {
        use ActionCategory::*;
        use Level::*;
        let u = Origin::User;
        assert_eq!(v(L2, u, PermissionMode::Default, &[Edit]), "allow");
        assert_eq!(v(L3, u, PermissionMode::Default, &[Edit]), "ask", "允许过改动，不代表允许特权操作");
        assert_eq!(v(L3, u, PermissionMode::AcceptEdits, &[Execute]), "allow");
        assert_eq!(v(L2, u, PermissionMode::Plan, &[Edit]), "PERMISSION_PLAN_READONLY", "只读规划档里授权也不放行");
    }

    #[test]
    fn autonomy_ignores_mode() {
        let a = Origin::Autonomy;
        assert_eq!(v(Level::L1, a, PermissionMode::Auto, &[]), "allow");
        assert_eq!(v(Level::L2, a, PermissionMode::Auto, &[]), "CAPABILITY_APPROVAL_REQUIRED", "自主回合没人批，全自动档也不放行改动");
        assert_eq!(v(Level::L2, a, PermissionMode::Default, &[ActionCategory::Edit]), "CAPABILITY_APPROVAL_REQUIRED");
    }

    #[test]
    fn unregistered_tools_are_execute_and_call_level_only_raises() {
        let g = HashSet::new();
        assert!(matches!(evaluate_mode(None, Level::L1, Origin::User, PermissionMode::AcceptEdits, &g), Verdict::NeedsApproval { level: Level::L3 }));
        assert!(matches!(evaluate_mode(Some(Level::L1), Level::L2, Origin::User, PermissionMode::Default, &g), Verdict::NeedsApproval { level: Level::L2 }));
    }

    #[test]
    fn parse_names_and_aliases() {
        for m in PermissionMode::ALL {
            assert_eq!(PermissionMode::parse(m.as_str()), Some(m));
        }
        for (raw, m) in [("ASK", PermissionMode::Default), (" accept_edits ", PermissionMode::AcceptEdits), ("yolo", PermissionMode::Auto), ("read-only", PermissionMode::Plan)] {
            assert_eq!(PermissionMode::parse(raw), Some(m), "{raw}");
        }
        assert_eq!(PermissionMode::parse("bypass"), None);
        assert_eq!(DEFAULT_MOBILE_MODE, PermissionMode::AcceptEdits, "内核默认保持以前的行为");
    }
}
