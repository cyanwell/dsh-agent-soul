//! Closed-set `rulebook.json` DSL AST, strict schema validator, Rule Shadowing detector,
//! protection-window eviction (`ageDays < 7 && hitCount < 3`), anti-collapse negative-op
//! freezing, and count-stripped canonical Slot-3 projection for Prompt Prefix Cache stability.

use crate::safe_fs::safe_clamp_f64;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const MAX_RULEBOOK_RULES: usize = 50;
pub const MAX_OPS_PER_AUDIT: usize = 8;
pub const PROTECTION_AGE_MS: i64 = 7 * 24 * 3600 * 1000;
pub const PROTECTION_MIN_HITS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OutreachStage {
    OutSilent,
    OutAmbient,
    OutInvite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleOwner {
    User,
    Model,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TonePreset {
    GentleShort,
    PlayfulBrief,
    DirectHelpful,
    SilentObserve,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuleCondition {
    #[serde(default)]
    pub trigger_kind: Vec<String>,
    #[serde(default)]
    pub app_category: Vec<String>,
    #[serde(default)]
    pub target_apps: Vec<String>,
    #[serde(default)]
    pub signal_tags: Vec<String>,
    #[serde(default)]
    pub rhythm: Vec<String>,
    #[serde(default)]
    pub min_dwell_sec: Option<u32>,
    #[serde(default)]
    pub time_bucket: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuleAction {
    pub outreach: OutreachStage,
    #[serde(default = "default_tone")]
    pub tone_preset: TonePreset,
    #[serde(default = "default_mult")]
    pub cooldown_multiplier: f64,
}

fn default_tone() -> TonePreset {
    TonePreset::GentleShort
}
fn default_mult() -> f64 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuleEntry {
    pub id: String,
    pub owner: RuleOwner,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default = "default_priority")]
    pub priority: i32,
    #[serde(default)]
    pub title: String,
    #[serde(default = "default_domain")]
    pub domain: String,
    #[serde(default)]
    pub rationale: String,
    pub created_at_ms: i64,
    #[serde(default)]
    pub hit_count: u32,
    #[serde(default)]
    pub helpful_count: u32,
    #[serde(default)]
    pub harmful_count: u32,
    #[serde(default)]
    pub evidence_run_ids: Vec<String>,
    pub when: RuleCondition,
    pub then: RuleAction,
}

fn default_priority() -> i32 {
    50
}
fn default_enabled() -> bool {
    true
}
fn default_domain() -> String {
    "mixed".to_string()
}

pub fn sanitize_human_text(raw: &str, max_chars: usize) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '<' | '>' | '＜' | '＞'))
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let s: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{s}…")
    }
}

