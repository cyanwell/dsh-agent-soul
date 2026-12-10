//! 能力闸与审批票据（DESIGN.md §2.12；票据逐条移植仓库 `organs/guard.mjs` 的 `createApprovalTicketGate`）。
//!
//! - **分级显式登记**：每个工具注册时写明等级（[`crate::tools::Tool::level`]），调用时只能往严里调
//!   （[`crate::tools::Tool::call_level`] 与登记等级取高者），没登记的一律 L3。不用仓库那套按名字猜的启发式。
//! - **放行上限**（§9 第 5 条）：用户发起（含续跑）的回合到 L2，自主回合到 L1；超过上限的，交互回合弹窗审批、
//!   自主回合直接拒绝（后台没人能批）。
//! - **票据**：`{generation, action, scopeHash, level, expiresAt}`，scopeHash 是参数按键排序后 JSON 的 sha256；
//!   默认 60 秒、最长 24 小时，最多 2048 张；代数在打开时随机生成，进程被杀后旧票自然作废。
//!   核销依次检查：id 不合法、不存在、已用过、代数不对、已过期、动作不对、范围不对、等级不够。

use serde_json::Value;

use crate::agent::context::{canonical_json, sha256_hex};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    L1,
    L2,
    L3,
}

impl Level {
    pub fn as_str(&self) -> &'static str {
        match self {
            Level::L1 => "L1",
            Level::L2 => "L2",
            Level::L3 => "L3",
        }
    }

    /// 仓库里的等级名。
    pub fn repo_name(&self) -> &'static str {
        match self {
            Level::L1 => "L1_READ_ONLY",
            Level::L2 => "L2_SCOPED_WRITE",
            Level::L3 => "L3_PRIVILEGED_EXEC",
        }
    }
}

/// 回合是谁发起的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    User,
    /// 用户在「续跑 / 放弃」里选了续跑。
    Resume,
    Autonomy,
}

impl Origin {
    /// 默认放行上限。
    pub fn cap(&self) -> Level {
        match self {
            Origin::User | Origin::Resume => Level::L2,
            Origin::Autonomy => Level::L1,
        }
    }

    /// 有没有人在场批审批。
    pub fn interactive(&self) -> bool {
        !matches!(self, Origin::Autonomy)
    }
}

/// 参数的作用域摘要：按键排序后的 JSON 的 sha256（仓库 `computeScopeHash`）。
pub fn scope_hash(scope: &Value) -> String {
    sha256_hex(&canonical_json(scope))
}

/// 闸门的判定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allow { level: Level },
    /// 超过上限：交互回合要弹窗审批。
    NeedsApproval { level: Level },
    Deny { level: Level, code: &'static str, reason: String },
}

/// 判定一次调用：`registered` 是工具登记的等级（没登记传 `None`，按 L3），`call_level` 是这次调用按参数要求的等级。
pub fn evaluate(registered: Option<Level>, call_level: Level, origin: Origin) -> Verdict {
    let base = registered.unwrap_or(Level::L3);
    let level = base.max(call_level); // 只能往严里调
    let cap = origin.cap();
    if level <= cap {
        Verdict::Allow { level }
    } else if origin.interactive() {
        Verdict::NeedsApproval { level }
    } else {
        Verdict::Deny {
            level,
            code: "CAPABILITY_APPROVAL_REQUIRED",
            reason: format!("action requires {} approval ticket (caller max: {})", level.repo_name(), cap.repo_name()),
        }
    }
}

pub const DEFAULT_TICKET_TTL_MS: u64 = 60_000;
pub const MAX_TICKET_TTL_MS: u64 = 24 * 60 * 60 * 1000;
pub const DEFAULT_MAX_TICKETS: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    pub id: String,
    pub generation: String,
    pub action: String,
    pub scope_hash: String,
    pub level: Level,
    pub issued_at: u64,
    pub expires_at: u64,
    pub used: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketError {
    pub code: &'static str,
    pub reason: &'static str,
}

