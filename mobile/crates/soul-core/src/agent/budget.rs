//! 六槽位拼装与预算裁剪（移植仓库 `assembleSixSlotMessages` 的包尾模式）。
//!
//! - 正文：① persona ② manual ③ index 拼成一条 system，后面是历史（只追加）；
//! - 包尾分段顺序固定：`runtime-state` → 调用方给的固定段（hmm-chain、questions、提供者段、runtime-context、
//!   一次性附注、steer）→ `material` → `alerts`；
//! - 预算 = 正文 + 包尾；超了依次裁：素材（优先级高的先走，同优先级从后往前）→ runtime-state → 最老的整轮历史
//!   （保留开头的检查点 system 和至少 1 轮）。**固定段（含提供者给的段）永远不裁。**

use serde_json::{Value, json};

use super::context::{estimate_context_tokens, estimate_message_tokens, estimate_tokens};
use super::runtime_tail::{self, RuntimeTail, TailSection, js_trim};

pub const DEFAULT_MAX_TOKENS: u64 = 40_000;
pub const MIN_BUDGET: u64 = 2_000;

/// ⑤ 素材的一条。
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialItem {
    pub id: String,
    /// 越大越先被裁（同仓库，默认 50；单个字符串素材是 10）。
    pub priority: f64,
    pub text: String,
}

#[derive(Debug, Clone, Default)]
pub struct SlotInputs {
    pub persona: String,
    pub manual: String,
    pub index: String,
    pub history: Vec<Value>,
    pub material_items: Vec<MaterialItem>,
    pub material: String,
    /// 本轮时空与运行态（回合内冻结）。
    pub runtime_state: String,
    pub alerts: String,
    /// 不参与裁剪的固定段，按呈现顺序。
    pub fixed_sections: Vec<TailSection>,
    pub max_tokens: u64,
    pub min_history_turns: usize,
}

#[derive(Debug, Clone)]
pub struct Assembled {
    /// 只有正文（system + 历史）。
    pub messages: Vec<Value>,
    pub tail: Option<RuntimeTail>,
    pub body_tokens: u64,
    pub tail_tokens: u64,
    pub total_tokens: u64,
    pub budget_tokens: u64,
    /// 裁掉的素材 id；裁了 runtime-state 时含 `ephemeralTail`（同仓库）。
    pub dropped_materials: Vec<String>,
    pub dropped_history_messages: usize,
    pub dropped_turns: usize,
}

/// 历史切成整轮（每轮从一条 user 开始），裁剪时整轮裁，不拆散 tool_calls 与 tool。
fn group_into_turns(history: &[Value]) -> Vec<Vec<Value>> {
    let mut groups: Vec<Vec<Value>> = Vec::new();
    let mut current: Vec<Value> = Vec::new();
    for m in history {
        if m["role"] == "user" && !current.is_empty() {
            groups.push(std::mem::take(&mut current));
        }
        current.push(m.clone());
    }
    if !current.is_empty() {
        groups.push(current);
    }
    groups
}

struct Item {
    id: String,
    priority: f64,
    order: usize,
    text: String,
}