pub fn normalize_domain(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "task" | "work" => "task".to_string(),
        "life" | "companion" => "life".to_string(),
        "boundary" | "dnd" => "boundary".to_string(),
        _ => "mixed".to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rulebook {
    pub schema: String,
    pub version: u32,
    pub updated_at_ms: i64,
    #[serde(default)]
    pub last_audit_run_id: Option<String>,
    pub rules: Vec<RuleEntry>,
}

impl Rulebook {
    pub fn seed_default(now_ms: i64) -> Self {
        Self {
            schema: "agent-soul/always-on-rulebook/v2.1".to_string(),
            version: 1,
            updated_at_ms: now_ms,
            last_audit_run_id: None,
            rules: vec![
                RuleEntry {
                    id: "rb_seed_stuck".to_string(),
                    owner: RuleOwner::Model,
                    pinned: false,
                    enabled: true,
                    priority: 50,
                    title: "开发或查文档卡壳时主动帮忙".to_string(),
                    domain: "task".to_string(),
                    rationale: "冷启动种子：在 IDE 或技术文档低输入高频切窗时尝试轻量排障邀请".to_string(),
                    created_at_ms: now_ms,
                    hit_count: 0,
                    helpful_count: 0,
                    harmful_count: 0,
                    evidence_run_ids: vec!["seed".to_string()],
                    when: RuleCondition {
                        trigger_kind: vec!["stuck_bounce".to_string(), "error_dialog".to_string()],
                        app_category: vec!["ide".to_string(), "browser_docs".to_string()],
                        target_apps: vec![],
                        signal_tags: vec![],
                        rhythm: vec!["low_input_high_switch".to_string(), "paused".to_string()],
                        min_dwell_sec: Some(120),
                        time_bucket: vec![],
                    },
                    then: RuleAction {
                        outreach: OutreachStage::OutInvite,
                        tone_preset: TonePreset::DirectHelpful,
                        cooldown_multiplier: 1.0,
                    },
                },
                RuleEntry {
                    id: "rb_seed_leisure".to_string(),
                    owner: RuleOwner::Model,
                    pinned: false,
                    enabled: true,
                    priority: 40,
                    title: "休闲娱乐稳定态轻气泡陪伴".to_string(),
                    domain: "life".to_string(),
                    rationale: "冷启动种子：在看片、听歌或休闲收尾时发不打扰的 L1 轻气泡".to_string(),
                    created_at_ms: now_ms,
                    hit_count: 0,
                    helpful_count: 0,
                    harmful_count: 0,
                    evidence_run_ids: vec!["seed".to_string()],
                    when: RuleCondition {
                        trigger_kind: vec!["leisure_steady".to_string(), "session_wrap".to_string()],
                        app_category: vec!["game".to_string(), "video".to_string(), "music".to_string()],
                        target_apps: vec![],
                        signal_tags: vec![],
                        rhythm: vec![],
                        min_dwell_sec: Some(300),
                        time_bucket: vec![],
                    },
                    then: RuleAction {
                        outreach: OutreachStage::OutAmbient,
                        tone_preset: TonePreset::PlayfulBrief,
                        cooldown_multiplier: 1.0,
                    },
                },
                RuleEntry {
                    id: "rb_seed_download".to_string(),
                    owner: RuleOwner::Model,
                    pinned: false,
                    enabled: true,
                    priority: 45,
                    title: "批量下载完成提醒整理".to_string(),
                    domain: "task".to_string(),
                    rationale: "冷启动种子：下载目录突增文件时询问是否归类".to_string(),
                    created_at_ms: now_ms,
                    hit_count: 0,
                    helpful_count: 0,
                    harmful_count: 0,
                    evidence_run_ids: vec!["seed".to_string()],
                    when: RuleCondition {
                        trigger_kind: vec!["download_burst".to_string()],
                        app_category: vec![],
                        target_apps: vec![],
                        signal_tags: vec![],
                        rhythm: vec![],
                        min_dwell_sec: None,
                        time_bucket: vec![],
                    },
                    then: RuleAction {
                        outreach: OutreachStage::OutInvite,
                        tone_preset: TonePreset::GentleShort,
                        cooldown_multiplier: 1.0,
                    },
                },
            ],
        }
    }

    /// Count-stripped canonical projection for persistent companion Slot 3 (preserves 95-99% KV cache).
    pub fn canonical_slot3_projection(&self) -> String {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct StaticRuleView<'a> {
            id: &'a str,
            owner: RuleOwner,
            pinned: bool,
            priority: i32,
            #[serde(skip_serializing_if = "str::is_empty")]
            title: &'a str,
            domain: &'a str,
            when: &'a RuleCondition,
            then: &'a RuleAction,
        }
        let mut sorted: Vec<&RuleEntry> = self.rules.iter().filter(|r| r.enabled).collect();
        sorted.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.id.cmp(&b.id)));
        let views: Vec<StaticRuleView<'_>> = sorted
            .into_iter()
            .map(|r| StaticRuleView {
                id: &r.id,
                owner: r.owner,
                pinned: r.pinned,
                priority: r.priority,
                title: &r.title,
                domain: &r.domain,
                when: &r.when,
                then: &r.then,
            })
            .collect();
        serde_json::to_string(&views).unwrap_or_else(|_| "[]".to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum RuleDeltaOp {
    #[serde(rename_all = "camelCase")]
    Add {
        id: String,
        #[serde(default = "default_priority")]
        priority: i32,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        domain: Option<String>,
        #[serde(default)]
        rationale: Option<String>,
        #[serde(default)]
        evidence_run_ids: Vec<String>,
        when: RuleCondition,
        then: RuleAction,
    },
    #[serde(rename_all = "camelCase")]
    Update {
        id: String,
        #[serde(default)]
        priority: Option<i32>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        domain: Option<String>,
        #[serde(default)]
        rationale: Option<String>,
        #[serde(default)]
        evidence_run_ids: Vec<String>,
        #[serde(default)]
        when: Option<RuleCondition>,
        #[serde(default)]
        then: Option<RuleAction>,
    },
    #[serde(rename_all = "camelCase")]
    Delete {
        id: String,
        #[serde(default)]
        reason: Option<String>,
    },
}

const ALLOWED_TRIGGER_KINDS: &[&str] = &[
    "stuck_bounce",
    "error_dialog",
    "download_burst",
    "leisure_steady",
    "session_wrap",
    "task_finished",
    "model_timer",
    "model_watch",
    "idle_return",
];

const ALLOWED_TRIGGER_PREFIXES: &[&str] = &["sensor:", "life:", "task:", "custom:"];

const ALLOWED_APP_CATEGORIES: &[&str] = &[
    "ide",
    "browser_docs",
    "browser_general",
    "game",
    "modding",
    "video",
    "music",
    "creative",
    "terminal",
    "files",
    "social",
    "ai_tool",
    "notes",
    "other",
];

const ALLOWED_RHYTHMS: &[&str] = &[
    "high_input_flow",
    "low_input_high_switch",
    "paused",
    "scrolling_review",
    "steady",
];

const ALLOWED_TIME_BUCKETS: &[&str] = &[
    "late_night",
    "morning",
    "noon",
    "afternoon",
    "evening",
];

pub fn is_valid_safe_slug(s: &str, max_len: usize) -> bool {
    if s.len() < 2 || s.len() > max_len {
        return false;
    }
    s.bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'.'))
}

