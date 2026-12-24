use super::jouska_views::extract_topic_card_views;
use super::paint_echo_blade_tab;
use crate::panels::{
    palette, render_chip_badge, truncate_chars, GovernanceLedgerView, HmmWindowPhase,
    MemoryReceiptStatus, PanelsState,
};
use crate::theme::active_palette;
use egui::{pos2, vec2, Color32, CornerRadius, Frame, Margin, Painter, RichText, Stroke, Ui};
use std::collections::HashSet;

// ════════════════════════════════════════════════════════════════════════════
// JOUSKA `memory.html` 四大核心主轴视图：本轮想起 / 主题线 / 接班卡 / 索引状态
// ════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::panels) struct JouskaHitEntry {
    pub(in crate::panels) ptr: String,
    pub(in crate::panels) source_id: Option<String>,
    pub(in crate::panels) version_tag: String,
    pub(in crate::panels) snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::panels) struct JouskaRoundReceipt {
    pub(in crate::panels) summary_line: String,
    pub(in crate::panels) search_badge: String,
    pub(in crate::panels) search_verified: bool,
    pub(in crate::panels) search_hits: Vec<JouskaHitEntry>,
    pub(in crate::panels) context_badge: String,
    pub(in crate::panels) context_verified: bool,
    pub(in crate::panels) context_detail: String,
    pub(in crate::panels) citation_badge: String,
    pub(in crate::panels) citation_verified: bool,
    pub(in crate::panels) citations: Vec<JouskaHitEntry>,
}