fn tkt_err(code: &'static str, reason: &'static str) -> TicketError {
    TicketError { code, reason }
}

fn random_hex16() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn ct_eq(a: &str, b: &str) -> bool {
    // 常数时间比较（同仓库 timingSafeEqual）
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// 一次性审批票据闸门。
pub struct TicketGate {
    generation: String,
    tickets: Vec<Ticket>,
    cap: usize,
}

impl Default for TicketGate {
    fn default() -> Self {
        Self::new()
    }
}

impl TicketGate {
    pub fn new() -> Self {
        Self { generation: format!("gen_{}", random_hex16()), tickets: Vec::new(), cap: DEFAULT_MAX_TICKETS }
    }

    pub fn with_capacity(cap: usize) -> Self {
        Self { cap: cap.max(1), ..Self::new() }
    }

    pub fn generation(&self) -> &str {
        &self.generation
    }

    /// 作废全部旧票。
    pub fn bump_generation(&mut self) {
        self.generation = format!("gen_{}", random_hex16());
    }

    pub fn len(&self) -> usize {
        self.tickets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tickets.is_empty()
    }

    fn prune(&mut self, now: u64) {
        if self.tickets.len() < self.cap {
            return;
        }
        let gen_ = self.generation.clone();
        let mut i = 0;
        while i < self.tickets.len() && self.tickets.len() >= self.cap {
            let t = &self.tickets[i];
            if t.used || now >= t.expires_at || t.generation != gen_ {
                self.tickets.remove(i);
            } else {
                i += 1;
            }
        }
        while self.tickets.len() >= self.cap {
            self.tickets.remove(0);
        }
    }

    /// 签发一张票。`ttl_ms` 为 `None` 用默认 60 秒；超过 24 小时按 24 小时。
    pub fn issue(&mut self, action: &str, scope: &Value, level: Level, ttl_ms: Option<u64>, now: u64) -> Ticket {
        let ttl = ttl_ms.filter(|t| *t > 0).unwrap_or(DEFAULT_TICKET_TTL_MS).min(MAX_TICKET_TTL_MS);
        self.prune(now);
        let t = Ticket {
            id: format!("tkt_{}", random_hex16()),
            generation: self.generation.clone(),
            action: action.trim().to_lowercase(),
            scope_hash: scope_hash(scope),
            level,
            issued_at: now,
            expires_at: now + ttl,
            used: false,
        };
        self.tickets.push(t.clone());
        t
    }

    /// 核销：全部检查通过才标记为已用。检查顺序同仓库。
    pub fn consume(&mut self, id: &str, action: &str, scope: &Value, required: Level, now: u64) -> Result<Ticket, TicketError> {
        let id = id.trim();
        if id.is_empty() {
            return Err(tkt_err("TICKET_INVALID_ID", "missing or malformed ticketId"));
        }
        let generation = self.generation.clone();
        let Some(rec) = self.tickets.iter_mut().find(|t| t.id == id) else {
            return Err(tkt_err("TICKET_NOT_FOUND", "approval ticket does not exist"));
        };
        if rec.used {
            return Err(tkt_err("TICKET_REPLAYED", "approval ticket has already been consumed"));
        }
        if !ct_eq(&rec.generation, &generation) {
            return Err(tkt_err("TICKET_GENERATION_MISMATCH", "approval ticket belongs to a revoked or prior generation"));
        }
        if now >= rec.expires_at {
            return Err(tkt_err("TICKET_EXPIRED", "approval ticket TTL has expired"));
        }
        let action = action.trim().to_lowercase();
        if action.is_empty() || action != rec.action {
            return Err(tkt_err("TICKET_ACTION_MISMATCH", "approval ticket action does not match requested action"));
        }
        if !ct_eq(&scope_hash(scope), &rec.scope_hash) {
            return Err(tkt_err("TICKET_SCOPE_MISMATCH", "approval ticket scope does not match requested scope"));
        }
        if rec.level < required {
            return Err(tkt_err("TICKET_LEVEL_INSUFFICIENT", "ticket capability level is below required level"));
        }
        rec.used = true;
        Ok(rec.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::ToolRegistry;
    use serde_json::json;

    /// 每个工具显式登记等级：仓库启发式会误判的几样在这里都不误判；没登记的按 L3；调用时只能往严里调。
    #[test]
    fn explicit_levels_no_heuristic_misfire() {
        let reg = ToolRegistry::standard();
        let lv = |name: &str, args: Value| reg.required_level(name, &args);
        // 仓库启发式会判成 L3 的：glob、ask_user、todo_write；会判成 L2 的只读 soul_ledger
        assert_eq!(lv("glob", json!({"pattern": "**/*.md"})), Level::L1);
        assert_eq!(lv("ask_user", json!({"question": "?"})), Level::L1);
        assert_eq!(lv("todo_write", json!({"todos": []})), Level::L1);
        assert_eq!(lv("soul_ledger", json!({"action": "list"})), Level::L1);
        assert_eq!(lv("read_file", json!({"path": "a"})), Level::L1);
        assert_eq!(lv("write_file", json!({"path": "a", "content": ""})), Level::L2);
        assert_eq!(lv("soul_ledger_append", json!({"type": "fact", "text": "x"})), Level::L2);
        // 往严里调：写 promise 要 L3（人签）
        assert_eq!(lv("soul_ledger_append", json!({"type": "promise", "text": "x"})), Level::L3);
        // 没登记的工具一律 L3
        assert_eq!(lv("run_shell", json!({})), Level::L3);
        assert_eq!(lv("web_fetch", json!({"url": "https://example.invalid"})), Level::L3, "这一版没有 web_fetch，按未登记处理");
        // 这一版登记的工具（名字不重复，每个都显式写了等级）
        let names = reg.names();
        assert_eq!(
            names,
            [
                "ask_user", "edit_file", "glob", "grep", "list_dir", "patch_file", "read_file", "read_file_range", "soul_autonomy", "soul_compact",
                "soul_context", "soul_diagnose", "soul_echo_open", "soul_echo_search", "soul_echo_stats", "soul_file", "soul_frame",
                "soul_guard", "soul_health", "soul_ledger", "soul_ledger_append", "soul_ledger_trace", "soul_persona", "soul_query",
                "soul_recall", "soul_self", "soul_sessions", "soul_skill", "soul_waker", "todo_read", "todo_write", "tool_log_read",
                "workspace_status", "write_file"
            ]
        );
        // 只读的灵魂工具只要 L1；soul_waker 写判定按参数抬到 L2
        assert_eq!(lv("soul_waker", json!({})), Level::L1);
        assert_eq!(lv("soul_waker", json!({"action": "decide", "key": "lr-1", "decision": "hold"})), Level::L2);
        for n in &names {
            let t = reg.get(n).unwrap();
            let expect = if ["write_file", "edit_file", "patch_file", "soul_ledger_append"].contains(n) { Level::L2 } else { Level::L1 };
            assert_eq!(t.level(), expect, "{n}");
        }
        // 放行上限
        assert_eq!(evaluate(Some(Level::L2), Level::L1, Origin::User), Verdict::Allow { level: Level::L2 });
        assert_eq!(evaluate(Some(Level::L2), Level::L1, Origin::Autonomy).clone(), Verdict::Deny {
            level: Level::L2,
            code: "CAPABILITY_APPROVAL_REQUIRED",
            reason: "action requires L2_SCOPED_WRITE approval ticket (caller max: L1_READ_ONLY)".into(),
        });
        assert_eq!(evaluate(Some(Level::L2), Level::L3, Origin::Resume), Verdict::NeedsApproval { level: Level::L3 });
        assert_eq!(evaluate(None, Level::L1, Origin::User), Verdict::NeedsApproval { level: Level::L3 }, "没登记 = L3");
        assert_eq!(evaluate(Some(Level::L3), Level::L1, Origin::User), Verdict::NeedsApproval { level: Level::L3 }, "不能放宽");
    }

    /// 核销顺序：id 不合法、不存在、已用过、代数不对、已过期、动作不对、范围不对、等级不够。
    #[test]
    fn ticket_consume_order() {
        let scope = json!({"type": "promise", "text": "明天见"});
        let same_scope_other_order = json!({"text": "明天见", "type": "promise"});
        let mut g = TicketGate::new();
        let now = 1_000_000;
        assert_eq!(g.consume("  ", "a", &scope, Level::L3, now).unwrap_err().code, "TICKET_INVALID_ID");
        assert_eq!(g.consume("tkt_nope", "a", &scope, Level::L3, now).unwrap_err().code, "TICKET_NOT_FOUND");

        // 正常核销一次：键顺序无关；动作大小写、空白无关
        let t = g.issue(" Soul_Ledger_Append ", &scope, Level::L3, None, now);
        assert_eq!(t.expires_at, now + DEFAULT_TICKET_TTL_MS);
        assert!(t.id.starts_with("tkt_") && t.generation.starts_with("gen_"));
        assert!(g.consume(&t.id, "soul_ledger_append", &same_scope_other_order, Level::L3, now + 1).is_ok());
        assert_eq!(g.consume(&t.id, "soul_ledger_append", &scope, Level::L3, now + 2).unwrap_err().code, "TICKET_REPLAYED");

        // 已用过排在代数之前；代数不对排在过期之前
        let old = g.issue("x", &scope, Level::L3, Some(10), now);
        g.bump_generation();
        assert_eq!(g.consume(&old.id, "x", &scope, Level::L3, now + 100).unwrap_err().code, "TICKET_GENERATION_MISMATCH");

        // 过期排在动作之前
        let t = g.issue("x", &scope, Level::L3, Some(10), now);
        assert_eq!(g.consume(&t.id, "y", &scope, Level::L3, now + 10).unwrap_err().code, "TICKET_EXPIRED");
        // 动作排在范围之前
        let t = g.issue("x", &scope, Level::L3, None, now);
        assert_eq!(g.consume(&t.id, "y", &json!({}), Level::L3, now).unwrap_err().code, "TICKET_ACTION_MISMATCH");
        // 范围排在等级之前
        let t = g.issue("x", &scope, Level::L2, None, now);
        assert_eq!(g.consume(&t.id, "x", &json!({"type": "fact"}), Level::L3, now).unwrap_err().code, "TICKET_SCOPE_MISMATCH");
        assert_eq!(g.consume(&t.id, "x", &scope, Level::L3, now).unwrap_err().code, "TICKET_LEVEL_INSUFFICIENT");
        // 失败的核销不消耗票：等级够的时候还能用
        assert!(g.consume(&t.id, "x", &scope, Level::L2, now).is_ok());

        // 有效期上限 24 小时
        let t = g.issue("x", &scope, Level::L1, Some(u64::MAX / 2), now);
        assert_eq!(t.expires_at, now + MAX_TICKET_TTL_MS);
    }

    #[test]
    fn capacity_prunes_used_expired_then_oldest() {
        let mut g = TicketGate::with_capacity(3);
        let s = json!(null);
        let a = g.issue("a", &s, Level::L1, Some(5), 0);
        let b = g.issue("b", &s, Level::L1, None, 0);
        let c = g.issue("c", &s, Level::L1, None, 0);
        let d = g.issue("d", &s, Level::L1, None, 10); // a 过期，先被清掉
        assert_eq!(g.len(), 3);
        assert_eq!(g.consume(&a.id, "a", &s, Level::L1, 10).unwrap_err().code, "TICKET_NOT_FOUND");
        let _e = g.issue("e", &s, Level::L1, None, 10); // 都有效：挤掉最老的 b
        assert_eq!(g.consume(&b.id, "b", &s, Level::L1, 10).unwrap_err().code, "TICKET_NOT_FOUND");
        assert!(g.consume(&c.id, "c", &s, Level::L1, 10).is_ok());
        assert!(g.consume(&d.id, "d", &s, Level::L1, 10).is_ok());
    }
}