pub fn is_valid_trigger_kind(raw: &str) -> bool {
    if ALLOWED_TRIGGER_KINDS.contains(&raw) {
        return true;
    }
    for pfx in ALLOWED_TRIGGER_PREFIXES {
        if let Some(rest) = raw.strip_prefix(pfx) {
            return is_valid_safe_slug(rest, 40);
        }
    }
    false
}

fn validate_trigger_kind_vec(vals: &[String]) -> Result<(), String> {
    if vals.len() > 8 {
        return Err("triggerKind exceeds max 8 values".to_string());
    }
    for v in vals {
        if !is_valid_trigger_kind(v) {
            return Err(format!("invalid triggerKind value: {v}"));
        }
    }
    Ok(())
}

fn validate_slug_vec(field: &str, vals: &[String]) -> Result<(), String> {
    if vals.len() > 8 {
        return Err(format!("{field} exceeds max 8 values"));
    }
    for v in vals {
        if !is_valid_safe_slug(v, 40) {
            return Err(format!("invalid {field} slug value: {v}"));
        }
    }
    Ok(())
}

fn validate_enum_vec(field: &str, vals: &[String], allowed: &[&str]) -> Result<(), String> {
    if vals.len() > 8 {
        return Err(format!("{field} exceeds max 8 enum values"));
    }
    for v in vals {
        if !allowed.contains(&v.as_str()) {
            return Err(format!("invalid {field} enum value: {v}"));
        }
    }
    Ok(())
}

fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 48 {
        return Err(format!("invalid rule id length: {id}"));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(format!("invalid chars in rule id: {id}"));
    }
    Ok(())
}

pub fn validate_condition_and_action(
    when: &RuleCondition,
    then: &mut RuleAction,
) -> Result<(), String> {
    validate_trigger_kind_vec(&when.trigger_kind)?;
    validate_enum_vec("appCategory", &when.app_category, ALLOWED_APP_CATEGORIES)?;
    validate_slug_vec("targetApps", &when.target_apps)?;
    validate_slug_vec("signalTags", &when.signal_tags)?;
    validate_enum_vec("rhythm", &when.rhythm, ALLOWED_RHYTHMS)?;
    validate_enum_vec("timeBucket", &when.time_bucket, ALLOWED_TIME_BUCKETS)?;
    if let Some(d) = when.min_dwell_sec {
        if d > 86_400 {
            return Err(format!("minDwellSec out of bounds: {d}"));
        }
    }
    if !then.cooldown_multiplier.is_finite() {
        return Err("cooldownMultiplier must be finite".to_string());
    }
    then.cooldown_multiplier = safe_clamp_f64(then.cooldown_multiplier, 0.5, 3.0, 1.0);
    Ok(())
}