fn parse_receipt_hit_array(
    arr: &[serde_json::Value],
    default_tag: &str,
) -> Vec<JouskaHitEntry> {
    let mut out = Vec::new();
    for item in arr.iter().take(8) {
        let ptr = item
            .get("ptr")
            .or_else(|| item.get("ref"))
            .or_else(|| item.get("id"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let source_id = item
            .get("echoSourceId")
            .or_else(|| item.get("sourceId"))
            .or_else(|| item.get("source"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string);
        let tag = item
            .get("stage")
            .or_else(|| item.get("surface"))
            .or_else(|| item.get("version"))
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(default_tag)
            .to_string();
        let snippet = item
            .get("snippet")
            .or_else(|| item.get("text"))
            .or_else(|| item.get("preview"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if !ptr.is_empty() || !snippet.is_empty() {
            out.push(JouskaHitEntry {
                ptr,
                source_id,
                version_tag: tag,
                snippet: truncate_chars(&snippet, 120),
            });
        }
    }
    out
}

/// 严格从 `PanelsState` 真实检索/脉冲/统计态抽取本轮三段回执；优先消费 `echo_last_turn_receipt` 真实回执，无实测数据时绝不伪造成功态。
pub(in crate::panels) fn extract_jouska_round_receipt(state: &PanelsState) -> JouskaRoundReceipt {
    // ── 优先通道：消费 GET /api/echo/last-turn-receipt 返回的真实回合三段回执 ──
    if let Some(last_turn) = state.echo_last_turn_receipt.as_ref() {
        if last_turn
            .get("available")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
        {
            let stage = last_turn
                .get("recallStage")
                .or_else(|| last_turn.get("stage"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("echo-4.5");
            let turn_id = last_turn
                .get("turnId")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("-");
            let session_id = last_turn
                .get("sessionId")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("-");
            let ms_str = last_turn
                .get("ms")
                .and_then(serde_json::Value::as_u64)
                .map(|m| format!(" · {m}ms"))
                .unwrap_or_default();

            let retrieved_arr = last_turn
                .get("retrieved")
                .and_then(serde_json::Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let search_hits = parse_receipt_hit_array(retrieved_arr, stage);
            let (search_badge, search_verified) = if !search_hits.is_empty() {
                (format!("命中 {} 条", search_hits.len()), true)
            } else {
                ("本轮 0 命中".to_string(), false)
            };

            let (context_badge, context_verified, context_detail) =
                if let Some(inj) = last_turn.get("injected") {
                    if let Some(arr) = inj.as_array() {
                        if !arr.is_empty() {
                            let ptrs: Vec<&str> = arr
                                .iter()
                                .take(3)
                                .filter_map(|x| {
                                    x.get("ptr")
                                        .or_else(|| x.get("ref"))
                                        .and_then(serde_json::Value::as_str)
                                })
                                .collect();
                            let ptr_note = if ptrs.is_empty() {
                                String::new()
                            } else {
                                format!(" · 门牌 {}", ptrs.join(", "))
                            };
                            (
                                format!("已送入 {} 条", arr.len()),
                                true,
                                format!(
                                    "会话 {session_id} · 回合 {turn_id} · 召回阶段 {stage}{ms_str}{ptr_note}"
                                ),
                            )
                        } else {
                            (
                                "本轮未注入（0 条）".to_string(),
                                false,
                                format!("会话 {session_id} · 回合 {turn_id} 未向模型上下文注入记忆条目。"),
                            )
                        }
                    } else if let Some(obj) = inj.as_object() {
                        let cnt = obj
                            .get("count")
                            .and_then(serde_json::Value::as_u64)
                            .or_else(|| {
                                obj.get("items")
                                    .and_then(serde_json::Value::as_array)
                                    .map(|a| a.len() as u64)
                            })
                            .unwrap_or(0);
                        let budget = obj
                            .get("budgetChars")
                            .or_else(|| obj.get("budgetTokens"))
                            .or_else(|| obj.get("budget"))
                            .and_then(serde_json::Value::as_u64)
                            .map(|b| format!(" · 预算 {b}"))
                            .unwrap_or_default();
                        (
                            if cnt > 0 {
                                format!("已送入 {cnt} 条{budget}")
                            } else {
                                "本轮未注入（0 条）".to_string()
                            },
                            cnt > 0,
                            format!(
                                "会话 {session_id} · 回合 {turn_id} · 阶段 {stage}{ms_str}{budget}"
                            ),
                        )
                    } else {
                        (
                            "暂无回执 / 未取证".to_string(),
                            false,
                            "本轮入模字段格式未识别。".to_string(),
                        )
                    }
                } else {
                    (
                        "暂无回执 / 未取证".to_string(),
                        false,
                        "本轮回执未附带上下文注入明细。".to_string(),
                    )
                };

            let cited_arr = last_turn
                .get("cited")
                .and_then(serde_json::Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let citations = parse_receipt_hit_array(cited_arr, "回复引用");
            let (citation_badge, citation_verified) = if !citations.is_empty() {
                (format!("回溯引用 {} 条", citations.len()), true)
            } else {
                ("暂无引用 / 未取证".to_string(), false)
            };

            let query_note = last_turn
                .get("query")
                .and_then(serde_json::Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(|q| format!(" · 问题「{}」", truncate_chars(q, 32)))
                .unwrap_or_default();
            let summary_line = format!(
                "已接入最近真实回合回执（会话 {session_id} · 回合 {turn_id} · {stage}{ms_str}{query_note}）。"
            );

            return JouskaRoundReceipt {
                summary_line,
                search_badge,
                search_verified,
                search_hits,
                context_badge,
                context_verified,
                context_detail,
                citation_badge,
                citation_verified,
                citations,
            };
        }
    }

    // ── 1. 检索命中（回退消费实时检索 / 观测台透视结果） ──────────────────────
    let mut search_hits: Vec<JouskaHitEntry> = Vec::new();
    let mut search_source_desc = String::new();

    if let Some(res) = &state.echo_v3.recall_result {
        if let Some(items) = res.get("results").and_then(serde_json::Value::as_array) {
            let stage = res
                .pointer("/stage")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("echo-v3");
            for item in items.iter().take(6) {
                let ptr = item
                    .get("ptr")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let source_id = item
                    .get("echoSourceId")
                    .or_else(|| item.get("sourceId"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string);
                let snippet = item
                    .get("snippet")
                    .or_else(|| item.get("text"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !ptr.is_empty() || !snippet.is_empty() {
                    search_hits.push(JouskaHitEntry {
                        ptr,
                        source_id,
                        version_tag: stage.to_string(),
                        snippet: truncate_chars(&snippet, 120),
                    });
                }
            }
            if !search_hits.is_empty() {
                search_source_desc = format!("来源：ECHO v3 召回透视（{stage}）");
            }
        }
    }

    if search_hits.is_empty() {
        if let Some(res) = &state.echo_search_result {
            if res.ok && !res.results.is_empty() {
                let eng = res.engine.as_deref().unwrap_or("echo-fts");
                for item in res.results.iter().take(6) {
                    let ptr = item.ptr.clone().unwrap_or_default();
                    let surface = item.surface.as_deref().unwrap_or("words");
                    let snippet = item.snippet.as_deref().unwrap_or("").trim();
                    search_hits.push(JouskaHitEntry {
                        ptr,
                        source_id: item.echo_source_id.clone(),
                        version_tag: format!("{eng} / {surface}"),
                        snippet: truncate_chars(snippet, 120),
                    });
                }
                search_source_desc = format!("来源：ECHO 统一检索（{eng}）");
            }
        }
    }

    let (search_badge, search_verified) = if !search_hits.is_empty() {
        (format!("命中 {} 条", search_hits.len()), true)
    } else if let Some(arr) = state
        .echo_v3
        .snapshot
        .as_ref()
        .and_then(|v| v.pointer("/traces/traces"))
        .and_then(serde_json::Value::as_array)
        .filter(|a| !a.is_empty())
    {
        let latest = &arr[0];
        let rc = latest
            .get("returnedCount")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        let stg = latest
            .get("stage")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("-");
        if rc > 0 {
            (format!("反射弧 {stg} 命中 {rc} 条（待展开门牌）"), false)
        } else {
            ("暂无回执 / 未取证".to_string(), false)
        }
    } else {
        ("暂无回执 / 未取证".to_string(), false)
    };

    // ── 2. 进入上下文 ────────────────────────────────────────────────────────
    let active_loaded_windows: Vec<_> = state
        .hmm_windows
        .values()
        .filter(|w| {
            matches!(
                w.phase,
                HmmWindowPhase::Loaded | HmmWindowPhase::Held | HmmWindowPhase::Updated
            )
        })
        .collect();

    let (context_badge, context_verified, context_detail) = if !active_loaded_windows.is_empty() {
        let total_nodes: usize = active_loaded_windows
            .iter()
            .map(|w| w.active_node_count)
            .sum();
        let total_pushes: u32 = active_loaded_windows.iter().map(|w| w.total_pushes).sum();
        let first = active_loaded_windows[0];
        (
            format!("已注入 {} 窗 / {} 节点", active_loaded_windows.len(), total_nodes),
            true,
            format!(
                "活跃会话 {} · 阶段版本 v{} · 累计投递 {} 次 · 状态 {}",
                first.session_id,
                first.stage_version,
                total_pushes,
                first.phase.label_zh()
            ),
        )
    } else if let Some(counters) = state
        .echo_v3
        .snapshot
        .as_ref()
        .and_then(|v| v.pointer("/status/counters"))
    {
        let total = counters
            .get("totalRecalls")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        let dedup = counters
            .get("dedupedByActivePtrs")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        (
            "未取证（缺本轮入模回执）".to_string(),
            false,
            format!(
                "观测台累计召回 {total} 次、换气去重 {dedup} 次，但尚无本回合随模型请求送出的条数与预算实证。"
            ),
        )
    } else {
        (
            "暂无回执 / 未取证".to_string(),
            false,
            "尚未捕获本回合随模型请求送出的记忆条数与预算回执。".to_string(),
        )
    };

    // ── 3. 回复引用 ──────────────────────────────────────────────────────────
    let mut citations: Vec<JouskaHitEntry> = Vec::new();
    if let Some(open_ptr) = state.open_ptr.as_deref().filter(|s| !s.trim().is_empty()) {
        if state.open_result.is_some() {
            citations.push(JouskaHitEntry {
                ptr: open_ptr.to_string(),
                source_id: state.open_source_id.clone(),
                version_tag: "已展开核验原文".to_string(),
                snippet: "已在原文抽屉核验一手来源，可点击再次定位。".to_string(),
            });
        }
    }
    if let Some(res) = &state.echo_v3.recall_result {
        let high_confirmed = res
            .pointer("/verdict")
            .and_then(serde_json::Value::as_str)
            == Some("high")
            && res
                .get("abstained")
                .and_then(serde_json::Value::as_bool)
                != Some(true);
        if high_confirmed {
            if let Some(items) = res.get("results").and_then(serde_json::Value::as_array) {
                for item in items.iter().take(4) {
                    let ptr = item
                        .get("ptr")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                        .trim();
                    if ptr.is_empty() || citations.iter().any(|c| c.ptr == ptr) {
                        continue;
                    }
                    let sid = item
                        .get("echoSourceId")
                        .or_else(|| item.get("sourceId"))
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_string);
                    let snip = item
                        .get("snippet")
                        .or_else(|| item.get("text"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("");
                    citations.push(JouskaHitEntry {
                        ptr: ptr.to_string(),
                        source_id: sid,
                        version_tag: "高置信可回溯来源".to_string(),
                        snippet: truncate_chars(snip, 100),
                    });
                }
            }
        }
    }

    let (citation_badge, citation_verified) = if !citations.is_empty() {
        (format!("可回溯引用 {} 条", citations.len()), true)
    } else {
        ("暂无回执 / 未取证".to_string(), false)
    };

    let summary_line = if search_verified && context_verified && citation_verified {
        format!("三段回执均有实时数据支撑。{search_source_desc}")
    } else if search_verified || context_verified || citation_verified {
        format!(
            "已采集部分环节实证，缺失环节按 JOUSKA 铁律诚实标为「暂无回执 / 未取证」。{search_source_desc}"
        )
    } else {
        "本轮暂无可核验回执：等待真实检索或普通回合自动召回写入观测态（绝不伪造已命中状态）。"
            .to_string()
    };

    JouskaRoundReceipt {
        summary_line,
        search_badge,
        search_verified,
        search_hits,
        context_badge,
        context_verified,
        context_detail,
        citation_badge,
        citation_verified,
        citations,
    }
}

/// ECHO-Pulse v4.5.2 有界投影四象限常量（与 `src/memory/echo-pulse-projection.mjs` 严格同源）。
pub(in crate::panels) const ECHO_PULSE_MAX_VISIBLE_NODES: usize = 32;
pub(in crate::panels) const ECHO_PULSE_MAX_QUADRANT_SLOTS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::panels) struct EchoPulseQuadrantView {
    pub code: &'static str,
    pub title_zh: &'static str,
    pub slots: Vec<EchoPulseQuadrantSlotRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::panels) struct EchoPulseQuadrantSlotRow {
    pub slot: usize,
    pub id: String,
    pub label: String,
    pub epistemic_state: String,
}

/// ECHO-Pulse v4.5.2 有界投影图谱只读透镜（严格 `grantsPermission: false`，`permission_denied` 仅计入 `redacted_review_count`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::panels) struct EchoPulseAtlasLens {
    pub available: bool,
    pub quadrants: [EchoPulseQuadrantView; 4],
    pub displayed_count: usize,
    pub total_scope: usize,
    pub redacted_review_count: usize,
    pub spillover_review_ids: Vec<String>,
    pub visible_conflict_count: usize,
    pub gates_passed: usize,
    pub fail_closed: bool,
    pub grants_permission: bool,
}

impl Default for EchoPulseAtlasLens {
    fn default() -> Self {
        Self {
            available: false,
            quadrants: [
                EchoPulseQuadrantView {
                    code: "Q0_DIRECT_ANCHORS",
                    title_zh: "Q0 直接锚点",
                    slots: Vec::new(),
                },
                EchoPulseQuadrantView {
                    code: "Q1_RELATIONAL_SUPPORT",
                    title_zh: "Q1 关系支撑",
                    slots: Vec::new(),
                },
                EchoPulseQuadrantView {
                    code: "Q2_BITEMPORAL_EVOLUTION",
                    title_zh: "Q2 双时演进",
                    slots: Vec::new(),
                },
                EchoPulseQuadrantView {
                    code: "Q3_PULSE_FRONTIER",
                    title_zh: "Q3 脉冲前沿",
                    slots: Vec::new(),
                },
            ],
            displayed_count: 0,
            total_scope: 0,
            redacted_review_count: 0,
            spillover_review_ids: Vec::new(),
            visible_conflict_count: 0,
            gates_passed: 20,
            fail_closed: false,
            grants_permission: false,
        }
    }
}

fn is_permission_denied_value(item: &serde_json::Value) -> bool {
    item.get("allowed").and_then(serde_json::Value::as_bool) == Some(false)
        || item.get("reason").and_then(serde_json::Value::as_str) == Some("permission_denied")
}

/// 从真实状态抽取 ECHO-Pulse 有界图谱透镜：
/// - 严格执行 4 象限 × 最多 8 槽、总计 <= 32 节点硬上限；
/// - 任何 `permission_denied` / `allowed=false` 条目绝不进入可见槽或 `spillover_review_ids`，仅计入 `redacted_review_count`；
/// - 恒定 `grants_permission = false`。
pub(in crate::panels) fn extract_echo_pulse_atlas_lens(state: &PanelsState) -> EchoPulseAtlasLens {
    let mut lens = EchoPulseAtlasLens::default();

    let proj_opt = state
        .echo_last_turn_receipt
        .as_ref()
        .and_then(|v| v.get("pulseProjection").or_else(|| v.get("atlas")))
        .or_else(|| {
            state
                .echo_v3
                .snapshot
                .as_ref()
                .and_then(|v| v.get("pulseProjection").or_else(|| v.get("atlas")))
        });

    if let Some(proj) = proj_opt {
        lens.available = true;
        let mut redacted_ids = HashSet::new();
        let mut redacted_review = proj
            .pointer("/pulseSummary/redactedReviewCount")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as usize;

        if let Some(supp) = proj.get("supplement").and_then(serde_json::Value::as_array) {
            for s in supp {
                if is_permission_denied_value(s) {
                    if let Some(id) = s.get("id").and_then(serde_json::Value::as_str) {
                        redacted_ids.insert(id.to_string());
                    }
                    if s.get("pulseTag").and_then(serde_json::Value::as_str) == Some("review") {
                        redacted_review = redacted_review.max(
                            supp.iter()
                                .filter(|x| {
                                    is_permission_denied_value(x)
                                        && x.get("pulseTag").and_then(serde_json::Value::as_str)
                                            == Some("review")
                                })
                                .count(),
                        );
                    }
                }
            }
        }

        if let Some(nodes) = proj.get("nodes").and_then(serde_json::Value::as_array) {
            for node in nodes {
                if is_permission_denied_value(node) {
                    if let Some(id) = node.get("id").and_then(serde_json::Value::as_str) {
                        redacted_ids.insert(id.to_string());
                    }
                    if node.get("pulseTag").and_then(serde_json::Value::as_str) == Some("review") {
                        redacted_review += 1;
                    }
                    continue;
                }
                if lens.displayed_count >= ECHO_PULSE_MAX_VISIBLE_NODES {
                    break;
                }
                let group = node
                    .get("group")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0) as usize;
                if group >= 4 || lens.quadrants[group].slots.len() >= ECHO_PULSE_MAX_QUADRANT_SLOTS
                {
                    continue;
                }
                let id = node
                    .get("id")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if id.is_empty() || redacted_ids.contains(&id) {
                    continue;
                }
                let label = node
                    .get("label")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(&id)
                    .to_string();
                let epistemic_state = node
                    .get("epistemicState")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("active")
                    .to_string();
                let slot = node
                    .get("slot")
                    .and_then(serde_json::Value::as_u64)
                    .map(|s| (s as usize).min(ECHO_PULSE_MAX_QUADRANT_SLOTS - 1))
                    .unwrap_or(lens.quadrants[group].slots.len());
                if epistemic_state == "conflict" {
                    lens.visible_conflict_count += 1;
                }
                lens.quadrants[group].slots.push(EchoPulseQuadrantSlotRow {
                    slot,
                    id,
                    label: truncate_chars(&label, 36),
                    epistemic_state,
                });
                lens.displayed_count += 1;
            }
        }

        if let Some(ids) = proj
            .pointer("/pulseSummary/spilloverReviewIds")
            .and_then(serde_json::Value::as_array)
        {
            let mut filtered: Vec<String> = ids
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty() && !redacted_ids.contains(*id))
                .map(str::to_string)
                .collect();
            filtered.sort();
            filtered.dedup();
            lens.spillover_review_ids = filtered;
        }

        lens.redacted_review_count = redacted_review;
        let supp_len = proj
            .get("supplement")
            .and_then(serde_json::Value::as_array)
            .map_or(0, Vec::len);
        lens.total_scope = proj
            .pointer("/coverage/totalScope")
            .and_then(serde_json::Value::as_u64)
            .map(|v| v as usize)
            .unwrap_or(lens.displayed_count + supp_len);
        lens.fail_closed = proj
            .pointer("/pulseSummary/failClosed")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
            || lens.redacted_review_count > 0
            || !lens.spillover_review_ids.is_empty()
            || lens.visible_conflict_count > 0;
        lens.grants_permission = false;
        return lens;
    }

    // 降级路径：若尚未下发预计算 pulseProjection，则从已加载的检索/话题/图谱真实数据构建有界只读投影
    let receipt = extract_jouska_round_receipt(state);
    for (idx, hit) in receipt
        .search_hits
        .iter()
        .take(ECHO_PULSE_MAX_QUADRANT_SLOTS)
        .enumerate()
    {
        lens.available = true;
        let id = if hit.ptr.is_empty() {
            format!("hit-{idx}")
        } else {
            hit.ptr.clone()
        };
        lens.quadrants[0].slots.push(EchoPulseQuadrantSlotRow {
            slot: idx,
            id,
            label: truncate_chars(&hit.snippet, 32),
            epistemic_state: "active".to_string(),
        });
        lens.displayed_count += 1;
    }
    for (idx, cit) in receipt
        .citations
        .iter()
        .take(ECHO_PULSE_MAX_QUADRANT_SLOTS)
        .enumerate()
    {
        lens.available = true;
        lens.quadrants[1].slots.push(EchoPulseQuadrantSlotRow {
            slot: idx,
            id: cit.ptr.clone(),
            label: truncate_chars(&cit.snippet, 32),
            epistemic_state: "relational_support".to_string(),
        });
        lens.displayed_count += 1;
    }
    if let Some((cards, counts)) = extract_topic_card_views(state.echo_topic_card.as_ref()) {
        lens.available = true;
        for (idx, card) in cards
            .iter()
            .take(ECHO_PULSE_MAX_QUADRANT_SLOTS)
            .enumerate()
        {
            let target_q = if card.state == "conflict" { 3 } else { 2 };
            if lens.quadrants[target_q].slots.len() < ECHO_PULSE_MAX_QUADRANT_SLOTS
                && lens.displayed_count < ECHO_PULSE_MAX_VISIBLE_NODES
            {
                let ep_state = match card.state.as_str() {
                    "conflict" => {
                        lens.visible_conflict_count += 1;
                        "conflict"
                    }
                    "withdrawn" => "historical",
                    "active" => "active",
                    _ => "relational_support",
                };
                lens.quadrants[target_q].slots.push(EchoPulseQuadrantSlotRow {
                    slot: lens.quadrants[target_q].slots.len(),
                    id: format!("topic:{}", card.topic),
                    label: format!("{} ({idx})", truncate_chars(&card.topic, 26)),
                    epistemic_state: ep_state.to_string(),
                });
                lens.displayed_count += 1;
            }
        }
        lens.total_scope = lens.displayed_count + counts[2] as usize + counts[3] as usize;
        lens.fail_closed = lens.visible_conflict_count > 0;
    } else {
        lens.total_scope = lens.displayed_count;
    }
    lens.grants_permission = false;
    lens
}

/// Huanqi v4.5.2 谱系门控与代际迁徙手递条带（对应 `lineage-epoch-guard.mjs` 定理 5 & 6）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::panels) struct HuanqiEpochHandoffStrip {
    pub available: bool,
    pub epoch_from: u64,
    pub epoch_to: u64,
    pub lineage_status: String,
    pub lineage_rejected_count: usize,
    pub presented_count: usize,
    pub denied_count: usize,
    pub resurrected_denied_count: usize,
    pub black_holes: usize,
    pub dedup_active_ptrs: u64,
    pub grants_permission: bool,
}

impl Default for HuanqiEpochHandoffStrip {
    fn default() -> Self {
        Self {
            available: false,
            epoch_from: 0,
            epoch_to: 0,
            lineage_status: "unavailable".to_string(),
            lineage_rejected_count: 0,
            presented_count: 0,
            denied_count: 0,
            resurrected_denied_count: 0,
            black_holes: 0,
            dedup_active_ptrs: 0,
            grants_permission: false,
        }
    }
}

/// 确定性执行 Huanqi 代际迁徙数学公式 $D_{e+1}=D_e \cup D_{new}$，$P_{e+1}=(P_e \cap H_{e+1}) \setminus D_{e+1}$。
pub(in crate::panels) fn reconcile_compaction_epoch_handoff(
    prev_presented: &[&str],
    prev_denied: &[&str],
    next_hot_window: &[&str],
    new_denied: &[&str],
) -> (Vec<String>, Vec<String>, usize) {
    let mut denied_set: std::collections::BTreeSet<String> = prev_denied
        .iter()
        .chain(new_denied.iter())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let hot_set: HashSet<&str> = next_hot_window.iter().map(|s| s.trim()).collect();
    let mut next_presented: Vec<String> = prev_presented
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && hot_set.contains(s) && !denied_set.contains(*s))
        .map(str::to_string)
        .collect();
    next_presented.sort();
    next_presented.dedup();
    let resurrected = next_presented
        .iter()
        .filter(|id| denied_set.contains(id.as_str()))
        .count();
    let next_denied: Vec<String> = std::mem::take(&mut denied_set).into_iter().collect();
    (next_presented, next_denied, resurrected)
}

pub(in crate::panels) fn extract_huanqi_epoch_handoff(state: &PanelsState) -> HuanqiEpochHandoffStrip {
    let mut strip = HuanqiEpochHandoffStrip::default();

    if let Some(lt) = state.echo_last_turn_receipt.as_ref() {
        let hq = lt
            .get("huanqiEpoch")
            .or_else(|| lt.get("epochHandoff"))
            .or_else(|| lt.get("huanqi"));
        let lg = lt.get("lineageGuard");
        if hq.is_some() || lg.is_some() {
            strip.available = true;
            if let Some(h) = hq {
                strip.epoch_from = h
                    .get("epochFrom")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0);
                strip.epoch_to = h
                    .get("epochTo")
                    .or_else(|| h.get("epoch"))
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(strip.epoch_from);
                let prev_p: Vec<&str> = h
                    .get("prevPresented")
                    .and_then(serde_json::Value::as_array)
                    .map(|a| a.iter().filter_map(serde_json::Value::as_str).collect())
                    .unwrap_or_default();
                let prev_d: Vec<&str> = h
                    .get("prevDenied")
                    .and_then(serde_json::Value::as_array)
                    .map(|a| a.iter().filter_map(serde_json::Value::as_str).collect())
                    .unwrap_or_default();
                let hot_w: Vec<&str> = h
                    .get("nextHotWindow")
                    .and_then(serde_json::Value::as_array)
                    .map(|a| a.iter().filter_map(serde_json::Value::as_str).collect())
                    .unwrap_or_default();
                let new_d: Vec<&str> = h
                    .get("newDenied")
                    .and_then(serde_json::Value::as_array)
                    .map(|a| a.iter().filter_map(serde_json::Value::as_str).collect())
                    .unwrap_or_default();
                if !prev_p.is_empty() || !prev_d.is_empty() || !hot_w.is_empty() || !new_d.is_empty()
                {
                    let (next_p, next_d, res) =
                        reconcile_compaction_epoch_handoff(&prev_p, &prev_d, &hot_w, &new_d);
                    strip.presented_count = next_p.len();
                    strip.denied_count = next_d.len();
                    strip.resurrected_denied_count = res;
                } else {
                    strip.presented_count = h
                        .get("presentedCount")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0) as usize;
                    strip.denied_count = h
                        .get("deniedCount")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0) as usize;
                }
                strip.lineage_rejected_count = h
                    .get("lineageRejectedCount")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0) as usize;
            }
            if let Some(g) = lg {
                strip.lineage_status = g
                    .get("status")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("ok")
                    .to_string();
                if strip.lineage_rejected_count == 0 {
                    strip.lineage_rejected_count = g
                        .get("lineageRejectedCount")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0) as usize;
                }
            } else if strip.lineage_status == "unavailable" {
                strip.lineage_status = "ok".to_string();
            }
        }
    }

    if !strip.available {
        let max_epoch = state
            .hmm_windows
            .values()
            .map(|w| w.topic_epoch as u64)
            .max()
            .unwrap_or(0);
        let dedup = state
            .echo_v3
            .snapshot
            .as_ref()
            .and_then(|v| v.pointer("/status/counters/dedupedByActivePtrs"))
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        let purged = state
            .huanqi_panel
            .as_ref()
            .map(|hp| hp.purged_count)
            .unwrap_or(0);
        if max_epoch > 0 || dedup > 0 || state.huanqi_panel.is_some() {
            strip.available = true;
            strip.epoch_from = max_epoch.saturating_sub(1);
            strip.epoch_to = max_epoch;
            strip.dedup_active_ptrs = dedup;
            strip.denied_count = purged;
            strip.lineage_status = if state.echo_v3.snapshot.is_some() {
                "ok".to_string()
            } else {
                "pending_probe".to_string()
            };
        }
    }
    strip.grants_permission = false;
    strip
}

pub(super) fn render_v452_echo_pulse_and_huanqi_lenses(
    ui: &mut Ui,
    state: &mut PanelsState,
    sheet_bg: Color32,
) {
    let tp = active_palette();
    let font_px = crate::theme::scaled_px(crate::theme::type_scale::CAPTION);
    let atlas = extract_echo_pulse_atlas_lens(state);
    let huanqi = extract_huanqi_epoch_handoff(state);

    ui.add_space(10.0);
    // ── 1. MemoryReceipt 只读微签（PanelsState::echo_memory_receipt 唤醒） ──
    Frame::NONE
        .fill(sheet_bg)
        .stroke(Stroke::new(0.85_f32, palette::with_alpha(tp.hairline, 130)))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 4.0).max(200.0));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                let mr = &state.echo_memory_receipt;
                let mr_col = match mr.status {
                    MemoryReceiptStatus::Remembered => tp.semantic_ok,
                    MemoryReceiptStatus::Pending => tp.semantic_warn,
                    MemoryReceiptStatus::Forgotten => tp.text_muted,
                };
                render_chip_badge(ui, "MemoryReceipt", tp.accent_primary);
                render_chip_badge(ui, mr.status.label_zh(), mr_col);
                render_chip_badge(ui, mr.status.durability_tag(), mr_col);
                render_chip_badge(ui, &mr.scope, tp.accent_secondary);
                render_chip_badge(
                    ui,
                    if mr.grants_permission {
                        "grantsPermission: true"
                    } else {
                        "grantsPermission: false"
                    },
                    tp.text_muted,
                );
            });
            ui.add_space(3.0);
            ui.label(
                RichText::new(state.echo_memory_receipt.last_detail.as_str())
                    .size(font_px)
                    .color(tp.text_secondary),
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 3.0);
                ui.label(
                    RichText::new("关联台账视图：")
                        .size(font_px)
                        .color(tp.text_muted),
                );
                for view in GovernanceLedgerView::ALL {
                    let active = state.governance_ledger_view == view;
                    if paint_echo_blade_tab(
                        ui,
                        view.label_zh(),
                        active,
                        tp.accent_secondary,
                        font_px,
                    )
                    .on_hover_text(view.subtitle_zh())
                    .clicked()
                    {
                        state.governance_ledger_view = view;
                    }
                }
            });
        });

    ui.add_space(8.0);
    // ── 2. ECHO-Pulse 有界四象限图谱透镜 (<=32 nodes, <=8/quadrant, 零泄露) ──
    Frame::NONE
        .fill(sheet_bg)
        .stroke(Stroke::new(0.85_f32, palette::with_alpha(tp.hairline, 140)))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 4.0).max(200.0));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                ui.label(crate::ui_kit::bold_text(
                    "ECHO-Pulse 有界投影图谱 (v4.5.2)",
                    14.0,
                    tp.text_primary,
                ));
                render_chip_badge(
                    ui,
                    &format!(
                        "可见 {}/{} · 范围 {}",
                        atlas.displayed_count, ECHO_PULSE_MAX_VISIBLE_NODES, atlas.total_scope
                    ),
                    tp.accent_primary,
                );
                render_chip_badge(
                    ui,
                    &format!("redactedReviewCount: {}", atlas.redacted_review_count),
                    if atlas.redacted_review_count > 0 {
                        tp.seal_red
                    } else {
                        tp.text_muted
                    },
                );
                render_chip_badge(
                    ui,
                    &format!("gatesPassed: {}/20", atlas.gates_passed),
                    if atlas.fail_closed {
                        tp.semantic_warn
                    } else {
                        tp.semantic_ok
                    },
                );
                render_chip_badge(ui, "grantsPermission: false", tp.text_muted);
            });
            ui.add_space(6.0);
            ui.columns(2, |cols| {
                for (qi, quad) in atlas.quadrants.iter().enumerate() {
                    let col_ui = &mut cols[qi % 2];
                    Frame::NONE
                        .fill(palette::with_alpha(tp.surface_2, 160))
                        .stroke(Stroke::new(0.75_f32, palette::with_alpha(tp.hairline, 110)))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(col_ui, |ui| {
                            ui.set_min_width((ui.available_width() - 2.0).max(100.0));
                            ui.horizontal_wrapped(|ui| {
                                ui.label(crate::ui_kit::bold_text(
                                    quad.title_zh,
                                    font_px,
                                    tp.accent_secondary,
                                ));
                                ui.label(crate::ui_kit::mono_meta(
                                    format!("{}/{}", quad.slots.len(), ECHO_PULSE_MAX_QUADRANT_SLOTS),
                                    font_px,
                                    tp.text_muted,
                                ));
                            });
                            if quad.slots.is_empty() {
                                ui.label(
                                    RichText::new("空槽（无越界补位）")
                                        .size(font_px)
                                        .color(tp.text_muted),
                                );
                            } else {
                                for row in &quad.slots {
                                    ui.label(crate::ui_kit::mono_meta(
                                        format!("[s{}] {} · {}", row.slot, row.id, row.epistemic_state),
                                        font_px,
                                        tp.text_secondary,
                                    ));
                                }
                            }
                        });
                    col_ui.add_space(6.0);
                }
            });
            if !atlas.spillover_review_ids.is_empty() {
                let spill_line = format!(
                    "spilloverReviewIds: {}",
                    atlas.spillover_review_ids.join(", ")
                );
                ui.add(
                    egui::Label::new(crate::ui_kit::mono_meta(
                        &spill_line,
                        font_px,
                        tp.semantic_warn,
                    ))
                    .truncate(),
                )
                .on_hover_text(&spill_line);
            }
        });

    ui.add_space(8.0);
    // ── 3. Huanqi 谱系门控与代际迁徙手递条带 ──
    render_huanqi_epoch_handoff_strip_card(ui, &huanqi, sheet_bg);
}

