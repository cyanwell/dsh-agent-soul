//! Zero-raw-text append-only audit ledger (`audit-log.jsonl`), self-contained `touchpoint_settled`
//! terminal frames, pending runs (`invitationId` + `rev` CAS), 60s post-watch tracking,
//! and streaming 0-Token aggregation with exploration-floor exclusion for anti-collapse metrics.

use crate::dsl::OutreachStage;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Judging,
    Inviting,
    Expanding,
    PostWatch,
    Settled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InviteAction {
    Accept,
    Reject,
    Dismiss,
    Timeout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostWatchOutcome {
    None,
    NoPostwatch,
    TypingResumedSameApp,
    SoughtHelp,
    Escalated,
    AmbientDismissed,
    Unobservable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpandingSummaryCode {
    ProblemSolved,
    PartialGuidance,
    UserTookOver,
    Aborted,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnTelemetry {
    #[serde(default)]
    pub latency_ms: u64,
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cache_read_tokens: u64,
}

/// Strictly zero-raw-text append-only events written to `audit-log.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AuditEvent {
    #[serde(rename_all = "camelCase")]
    TouchpointOpened {
        run_id: String,
        trigger_id: String,
        trigger_kind: String,
        app_category: String,
        rhythm: String,
        time_bucket: String,
        matched_rule_id: Option<String>,
        opened_at_ms: i64,
    },
    /// Self-contained terminal frame emitted for EVERY branch (including suppressed/no_postwatch/aborted/unobservable).
    /// SM-C consumes strictly by `settled_seq > last_settled_seq` with zero cross-file joins.
    #[serde(rename_all = "camelCase")]
    TouchpointSettled {
        settled_seq: u64,
        run_id: String,
        trigger_id: String,
        trigger_kind: String,
        app_category: String,
        #[serde(default)]
        app_id: String,
        #[serde(default)]
        signal_tags: Vec<String>,
        rhythm: String,
        time_bucket: String,
        dwell_sec: u32,
        matched_rule_id: Option<String>,
        outreach: OutreachStage,
        /// True if this touchpoint was emitted by the local forced 5% `OUT_AMBIENT` exploration floor.
        /// Strictly excluded from rolling-20 model non-silence rate denominator & numerator!
        forced_ambient_floor: bool,
        terminal_reason: String,
        user_action: Option<InviteAction>,
        postwatch_outcome: PostWatchOutcome,
        anchor_hit: bool,
        expanding_summary: Option<ExpandingSummaryCode>,
        settled_at_ms: i64,
        #[serde(default)]
        telemetry: TurnTelemetry,
    },
    #[serde(rename_all = "camelCase")]
    AuditCommitted {
        audit_run_id: String,
        committed_at_ms: i64,
        from_settled_seq: u64,
        to_settled_seq: u64,
        rulebook_version_after: u32,
        applied_ops: usize,
        frozen_negative_ops: usize,
        anti_collapse_frozen: bool,
    },
    /// Recorded whenever the LLM fails / times out / returns unparseable JSON during `JUDGING`.
    /// Strictly excluded from settled rule hit/harmful/missed-help/non-silence counters so
    /// SM-C Audit never misattributes a model outage to rule inaccuracy!
    #[serde(rename_all = "camelCase")]
    JudgingModelError {
        run_id: String,
        trigger_id: String,
        trigger_kind: String,
        app_category: String,
        #[serde(default)]
        app_id: String,
        matched_rule_id: Option<String>,
        error_code: String,
        error_summary: String,
        failed_at_ms: i64,
    },
    /// Recorded whenever SM-C Audit fails (LLM outage, upstream truncation, invalid JSON).
    /// Lease is released WITHOUT advancing `last_settled_seq` or `next_due_at_ms`.
    #[serde(rename_all = "camelCase")]
    AuditFailed {
        audit_run_id: String,
        stage: String,
        error_code: String,
        error_summary: String,
        failed_at_ms: i64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingRun {
    pub run_id: String,
    pub invitation_id: String,
    pub rev: u32,
    pub state: RunState,
    pub trigger_id: String,
    pub trigger_kind: String,
    pub source_chain_depth: u8,
    pub app_category: String,
    #[serde(default)]
    pub app_id: String,
    #[serde(default)]
    pub signal_tags: Vec<String>,
    pub rhythm: String,
    pub time_bucket: String,
    pub dwell_sec: u32,
    pub matched_rule_id: Option<String>,
    pub outreach: OutreachStage,
    pub forced_ambient_floor: bool,
    pub public_anchors: Vec<String>,
    pub created_at_ms: i64,
    pub expires_at_ms: i64,
    #[serde(default)]
    pub telemetry: TurnTelemetry,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingPostWatch {
    pub run_id: String,
    pub trigger_id: String,
    pub trigger_kind: String,
    pub app_category: String,
    #[serde(default)]
    pub app_id: String,
    #[serde(default)]
    pub signal_tags: Vec<String>,
    pub rhythm: String,
    pub time_bucket: String,
    pub dwell_sec: u32,
    pub matched_rule_id: Option<String>,
    pub outreach: OutreachStage,
    pub forced_ambient_floor: bool,
    pub public_anchors: Vec<String>,
    pub started_at_ms: i64,
    pub deadline_ms: i64,
    pub observed_outcome: PostWatchOutcome,
    pub anchor_hit: bool,
    #[serde(default)]
    pub telemetry: TurnTelemetry,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingStore {
    pub schema: String,
    pub next_settled_seq: u64,
    pub runs: Vec<PendingRun>,
    pub postwatches: Vec<PendingPostWatch>,
}

impl Default for PendingStore {
    fn default() -> Self {
        Self {
            schema: "agent-soul/always-on-pending/v2.1".to_string(),
            next_settled_seq: 1,
            runs: Vec::new(),
            postwatches: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerWindowStats {
    pub trigger_id: String,
    pub trigger_kind: String,
    pub total_settled: u32,
    pub suppressed: u32,
    pub out_silent: u32,
    pub out_ambient: u32,
    pub out_invite: u32,
    pub accepted: u32,
    pub rejected: u32,
    pub dismissed: u32,
    pub timed_out: u32,
    pub missed_help: u32,
    pub missed_help_anchor_hit: u32,
    pub self_resolved_typing: u32,
    pub escalated_from_ambient: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleWindowStats {
    pub rule_id: String,
    pub hits: u32,
    pub helpful: u32,
    pub harmful: u32,
    pub missed_help: u32,
    pub neutral: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContrastiveSample {
    pub run_id: String,
    pub trigger_id: String,
    pub trigger_kind: String,
    pub app_category: String,
    #[serde(default)]
    pub app_id: String,
    #[serde(default)]
    pub signal_tags: Vec<String>,
    pub rhythm: String,
    pub time_bucket: String,
    pub dwell_sec: u32,
    pub matched_rule_id: Option<String>,
    pub outreach: OutreachStage,
    pub outcome_tag: String,
    pub anchor_hit: bool,
    pub forced_ambient_floor: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelErrorRecord {
    pub kind: String,
    pub run_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_rule_id: Option<String>,
    pub error_code: String,
    pub error_summary: String,
    pub failed_at_ms: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelErrorSummary {
    pub judging_error_count: u32,
    pub audit_error_count: u32,
    pub by_trigger: HashMap<String, u32>,
    pub by_rule: HashMap<String, u32>,
    pub recent_errors: Vec<ModelErrorRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditWindowAggregate {
    pub from_settled_seq: u64,
    pub to_settled_seq: u64,
    pub new_settled_count: usize,
    pub by_trigger: Vec<TriggerWindowStats>,
    pub by_rule: Vec<RuleWindowStats>,
    pub valid_evidence_run_ids: HashSet<String>,
    pub contrastive_samples: Vec<ContrastiveSample>,
    /// Number of valid observable autonomous decisions in the rolling tail (max 20),
    /// strictly excluding `suppressed`, `unobservable`, `forced_ambient_floor == true`,
    /// and model-error aborted runs.
    pub rolling20_sample_count: usize,
    /// Fraction of those decisions that were non-silent (`OUT_AMBIENT` or `OUT_INVITE`).
    pub rolling20_non_silence_rate: f64,
    pub window_invite_precision: Option<f64>,
    pub window_missed_help_rate: Option<f64>,
    /// Model / infrastructure failures recorded since the previous committed audit,
    /// surfaced explicitly so the SM-C Audit model does NOT blame rules for missing feedback.
    #[serde(default)]
    pub model_errors: ModelErrorSummary,
}

/// Extract settled fields cleanly for aggregation.
pub struct SettledRef<'a> {
    pub settled_seq: u64,
    pub run_id: &'a str,
    pub trigger_id: &'a str,
    pub trigger_kind: &'a str,
    pub app_category: &'a str,
    pub app_id: &'a str,
    pub signal_tags: &'a [String],
    pub rhythm: &'a str,
    pub time_bucket: &'a str,
    pub dwell_sec: u32,
    pub matched_rule_id: Option<&'a str>,
    pub outreach: OutreachStage,
    pub forced_ambient_floor: bool,
    pub terminal_reason: &'a str,
    pub user_action: Option<InviteAction>,
    pub postwatch_outcome: PostWatchOutcome,
    pub anchor_hit: bool,
}

fn as_settled(ev: &AuditEvent) -> Option<SettledRef<'_>> {
    match ev {
        AuditEvent::TouchpointSettled {
            settled_seq,
            run_id,
            trigger_id,
            trigger_kind,
            app_category,
            app_id,
            signal_tags,
            rhythm,
            time_bucket,
            dwell_sec,
            matched_rule_id,
            outreach,
            forced_ambient_floor,
            terminal_reason,
            user_action,
            postwatch_outcome,
            anchor_hit,
            ..
        } => Some(SettledRef {
            settled_seq: *settled_seq,
            run_id,
            trigger_id,
            trigger_kind,
            app_category,
            app_id,
            signal_tags: signal_tags.as_slice(),
            rhythm,
            time_bucket,
            dwell_sec: *dwell_sec,
            matched_rule_id: matched_rule_id.as_deref(),
            outreach: *outreach,
            forced_ambient_floor: *forced_ambient_floor,
            terminal_reason,
            user_action: *user_action,
            postwatch_outcome: *postwatch_outcome,
            anchor_hit: *anchor_hit,
        }),
        _ => None,
    }
}

/// 0-Token streaming aggregation over append-only `AuditEvent` frames.
pub fn aggregate_settled_window(
    all_events: &[AuditEvent],
    last_settled_seq: u64,
) -> AuditWindowAggregate {
    let mut settled_all: Vec<SettledRef<'_>> = all_events.iter().filter_map(as_settled).collect();
    settled_all.sort_by_key(|s| s.settled_seq);

    // 1. Compute rolling-20 observable model non-silence rate over full history tail,
    // strictly excluding suppressed, unobservable, and forced_ambient_floor events.
    let observable_autonomous: Vec<&SettledRef<'_>> = settled_all
        .iter()
        .filter(|s| {
            !s.forced_ambient_floor
                && s.terminal_reason != "suppressed"
                && s.terminal_reason != "unobservable"
                && s.postwatch_outcome != PostWatchOutcome::Unobservable
        })
        .collect();
    let tail_start = observable_autonomous.len().saturating_sub(20);
    let rolling_slice = &observable_autonomous[tail_start..];
    let rolling20_sample_count = rolling_slice.len();
    let rolling20_non_silence_rate = if rolling20_sample_count == 0 {
        1.0
    } else {
        let non_silent = rolling_slice
            .iter()
            .filter(|s| s.outreach != OutreachStage::OutSilent)
            .count();
        (non_silent as f64) / (rolling20_sample_count as f64)
    };

    // 2. Aggregate new events strictly after `last_settled_seq`
    let mut trigger_map: HashMap<String, TriggerWindowStats> = HashMap::new();
    let mut rule_map: HashMap<String, RuleWindowStats> = HashMap::new();
    let mut valid_evidence_run_ids = HashSet::new();
    let mut max_seq = last_settled_seq;
    let mut new_settled_count = 0usize;

    let mut total_invites = 0u32;
    let mut total_accepted = 0u32;
    let mut total_silent_observable = 0u32;
    let mut total_missed_help = 0u32;

    let mut missed_samples: Vec<ContrastiveSample> = Vec::new();
    let mut negative_samples: Vec<ContrastiveSample> = Vec::new();
    let mut positive_samples: Vec<ContrastiveSample> = Vec::new();

    for s in settled_all.iter().filter(|x| x.settled_seq > last_settled_seq) {
        new_settled_count += 1;
        if s.settled_seq > max_seq {
            max_seq = s.settled_seq;
        }
        valid_evidence_run_ids.insert(s.run_id.to_string());

        let tstat = trigger_map
            .entry(s.trigger_id.to_string())
            .or_insert_with(|| TriggerWindowStats {
                trigger_id: s.trigger_id.to_string(),
                trigger_kind: s.trigger_kind.to_string(),
                ..Default::default()
            });
        tstat.total_settled += 1;

        if s.terminal_reason == "suppressed" {
            tstat.suppressed += 1;
            continue;
        }

        match s.outreach {
            OutreachStage::OutSilent => {
                tstat.out_silent += 1;
                if s.postwatch_outcome != PostWatchOutcome::Unobservable {
                    total_silent_observable += 1;
                }
            }
            OutreachStage::OutAmbient => tstat.out_ambient += 1,
            OutreachStage::OutInvite => {
                tstat.out_invite += 1;
                total_invites += 1;
            }
        }

        let mut is_helpful = false;
        let mut is_harmful = false;
        let mut is_missed = false;
        let mut outcome_tag = s.terminal_reason.to_string();

        match s.user_action {
            Some(InviteAction::Accept) => {
                tstat.accepted += 1;
                total_accepted += 1;
                is_helpful = true;
                outcome_tag = "invite_accepted".to_string();
            }
            Some(InviteAction::Reject) => {
                tstat.rejected += 1;
                is_harmful = true;
                outcome_tag = "invite_rejected".to_string();
            }
            Some(InviteAction::Dismiss) => {
                tstat.dismissed += 1;
                is_harmful = true;
                outcome_tag = "invite_dismissed".to_string();
            }
            Some(InviteAction::Timeout) => {
                tstat.timed_out += 1;
                outcome_tag = "invite_timeout".to_string();
            }
            None => {}
        }

        match s.postwatch_outcome {
            PostWatchOutcome::SoughtHelp => {
                tstat.missed_help += 1;
                if s.anchor_hit {
                    tstat.missed_help_anchor_hit += 1;
                }
                total_missed_help += 1;
                is_missed = true;
                outcome_tag = if s.anchor_hit {
                    "missed_help_anchor_hit".to_string()
                } else {
                    "missed_help_sought_help".to_string()
                };
            }
            PostWatchOutcome::Escalated => {
                tstat.escalated_from_ambient += 1;
                is_helpful = true;
                outcome_tag = "ambient_escalated_helpful".to_string();
            }
            PostWatchOutcome::AmbientDismissed => {
                tstat.dismissed += 1;
                is_harmful = true;
                outcome_tag = "ambient_dismissed_harmful".to_string();
            }
            PostWatchOutcome::TypingResumedSameApp => {
                tstat.self_resolved_typing += 1;
                outcome_tag = "self_resolved_typing".to_string();
            }
            _ => {}
        }

        if let Some(rid) = s.matched_rule_id {
            let rstat = rule_map
                .entry(rid.to_string())
                .or_insert_with(|| RuleWindowStats {
                    rule_id: rid.to_string(),
                    ..Default::default()
                });
            rstat.hits += 1;
            if is_helpful {
                rstat.helpful += 1;
            } else if is_harmful {
                rstat.harmful += 1;
            } else if is_missed {
                rstat.missed_help += 1;
            } else {
                rstat.neutral += 1;
            }
        }

        let sample = ContrastiveSample {
            run_id: s.run_id.to_string(),
            trigger_id: s.trigger_id.to_string(),
            trigger_kind: s.trigger_kind.to_string(),
            app_category: s.app_category.to_string(),
            app_id: s.app_id.to_string(),
            signal_tags: s.signal_tags.to_vec(),
            rhythm: s.rhythm.to_string(),
            time_bucket: s.time_bucket.to_string(),
            dwell_sec: s.dwell_sec,
            matched_rule_id: s.matched_rule_id.map(|x| x.to_string()),
            outreach: s.outreach,
            outcome_tag,
            anchor_hit: s.anchor_hit,
            forced_ambient_floor: s.forced_ambient_floor,
        };

        if is_missed {
            missed_samples.push(sample);
        } else if is_harmful {
            negative_samples.push(sample);
        } else if is_helpful {
            positive_samples.push(sample);
        }
    }

    // Bounded contrastive sample budget: max 12 samples (prioritize missed_help, harmful, then helpful)
    let mut contrastive_samples = Vec::new();
    for s in missed_samples.into_iter().take(5) {
        contrastive_samples.push(s);
    }
    for s in negative_samples.into_iter().take(4) {
        contrastive_samples.push(s);
    }
    let rem = 12usize.saturating_sub(contrastive_samples.len());
    for s in positive_samples.into_iter().take(rem) {
        contrastive_samples.push(s);
    }

    let mut by_trigger: Vec<TriggerWindowStats> = trigger_map.into_values().collect();
    by_trigger.sort_by(|a, b| a.trigger_id.cmp(&b.trigger_id));

    let mut by_rule: Vec<RuleWindowStats> = rule_map.into_values().collect();
    by_rule.sort_by(|a, b| a.rule_id.cmp(&b.rule_id));

    let window_invite_precision = if total_invites > 0 {
        Some((total_accepted as f64) / (total_invites as f64))
    } else {
        None
    };
    let window_missed_help_rate = if total_silent_observable > 0 {
        Some((total_missed_help as f64) / (total_silent_observable as f64))
    } else {
        None
    };

    // 3. Aggregate model/infrastructure failures since the last committed audit so the
    // SM-C Audit model can distinguish LLM outages from rule inaccuracy / user silence.
    let last_committed_ms = all_events
        .iter()
        .filter_map(|e| match e {
            AuditEvent::AuditCommitted { committed_at_ms, .. } => Some(*committed_at_ms),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    let mut model_errors = ModelErrorSummary::default();
    for ev in all_events {
        match ev {
            AuditEvent::JudgingModelError {
                run_id,
                trigger_kind,
                matched_rule_id,
                error_code,
                error_summary,
                failed_at_ms,
                ..
            } if *failed_at_ms >= last_committed_ms => {
                model_errors.judging_error_count += 1;
                *model_errors
                    .by_trigger
                    .entry(trigger_kind.clone())
                    .or_insert(0) += 1;
                if let Some(rid) = matched_rule_id {
                    *model_errors.by_rule.entry(rid.clone()).or_insert(0) += 1;
                }
                model_errors.recent_errors.push(ModelErrorRecord {
                    kind: "judging_model_error".to_string(),
                    run_id: run_id.clone(),
                    trigger_kind: Some(trigger_kind.clone()),
                    matched_rule_id: matched_rule_id.clone(),
                    error_code: error_code.clone(),
                    error_summary: error_summary.clone(),
                    failed_at_ms: *failed_at_ms,
                });
            }
            AuditEvent::AuditFailed {
                audit_run_id,
                error_code,
                error_summary,
                failed_at_ms,
                ..
            } if *failed_at_ms >= last_committed_ms => {
                model_errors.audit_error_count += 1;
                model_errors.recent_errors.push(ModelErrorRecord {
                    kind: "audit_failed".to_string(),
                    run_id: audit_run_id.clone(),
                    trigger_kind: None,
                    matched_rule_id: None,
                    error_code: error_code.clone(),
                    error_summary: error_summary.clone(),
                    failed_at_ms: *failed_at_ms,
                });
            }
            _ => {}
        }
    }
    if model_errors.recent_errors.len() > 12 {
        let drop_n = model_errors.recent_errors.len() - 12;
        model_errors.recent_errors.drain(0..drop_n);
    }

    AuditWindowAggregate {
        from_settled_seq: last_settled_seq,
        to_settled_seq: max_seq,
        new_settled_count,
        by_trigger,
        by_rule,
        valid_evidence_run_ids,
        contrastive_samples,
        rolling20_sample_count,
        rolling20_non_silence_rate,
        window_invite_precision,
        window_missed_help_rate,
        model_errors,
    }
}