/// True if `broad` condition is a superset of (covers every signal matched by) `narrow`.
fn list_covers(broad: &[String], narrow: &[String]) -> bool {
    if broad.is_empty() {
        return true; // wildcard covers everything
    }
    if narrow.is_empty() {
        return false; // concrete list cannot cover wildcard
    }
    narrow.iter().all(|x| broad.contains(x))
}

fn condition_covers(broad: &RuleCondition, narrow: &RuleCondition) -> bool {
    let dwell_ok = match (broad.min_dwell_sec, narrow.min_dwell_sec) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(b), Some(n)) => b <= n,
    };
    dwell_ok
        && list_covers(&broad.trigger_kind, &narrow.trigger_kind)
        && list_covers(&broad.app_category, &narrow.app_category)
        && list_covers(&broad.target_apps, &narrow.target_apps)
        && list_covers(&broad.signal_tags, &narrow.signal_tags)
        && list_covers(&broad.rhythm, &narrow.rhythm)
        && list_covers(&broad.time_bucket, &narrow.time_bucket)
}

/// Detect Rule Shadowing: a non-pinned `OUT_SILENT` rule with priority >= a `pinned` non-silent rule
/// whose condition fully covers the pinned rule.
pub fn find_rule_shadowing(rules: &[RuleEntry]) -> Option<String> {
    for pinned in rules
        .iter()
        .filter(|r| r.enabled && r.pinned && r.then.outreach != OutreachStage::OutSilent)
    {
        for cand in rules
            .iter()
            .filter(|r| r.enabled && !r.pinned && r.then.outreach == OutreachStage::OutSilent)
        {
            if cand.priority >= pinned.priority && condition_covers(&cand.when, &pinned.when) {
                return Some(format!(
                    "RULE_SHADOWING: silent rule '{}' (prio {}) shadows pinned rule '{}' (prio {})",
                    cand.id, cand.priority, pinned.id, pinned.priority
                ));
            }
        }
    }
    None
}

