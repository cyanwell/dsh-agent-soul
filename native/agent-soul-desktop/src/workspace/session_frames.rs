#[allow(unused_imports)]
use super::*;

/// 将服务端 `/api/session/:id/frames` 历史帧转换为对话消息流与工具轨迹（完整保留纯图片消息帧）。
pub fn build_entries_from_frames(frames: &[SessionFrame]) -> (Vec<ChatEntry>, Vec<ToolTraceEntry>) {
    let mut entries: Vec<ChatEntry> = Vec::new();
    let mut traces: Vec<ToolTraceEntry> = Vec::new();

    for f in frames {
        let kind = f.frame_type.trim().to_ascii_lowercase();
        let time =
            f.t.as_str()
                .filter(|s| s.chars().count() >= 16)
                .map(|s| crate::panels::safe_char_slice(s, 11, 16).to_string());

        match kind.as_str() {
            "user" => {
                let text = f.text.clone().unwrap_or_default();
                let imgs: Vec<UserImage> = f
                    .images
                    .iter()
                    .filter(|im| !im.data.trim().is_empty())
                    .map(|im| UserImage {
                        media_type: if im.media_type.trim().is_empty() {
                            "image/png".to_string()
                        } else {
                            im.media_type.clone()
                        },
                        data: im.data.clone(),
                        size: [0, 0],
                    })
                    .collect();
                if text.trim().is_empty() && imgs.is_empty() {
                    continue;
                }
                entries.push(ChatEntry::User {
                    text,
                    time,
                    is_steer: false,
                    images: imgs,
                });
            }
            "assistant" | "reply" | "text" => {
                let text = f.text.clone().unwrap_or_default();
                let reasoning = f.reasoning.clone().unwrap_or_default();
                if text.trim().is_empty() && reasoning.trim().is_empty() {
                    continue;
                }
                entries.push(ChatEntry::Assistant {
                    text,
                    reasoning,
                    reasoning_open: false,
                    streaming: false,
                    time,
                });
            }
            "tool" | "tool_call" => {
                let name = f.name.clone().unwrap_or_else(|| "tool".to_string());
                let args_s = f
                    .args
                    .as_ref()
                    .map(|v| summarize_json(v, 240))
                    .unwrap_or_default();
                entries.push(ChatEntry::ToolCall {
                    call_id: f.call_id.clone(),
                    name: name.clone(),
                    args_summary: args_s.clone(),
                    result_summary: None,
                    ok: None,
                    parallel: false,
                    expanded: false,
                });
                traces.push(ToolTraceEntry {
                    call_id: f.call_id.clone(),
                    name,
                    summary: truncate_chars(&args_s, 72),
                    ok: None,
                    parallel: false,
                });
            }
            "tool_result" => {
                let name = f.name.clone().unwrap_or_else(|| "tool".to_string());
                let content = f
                    .content
                    .as_ref()
                    .map(|v| {
                        if let Some(s) = v.as_str() {
                            s.to_string()
                        } else {
                            summarize_json(v, 900)
                        }
                    })
                    .or_else(|| f.text.clone())
                    .unwrap_or_default();
                let summary = truncate_chars(content.trim(), 900);
                let ok_val = f.ok.unwrap_or_else(|| {
                    if let Some(obj) = f.content.as_ref().and_then(|v| v.as_object()) {
                        if let Some(b) = obj.get("ok").and_then(|v| v.as_bool()) {
                            return b;
                        }
                        if obj
                            .get("error")
                            .and_then(|v| v.as_str())
                            .is_some_and(|s| !s.trim().is_empty())
                        {
                            return false;
                        }
                    }
                    true
                });
                let mut matched = false;
                for e in entries.iter_mut().rev() {
                    if let ChatEntry::ToolCall {
                        call_id,
                        name: tname,
                        result_summary,
                        ok,
                        ..
                    } = e
                    {
                        if (f.call_id.is_some() && *call_id == f.call_id)
                            || (f.call_id.is_none() && *tname == name && ok.is_none())
                        {
                            *result_summary = Some(summary.clone());
                            *ok = Some(ok_val);
                            matched = true;
                            break;
                        }
                    }
                }
                if !matched {
                    entries.push(ChatEntry::ToolCall {
                        call_id: f.call_id.clone(),
                        name: name.clone(),
                        args_summary: String::new(),
                        result_summary: Some(summary.clone()),
                        ok: Some(ok_val),
                        parallel: false,
                        expanded: false,
                    });
                }
                if let Some(tr) = traces
                    .iter_mut()
                    .rev()
                    .find(|t| (f.call_id.is_some() && t.call_id == f.call_id) || t.name == name)
                {
                    tr.ok = Some(ok_val);
                    if !summary.is_empty() {
                        tr.summary = truncate_chars(&summary, 72);
                    }
                }
            }
            _ => {}
        }
    }

    if traces.len() > 24 {
        traces.drain(0..traces.len() - 24);
    }
    (entries, traces)
}

pub(super) fn summarize_json(val: &Value, max_chars: usize) -> String {
    if val.is_null() {
        return String::new();
    }
    let raw = serde_json::to_string(val).unwrap_or_default();
    truncate_chars(&raw, max_chars)
}

pub(super) fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut iter = s.chars();
    let head: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{head}...")
    } else {
        head
    }
}

pub(super) fn reasoning_effort_label(val: &str) -> &'static str {
    match val.trim().to_ascii_lowercase().as_str() {
        "off" => "关闭",
        "low" => "轻",
        "medium" => "均",
        "high" => "深",
        "max" => "极",
        _ => "均",
    }
}

