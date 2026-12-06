//! 回合中断与「发出后结果不明」的判定和处理（DESIGN.md §6.1，已修正版）。
//!
//! 判定：从最后一帧往前看——
//! 1. 碰到「处理记录」帧（`system`、`kind = turn-resolution`）：已经处理过，不再提示；
//! 2. 跳过续接帧、transient 的 system 帧、summary 帧、event 帧；
//! 3. 剩下的最后一帧如果是 user、tool_call 或 tool_result（后面没有 assistant 的最终回复）→ **中断**；
//!    如果是 `code = UNCONFIRMED` 的 error 帧 → **发出后结果不明**；其余都不算。
//!
//! 两种情况都**永远不自动重发**：界面显示「续跑 / 放弃」（仓库的 allow-retry / discarded），
//! 用户的选择追加成一条 transient 的 system 帧作为台账（不进正文），重启后也不会丢。

use serde_json::{Map, Value, json};

use crate::session::Frame;

pub const RESOLUTION_KIND: &str = "turn-resolution";
pub const UNCONFIRMED_CODE: &str = "UNCONFIRMED";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingKind {
    Interrupted,
    Unconfirmed,
}

impl PendingKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            PendingKind::Interrupted => "interrupted",
            PendingKind::Unconfirmed => "unconfirmed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub kind: PendingKind,
    /// 判定依据的那一帧。
    pub last_seq: u64,
    pub at_ms: u64,
    pub detail: String,
}

/// 用户的处理。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// 续跑（allow-retry）。
    Resume,
    /// 放弃（discarded）。
    Abandon,
}

impl Resolution {
    pub fn as_str(&self) -> &'static str {
        match self {
            Resolution::Resume => "resume",
            Resolution::Abandon => "abandon",
        }
    }
}

fn skippable(f: &Frame) -> bool {
    match f.kind.as_str() {
        "event" | "summary" => true,
        "system" => f.transient() || f.sub_kind() == Some("dejavu-continuity"),
        _ => false,
    }
}

/// 判定一个会话末尾有没有待处理的中断。
pub fn detect(frames: &[Frame]) -> Option<Pending> {
    for f in frames.iter().rev() {
        if f.kind == "system" && f.sub_kind() == Some(RESOLUTION_KIND) {
            return None;
        }
        if f.kind == "session" {
            return None;
        }
        if skippable(f) {
            continue;
        }
        return match f.kind.as_str() {
            "user" | "tool_call" | "tool_result" => Some(Pending {
                kind: PendingKind::Interrupted,
                last_seq: f.seq,
                at_ms: f.t,
                detail: match f.kind.as_str() {
                    "user" => "回合在模型回复之前中断了".into(),
                    "tool_call" => format!("回合在执行工具 {} 时中断了", f.str_field("name").unwrap_or("?")),
                    _ => "回合在工具执行完、模型还没回复时中断了".into(),
                },
            }),
            "error" if f.str_field("code") == Some(UNCONFIRMED_CODE) => Some(Pending {
                kind: PendingKind::Unconfirmed,
                last_seq: f.seq,
                at_ms: f.t,
                detail: f.str_field("message").unwrap_or("请求发出后结果不明").to_string(),
            }),
            _ => None,
        };
    }
    None
}

/// 处理记录帧的字段（`type = system`，transient，不进正文）。
pub fn resolution_fields(p: &Pending, r: Resolution, by: &str) -> Map<String, Value> {
    let v = json!({
        "kind": RESOLUTION_KIND,
        "transient": true,
        "action": r.as_str(),
        "target": p.kind.as_str(),
        "targetSeq": p.last_seq,
        "by": by,
        "text": format!("（{}：{}）", if r == Resolution::Resume { "续跑" } else { "放弃" }, p.detail),
    });
    v.as_object().cloned().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fr(seq: u64, kind: &str, fields: Value) -> Frame {
        Frame { seq, t: seq * 10, kind: kind.into(), fields: fields.as_object().cloned().unwrap_or_default() }
    }

    /// 跳过续接帧、transient system、summary、event 之后再判；有最终回复、有处理记录都不算中断。
    #[test]
    fn interrupted_detection_skips_continuity_summary_event() {
        let head = fr(0, "session", json!({}));
        let user = fr(1, "user", json!({"text": "你好"}));
        let noise = vec![
            fr(2, "system", json!({"kind": "dejavu-continuity", "text": "续接"})),
            fr(3, "summary", json!({"kind": "native-checkpoint", "text": "摘要"})),
            fr(4, "event", json!({"kind": "turn-aborted"})),
            fr(5, "system", json!({"text": "换气", "transient": true})),
        ];
        // 用户消息之后只有这些噪声帧：中断
        let mut frames = vec![head.clone(), user.clone()];
        frames.extend(noise.clone());
        let p = detect(&frames).expect("应判为中断");
        assert_eq!((p.kind, p.last_seq), (PendingKind::Interrupted, 1));

        // 有了最终回复：不算
        let mut done = vec![head.clone(), user.clone(), fr(6, "assistant", json!({"text": "在"}))];
        done.extend(noise.clone());
        assert_eq!(detect(&done), None);

        // 工具调用、工具结果之后断了：中断
        for last in ["tool_call", "tool_result"] {
            let mut f = vec![head.clone(), user.clone(), fr(7, last, json!({"callId": "c", "name": "read_file"}))];
            f.extend(noise.clone());
            assert_eq!(detect(&f).unwrap().kind, PendingKind::Interrupted, "{last}");
        }

        // 发出后结果不明
        let mut u = vec![head.clone(), user.clone(), fr(8, "error", json!({"code": "UNCONFIRMED", "message": "读到一半断了"}))];
        u.extend(noise.clone());
        let p = detect(&u).unwrap();
        assert_eq!((p.kind, p.detail.as_str()), (PendingKind::Unconfirmed, "读到一半断了"));

        // 普通失败、非 transient 的 system：不算
        assert_eq!(detect(&[head.clone(), user.clone(), fr(9, "error", json!({"message": "401"}))]), None);
        assert_eq!(detect(&[head.clone(), user.clone(), fr(9, "system", json!({"text": "规则"}))]), None);
        assert_eq!(detect(std::slice::from_ref(&head)), None, "只有会话头");

        // 处理过了：不再提示
        let mut r = frames.clone();
        let fields = resolution_fields(&p, Resolution::Abandon, "user");
        r.push(Frame { seq: 10, t: 100, kind: "system".into(), fields });
        assert_eq!(detect(&r), None);
        // 处理记录之后又有新的中断：照样能判出来
        r.push(fr(11, "user", json!({"text": "再来"})));
        assert_eq!(detect(&r).unwrap().last_seq, 11);
    }
}
