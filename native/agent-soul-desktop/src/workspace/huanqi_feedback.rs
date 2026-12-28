#[allow(unused_imports)]
use super::*;
pub(super) fn is_internal_huanqi_trigger_reason(raw: &str) -> bool {
    matches!(
        raw.trim(),
        "manual"
            | "manual-compact"
            | "manual-lung-huanqi"
            | "desktop-vitals-bar"
            | "watermark"
            | "huanqi-intervene"
            | "huanqi-break"
    )
}

pub(super) fn localize_fidelity_reason_code(code: &str) -> String {
    let base = code.split(':').next().unwrap_or(code).trim();
    match base {
        "condition_missing" => "关键条件原文缺失".to_string(),
        "critical_units_require_exact_restore" => "关键信息需精确还原".to_string(),
        "conflicts_detected" => "摘要与原文存在冲突".to_string(),
        "retention_below_threshold" => "保留度低于安全阈值".to_string(),
        "critical_retention_below_threshold" => "关键信息保留度不足".to_string(),
        "unresolved_binding" => "存在未消解的值冲突".to_string(),
        "reverse_binding_conflict" => "摘要出现已作废或冲突值".to_string(),
        "retired_decision" => "摘要复述了已撤回决策".to_string(),
        "withdrawal_missing" => "缺少撤回/更正记录".to_string(),
        "origin_unavailable" => "原话帧不可读取".to_string(),
        "origin_changed" => "原话帧摘要校验不一致".to_string(),
        "origin_budget" => "原话引用超出安全预算，已保留原文".to_string(),
        "source-changed" | "source_changed" => "核查期间会话已更新，本轮不写入旧检查点".to_string(),
        "archive_unavailable" => "历史工具原件不可核验，保留当前窗口".to_string(),
        "row_budget_exhausted" => "本批包含过多独立证据，未降低保留标准".to_string(),
        "empty_summary" => "候选摘要为空".to_string(),
        _ => code.trim().to_string(),
    }
}

pub(super) fn format_non_compacted_huanqi_feedback(
    skipped_reason: Option<&str>,
    reason: Option<&str>,
    backend_message: Option<&str>,
    details: Option<&crate::models::FidelityBlockDetails>,
    dry_run: bool,
    would_commit: Option<bool>,
    saved_tokens: u64,
) -> (String, bool) {
    let effective_skip = skipped_reason
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            reason
                .map(str::trim)
                .filter(|s| !s.is_empty() && !is_internal_huanqi_trigger_reason(s))
        });

    if effective_skip == Some("fidelity-blocked") {
        if let Some(msg) = backend_message.map(str::trim).filter(|m| {
            !m.is_empty()
                && !is_internal_huanqi_trigger_reason(m)
                && (m.contains("未保存") || m.contains("未压缩"))
                && m.contains("0 tokens")
        }) {
            return (msg.to_string(), false);
        }
        let mut labels: Vec<String> = Vec::new();
        if let Some(d) = details {
            for code in &d.reasons {
                let lbl = localize_fidelity_reason_code(code);
                if !lbl.is_empty() && !labels.contains(&lbl) {
                    labels.push(lbl);
                }
                if labels.len() >= 4 {
                    break;
                }
            }
        }
        let why = if labels.is_empty() {
            "保真度未达标".to_string()
        } else {
            labels.join("、")
        };
        return (
            format!("未压缩：保真保护拦截（{why}），本次释放 0 tokens"),
            false,
        );
    }

    if effective_skip == Some("below-min-frames") {
        return (
            "未压缩：当前对话帧数较少，无需整理，本次释放 0 tokens".to_string(),
            false,
        );
    }
    if effective_skip == Some("low-savings") {
        return (
            "未压缩：预计可释放空间过小，本次释放 0 tokens".to_string(),
            false,
        );
    }
    if effective_skip == Some("no-safe-cut-point") {
        return (
            "未压缩：未找到安全切点（保护工具调用配对），本次释放 0 tokens".to_string(),
            false,
        );
    }
    if dry_run {
        if would_commit == Some(true) {
            return (
                format!(
                    "换气预演通过：预计可释放约 {} tokens（dryRun 未落盘）",
                    saved_tokens
                ),
                true,
            );
        }
        return ("换气预演未通过：不会落盘，预计释放 0 tokens".to_string(), false);
    }
    if let Some(msg) = backend_message
        .map(str::trim)
        .filter(|m| !m.is_empty() && !is_internal_huanqi_trigger_reason(m))
    {
        return (msg.to_string(), false);
    }
    (
        "未压缩：本次未满足压缩条件，释放 0 tokens".to_string(),
        false,
    )
}