/// 融合服务端 `/api/context/vitals`、SSE/引擎 `CacheTelemetrySnapshot` 与右翼 Powertools 实时 `context` Quota，
/// 确保流式生成期间与右翼「上下文占用」始终 100% 同源一致，杜绝「右翼已显示 77.17K、下方仍显示肺活量 0%」的脱节。
pub(crate) fn resolve_effective_context_vitals(
    selected_session_id: Option<&str>,
    base_vitals: Option<&ContextVitalsResponse>,
    cache_snap: Option<&CacheTelemetrySnapshot>,
    live_context_quota: Option<(Option<&str>, &crate::powertools::models::QuotaItem)>,
    streaming: bool,
) -> Option<ContextVitalsResponse> {
    let cur_sid = selected_session_id.map(str::trim).filter(|s| !s.is_empty());

    let session_compatible = |candidate: Option<&str>| -> bool {
        match (candidate.map(str::trim).filter(|s| !s.is_empty()), cur_sid) {
            (Some(cand), Some(cur)) => cand == cur,
            _ => true,
        }
    };

    let base_valid = base_vitals
        .filter(|v| v.ok && v.window_tokens > 0 && session_compatible(v.session_id.as_deref()));

    let pt_quota = live_context_quota.and_then(|(live_sid, q)| {
        if session_compatible(live_sid) {
            Some(q)
        } else {
            None
        }
    });

    let pt_used: Option<u64> = pt_quota
        .and_then(|q| q.used)
        .filter(|u| u.is_finite() && *u > 0.0)
        .map(|u| u.round() as u64);
    let pt_limit: Option<u64> = pt_quota
        .and_then(|q| q.limit)
        .filter(|l| l.is_finite() && *l > 0.0)
        .map(|l| l.round() as u64);
    let pt_ratio: Option<f64> = pt_quota
        .and_then(crate::powertools::sidebar::quota_ratio)
        .filter(|r| r.is_finite() && *r > 0.0)
        .map(|r| r.clamp(0.0, 1.0));

    let cache_used: Option<u64> = cache_snap.and_then(|s| {
        if s.total_context_tokens > 0 {
            Some(s.total_context_tokens)
        } else if let Some(inp) = s.input_tokens.filter(|&v| v > 0) {
            Some(inp)
        } else {
            s.six_slot_breakdown
                .as_ref()
                .map(|b| b.total_tokens())
                .filter(|&v| v > 0)
        }
    });
    let cache_window: Option<u64> =
        cache_snap.and_then(|s| (s.budget_tokens > 0).then_some(s.budget_tokens));
    let cache_ratio: Option<f64> = cache_snap.and_then(|s| {
        (s.watermark_ratio.is_finite() && s.watermark_ratio > 0.0)
            .then_some(s.watermark_ratio.clamp(0.0, 1.0))
    });

    let live_used = pt_used.unwrap_or(0).max(cache_used.unwrap_or(0));
    let live_ratio = match (pt_ratio, cache_ratio) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };

    let mut out = if let Some(base) = base_valid {
        base.clone()
    } else if live_used > 0 || live_ratio.is_some() {
        let win = pt_limit.or(cache_window).unwrap_or(131_072);
        ContextVitalsResponse {
            ok: true,
            session_id: cur_sid.map(str::to_string),
            model: pt_quota
                .and_then(|q| q.model.clone())
                .or_else(|| cache_snap.and_then(|s| s.model.clone())),
            context_window_source: if pt_limit.is_some() {
                "powertools-live".to_string()
            } else if cache_window.is_some() {
                "turn-budget".to_string()
            } else {
                "default".to_string()
            },
            estimated_tokens: 0,
            window_tokens: win,
            frame_count: 0,
            max_frames: 0,
            usage_ratio: 0.0,
            watermark: crate::models::ContextWatermarkSpec {
                warn: 0.65,
                alert: 0.80,
                emergency: 0.92,
                compact: 0.72,
            },
            level: "ok".to_string(),
            error: None,
            ..Default::default()
        }
    } else {
        return None;
    };

    // 若服务端回包缺少有效窗口，使用实时遥测窗口补齐
    if out.window_tokens == 0 {
        out.window_tokens = pt_limit.or(cache_window).unwrap_or(131_072);
    }

    // 在流式生成期间、静态 vitals 为 0、或同会话实时遥测高于静态快照时，实时同步占用与水位
    let should_apply_live = streaming
        || (out.estimated_tokens == 0 && (live_used > 0 || live_ratio.is_some()))
        || live_used > out.estimated_tokens;

    if should_apply_live {
        if live_used > out.estimated_tokens {
            out.estimated_tokens = live_used;
        }
        let mut next_ratio = if out.window_tokens > 0 && out.estimated_tokens > 0 {
            (out.estimated_tokens as f64 / out.window_tokens as f64).clamp(0.0, 1.0)
        } else {
            out.usage_ratio.clamp(0.0, 1.0)
        };
        if let Some(lr) = live_ratio {
            if out.estimated_tokens == 0 || pt_limit.is_none() {
                next_ratio = next_ratio.max(lr);
            }
        }
        if next_ratio > out.usage_ratio || out.estimated_tokens > 0 {
            out.usage_ratio = next_ratio;
            let warn_th = if out.watermark.warn > 0.0 {
                out.watermark.warn
            } else {
                0.65
            };
            let alert_th = if out.watermark.alert > 0.0 {
                out.watermark.alert
            } else {
                0.80
            };
            let emer_th = if out.watermark.emergency > 0.0 {
                out.watermark.emergency
            } else {
                0.92
            };
            out.level = if out.usage_ratio >= emer_th {
                "emergency".to_string()
            } else if out.usage_ratio >= alert_th {
                "alert".to_string()
            } else if out.usage_ratio >= warn_th {
                "warn".to_string()
            } else {
                "ok".to_string()
            };
        }
    }

    Some(out)
}