fn is_negative_reach_op(op: &RuleDeltaOp, existing: &[RuleEntry]) -> bool {
    match op {
        RuleDeltaOp::Add { then, .. } => then.outreach == OutreachStage::OutSilent,
        RuleDeltaOp::Delete { id, .. } => existing
            .iter()
            .find(|r| r.id == *id)
            .map(|r| r.then.outreach != OutreachStage::OutSilent)
            .unwrap_or(false),
        RuleDeltaOp::Update { id, then, .. } => {
            if let Some(new_then) = then {
                if let Some(old) = existing.iter().find(|r| r.id == *id) {
                    let old_rank = match old.then.outreach {
                        OutreachStage::OutSilent => 0,
                        OutreachStage::OutAmbient => 1,
                        OutreachStage::OutInvite => 2,
                    };
                    let new_rank = match new_then.outreach {
                        OutreachStage::OutSilent => 0,
                        OutreachStage::OutAmbient => 1,
                        OutreachStage::OutInvite => 2,
                    };
                    return new_rank < old_rank
                        || new_then.cooldown_multiplier > old.then.cooldown_multiplier + 0.05;
                }
            }
            false
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyDeltaResult {
    pub next_rulebook: Rulebook,
    pub applied_ops: usize,
    pub frozen_negative_ops: Vec<String>,
    pub evicted_ids: Vec<String>,
    pub warnings: Vec<String>,
}

/// Apply validated delta operations atomically (all-or-nothing on schema/pinned/shadowing violations;
/// negative-reach ops are frozen and recorded when `freeze_negative_ops == true`).
pub fn apply_rule_delta(
    current: &Rulebook,
    ops: &[RuleDeltaOp],
    valid_evidence_ids: &HashSet<String>,
    freeze_negative_ops: bool,
    audit_run_id: &str,
    now_ms: i64,
) -> Result<ApplyDeltaResult, String> {
    if ops.len() > MAX_OPS_PER_AUDIT {
        return Err(format!(
            "ops count {} exceeds MAX_OPS_PER_AUDIT ({MAX_OPS_PER_AUDIT})",
            ops.len()
        ));
    }

    let mut next = current.clone();
    let mut applied_ops = 0usize;
    let mut frozen_negative_ops = Vec::new();
    let mut evicted_ids = Vec::new();
    let mut warnings = Vec::new();

    for op in ops {
        if freeze_negative_ops && is_negative_reach_op(op, &next.rules) {
            frozen_negative_ops.push(format!("{op:?}"));
            warnings.push("ANTI_COLLAPSE_FROZE_NEGATIVE_OP".to_string());
            continue;
        }

        match op {
            RuleDeltaOp::Add {
                id,
                priority,
                title,
                domain,
                rationale,
                evidence_run_ids,
                when,
                then,
            } => {
                validate_id(id)?;
                if next.rules.iter().any(|r| r.id == *id) {
                    return Err(format!("duplicate rule id on add: {id}"));
                }
                if evidence_run_ids.is_empty() {
                    return Err(format!("add rule '{id}' requires non-empty evidenceRunIds"));
                }
                if !valid_evidence_ids.is_empty()
                    && !evidence_run_ids
                        .iter()
                        .all(|eid| valid_evidence_ids.contains(eid))
                {
                    return Err(format!(
                        "add rule '{id}' cites unknown evidenceRunIds not in audit window"
                    ));
                }
                let mut clean_then = then.clone();
                validate_condition_and_action(when, &mut clean_then)?;
                let prio = (*priority).clamp(1, 100);

                // Eviction check if at cap
                if next.rules.len() >= MAX_RULEBOOK_RULES {
                    let evict_idx = next
                        .rules
                        .iter()
                        .enumerate()
                        .filter(|(_, r)| {
                            let protected = (now_ms - r.created_at_ms) < PROTECTION_AGE_MS
                                && r.hit_count < PROTECTION_MIN_HITS;
                            !r.pinned && !protected
                        })
                        .min_by(|(_, a), (_, b)| {
                            let score_a = (a.helpful_count as i64) - (a.harmful_count as i64) * 2;
                            let score_b = (b.helpful_count as i64) - (b.harmful_count as i64) * 2;
                            score_a
                                .cmp(&score_b)
                                .then_with(|| a.hit_count.cmp(&b.hit_count))
                                .then_with(|| a.created_at_ms.cmp(&b.created_at_ms))
                        })
                        .map(|(i, _)| i);
                    match evict_idx {
                        Some(idx) => {
                            let removed = next.rules.remove(idx);
                            evicted_ids.push(removed.id);
                        }
                        None => {
                            return Err(
                                "RULEBOOK_FULL_ALL_PROTECTED_OR_PINNED: cannot add new rule"
                                    .to_string(),
                            );
                        }
                    }
                }

                next.rules.push(RuleEntry {
                    id: id.clone(),
                    owner: RuleOwner::Model,
                    pinned: false,
                    enabled: true,
                    priority: prio,
                    title: sanitize_human_text(title.as_deref().unwrap_or(""), 64),
                    domain: normalize_domain(domain.as_deref().unwrap_or("mixed")),
                    rationale: sanitize_human_text(rationale.as_deref().unwrap_or(""), 160),
                    created_at_ms: now_ms,
                    hit_count: 0,
                    helpful_count: 0,
                    harmful_count: 0,
                    evidence_run_ids: evidence_run_ids.clone(),
                    when: when.clone(),
                    then: clean_then,
                });
                applied_ops += 1;
            }
            RuleDeltaOp::Update {
                id,
                priority,
                title,
                domain,
                rationale,
                evidence_run_ids,
                when,
                then,
            } => {
                let target = next
                    .rules
                    .iter_mut()
                    .find(|r| r.id == *id)
                    .ok_or_else(|| format!("update target rule not found: {id}"))?;
                if target.pinned {
                    return Err(format!("PINNED_RULE_IMMUTABLE: cannot update '{id}'"));
                }
                if !evidence_run_ids.is_empty() && !valid_evidence_ids.is_empty() {
                    if !evidence_run_ids
                        .iter()
                        .all(|eid| valid_evidence_ids.contains(eid))
                    {
                        return Err(format!(
                            "update rule '{id}' cites unknown evidenceRunIds not in audit window"
                        ));
                    }
                    target.evidence_run_ids = evidence_run_ids.clone();
                }
                let new_when = when.clone().unwrap_or_else(|| target.when.clone());
                let mut new_then = then.clone().unwrap_or_else(|| target.then.clone());
                validate_condition_and_action(&new_when, &mut new_then)?;
                target.when = new_when;
                target.then = new_then;
                if let Some(p) = priority {
                    target.priority = (*p).clamp(1, 100);
                }
                if let Some(t) = title {
                    target.title = sanitize_human_text(t, 64);
                }
                if let Some(d) = domain {
                    target.domain = normalize_domain(d);
                }
                if let Some(rat) = rationale {
                    target.rationale = sanitize_human_text(rat, 160);
                }
                applied_ops += 1;
            }
            RuleDeltaOp::Delete { id, .. } => {
                let idx = next
                    .rules
                    .iter()
                    .position(|r| r.id == *id)
                    .ok_or_else(|| format!("delete target rule not found: {id}"))?;
                if next.rules[idx].pinned {
                    return Err(format!("PINNED_RULE_IMMUTABLE: cannot delete '{id}'"));
                }
                next.rules.remove(idx);
                applied_ops += 1;
            }
        }
    }

    if let Some(shadow_err) = find_rule_shadowing(&next.rules) {
        return Err(shadow_err);
    }

    if applied_ops > 0 {
        next.version += 1;
    }
    next.updated_at_ms = now_ms;
    next.last_audit_run_id = Some(audit_run_id.to_string());

    Ok(ApplyDeltaResult {
        next_rulebook: next,
        applied_ops,
        frozen_negative_ops,
        evicted_ids,
        warnings,
    })
}

/// Evaluate rulebook deterministically against a structured signal summary (highest priority wins).
pub fn match_rulebook<'a>(
    rulebook: &'a Rulebook,
    trigger_kind: &str,
    app_category: &str,
    rhythm: &str,
    dwell_sec: u32,
    time_bucket: &str,
) -> Option<&'a RuleEntry> {
    match_rulebook_ext(
        rulebook,
        trigger_kind,
        app_category,
        "",
        &[],
        rhythm,
        dwell_sec,
        time_bucket,
    )
}

/// Extended deterministic matcher supporting `enabled`, `target_apps`, and `signal_tags`.
#[allow(clippy::too_many_arguments)]
pub fn match_rulebook_ext<'a>(
    rulebook: &'a Rulebook,
    trigger_kind: &str,
    app_category: &str,
    app_id: &str,
    signal_tags: &[String],
    rhythm: &str,
    dwell_sec: u32,
    time_bucket: &str,
) -> Option<&'a RuleEntry> {
    let mut best: Option<&RuleEntry> = None;
    for r in &rulebook.rules {
        if !r.enabled {
            continue;
        }
        let c = &r.when;
        if !c.trigger_kind.is_empty() && !c.trigger_kind.iter().any(|x| x == trigger_kind) {
            continue;
        }
        if !c.app_category.is_empty() && !c.app_category.iter().any(|x| x == app_category) {
            continue;
        }
        if !c.target_apps.is_empty()
            && (app_id.is_empty() || !c.target_apps.iter().any(|x| x == app_id))
        {
            continue;
        }
        if !c.signal_tags.is_empty()
            && !c
                .signal_tags
                .iter()
                .any(|req| signal_tags.iter().any(|t| t == req))
        {
            continue;
        }
        if !c.rhythm.is_empty() && !c.rhythm.iter().any(|x| x == rhythm) {
            continue;
        }
        if let Some(min_d) = c.min_dwell_sec {
            if dwell_sec < min_d {
                continue;
            }
        }
        if !c.time_bucket.is_empty() && !c.time_bucket.iter().any(|x| x == time_bucket) {
            continue;
        }
        match best {
            None => best = Some(r),
            Some(prev) => {
                if r.priority > prev.priority || (r.priority == prev.priority && r.id < prev.id) {
                    best = Some(r);
                }
            }
        }
    }
    best
}