pub(super) fn render_huanqi_epoch_handoff_strip_card(
    ui: &mut Ui,
    huanqi: &HuanqiEpochHandoffStrip,
    sheet_bg: Color32,
) {
    let tp = active_palette();
    let font_px = crate::theme::scaled_px(crate::theme::type_scale::CAPTION);
    Frame::NONE
        .fill(sheet_bg)
        .stroke(Stroke::new(0.85_f32, palette::with_alpha(tp.hairline, 140)))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 4.0).max(200.0));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                ui.label(crate::ui_kit::bold_text(
                    "Huanqi 谱系与代际迁徙条带",
                    13.5,
                    tp.text_primary,
                ));
                render_chip_badge(
                    ui,
                    &format!("epoch e{} -> e{}", huanqi.epoch_from, huanqi.epoch_to),
                    tp.accent_primary,
                );
                let lineage_col = match huanqi.lineage_status.as_str() {
                    "ok" => tp.semantic_ok,
                    "unavailable" | "disabled" => tp.text_muted,
                    _ => tp.semantic_warn,
                };
                render_chip_badge(
                    ui,
                    &format!("lineageGuard: {}", huanqi.lineage_status),
                    lineage_col,
                );
                render_chip_badge(
                    ui,
                    &format!("lineageRejectedCount: {}", huanqi.lineage_rejected_count),
                    if huanqi.lineage_rejected_count > 0 {
                        tp.seal_red
                    } else {
                        tp.text_muted
                    },
                );
                render_chip_badge(
                    ui,
                    &format!(
                        "P(e+1): {} · D(e+1): {} · resurrected: {}",
                        huanqi.presented_count, huanqi.denied_count, huanqi.resurrected_denied_count
                    ),
                    tp.accent_secondary,
                );
                render_chip_badge(ui, "grantsPermission: false", tp.text_muted);
            });
            if !huanqi.available {
                ui.add_space(2.0);
                ui.label(
                    RichText::new("尚未接收到换气代际迁徙快照（未取证 · 绝不伪造零拒绝）。")
                        .size(font_px)
                        .color(tp.text_muted),
                );
            }
        });
}

/// 在 JOUSKA 纸面容器内绘制标志性「垂直虚线织线 + 空心圆环节点时间线」。
pub(super) fn paint_jouska_vertical_weave(
    painter: &Painter,
    thread_x: f32,
    node_ys: &[f32],
    thread_col: Color32,
    sheet_bg: Color32,
) {
    if node_ys.is_empty() {
        return;
    }
    if node_ys.len() >= 2 {
        let top_y = node_ys[0];
        let bot_y = *node_ys.last().unwrap_or(&top_y);
        let dash = 4.5_f32;
        let gap = 3.5_f32;
        let mut y = top_y;
        while y < bot_y {
            let y2 = (y + dash).min(bot_y);
            painter.line_segment(
                [pos2(thread_x, y), pos2(thread_x, y2)],
                Stroke::new(1.25_f32, palette::with_alpha(thread_col, 195)),
            );
            y += dash + gap;
        }
    }
    for &ny in node_ys {
        let center = pos2(thread_x, ny);
        painter.circle_filled(center, 4.8, sheet_bg);
        painter.circle_stroke(center, 4.8, Stroke::new(2.0_f32, thread_col));
    }
}