pub fn assemble(inp: SlotInputs) -> Assembled {
    let s1 = js_trim(&inp.persona);
    let s2 = js_trim(&inp.manual);
    let s3 = js_trim(&inp.index);
    let alerts = js_trim(&inp.alerts).to_string();
    let system = [s1, s2, s3].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("\n\n");
    let system_msg = json!({"role": "system", "content": system});

    let mut items: Vec<Item> = Vec::new();
    for (i, m) in inp.material_items.iter().enumerate() {
        let text = js_trim(&m.text);
        if text.is_empty() {
            continue;
        }
        let id = if m.id.is_empty() { format!("mat-{i}") } else { m.id.clone() };
        items.push(Item { id, priority: m.priority, order: i, text: text.to_string() });
    }
    let extra = js_trim(&inp.material);
    if !extra.is_empty() {
        let order = items.len();
        items.push(Item { id: "material".into(), priority: 10.0, order, text: extra.to_string() });
    }

    let fixed = runtime_tail::normalize_sections(inp.fixed_sections.clone());
    let budget = if inp.max_tokens > 0 { inp.max_tokens } else { DEFAULT_MAX_TOKENS };
    let mut kept_history = inp.history.clone();
    let mut kept_state = js_trim(&inp.runtime_state).to_string();
    let mut dropped_materials = Vec::new();
    let mut dropped_history_messages = 0usize;
    let mut dropped_turns = 0usize;

    let build = |items: &[Item], state: &str, history: &[Value]| -> (Vec<Value>, Option<RuntimeTail>) {
        let mat = items.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join("\n\n");
        let mut sections = Vec::new();
        if !state.is_empty() {
            sections.push(TailSection::new("runtime-state", "本轮时空与运行态", state));
        }
        sections.extend(fixed.iter().cloned());
        if !mat.is_empty() {
            sections.push(TailSection::new("material", "本轮背景素材", mat));
        }
        if !alerts.is_empty() {
            sections.push(TailSection::new("alerts", "", alerts.clone()));
        }
        let mut msgs = vec![system_msg.clone()];
        msgs.extend(history.iter().cloned());
        (msgs, runtime_tail::build(sections))
    };
    let measure = |msgs: &[Value], tail: &Option<RuntimeTail>| -> u64 {
        estimate_context_tokens(msgs) + tail.as_ref().map(|t| estimate_message_tokens(&json!({"role": "user", "content": t.text}))).unwrap_or(0)
    };

    let (mut msgs, mut tail) = build(&items, &kept_state, &kept_history);
    let mut total = measure(&msgs, &tail);

    // 第 1 顺位：素材
    while total > budget && !items.is_empty() {
        let mut drop = 0;
        for i in 1..items.len() {
            let (a, b) = (&items[i], &items[drop]);
            if a.priority > b.priority || (a.priority == b.priority && a.order > b.order) {
                drop = i;
            }
        }
        dropped_materials.push(items.remove(drop).id);
        (msgs, tail) = build(&items, &kept_state, &kept_history);
        total = measure(&msgs, &tail);
    }
    // 然后：本轮时空与运行态
    if total > budget && !kept_state.is_empty() {
        kept_state.clear();
        dropped_materials.push("ephemeralTail".into());
        (msgs, tail) = build(&items, &kept_state, &kept_history);
        total = measure(&msgs, &tail);
    }
    // 第 2 顺位：最老的整轮历史
    if total > budget && kept_history.len() > 1 {
        // 开头的检查点不裁：老格式是开头的 system，新格式（电脑端 v3.3.0）是开头 user 里带标签的那一段
        let (checkpoint, body) = super::context::split_leading_checkpoint(&kept_history);
        let lead = body.iter().take_while(|m| m["role"] == "system").count();
        let leading: Vec<Value> = body[..lead].to_vec();
        let mut turns = group_into_turns(&body[lead..]);
        let min_turns = inp.min_history_turns.max(1);
        while total > budget && turns.len() > min_turns {
            let dropped = turns.remove(0);
            dropped_history_messages += dropped.len();
            dropped_turns += 1;
            let rest: Vec<Value> = leading.iter().cloned().chain(turns.iter().flatten().cloned()).collect();
            kept_history = super::context::with_leading_checkpoint(checkpoint.as_deref(), rest);
            (msgs, tail) = build(&items, &kept_state, &kept_history);
            total = measure(&msgs, &tail);
        }
    }

    let body_tokens = estimate_context_tokens(&msgs);
    let tail_tokens = tail.as_ref().map(|t| estimate_tokens(&t.text)).unwrap_or(0);
    Assembled {
        messages: msgs,
        tail,
        body_tokens,
        tail_tokens,
        total_tokens: total,
        budget_tokens: budget,
        dropped_materials,
        dropped_history_messages,
        dropped_turns,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history(rounds: usize, chars: usize) -> Vec<Value> {
        let mut h = Vec::new();
        for i in 0..rounds {
            h.push(json!({"role": "user", "content": format!("问{i}{}", "字".repeat(chars))}));
            h.push(json!({"role": "assistant", "content": format!("答{i}{}", "字".repeat(chars))}));
        }
        h
    }

    /// 超预算时依次裁素材、runtime-state、最老的整轮；提供者等固定段一个字都不裁。
    #[test]
    fn plugin_sections_never_trimmed() {
        let provider = TailSection::new("dejavu-card", "认识卡", "插件给的段".repeat(400));
        let inp = SlotInputs {
            persona: "我是谁".into(),
            history: history(12, 600),
            material_items: vec![
                MaterialItem { id: "低".into(), priority: 5.0, text: "素材甲".repeat(300) },
                MaterialItem { id: "高".into(), priority: 90.0, text: "素材乙".repeat(300) },
            ],
            runtime_state: "现在是晚上".repeat(200),
            fixed_sections: vec![provider.clone()],
            max_tokens: 3_000,
            ..Default::default()
        };
        let a = assemble(inp);
        assert_eq!(a.dropped_materials, ["高", "低", "ephemeralTail"], "先砍优先级高的素材，再砍 runtime-state");
        assert!(a.dropped_turns > 0, "最后裁最老的整轮");
        let tail = a.tail.expect("固定段还在，包尾就还在");
        assert!(tail.text.contains(&provider.text), "提供者给的段原样保留");
        assert_eq!(tail.sections.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["dejavu-card"]);
        assert!(a.messages.len() >= 3, "至少保留一整轮");
        assert_eq!(a.messages[0]["role"], "system");
        assert_eq!(a.messages[1]["role"], "user", "整轮裁剪后从 user 开始");
    }

    /// 开头的检查点（user + 标签）裁整轮时不裁：留在最前面，并进剩下的第一条 user。
    #[test]
    fn leading_checkpoint_survives_turn_trimming() {
        let mut h = history(12, 600);
        let block = crate::agent::context::wrap_checkpoint_context("会话检查点：之前聊过的要点");
        let first = h[0]["content"].as_str().unwrap().to_string();
        h[0]["content"] = Value::String(format!("{block}\n\n{first}"));
        let a = assemble(SlotInputs { persona: "我是谁".into(), history: h, max_tokens: 3_000, ..Default::default() });
        assert!(a.dropped_turns > 0);
        assert_eq!(a.messages[0]["role"], "system");
        assert_eq!(a.messages[1]["role"], "user");
        let t = a.messages[1]["content"].as_str().unwrap();
        assert!(t.starts_with(&block), "检查点还在最前面：{}", t.chars().take(40).collect::<String>());
        assert!(!t.contains("问0"), "第一轮的用户正文跟着那一轮被裁掉了");
        assert_eq!(a.messages.iter().filter(|m| m["role"] == "user").count() * 2, a.messages.len() - 1, "没有连续 user");
    }

    #[test]
    fn section_order_and_within_budget_untouched() {
        let a = assemble(SlotInputs {
            persona: "人".into(),
            manual: "规".into(),
            index: "引".into(),
            history: history(1, 2),
            material: "素材".into(),
            runtime_state: "此刻".into(),
            alerts: "提醒".into(),
            fixed_sections: vec![TailSection::new("hmm-chain", "", "链"), TailSection::new("steer", "插话纠偏", "纠偏")],
            max_tokens: 40_000,
            ..Default::default()
        });
        assert_eq!(a.messages[0]["content"], "人\n\n规\n\n引");
        let ids: Vec<&str> = a.tail.as_ref().unwrap().sections.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["runtime-state", "hmm-chain", "steer", "material", "alerts"]);
        assert!(a.dropped_materials.is_empty() && a.dropped_turns == 0);
        assert_eq!(a.total_tokens, a.body_tokens + estimate_message_tokens(&json!({"role": "user", "content": a.tail.unwrap().text})));
    }
}
