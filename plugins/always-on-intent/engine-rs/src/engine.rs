//! Unified Always-On Proactive Intent State Machine Engine (v2.1):
//! Coordinates SM-A (triggers & global L2 budget), SM-B (touchpoint flow, CAS, post-watch),
//! and SM-C (12h coalesced catch-up audit, anti-collapse freeze, 2-Phase Manifest Redo recovery).

use crate::dsl::{
    apply_rule_delta, match_rulebook_ext, normalize_domain, sanitize_human_text, OutreachStage,
    RuleDeltaOp, Rulebook, TonePreset,
};
use crate::ledger::{
    aggregate_settled_window, AuditEvent, AuditWindowAggregate, ExpandingSummaryCode, InviteAction,
    PendingPostWatch, PendingRun, PendingStore, PostWatchOutcome, RunState, TurnTelemetry,
};
use crate::redact::{
    extract_public_anchors, generate_turn_nonce, normalize_app_id, wrap_untrusted_envelope,
};
use crate::safe_fs::{
    read_verified_json, safe_clamp_f64, write_verified_json, AppendLog, LoadOutcome,
    SingleWriterLock, StorageError,
};
use crate::sha256::sha256_hex;
use crate::triggers::{
    EphemeralMountRequest, TriggerRegistry, TriggerSource, TriggerStatus,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_AUDIT_INTERVAL_HOURS: f64 = 12.0;
pub const DEFAULT_STARTUP_GRACE_SEC: i64 = 60;
pub const DEFAULT_INVITE_TTL_SEC: i64 = 45;
pub const DEFAULT_POSTWATCH_WINDOW_SEC: i64 = 60;
pub const AUDIT_LEASE_TTL_MS: i64 = 10 * 60 * 1000;
pub const AUDIT_LOG_MAX_BYTES: u64 = 5 * 1024 * 1024;

pub const ANTI_COLLAPSE_FREEZE_THRESHOLD: f64 = 0.10;
pub const ANTI_COLLAPSE_UNFREEZE_THRESHOLD: f64 = 0.15;
pub const ANTI_COLLAPSE_MIN_SAMPLES: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineConfig {
    pub audit_interval_hours: f64,
    pub startup_grace_sec: i64,
    pub readonly: bool,
    pub invite_ttl_sec: i64,
    pub postwatch_window_sec: i64,
    /// Deterministic exploration floor cadence while `anti_collapse_frozen == true` (default 20 -> 5%).
    pub ambient_floor_every_n: u64,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            audit_interval_hours: DEFAULT_AUDIT_INTERVAL_HOURS,
            startup_grace_sec: DEFAULT_STARTUP_GRACE_SEC,
            readonly: false,
            invite_ttl_sec: DEFAULT_INVITE_TTL_SEC,
            postwatch_window_sec: DEFAULT_POSTWATCH_WINDOW_SEC,
            ambient_floor_every_n: 20,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditLease {
    pub audit_run_id: String,
    pub owner_instance_nonce: String,
    pub acquired_at_ms: i64,
    pub expires_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastAuditError {
    pub audit_run_id: String,
    pub stage: String,
    pub error_code: String,
    pub error_summary: String,
    pub failed_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditState {
    pub schema: String,
    pub last_audit_at_ms: i64,
    pub next_due_at_ms: i64,
    pub last_settled_seq: u64,
    pub consecutive_empty_audits: u32,
    pub anti_collapse_frozen: bool,
    pub floor_opportunity_counter: u64,
    pub active_lease: Option<AuditLease>,
    pub last_audit_run_id: Option<String>,
    pub total_audits_completed: u32,
    pub coalesced_catchups: u32,
    pub clock_rollback_resets: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_audit_error: Option<LastAuditError>,
}

impl AuditState {
    pub fn initial(now_ms: i64, interval_ms: i64) -> Self {
        Self {
            schema: "agent-soul/always-on-audit-state/v2.1".to_string(),
            last_audit_at_ms: now_ms,
            next_due_at_ms: now_ms + interval_ms,
            last_settled_seq: 0,
            consecutive_empty_audits: 0,
            anti_collapse_frozen: false,
            floor_opportunity_counter: 0,
            active_lease: None,
            last_audit_run_id: None,
            total_audits_completed: 0,
            coalesced_catchups: 0,
            clock_rollback_resets: 0,
            last_audit_error: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ManifestPhase {
    Evaluated,
    Committed,
    Rejected,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditManifest {
    pub schema: String,
    pub audit_run_id: String,
    pub phase: ManifestPhase,
    pub created_at_ms: i64,
    pub from_settled_seq: u64,
    pub to_settled_seq: u64,
    pub rulebook_version_before: u32,
    pub rulebook_version_after: u32,
    pub rulebook_snapshot_before: Rulebook,
    pub next_rulebook: Rulebook,
    pub next_triggers: TriggerRegistry,
    pub next_audit_state: AuditState,
    pub applied_ops: usize,
    pub frozen_negative_ops: Vec<String>,
    pub evicted_ids: Vec<String>,
    pub warnings: Vec<String>,
    pub reject_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructuredSignal {
    pub trigger_id: Option<String>,
    pub trigger_kind: String,
    pub app_name: String,
    pub app_category: String,
    #[serde(default)]
    pub signal_tags: Vec<String>,
    #[serde(default)]
    pub domain: String,
    pub rhythm: String,
    pub dwell_sec: u32,
    pub time_bucket: String,
    /// Untrusted desktop window title or context snippet; ONLY used transiently inside Nonce envelope,
    /// NEVER persisted to `audit-log.jsonl` or companion session history.
    #[serde(default)]
    pub untrusted_title: String,
    pub now_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JudgingPacket {
    pub run_id: String,
    pub invitation_id: String,
    pub rev: u32,
    pub trigger_id: String,
    pub trigger_kind: String,
    pub app_id: String,
    pub app_category: String,
    #[serde(default)]
    pub signal_tags: Vec<String>,
    #[serde(default)]
    pub domain: String,
    pub rhythm: String,
    pub dwell_sec: u32,
    pub time_bucket: String,
    pub matched_rule_id: Option<String>,
    pub rule_suggested_outreach: Option<OutreachStage>,
    pub rule_suggested_tone: Option<TonePreset>,
    pub slot3_rulebook_version: u32,
    pub slot3_canonical_projection: String,
    pub slot3_projection_hash: String,
    pub nonce: String,
    pub untrusted_envelope: String,
    pub public_anchors: Vec<String>,
    pub anti_collapse_frozen: bool,
    pub persist_to_companion_history: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum SignalStepResult {
    #[serde(rename_all = "camelCase")]
    Suppressed {
        run_id: String,
        reason: String,
        settled_seq: u64,
    },
    #[serde(rename_all = "camelCase")]
    ForcedAmbientFloor {
        run_id: String,
        trigger_id: String,
        postwatch_deadline_ms: i64,
    },
    #[serde(rename_all = "camelCase")]
    NeedJudging { packet: Box<JudgingPacket> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JudgingDecision {
    pub outreach: OutreachStage,
    #[serde(default = "default_judging_tone")]
    pub tone_preset: TonePreset,
    /// Transient UI bubble text (never written to audit ledger or persistent companion history).
    #[serde(default)]
    pub short_message: Option<String>,
}

fn default_judging_tone() -> TonePreset {
    TonePreset::GentleShort
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JudgingAppliedResult {
    pub run_id: String,
    pub invitation_id: String,
    pub rev: u32,
    pub state: RunState,
    pub effective_outreach: OutreachStage,
    pub downgraded_reason: Option<String>,
    pub settled_seq: Option<u64>,
    pub persist_to_companion_history: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JudgingErrorResult {
    pub run_id: String,
    pub trigger_id: String,
    pub trigger_kind: String,
    pub matched_rule_id: Option<String>,
    pub error_code: String,
    pub error_summary: String,
    pub failed_at_ms: i64,
    pub recorded_in_audit_log: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditAbortedResult {
    pub audit_run_id: String,
    pub stage: String,
    pub error_code: String,
    pub error_summary: String,
    pub failed_at_ms: i64,
    pub lease_released: bool,
    pub next_due_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteActionResult {
    pub run_id: String,
    pub invitation_id: String,
    pub rev: u32,
    pub state: RunState,
    pub need_isolated_high_reasoning_session: bool,
    pub settled_seq: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpandingCompletedResult {
    pub run_id: String,
    pub settled_seq: u64,
    pub mounted_ephemerals: Vec<String>,
    pub rejected_ephemerals: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostWatchObservation {
    /// `"user_help_request"` | `"ambient_escalated"` | `"typing_resumed"` | `"unobservable"`
    pub kind: String,
    pub app_category: String,
    #[serde(default)]
    pub text_for_anchor_check: String,
    pub now_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AuditDueStatus {
    SkippedReadonly,
    DeferredStartupGrace { remaining_ms: i64 },
    ClockRollbackReset { next_due_at_ms: i64 },
    LeaseBusy { active_audit_run_id: String },
    NotDue { remaining_ms: i64 },
    SkippedZeroEvents { next_due_at_ms: i64 },
    Due { new_settled_count: usize, coalesced: bool },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerSummary {
    pub id: String,
    pub kind: String,
    pub normalized_target: String,
    pub status: TriggerStatus,
    pub label: String,
    pub sensor_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TombstoneSummary {
    pub kind: String,
    pub normalized_target: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditPacket {
    pub audit_run_id: String,
    pub owner_instance_nonce: String,
    pub coalesced: bool,
    pub current_rulebook: Rulebook,
    pub active_trigger_ids: Vec<String>,
    #[serde(default)]
    pub active_trigger_kinds: Vec<String>,
    #[serde(default)]
    pub pending_proposed_triggers: Vec<TriggerSummary>,
    #[serde(default)]
    pub tombstoned_targets: Vec<TombstoneSummary>,
    pub aggregate: AuditWindowAggregate,
    pub anti_collapse_frozen: bool,
    pub max_ops_per_audit: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CooldownAdjustment {
    pub trigger_id: String,
    pub cooldown_sec: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TriggerProposal {
    pub id: String,
    pub source: TriggerSource,
    pub kind: String,
    pub target: String,
    pub cooldown_sec: i64,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub sensor_key: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuditProposal {
    #[serde(default)]
    pub rule_ops: Vec<RuleDeltaOp>,
    #[serde(default)]
    pub cooldown_adjustments: Vec<CooldownAdjustment>,
    #[serde(default)]
    pub trigger_proposals: Vec<TriggerProposal>,
    #[serde(default)]
    pub rationale_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditCommitResult {
    pub audit_run_id: String,
    pub phase: ManifestPhase,
    pub rulebook_version_before: u32,
    pub rulebook_version_after: u32,
    pub applied_ops: usize,
    pub frozen_negative_ops: Vec<String>,
    pub evicted_ids: Vec<String>,
    pub anti_collapse_frozen: bool,
    pub rolling20_sample_count: usize,
    pub rolling20_non_silence_rate: f64,
    pub warnings: Vec<String>,
    pub reject_reason: Option<String>,
}

pub struct AlwaysOnEngine {
    data_dir: PathBuf,
    _lock: SingleWriterLock,
    pub config: EngineConfig,
    pub rulebook: Rulebook,
    pub triggers: TriggerRegistry,
    pub pending: PendingStore,
    pub audit_state: AuditState,
    pub recovery_notes: Vec<String>,
    audit_log: AppendLog,
    run_counter: u64,
}

impl AlwaysOnEngine {
    pub fn open(
        data_dir: impl AsRef<Path>,
        config: EngineConfig,
        now_ms: i64,
    ) -> Result<Self, String> {
        let data_dir = data_dir.as_ref().to_path_buf();
        fs::create_dir_all(&data_dir).map_err(|e| format!("create data_dir failed: {e}"))?;
        let lock = SingleWriterLock::acquire(&data_dir.join(".engine.lock"))
            .map_err(|e| e.to_string())?;

        let mut recovery_notes = Vec::new();
        let interval_ms = Self::interval_ms_of(&config);

        let rulebook = Self::load_or_init(
            &data_dir.join("rulebook.json"),
            || Rulebook::seed_default(now_ms),
            "rulebook.json",
            &mut recovery_notes,
        )?;
        let triggers = Self::load_or_init(
            &data_dir.join("triggers.json"),
            || TriggerRegistry::seed_default(now_ms),
            "triggers.json",
            &mut recovery_notes,
        )?;
        let pending = Self::load_or_init(
            &data_dir.join("pending-runs.json"),
            PendingStore::default,
            "pending-runs.json",
            &mut recovery_notes,
        )?;
        let audit_state = Self::load_or_init(
            &data_dir.join("audit-state.json"),
            || AuditState::initial(now_ms, interval_ms),
            "audit-state.json",
            &mut recovery_notes,
        )?;

        let audit_log = AppendLog::new(data_dir.join("audit-log.jsonl"), AUDIT_LOG_MAX_BYTES);
        if audit_log.repair_torn_tail().map_err(|e| e.to_string())? {
            recovery_notes.push("REPAIRED_AUDIT_LOG_TORN_TAIL".to_string());
        }

        let mut engine = Self {
            data_dir,
            _lock: lock,
            config,
            rulebook,
            triggers,
            pending,
            audit_state,
            recovery_notes,
            audit_log,
            run_counter: 0,
        };

        // 2-Phase Manifest Redo crash recovery on startup
        engine.recover_incomplete_manifests()?;

        Ok(engine)
    }

    fn interval_ms_of(cfg: &EngineConfig) -> i64 {
        let hrs = safe_clamp_f64(cfg.audit_interval_hours, 0.25, 168.0, 12.0);
        (hrs * 3_600_000.0).round() as i64
    }

    fn load_or_init<T, F>(
        path: &Path,
        init: F,
        label: &str,
        notes: &mut Vec<String>,
    ) -> Result<T, String>
    where
        T: serde::Serialize + serde::de::DeserializeOwned,
        F: FnOnce() -> T,
    {
        match read_verified_json::<T>(path) {
            Ok(LoadOutcome::Missing) => {
                let val = init();
                write_verified_json(path, &val).map_err(|e| e.to_string())?;
                Ok(val)
            }
            Ok(LoadOutcome::Loaded(val)) => Ok(val),
            Ok(LoadOutcome::RecoveredFromBak(val)) => {
                notes.push(format!("RECOVERED_FROM_BAK:{label}"));
                // Repair primary immediately from verified .bak without overwriting .bak
                write_verified_json(path, &val).map_err(|e| e.to_string())?;
                Ok(val)
            }
            Err(StorageError::CorruptedBoth(msg)) => {
                // Fail-closed: NEVER auto-reset corrupted primary+.bak!
                Err(format!("CORRUPTED_FAIL_CLOSED:{label}:{msg}"))
            }
            Err(e) => Err(e.to_string()),
        }
    }

    fn persist_rulebook(&self) -> Result<(), String> {
        write_verified_json(&self.data_dir.join("rulebook.json"), &self.rulebook)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn persist_triggers(&self) -> Result<(), String> {
        write_verified_json(&self.data_dir.join("triggers.json"), &self.triggers)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn persist_pending(&self) -> Result<(), String> {
        write_verified_json(&self.data_dir.join("pending-runs.json"), &self.pending)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn persist_audit_state(&self) -> Result<(), String> {
        write_verified_json(&self.data_dir.join("audit-state.json"), &self.audit_state)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn next_run_id(&mut self, now_ms: i64) -> String {
        self.run_counter += 1;
        format!(
            "run_{}_{}_{}",
            now_ms,
            self.run_counter,
            &sha256_hex(format!("{now_ms}|{}|{}", std::process::id(), self.run_counter).as_bytes())
                [..6]
        )
    }

    fn allocate_settled_seq(&mut self) -> u64 {
        let seq = self.pending.next_settled_seq;
        self.pending.next_settled_seq += 1;
        seq
    }

    /// Scan `audit-runs/*/manifest.json` on startup and roll forward any `EVALUATED` manifest idempotently.
    fn recover_incomplete_manifests(&mut self) -> Result<(), String> {
        let runs_dir = self.data_dir.join("audit-runs");
        if !runs_dir.exists() {
            return Ok(());
        }
        let mut dirs: Vec<PathBuf> = fs::read_dir(&runs_dir)
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();

        for d in dirs {
            let mpath = d.join("manifest.json");
            if !mpath.exists() {
                continue;
            }
            match read_verified_json::<AuditManifest>(&mpath) {
                Ok(LoadOutcome::Loaded(manifest)) | Ok(LoadOutcome::RecoveredFromBak(manifest)) => {
                    if manifest.phase == ManifestPhase::Evaluated {
                        self.roll_forward_manifest(&manifest, &mpath, None)?;
                        self.recovery_notes.push(format!(
                            "ROLLED_FORWARD_MANIFEST:{}",
                            manifest.audit_run_id
                        ));
                    }
                }
                Ok(LoadOutcome::Missing) => {}
                Err(e) => {
                    return Err(format!("corrupted manifest in {}: {e}", d.display()));
                }
            }
        }
        Ok(())
    }

    fn roll_forward_manifest(
        &mut self,
        manifest: &AuditManifest,
        manifest_path: &Path,
        simulate_crash_after: Option<&str>,
    ) -> Result<(), String> {
        // Step 1: Archive previous rulebook snapshot idempotently
        if manifest.rulebook_version_after > manifest.rulebook_version_before {
            let hist_dir = self.data_dir.join("rulebook-history");
            let hist_file = hist_dir.join(format!(
                "v{}_{}.json",
                manifest.rulebook_version_before, manifest.audit_run_id
            ));
            if !hist_file.exists() {
                write_verified_json(&hist_file, &manifest.rulebook_snapshot_before)
                    .map_err(|e| e.to_string())?;
            }
        }

        // Step 2: Commit rulebook.json
        write_verified_json(&self.data_dir.join("rulebook.json"), &manifest.next_rulebook)
            .map_err(|e| e.to_string())?;
        self.rulebook = manifest.next_rulebook.clone();
        if simulate_crash_after == Some("after_rulebook") {
            return Err("SIMULATED_CRASH_AFTER_RULEBOOK".to_string());
        }

        // Step 3: Commit triggers.json
        write_verified_json(&self.data_dir.join("triggers.json"), &manifest.next_triggers)
            .map_err(|e| e.to_string())?;
        self.triggers = manifest.next_triggers.clone();
        if simulate_crash_after == Some("after_triggers") {
            return Err("SIMULATED_CRASH_AFTER_TRIGGERS".to_string());
        }

        // Step 4: Commit audit-state.json
        write_verified_json(
            &self.data_dir.join("audit-state.json"),
            &manifest.next_audit_state,
        )
        .map_err(|e| e.to_string())?;
        self.audit_state = manifest.next_audit_state.clone();
        if simulate_crash_after == Some("after_audit_state") {
            return Err("SIMULATED_CRASH_AFTER_AUDIT_STATE".to_string());
        }

        // Step 5: Mark manifest COMMITTED
        let mut committed = manifest.clone();
        committed.phase = ManifestPhase::Committed;
        write_verified_json(manifest_path, &committed).map_err(|e| e.to_string())?;

        // Step 6: Idempotent append of `AuditCommitted` frame to audit-log.jsonl
        let existing: Vec<AuditEvent> = self
            .audit_log
            .read_all_lines()
            .map_err(|e| e.to_string())?;
        let already_logged = existing.iter().any(|ev| {
            matches!(ev, AuditEvent::AuditCommitted { audit_run_id, .. } if audit_run_id == &manifest.audit_run_id)
        });
        if !already_logged {
            self.audit_log
                .append_json_line(&AuditEvent::AuditCommitted {
                    audit_run_id: manifest.audit_run_id.clone(),
                    committed_at_ms: manifest.next_audit_state.last_audit_at_ms,
                    from_settled_seq: manifest.from_settled_seq,
                    to_settled_seq: manifest.to_settled_seq,
                    rulebook_version_after: manifest.rulebook_version_after,
                    applied_ops: manifest.applied_ops,
                    frozen_negative_ops: manifest.frozen_negative_ops.len(),
                    anti_collapse_frozen: manifest.next_audit_state.anti_collapse_frozen,
                })
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Expire timed-out invitations and post-watch windows.
    pub fn tick_runtime(&mut self, now_ms: i64) -> Result<Vec<u64>, String> {
        let mut newly_settled = Vec::new();
        self.triggers.tick_lifecycle(now_ms);

        // 1. Timeout expired invitations
        let mut expired_runs = Vec::new();
        self.pending.runs.retain(|r| {
            if r.state == RunState::Inviting && now_ms >= r.expires_at_ms {
                expired_runs.push(r.clone());
                false
            } else {
                true
            }
        });
        for r in expired_runs {
            self.triggers.release_l2_slot(&r.invitation_id, false, now_ms);
            let seq = self.allocate_settled_seq();
            self.audit_log
                .append_json_line(&AuditEvent::TouchpointSettled {
                    settled_seq: seq,
                    run_id: r.run_id,
                    trigger_id: r.trigger_id,
                    trigger_kind: r.trigger_kind,
                    app_category: r.app_category,
                    app_id: r.app_id,
                    signal_tags: r.signal_tags,
                    rhythm: r.rhythm,
                    time_bucket: r.time_bucket,
                    dwell_sec: r.dwell_sec,
                    matched_rule_id: r.matched_rule_id,
                    outreach: r.outreach,
                    forced_ambient_floor: r.forced_ambient_floor,
                    terminal_reason: "invite_timeout".to_string(),
                    user_action: Some(InviteAction::Timeout),
                    postwatch_outcome: PostWatchOutcome::None,
                    anchor_hit: false,
                    expanding_summary: None,
                    settled_at_ms: now_ms,
                    telemetry: r.telemetry,
                })
                .map_err(|e| e.to_string())?;
            newly_settled.push(seq);
        }

        // 2. Settle expired postwatch entries
        let mut expired_pw = Vec::new();
        self.pending.postwatches.retain(|pw| {
            if now_ms >= pw.deadline_ms {
                expired_pw.push(pw.clone());
                false
            } else {
                true
            }
        });
        for pw in expired_pw {
            let seq = self.settle_postwatch_item(pw, now_ms)?;
            newly_settled.push(seq);
        }

        if !newly_settled.is_empty() {
            self.persist_triggers()?;
            self.persist_pending()?;
        }
        Ok(newly_settled)
    }

    fn settle_postwatch_item(
        &mut self,
        pw: PendingPostWatch,
        now_ms: i64,
    ) -> Result<u64, String> {
        let seq = self.allocate_settled_seq();
        let terminal_reason = match pw.observed_outcome {
            PostWatchOutcome::SoughtHelp => "sought_help",
            PostWatchOutcome::Escalated => "escalated",
            PostWatchOutcome::AmbientDismissed => "ambient_dismissed",
            PostWatchOutcome::TypingResumedSameApp => "typing_resumed_same_app",
            PostWatchOutcome::Unobservable => "unobservable",
            PostWatchOutcome::NoPostwatch => "no_postwatch",
            PostWatchOutcome::None => "postwatch_quiet",
        }
        .to_string();
        self.audit_log
            .append_json_line(&AuditEvent::TouchpointSettled {
                settled_seq: seq,
                run_id: pw.run_id,
                trigger_id: pw.trigger_id,
                trigger_kind: pw.trigger_kind,
                app_category: pw.app_category,
                app_id: pw.app_id,
                signal_tags: pw.signal_tags,
                rhythm: pw.rhythm,
                time_bucket: pw.time_bucket,
                dwell_sec: pw.dwell_sec,
                matched_rule_id: pw.matched_rule_id,
                outreach: pw.outreach,
                forced_ambient_floor: pw.forced_ambient_floor,
                terminal_reason,
                user_action: None,
                postwatch_outcome: pw.observed_outcome,
                anchor_hit: pw.anchor_hit,
                expanding_summary: None,
                settled_at_ms: now_ms,
                telemetry: pw.telemetry,
            })
            .map_err(|e| e.to_string())?;
        Ok(seq)
    }

    /// SM-B Entry: ingest structured desktop signal with upfront 0-Token budget/flow/trigger gates.
    pub fn on_signal(&mut self, sig: StructuredSignal) -> Result<SignalStepResult, String> {
        let now_ms = sig.now_ms;
        self.tick_runtime(now_ms)?;

        let run_id = self.next_run_id(now_ms);
        let app_id = normalize_app_id(&sig.app_name);
        let clean_tags: Vec<String> = sig
            .signal_tags
            .iter()
            .filter(|t| crate::dsl::is_valid_safe_slug(t, 40))
            .take(8)
            .cloned()
            .collect();
        let matched_rule = match_rulebook_ext(
            &self.rulebook,
            &sig.trigger_kind,
            &sig.app_category,
            &app_id,
            &clean_tags,
            &sig.rhythm,
            sig.dwell_sec,
            &sig.time_bucket,
        )
        .cloned();
        let matched_rule_id = matched_rule.as_ref().map(|r| r.id.clone());

        // 1. Trigger readiness check
        let trg = self
            .triggers
            .resolve_trigger(sig.trigger_id.as_deref(), &sig.trigger_kind)
            .cloned();
        let trg = match trg {
            Some(t) if matches!(t.status, TriggerStatus::Active | TriggerStatus::Trial) => t,
            other => {
                let tid = other
                    .as_ref()
                    .map(|x| x.id.clone())
                    .or(sig.trigger_id.clone())
                    .unwrap_or_else(|| format!("unresolved:{}", sig.trigger_kind));
                let reason = match other {
                    Some(t) => format!("trigger_status_{:?}", t.status).to_ascii_lowercase(),
                    None => "trigger_not_found".to_string(),
                };
                return self.emit_suppressed(
                    run_id,
                    tid,
                    sig,
                    matched_rule_id,
                    reason,
                );
            }
        };

        // 2. High-input flow protection gate (0-Token suppression unless pinned non-silent rule overrides)
        let pinned_override = matched_rule
            .as_ref()
            .map(|r| r.pinned && r.then.outreach != OutreachStage::OutSilent)
            .unwrap_or(false);
        if sig.rhythm == "high_input_flow" && sig.trigger_kind != "error_dialog" && !pinned_override
        {
            return self.emit_suppressed(
                run_id,
                trg.id,
                sig,
                matched_rule_id,
                "flow_protection_high_input".to_string(),
            );
        }

        // 3. Upfront global L2 budget / single active slot / backoff gate (0-Token in TRIGGERED)
        if let Err(block) = self.triggers.check_l2_budget(now_ms) {
            let block_code = block.code();
            let wants_invite = matched_rule
                .as_ref()
                .map(|r| r.then.outreach == OutreachStage::OutInvite)
                .unwrap_or(true);
            let hard_block = matches!(
                block,
                crate::triggers::BudgetBlockReason::ActiveInviteSlotBusy(_)
                    | crate::triggers::BudgetBlockReason::RejectBackoffActive(_)
            );
            if hard_block || wants_invite {
                return self.emit_suppressed(
                    run_id,
                    trg.id,
                    sig,
                    matched_rule_id,
                    block_code.to_string(),
                );
            }
        }

        // 4. Anti-collapse forced 5% OUT_AMBIENT exploration floor (0-Token, strictly excluded from rolling-20)
        if self.audit_state.anti_collapse_frozen {
            self.audit_state.floor_opportunity_counter += 1;
            let cadence = self.config.ambient_floor_every_n.max(1);
            if self.audit_state.floor_opportunity_counter.is_multiple_of(cadence) {
                let anchors = extract_public_anchors(&sig.untrusted_title);
                let _ = self.triggers.mark_trigger_fired(&trg.id, 1.0, now_ms);
                let deadline = now_ms + self.config.postwatch_window_sec * 1000;
                self.pending.postwatches.push(PendingPostWatch {
                    run_id: run_id.clone(),
                    trigger_id: trg.id.clone(),
                    trigger_kind: sig.trigger_kind.clone(),
                    app_category: sig.app_category.clone(),
                    app_id: app_id.clone(),
                    signal_tags: clean_tags.clone(),
                    rhythm: sig.rhythm.clone(),
                    time_bucket: sig.time_bucket.clone(),
                    dwell_sec: sig.dwell_sec,
                    matched_rule_id,
                    outreach: OutreachStage::OutAmbient,
                    forced_ambient_floor: true,
                    public_anchors: anchors,
                    started_at_ms: now_ms,
                    deadline_ms: deadline,
                    observed_outcome: PostWatchOutcome::None,
                    anchor_hit: false,
                    telemetry: TurnTelemetry::default(),
                });
                self.persist_triggers()?;
                self.persist_pending()?;
                self.persist_audit_state()?;
                return Ok(SignalStepResult::ForcedAmbientFloor {
                    run_id,
                    trigger_id: trg.id,
                    postwatch_deadline_ms: deadline,
                });
            }
            self.persist_audit_state()?;
        }

        // 5. Enter JUDGING (prepare Nonce-wrapped sanitized brief; zero raw text in audit log)
        let nonce = generate_turn_nonce();
        let envelope = wrap_untrusted_envelope(&sig.untrusted_title, &nonce, 120);
        let anchors = extract_public_anchors(&sig.untrusted_title);
        let invitation_id = format!("inv_{run_id}");
        let slot3_proj = self.rulebook.canonical_slot3_projection();
        let slot3_hash = sha256_hex(slot3_proj.as_bytes());
        let sig_domain = if sig.domain.trim().is_empty() {
            trg.domain.clone()
        } else {
            normalize_domain(&sig.domain)
        };

        self.pending.runs.push(PendingRun {
            run_id: run_id.clone(),
            invitation_id: invitation_id.clone(),
            rev: 1,
            state: RunState::Judging,
            trigger_id: trg.id.clone(),
            trigger_kind: sig.trigger_kind.clone(),
            source_chain_depth: trg.chain_depth,
            app_category: sig.app_category.clone(),
            app_id: app_id.clone(),
            signal_tags: clean_tags.clone(),
            rhythm: sig.rhythm.clone(),
            time_bucket: sig.time_bucket.clone(),
            dwell_sec: sig.dwell_sec,
            matched_rule_id: matched_rule_id.clone(),
            outreach: OutreachStage::OutSilent,
            forced_ambient_floor: false,
            public_anchors: anchors.clone(),
            created_at_ms: now_ms,
            expires_at_ms: now_ms + 30_000,
            telemetry: TurnTelemetry::default(),
        });
        self.persist_pending()?;

        self.audit_log
            .append_json_line(&AuditEvent::TouchpointOpened {
                run_id: run_id.clone(),
                trigger_id: trg.id.clone(),
                trigger_kind: sig.trigger_kind.clone(),
                app_category: sig.app_category.clone(),
                rhythm: sig.rhythm.clone(),
                time_bucket: sig.time_bucket.clone(),
                matched_rule_id: matched_rule_id.clone(),
                opened_at_ms: now_ms,
            })
            .map_err(|e| e.to_string())?;

        Ok(SignalStepResult::NeedJudging {
            packet: Box::new(JudgingPacket {
                run_id,
                invitation_id,
                rev: 1,
                trigger_id: trg.id,
                trigger_kind: sig.trigger_kind,
                app_id,
                app_category: sig.app_category,
                signal_tags: clean_tags,
                domain: sig_domain,
                rhythm: sig.rhythm,
                dwell_sec: sig.dwell_sec,
                time_bucket: sig.time_bucket,
                matched_rule_id,
                rule_suggested_outreach: matched_rule.as_ref().map(|r| r.then.outreach),
                rule_suggested_tone: matched_rule.as_ref().map(|r| r.then.tone_preset),
                slot3_rulebook_version: self.rulebook.version,
                slot3_canonical_projection: slot3_proj,
                slot3_projection_hash: slot3_hash,
                nonce,
                untrusted_envelope: envelope,
                public_anchors: anchors,
                anti_collapse_frozen: self.audit_state.anti_collapse_frozen,
                persist_to_companion_history: false,
            }),
        })
    }

    fn emit_suppressed(
        &mut self,
        run_id: String,
        trigger_id: String,
        sig: StructuredSignal,
        matched_rule_id: Option<String>,
        reason: String,
    ) -> Result<SignalStepResult, String> {
        let seq = self.allocate_settled_seq();
        self.persist_pending()?;
        let app_id = normalize_app_id(&sig.app_name);
        let clean_tags: Vec<String> = sig
            .signal_tags
            .iter()
            .filter(|t| crate::dsl::is_valid_safe_slug(t, 40))
            .take(8)
            .cloned()
            .collect();
        self.audit_log
            .append_json_line(&AuditEvent::TouchpointSettled {
                settled_seq: seq,
                run_id: run_id.clone(),
                trigger_id,
                trigger_kind: sig.trigger_kind,
                app_category: sig.app_category,
                app_id,
                signal_tags: clean_tags,
                rhythm: sig.rhythm,
                time_bucket: sig.time_bucket,
                dwell_sec: sig.dwell_sec,
                matched_rule_id,
                outreach: OutreachStage::OutSilent,
                forced_ambient_floor: false,
                terminal_reason: "suppressed".to_string(),
                user_action: None,
                postwatch_outcome: PostWatchOutcome::NoPostwatch,
                anchor_hit: false,
                expanding_summary: None,
                settled_at_ms: sig.now_ms,
                telemetry: TurnTelemetry::default(),
            })
            .map_err(|e| e.to_string())?;
        Ok(SignalStepResult::Suppressed {
            run_id,
            reason,
            settled_seq: seq,
        })
    }

    /// Apply LLM JUDGING decision. Enforces `persist_to_companion_history: false` and secondary L2 race check.
    pub fn apply_judging_decision(
        &mut self,
        run_id: &str,
        decision: JudgingDecision,
        telemetry: TurnTelemetry,
        now_ms: i64,
    ) -> Result<JudgingAppliedResult, String> {
        let pos = self
            .pending
            .runs
            .iter()
            .position(|r| r.run_id == run_id)
            .ok_or_else(|| format!("pending run not found: {run_id}"))?;
        if self.pending.runs[pos].state != RunState::Judging {
            return Err(format!(
                "run '{run_id}' is not in JUDGING state (actual: {:?})",
                self.pending.runs[pos].state
            ));
        }

        let mult = self.pending.runs[pos]
            .matched_rule_id
            .as_deref()
            .and_then(|rid| self.rulebook.rules.iter().find(|r| r.id == rid))
            .map(|r| r.then.cooldown_multiplier)
            .unwrap_or(1.0);

        let mut run = self.pending.runs.remove(pos);
        run.telemetry = telemetry;
        run.outreach = decision.outreach;
        let _ = self.triggers.mark_trigger_fired(&run.trigger_id, mult, now_ms);

        match decision.outreach {
            OutreachStage::OutInvite => {
                match self.triggers.reserve_l2_slot(&run.invitation_id, now_ms) {
                    Ok(()) => {
                        run.state = RunState::Inviting;
                        run.rev += 1;
                        run.expires_at_ms = now_ms + self.config.invite_ttl_sec * 1000;
                        let res = JudgingAppliedResult {
                            run_id: run.run_id.clone(),
                            invitation_id: run.invitation_id.clone(),
                            rev: run.rev,
                            state: RunState::Inviting,
                            effective_outreach: OutreachStage::OutInvite,
                            downgraded_reason: None,
                            settled_seq: None,
                            persist_to_companion_history: false,
                        };
                        self.pending.runs.push(run);
                        self.persist_triggers()?;
                        self.persist_pending()?;
                        Ok(res)
                    }
                    Err(block) => {
                        // Secondary race guard: downgrade to suppressed self-contained terminal frame
                        let seq = self.allocate_settled_seq();
                        self.persist_triggers()?;
                        self.persist_pending()?;
                        self.audit_log
                            .append_json_line(&AuditEvent::TouchpointSettled {
                                settled_seq: seq,
                                run_id: run.run_id.clone(),
                                trigger_id: run.trigger_id,
                                trigger_kind: run.trigger_kind,
                                app_category: run.app_category,
                                app_id: run.app_id,
                                signal_tags: run.signal_tags,
                                rhythm: run.rhythm,
                                time_bucket: run.time_bucket,
                                dwell_sec: run.dwell_sec,
                                matched_rule_id: run.matched_rule_id,
                                outreach: OutreachStage::OutSilent,
                                forced_ambient_floor: false,
                                terminal_reason: "suppressed".to_string(),
                                user_action: None,
                                postwatch_outcome: PostWatchOutcome::NoPostwatch,
                                anchor_hit: false,
                                expanding_summary: None,
                                settled_at_ms: now_ms,
                                telemetry: run.telemetry,
                            })
                            .map_err(|e| e.to_string())?;
                        Ok(JudgingAppliedResult {
                            run_id: run.run_id,
                            invitation_id: run.invitation_id,
                            rev: run.rev,
                            state: RunState::Settled,
                            effective_outreach: OutreachStage::OutSilent,
                            downgraded_reason: Some(block.code().to_string()),
                            settled_seq: Some(seq),
                            persist_to_companion_history: false,
                        })
                    }
                }
            }
            OutreachStage::OutSilent | OutreachStage::OutAmbient => {
                if self.config.postwatch_window_sec > 0 {
                    self.pending.postwatches.push(PendingPostWatch {
                        run_id: run.run_id.clone(),
                        trigger_id: run.trigger_id,
                        trigger_kind: run.trigger_kind,
                        app_category: run.app_category,
                        app_id: run.app_id,
                        signal_tags: run.signal_tags,
                        rhythm: run.rhythm,
                        time_bucket: run.time_bucket,
                        dwell_sec: run.dwell_sec,
                        matched_rule_id: run.matched_rule_id,
                        outreach: decision.outreach,
                        forced_ambient_floor: false,
                        public_anchors: run.public_anchors,
                        started_at_ms: now_ms,
                        deadline_ms: now_ms + self.config.postwatch_window_sec * 1000,
                        observed_outcome: PostWatchOutcome::None,
                        anchor_hit: false,
                        telemetry: run.telemetry,
                    });
                    self.persist_triggers()?;
                    self.persist_pending()?;
                    Ok(JudgingAppliedResult {
                        run_id: run.run_id,
                        invitation_id: run.invitation_id,
                        rev: run.rev,
                        state: RunState::PostWatch,
                        effective_outreach: decision.outreach,
                        downgraded_reason: None,
                        settled_seq: None,
                        persist_to_companion_history: false,
                    })
                } else {
                    let seq = self.allocate_settled_seq();
                    self.persist_triggers()?;
                    self.persist_pending()?;
                    self.audit_log
                        .append_json_line(&AuditEvent::TouchpointSettled {
                            settled_seq: seq,
                            run_id: run.run_id.clone(),
                            trigger_id: run.trigger_id,
                            trigger_kind: run.trigger_kind,
                            app_category: run.app_category,
                            app_id: run.app_id,
                            signal_tags: run.signal_tags,
                            rhythm: run.rhythm,
                            time_bucket: run.time_bucket,
                            dwell_sec: run.dwell_sec,
                            matched_rule_id: run.matched_rule_id,
                            outreach: decision.outreach,
                            forced_ambient_floor: false,
                            terminal_reason: "no_postwatch".to_string(),
                            user_action: None,
                            postwatch_outcome: PostWatchOutcome::NoPostwatch,
                            anchor_hit: false,
                            expanding_summary: None,
                            settled_at_ms: now_ms,
                            telemetry: run.telemetry,
                        })
                        .map_err(|e| e.to_string())?;
                    Ok(JudgingAppliedResult {
                        run_id: run.run_id,
                        invitation_id: run.invitation_id,
                        rev: run.rev,
                        state: RunState::Settled,
                        effective_outreach: decision.outreach,
                        downgraded_reason: None,
                        settled_seq: Some(seq),
                        persist_to_companion_history: false,
                    })
                }
            }
        }
    }

    /// Abort a `JUDGING` run explicitly when the LLM call fails, times out, or returns unparseable output.
    /// Does NOT settle as silent/missed_help, does NOT enter PostWatch, does NOT mark trigger cooldown,
    /// and DOES append a zero-raw-text `JudgingModelError` event to the audit ledger so SM-C Audit
    /// never blames the rulebook for a model/network outage.
    pub fn abort_judging_with_error(
        &mut self,
        run_id: &str,
        error_code: &str,
        error_summary: &str,
        now_ms: i64,
    ) -> Result<JudgingErrorResult, String> {
        let pos = self
            .pending
            .runs
            .iter()
            .position(|r| r.run_id == run_id)
            .ok_or_else(|| format!("pending run not found: {run_id}"))?;
        if self.pending.runs[pos].state != RunState::Judging {
            return Err(format!(
                "run '{run_id}' is not in JUDGING state (actual: {:?})",
                self.pending.runs[pos].state
            ));
        }

        let run = self.pending.runs.remove(pos);
        let clean_code = Self::sanitize_error_code(error_code, "JUDGING_MODEL_ERROR");
        let clean_summary = Self::sanitize_error_summary(error_summary, 180);

        self.persist_pending()?;
        self.audit_log
            .append_json_line(&AuditEvent::JudgingModelError {
                run_id: run.run_id.clone(),
                trigger_id: run.trigger_id.clone(),
                trigger_kind: run.trigger_kind.clone(),
                app_category: run.app_category,
                app_id: run.app_id,
                matched_rule_id: run.matched_rule_id.clone(),
                error_code: clean_code.clone(),
                error_summary: clean_summary.clone(),
                failed_at_ms: now_ms,
            })
            .map_err(|e| e.to_string())?;

        Ok(JudgingErrorResult {
            run_id: run.run_id,
            trigger_id: run.trigger_id,
            trigger_kind: run.trigger_kind,
            matched_rule_id: run.matched_rule_id,
            error_code: clean_code,
            error_summary: clean_summary,
            failed_at_ms: now_ms,
            recorded_in_audit_log: true,
        })
    }

    fn sanitize_error_code(raw: &str, default_code: &str) -> String {
        let s: String = raw
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .take(48)
            .collect();
        if s.is_empty() {
            default_code.to_string()
        } else {
            s
        }
    }

    fn sanitize_error_summary(raw: &str, max_chars: usize) -> String {
        let cleaned: String = raw
            .chars()
            .map(|c| {
                if c.is_control() || c == '<' || c == '>' {
                    ' '
                } else {
                    c
                }
            })
            .collect();
        let compact = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut out: String = compact.chars().take(max_chars).collect();
        if out.is_empty() {
            out = "unknown_model_error".to_string();
        }
        out
    }

    /// Handle user action on an active L2 invitation with strict `invitationId` + `rev` CAS.
    pub fn handle_invite_action(
        &mut self,
        invitation_id: &str,
        expected_rev: u32,
        action: InviteAction,
        now_ms: i64,
    ) -> Result<InviteActionResult, String> {
        let pos = self
            .pending
            .runs
            .iter()
            .position(|r| r.invitation_id == invitation_id)
            .ok_or_else(|| format!("INVITATION_NOT_FOUND: {invitation_id}"))?;
        let cur = &self.pending.runs[pos];
        if cur.state != RunState::Inviting {
            return Err(format!(
                "INVALID_INVITATION_STATE: expected Inviting, got {:?}",
                cur.state
            ));
        }
        if cur.rev != expected_rev {
            return Err(format!(
                "CAS_REV_MISMATCH: expected rev {expected_rev}, actual {}",
                cur.rev
            ));
        }

        if action == InviteAction::Accept {
            let run = &mut self.pending.runs[pos];
            run.state = RunState::Expanding;
            run.rev += 1;
            let res = InviteActionResult {
                run_id: run.run_id.clone(),
                invitation_id: run.invitation_id.clone(),
                rev: run.rev,
                state: RunState::Expanding,
                need_isolated_high_reasoning_session: true,
                settled_seq: None,
            };
            self.persist_pending()?;
            return Ok(res);
        }

        let run = self.pending.runs.remove(pos);
        self.triggers
            .release_l2_slot(&run.invitation_id, action == InviteAction::Reject, now_ms);
        let seq = self.allocate_settled_seq();
        self.persist_triggers()?;
        self.persist_pending()?;

        let terminal_reason = match action {
            InviteAction::Reject => "invite_rejected",
            InviteAction::Dismiss => "invite_dismissed",
            InviteAction::Timeout => "invite_timeout",
            InviteAction::Accept => unreachable!(),
        }
        .to_string();

        self.audit_log
            .append_json_line(&AuditEvent::TouchpointSettled {
                settled_seq: seq,
                run_id: run.run_id.clone(),
                trigger_id: run.trigger_id,
                trigger_kind: run.trigger_kind,
                app_category: run.app_category,
                app_id: run.app_id,
                signal_tags: run.signal_tags,
                rhythm: run.rhythm,
                time_bucket: run.time_bucket,
                dwell_sec: run.dwell_sec,
                matched_rule_id: run.matched_rule_id,
                outreach: run.outreach,
                forced_ambient_floor: run.forced_ambient_floor,
                terminal_reason,
                user_action: Some(action),
                postwatch_outcome: PostWatchOutcome::None,
                anchor_hit: false,
                expanding_summary: None,
                settled_at_ms: now_ms,
                telemetry: run.telemetry,
            })
            .map_err(|e| e.to_string())?;

        Ok(InviteActionResult {
            run_id: run.run_id,
            invitation_id: run.invitation_id,
            rev: run.rev + 1,
            state: RunState::Settled,
            need_isolated_high_reasoning_session: false,
            settled_seq: Some(seq),
        })
    }

    /// Complete `EXPANDING` with 0-LLM closed-set enum summary and guarded ephemeral trigger mounts.
    pub fn complete_expanding(
        &mut self,
        run_id: &str,
        summary_code: ExpandingSummaryCode,
        ephemeral_mounts: &[EphemeralMountRequest],
        expanding_telemetry: TurnTelemetry,
        now_ms: i64,
    ) -> Result<ExpandingCompletedResult, String> {
        let pos = self
            .pending
            .runs
            .iter()
            .position(|r| r.run_id == run_id)
            .ok_or_else(|| format!("expanding run not found: {run_id}"))?;
        if self.pending.runs[pos].state != RunState::Expanding {
            return Err(format!(
                "run '{run_id}' is not in EXPANDING state (actual: {:?})",
                self.pending.runs[pos].state
            ));
        }

        let mut run = self.pending.runs.remove(pos);
        self.triggers
            .release_l2_slot(&run.invitation_id, false, now_ms);

        let mut mounted_ephemerals = Vec::new();
        let mut rejected_ephemerals = Vec::new();
        for req in ephemeral_mounts {
            match self
                .triggers
                .mount_ephemeral(req, run.source_chain_depth, now_ms)
            {
                Ok(entry) => mounted_ephemerals.push(entry.id),
                Err(err) => rejected_ephemerals.push(err),
            }
        }

        run.telemetry.latency_ms += expanding_telemetry.latency_ms;
        run.telemetry.input_tokens += expanding_telemetry.input_tokens;
        run.telemetry.output_tokens += expanding_telemetry.output_tokens;
        run.telemetry.cache_read_tokens += expanding_telemetry.cache_read_tokens;

        let seq = self.allocate_settled_seq();
        self.persist_triggers()?;
        self.persist_pending()?;

        let terminal_reason = if summary_code == ExpandingSummaryCode::Aborted {
            "aborted"
        } else {
            "expanding_completed"
        }
        .to_string();

        self.audit_log
            .append_json_line(&AuditEvent::TouchpointSettled {
                settled_seq: seq,
                run_id: run.run_id.clone(),
                trigger_id: run.trigger_id,
                trigger_kind: run.trigger_kind,
                app_category: run.app_category,
                app_id: run.app_id,
                signal_tags: run.signal_tags,
                rhythm: run.rhythm,
                time_bucket: run.time_bucket,
                dwell_sec: run.dwell_sec,
                matched_rule_id: run.matched_rule_id,
                outreach: run.outreach,
                forced_ambient_floor: run.forced_ambient_floor,
                terminal_reason,
                user_action: Some(InviteAction::Accept),
                postwatch_outcome: PostWatchOutcome::None,
                anchor_hit: false,
                expanding_summary: Some(summary_code),
                settled_at_ms: now_ms,
                telemetry: run.telemetry,
            })
            .map_err(|e| e.to_string())?;

        Ok(ExpandingCompletedResult {
            run_id: run.run_id,
            settled_seq: seq,
            mounted_ephemerals,
            rejected_ephemerals,
        })
    }

    /// Feed a 60s post-watch observation (missed-help anchor hit, ambient escalation, typing resumed, or unobservable).
    pub fn observe_postwatch(&mut self, obs: PostWatchObservation) -> Result<Vec<u64>, String> {
        let obs_anchors = extract_public_anchors(&obs.text_for_anchor_check);
        let mut to_settle = Vec::new();
        let mut kept = Vec::new();

        for mut pw in self.pending.postwatches.drain(..) {
            if obs.now_ms > pw.deadline_ms {
                to_settle.push(pw);
                continue;
            }
            match obs.kind.as_str() {
                "user_help_request" => {
                    let hit_anchor = !obs_anchors.is_empty()
                        && obs_anchors.iter().any(|a| pw.public_anchors.contains(a));
                    if hit_anchor || pw.app_category == obs.app_category {
                        pw.observed_outcome = PostWatchOutcome::SoughtHelp;
                        pw.anchor_hit = hit_anchor;
                        to_settle.push(pw);
                        continue;
                    }
                }
                "ambient_escalated" => {
                    if pw.outreach == OutreachStage::OutAmbient
                        && pw.app_category == obs.app_category
                    {
                        pw.observed_outcome = PostWatchOutcome::Escalated;
                        to_settle.push(pw);
                        continue;
                    }
                }
                "ambient_dismissed" => {
                    if pw.outreach == OutreachStage::OutAmbient
                        && pw.app_category == obs.app_category
                    {
                        pw.observed_outcome = PostWatchOutcome::AmbientDismissed;
                        to_settle.push(pw);
                        continue;
                    }
                }
                "typing_resumed" => {
                    if pw.app_category == obs.app_category
                        && pw.observed_outcome == PostWatchOutcome::None
                    {
                        pw.observed_outcome = PostWatchOutcome::TypingResumedSameApp;
                    }
                }
                "unobservable" if pw.app_category == obs.app_category => {
                    pw.observed_outcome = PostWatchOutcome::Unobservable;
                    to_settle.push(pw);
                    continue;
                }
                _ => {}
            }
            kept.push(pw);
        }
        self.pending.postwatches = kept;

        let mut settled_seqs = Vec::new();
        for pw in to_settle {
            settled_seqs.push(self.settle_postwatch_item(pw, obs.now_ms)?);
        }
        self.persist_pending()?;
        Ok(settled_seqs)
    }

    /// SM-C due check with 12h default, `coalesce-once`, 60s startup grace, clock rollback clamp,
    /// readonly and zero-new-events 0-Token short-circuits.
    pub fn check_audit_due(
        &mut self,
        now_ms: i64,
        app_started_at_ms: i64,
    ) -> Result<AuditDueStatus, String> {
        if self.config.readonly {
            return Ok(AuditDueStatus::SkippedReadonly);
        }
        let grace_ms = self.config.startup_grace_sec.max(0) * 1000;
        if now_ms < app_started_at_ms + grace_ms {
            return Ok(AuditDueStatus::DeferredStartupGrace {
                remaining_ms: (app_started_at_ms + grace_ms) - now_ms,
            });
        }

        let interval_ms = Self::interval_ms_of(&self.config);

        // Clock rollback guard
        if now_ms < self.audit_state.last_audit_at_ms {
            self.audit_state.last_audit_at_ms = now_ms;
            self.audit_state.next_due_at_ms = now_ms + interval_ms;
            self.audit_state.clock_rollback_resets += 1;
            self.persist_audit_state()?;
            return Ok(AuditDueStatus::ClockRollbackReset {
                next_due_at_ms: self.audit_state.next_due_at_ms,
            });
        }

        // Single-flight lease check
        if let Some(ref lease) = self.audit_state.active_lease {
            if now_ms < lease.expires_at_ms {
                return Ok(AuditDueStatus::LeaseBusy {
                    active_audit_run_id: lease.audit_run_id.clone(),
                });
            }
        }

        if now_ms < self.audit_state.next_due_at_ms {
            return Ok(AuditDueStatus::NotDue {
                remaining_ms: self.audit_state.next_due_at_ms - now_ms,
            });
        }

        // Flush expired postwatch/invites before checking new settled count
        self.tick_runtime(now_ms)?;

        let events: Vec<AuditEvent> = self
            .audit_log
            .read_all_lines()
            .map_err(|e| e.to_string())?;
        let agg = aggregate_settled_window(&events, self.audit_state.last_settled_seq);
        if agg.new_settled_count == 0 {
            self.audit_state.last_audit_at_ms = now_ms;
            self.audit_state.next_due_at_ms = now_ms + interval_ms;
            self.audit_state.consecutive_empty_audits += 1;
            self.persist_audit_state()?;
            return Ok(AuditDueStatus::SkippedZeroEvents {
                next_due_at_ms: self.audit_state.next_due_at_ms,
            });
        }

        let coalesced = now_ms >= self.audit_state.next_due_at_ms + interval_ms;
        Ok(AuditDueStatus::Due {
            new_settled_count: agg.new_settled_count,
            coalesced,
        })
    }

    /// Acquire single-flight lease and produce zero-raw-text `AuditPacket` for SM-C `EVALUATE`.
    pub fn begin_audit(&mut self, now_ms: i64) -> Result<AuditPacket, String> {
        if self.config.readonly {
            return Err("READONLY_MODE: audit disabled".to_string());
        }
        if let Some(ref lease) = self.audit_state.active_lease {
            if now_ms < lease.expires_at_ms {
                return Err(format!(
                    "AUDIT_LEASE_BUSY: held by {}",
                    lease.audit_run_id
                ));
            }
        }
        self.tick_runtime(now_ms)?;

        let events: Vec<AuditEvent> = self
            .audit_log
            .read_all_lines()
            .map_err(|e| e.to_string())?;
        let agg = aggregate_settled_window(&events, self.audit_state.last_settled_seq);
        if agg.new_settled_count == 0 {
            return Err("ZERO_NEW_SETTLED_EVENTS".to_string());
        }

        let interval_ms = Self::interval_ms_of(&self.config);
        let coalesced = now_ms >= self.audit_state.next_due_at_ms + interval_ms;
        let owner_nonce = generate_turn_nonce();
        let audit_run_id = format!(
            "aud_{}_{}",
            now_ms,
            &owner_nonce[..8]
        );

        self.audit_state.active_lease = Some(AuditLease {
            audit_run_id: audit_run_id.clone(),
            owner_instance_nonce: owner_nonce.clone(),
            acquired_at_ms: now_ms,
            expires_at_ms: now_ms + AUDIT_LEASE_TTL_MS,
        });
        self.persist_audit_state()?;

        let active_trigger_ids: Vec<String> = self
            .triggers
            .triggers
            .iter()
            .filter(|t| matches!(t.status, TriggerStatus::Active | TriggerStatus::Cooldown | TriggerStatus::Trial))
            .map(|t| t.id.clone())
            .collect();

        let mut active_trigger_kinds: Vec<String> = self
            .triggers
            .triggers
            .iter()
            .filter(|t| matches!(t.status, TriggerStatus::Active | TriggerStatus::Cooldown | TriggerStatus::Trial))
            .map(|t| t.kind.clone())
            .collect();
        active_trigger_kinds.sort();
        active_trigger_kinds.dedup();

        let pending_proposed_triggers: Vec<TriggerSummary> = self
            .triggers
            .triggers
            .iter()
            .filter(|t| t.status == TriggerStatus::Proposed)
            .map(|t| TriggerSummary {
                id: t.id.clone(),
                kind: t.kind.clone(),
                normalized_target: t.normalized_target.clone(),
                status: t.status,
                label: t.label.clone(),
                sensor_key: t.sensor_key.clone(),
            })
            .collect();

        let tombstoned_targets: Vec<TombstoneSummary> = self
            .triggers
            .tombstones
            .values()
            .map(|tb| TombstoneSummary {
                kind: tb.kind.clone(),
                normalized_target: tb.normalized_target.clone(),
                reason: tb.reason.clone(),
            })
            .collect();

        Ok(AuditPacket {
            audit_run_id,
            owner_instance_nonce: owner_nonce,
            coalesced,
            current_rulebook: self.rulebook.clone(),
            active_trigger_ids,
            active_trigger_kinds,
            pending_proposed_triggers,
            tombstoned_targets,
            aggregate: agg,
            anti_collapse_frozen: self.audit_state.anti_collapse_frozen,
            max_ops_per_audit: crate::dsl::MAX_OPS_PER_AUDIT,
        })
    }

    /// Abort an active SM-C Audit lease explicitly when LLM call, JSON parsing, or schema repair fails.
    /// Releases `active_lease` WITHOUT advancing `last_settled_seq` or `next_due_at_ms` (no silent noop degradation!),
    /// records `last_audit_error` on `AuditState`, and appends an `AuditFailed` event to `audit-log.jsonl`.
    pub fn abort_audit(
        &mut self,
        audit_run_id: &str,
        owner_instance_nonce: &str,
        stage: &str,
        error_code: &str,
        error_summary: &str,
        now_ms: i64,
    ) -> Result<AuditAbortedResult, String> {
        let lease = self
            .audit_state
            .active_lease
            .clone()
            .ok_or_else(|| "NO_ACTIVE_AUDIT_LEASE".to_string())?;
        if lease.audit_run_id != audit_run_id || lease.owner_instance_nonce != owner_instance_nonce
        {
            return Err("AUDIT_LEASE_OWNER_MISMATCH".to_string());
        }

        let clean_stage = Self::sanitize_error_code(stage, "audit_llm");
        let clean_code = Self::sanitize_error_code(error_code, "AUDIT_MODEL_ERROR");
        let clean_summary = Self::sanitize_error_summary(error_summary, 220);

        self.audit_state.active_lease = None;
        self.audit_state.last_audit_error = Some(LastAuditError {
            audit_run_id: audit_run_id.to_string(),
            stage: clean_stage.clone(),
            error_code: clean_code.clone(),
            error_summary: clean_summary.clone(),
            failed_at_ms: now_ms,
        });
        self.persist_audit_state()?;

        self.audit_log
            .append_json_line(&AuditEvent::AuditFailed {
                audit_run_id: audit_run_id.to_string(),
                stage: clean_stage.clone(),
                error_code: clean_code.clone(),
                error_summary: clean_summary.clone(),
                failed_at_ms: now_ms,
            })
            .map_err(|e| e.to_string())?;

        Ok(AuditAbortedResult {
            audit_run_id: audit_run_id.to_string(),
            stage: clean_stage,
            error_code: clean_code,
            error_summary: clean_summary,
            failed_at_ms: now_ms,
            lease_released: true,
            next_due_at_ms: self.audit_state.next_due_at_ms,
        })
    }

    /// Validate and commit SM-C proposal via 2-Phase Manifest Redo (`audit-runs/<id>/manifest.json`).
    pub fn commit_audit_2phase(
        &mut self,
        audit_run_id: &str,
        owner_instance_nonce: &str,
        proposal: AuditProposal,
        now_ms: i64,
        simulate_crash_after: Option<&str>,
    ) -> Result<AuditCommitResult, String> {
        let lease = self
            .audit_state
            .active_lease
            .clone()
            .ok_or_else(|| "NO_ACTIVE_AUDIT_LEASE".to_string())?;
        if lease.audit_run_id != audit_run_id || lease.owner_instance_nonce != owner_instance_nonce
        {
            return Err("AUDIT_LEASE_OWNER_MISMATCH".to_string());
        }

        let events: Vec<AuditEvent> = self
            .audit_log
            .read_all_lines()
            .map_err(|e| e.to_string())?;
        let agg = aggregate_settled_window(&events, self.audit_state.last_settled_seq);
        let interval_ms = Self::interval_ms_of(&self.config);
        let coalesced = now_ms >= self.audit_state.next_due_at_ms + interval_ms;

        // Hysteresis anti-collapse calculation strictly excluding forced 5% OUT_AMBIENT floor
        let mut next_frozen = self.audit_state.anti_collapse_frozen;
        if agg.rolling20_sample_count >= ANTI_COLLAPSE_MIN_SAMPLES {
            if agg.rolling20_non_silence_rate < ANTI_COLLAPSE_FREEZE_THRESHOLD {
                next_frozen = true;
            } else if next_frozen
                && agg.rolling20_non_silence_rate >= ANTI_COLLAPSE_UNFREEZE_THRESHOLD
            {
                next_frozen = false;
            }
        }

        // Update rule hit/helpful/harmful counters from window aggregate before applying delta
        let mut base_rulebook = self.rulebook.clone();
        for rs in &agg.by_rule {
            if let Some(entry) = base_rulebook.rules.iter_mut().find(|r| r.id == rs.rule_id) {
                entry.hit_count = entry.hit_count.saturating_add(rs.hits);
                entry.helpful_count = entry.helpful_count.saturating_add(rs.helpful);
                entry.harmful_count = entry.harmful_count.saturating_add(rs.harmful);
            }
        }

        // Filter out speculative "orphan rules" whose `when.trigger_kind` ONLY references unapproved/non-runnable
        // triggers (e.g. a trigger still in PROPOSED status). Warn instead of polluting the rulebook with 0-hit rules!
        let runnable_kinds: std::collections::HashSet<String> = self
            .triggers
            .triggers
            .iter()
            .filter(|t| matches!(t.status, TriggerStatus::Active | TriggerStatus::Cooldown | TriggerStatus::Trial))
            .map(|t| t.kind.clone())
            .collect();
        let mut filtered_ops = Vec::with_capacity(proposal.rule_ops.len());
        let mut pre_warnings: Vec<String> = Vec::new();
        for op in &proposal.rule_ops {
            let orphan_check = match op {
                RuleDeltaOp::Add { id, when, .. } => {
                    if !when.trigger_kind.is_empty()
                        && !when.trigger_kind.iter().any(|k| runnable_kinds.contains(k))
                    {
                        Some((id.clone(), when.trigger_kind.join(",")))
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some((rid, kinds)) = orphan_check {
                pre_warnings.push(format!(
                    "ORPHAN_RULE_SKIPPED_UNAPPROVED_TRIGGER:{rid}:[{kinds}]"
                ));
            } else {
                filtered_ops.push(op.clone());
            }
        }

        let delta_res = apply_rule_delta(
            &base_rulebook,
            &filtered_ops,
            &agg.valid_evidence_run_ids,
            next_frozen,
            audit_run_id,
            now_ms,
        );

        let mut next_triggers = self.triggers.clone();
        let mut next_audit_state = self.audit_state.clone();
        next_audit_state.active_lease = None;
        next_audit_state.last_audit_at_ms = now_ms;
        next_audit_state.next_due_at_ms = now_ms + interval_ms;
        next_audit_state.last_settled_seq = agg.to_settled_seq;
        next_audit_state.consecutive_empty_audits = 0;
        next_audit_state.anti_collapse_frozen = next_frozen;
        next_audit_state.last_audit_run_id = Some(audit_run_id.to_string());
        next_audit_state.total_audits_completed += 1;
        next_audit_state.last_audit_error = None;
        if coalesced {
            next_audit_state.coalesced_catchups += 1;
        }

        let manifest_dir = self.data_dir.join("audit-runs").join(audit_run_id);
        let manifest_path = manifest_dir.join("manifest.json");

        match delta_res {
            Err(reject_reason) => {
                // Proposal rejected atomically (pinned/shadowing/evidence/schema violation);
                // keep existing rulebook untouched, advance settled_seq & clock, record REJECTED manifest.
                let manifest = AuditManifest {
                    schema: "agent-soul/always-on-audit-manifest/v2.1".to_string(),
                    audit_run_id: audit_run_id.to_string(),
                    phase: ManifestPhase::Rejected,
                    created_at_ms: now_ms,
                    from_settled_seq: agg.from_settled_seq,
                    to_settled_seq: agg.to_settled_seq,
                    rulebook_version_before: self.rulebook.version,
                    rulebook_version_after: self.rulebook.version,
                    rulebook_snapshot_before: self.rulebook.clone(),
                    next_rulebook: base_rulebook.clone(),
                    next_triggers: next_triggers.clone(),
                    next_audit_state: next_audit_state.clone(),
                    applied_ops: 0,
                    frozen_negative_ops: Vec::new(),
                    evicted_ids: Vec::new(),
                    warnings: vec![format!("PROPOSAL_REJECTED:{reject_reason}")],
                    reject_reason: Some(reject_reason.clone()),
                };
                write_verified_json(&manifest_path, &manifest).map_err(|e| e.to_string())?;
                self.rulebook = base_rulebook;
                self.audit_state = next_audit_state;
                self.persist_rulebook()?;
                self.persist_audit_state()?;

                Ok(AuditCommitResult {
                    audit_run_id: audit_run_id.to_string(),
                    phase: ManifestPhase::Rejected,
                    rulebook_version_before: manifest.rulebook_version_before,
                    rulebook_version_after: manifest.rulebook_version_after,
                    applied_ops: 0,
                    frozen_negative_ops: Vec::new(),
                    evicted_ids: Vec::new(),
                    anti_collapse_frozen: next_frozen,
                    rolling20_sample_count: agg.rolling20_sample_count,
                    rolling20_non_silence_rate: agg.rolling20_non_silence_rate,
                    warnings: manifest.warnings,
                    reject_reason: Some(reject_reason),
                })
            }
            Ok(mut applied) => {
                applied.warnings.extend(pre_warnings);
                // Apply cooldown adjustments (freeze lengthening if anti_collapse_frozen)
                for adj in &proposal.cooldown_adjustments {
                    let current_cd = next_triggers
                        .triggers
                        .iter()
                        .find(|t| t.id == adj.trigger_id)
                        .map(|t| t.cooldown_sec);
                    if let Some(cur_cd) = current_cd {
                        if next_frozen && adj.cooldown_sec > cur_cd {
                            applied
                                .frozen_negative_ops
                                .push(format!("cooldown_increase:{}:{}->{}", adj.trigger_id, cur_cd, adj.cooldown_sec));
                            applied
                                .warnings
                                .push("ANTI_COLLAPSE_FROZE_COOLDOWN_INCREASE".to_string());
                            continue;
                        }
                        if let Err(w) = next_triggers.tune_cooldown(
                            &adj.trigger_id,
                            adj.cooldown_sec,
                            now_ms,
                        ) {
                            applied.warnings.push(format!("COOLDOWN_SKIP:{w}"));
                        }
                    }
                }

                // Apply trigger proposals (strictly enter PROPOSED, never auto-ACTIVE; tombstones blocked)
                for tp in &proposal.trigger_proposals {
                    if let Err(w) = next_triggers.propose_persistent_trigger_with_meta(
                        tp.id.clone(),
                        tp.source,
                        tp.kind.clone(),
                        tp.target.clone(),
                        tp.cooldown_sec,
                        tp.label.clone(),
                        tp.domain.clone(),
                        tp.description.clone(),
                        tp.sensor_key.clone(),
                        now_ms,
                    ) {
                        applied.warnings.push(format!("TRIGGER_PROPOSAL_SKIP:{w}"));
                    }
                }

                // Phase 1 Commit Point: atomically write EVALUATED manifest before touching live state files
                let manifest = AuditManifest {
                    schema: "agent-soul/always-on-audit-manifest/v2.1".to_string(),
                    audit_run_id: audit_run_id.to_string(),
                    phase: ManifestPhase::Evaluated,
                    created_at_ms: now_ms,
                    from_settled_seq: agg.from_settled_seq,
                    to_settled_seq: agg.to_settled_seq,
                    rulebook_version_before: self.rulebook.version,
                    rulebook_version_after: applied.next_rulebook.version,
                    rulebook_snapshot_before: self.rulebook.clone(),
                    next_rulebook: applied.next_rulebook,
                    next_triggers,
                    next_audit_state,
                    applied_ops: applied.applied_ops,
                    frozen_negative_ops: applied.frozen_negative_ops.clone(),
                    evicted_ids: applied.evicted_ids.clone(),
                    warnings: applied.warnings.clone(),
                    reject_reason: None,
                };
                write_verified_json(&manifest_path, &manifest).map_err(|e| e.to_string())?;

                // Phase 2: Sequential idempotent roll-forward
                self.roll_forward_manifest(&manifest, &manifest_path, simulate_crash_after)?;

                Ok(AuditCommitResult {
                    audit_run_id: audit_run_id.to_string(),
                    phase: ManifestPhase::Committed,
                    rulebook_version_before: manifest.rulebook_version_before,
                    rulebook_version_after: manifest.rulebook_version_after,
                    applied_ops: manifest.applied_ops,
                    frozen_negative_ops: manifest.frozen_negative_ops,
                    evicted_ids: manifest.evicted_ids,
                    anti_collapse_frozen: self.audit_state.anti_collapse_frozen,
                    rolling20_sample_count: agg.rolling20_sample_count,
                    rolling20_non_silence_rate: agg.rolling20_non_silence_rate,
                    warnings: manifest.warnings,
                    reject_reason: None,
                })
            }
        }
    }

    pub fn read_all_audit_events(&self) -> Result<Vec<AuditEvent>, String> {
        self.audit_log
            .read_all_lines()
            .map_err(|e| e.to_string())
    }

    pub fn approve_trigger_and_save(
        &mut self,
        id: &str,
        to_active: bool,
        now_ms: i64,
    ) -> Result<(), String> {
        self.triggers.approve_trigger(id, to_active, now_ms)?;
        self.persist_triggers()
    }

    pub fn reject_trigger_and_save(
        &mut self,
        id: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<String, String> {
        let key = self
            .triggers
            .reject_or_remove_trigger(id, reason, now_ms)?;
        self.persist_triggers()?;
        Ok(key)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn propose_trigger_with_meta_and_save(
        &mut self,
        id: String,
        source: TriggerSource,
        kind: String,
        target: String,
        cooldown_sec: i64,
        label: String,
        domain: String,
        description: String,
        sensor_key: String,
        now_ms: i64,
    ) -> Result<crate::triggers::TriggerEntry, String> {
        let entry = self
            .triggers
            .propose_persistent_trigger_with_meta(
                id,
                source,
                kind,
                target,
                cooldown_sec,
                label,
                domain,
                description,
                sensor_key,
                now_ms,
            )?
            .clone();
        self.persist_triggers()?;
        Ok(entry)
    }

    pub fn propose_trigger_and_save(
        &mut self,
        id: String,
        source: TriggerSource,
        kind: String,
        target: String,
        cooldown_sec: i64,
        now_ms: i64,
    ) -> Result<crate::triggers::TriggerEntry, String> {
        self.propose_trigger_with_meta_and_save(
            id,
            source,
            kind,
            target,
            cooldown_sec,
            String::new(),
            "mixed".to_string(),
            String::new(),
            String::new(),
            now_ms,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_trigger_and_save(
        &mut self,
        id: String,
        source: TriggerSource,
        kind: String,
        target: String,
        cooldown_sec: i64,
        status: TriggerStatus,
        label: String,
        domain: String,
        description: String,
        sensor_key: String,
        now_ms: i64,
    ) -> Result<crate::triggers::TriggerEntry, String> {
        let entry = self.triggers.upsert_user_trigger(
            id,
            source,
            kind,
            target,
            cooldown_sec,
            status,
            label,
            domain,
            description,
            sensor_key,
            now_ms,
        )?;
        self.persist_triggers()?;
        Ok(entry)
    }

    pub fn toggle_trigger_and_save(
        &mut self,
        id: &str,
        status: Option<TriggerStatus>,
        cooldown_sec: Option<i64>,
        label: Option<String>,
        description: Option<String>,
        now_ms: i64,
    ) -> Result<crate::triggers::TriggerEntry, String> {
        if let Some(cd) = cooldown_sec {
            self.triggers.tune_cooldown(id, cd, now_ms)?;
        }
        let entry = self
            .triggers
            .triggers
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or_else(|| format!("trigger not found: {id}"))?;
        if let Some(st) = status {
            match st {
                TriggerStatus::Active | TriggerStatus::Paused | TriggerStatus::Trial => {
                    entry.status = st;
                    if st == TriggerStatus::Trial && entry.trial_expires_at_ms.is_none() {
                        entry.trial_expires_at_ms = Some(now_ms + crate::triggers::TRIAL_DURATION_MS);
                    }
                }
                _ => {}
            }
        }
        if let Some(l) = label {
            entry.label = sanitize_human_text(&l, 48);
        }
        if let Some(d) = description {
            entry.description = sanitize_human_text(&d, 160);
        }
        entry.updated_at_ms = now_ms;
        let cloned = entry.clone();
        self.triggers.updated_at_ms = now_ms;
        self.persist_triggers()?;
        Ok(cloned)
    }

    pub fn remove_tombstone_and_save(&mut self, key: &str, now_ms: i64) -> Result<(), String> {
        self.triggers.remove_tombstone(key, now_ms)?;
        self.persist_triggers()
    }

    pub fn upsert_user_rule_and_save(
        &mut self,
        mut rule: crate::dsl::RuleEntry,
        now_ms: i64,
    ) -> Result<u32, String> {
        if rule.id.is_empty() || rule.id.len() > 48 {
            return Err(format!("invalid rule id length: {}", rule.id));
        }
        rule.owner = crate::dsl::RuleOwner::User;
        rule.priority = rule.priority.clamp(1, 100);
        rule.title = sanitize_human_text(&rule.title, 64);
        rule.domain = normalize_domain(&rule.domain);
        rule.rationale = sanitize_human_text(&rule.rationale, 160);
        crate::dsl::validate_condition_and_action(&rule.when, &mut rule.then)?;

        let mut candidate = self.rulebook.rules.clone();
        if let Some(existing) = candidate.iter_mut().find(|r| r.id == rule.id) {
            rule.hit_count = existing.hit_count;
            rule.helpful_count = existing.helpful_count;
            rule.harmful_count = existing.harmful_count;
            rule.created_at_ms = existing.created_at_ms;
            *existing = rule;
        } else {
            if candidate.len() >= crate::dsl::MAX_RULEBOOK_RULES {
                return Err("RULEBOOK_FULL".to_string());
            }
            if rule.created_at_ms <= 0 {
                rule.created_at_ms = now_ms;
            }
            candidate.push(rule);
        }
        if let Some(shadow) = crate::dsl::find_rule_shadowing(&candidate) {
            return Err(shadow);
        }
        self.rulebook.rules = candidate;
        self.rulebook.version += 1;
        self.rulebook.updated_at_ms = now_ms;
        self.persist_rulebook()?;
        Ok(self.rulebook.version)
    }

    pub fn toggle_rule_and_save(
        &mut self,
        id: &str,
        enabled: Option<bool>,
        pinned: Option<bool>,
        now_ms: i64,
    ) -> Result<u32, String> {
        let mut candidate = self.rulebook.rules.clone();
        let target = candidate
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| format!("rule not found: {id}"))?;
        if let Some(en) = enabled {
            target.enabled = en;
        }
        if let Some(pin) = pinned {
            target.pinned = pin;
            if pin {
                target.owner = crate::dsl::RuleOwner::User;
            }
        }
        if let Some(shadow) = crate::dsl::find_rule_shadowing(&candidate) {
            return Err(shadow);
        }
        self.rulebook.rules = candidate;
        self.rulebook.version += 1;
        self.rulebook.updated_at_ms = now_ms;
        self.persist_rulebook()?;
        Ok(self.rulebook.version)
    }

    pub fn delete_user_rule_and_save(&mut self, id: &str, now_ms: i64) -> Result<u32, String> {
        let idx = self
            .rulebook
            .rules
            .iter()
            .position(|r| r.id == id)
            .ok_or_else(|| format!("rule not found: {id}"))?;
        self.rulebook.rules.remove(idx);
        self.rulebook.version += 1;
        self.rulebook.updated_at_ms = now_ms;
        self.persist_rulebook()?;
        Ok(self.rulebook.version)
    }

    pub fn recent_audit_events(&self, limit: usize) -> Result<Vec<AuditEvent>, String> {
        let all = self.read_all_audit_events()?;
        let cap = limit.clamp(1, 200);
        let start = all.len().saturating_sub(cap);
        Ok(all[start..].to_vec())
    }

    pub fn add_pinned_rule_and_save(
        &mut self,
        mut rule: crate::dsl::RuleEntry,
        now_ms: i64,
    ) -> Result<u32, String> {
        rule.owner = crate::dsl::RuleOwner::User;
        rule.pinned = true;
        crate::dsl::validate_condition_and_action(&rule.when, &mut rule.then)?;
        if self.rulebook.rules.iter().any(|r| r.id == rule.id) {
            return Err(format!("duplicate rule id: {}", rule.id));
        }
        self.rulebook.rules.push(rule);
        if let Some(shadow) = crate::dsl::find_rule_shadowing(&self.rulebook.rules) {
            self.rulebook.rules.pop();
            return Err(shadow);
        }
        self.rulebook.version += 1;
        self.rulebook.updated_at_ms = now_ms;
        self.persist_rulebook()?;
        Ok(self.rulebook.version)
    }

    /// Apply empirically tuned cold-start initialization profile:
    /// - `"troubleshoot_only"`: narrow L2 for IDE/docs stuck/error; leisure/download silent; game pinned silent
    /// - `"companion_balanced"`: narrow L2 for IDE/docs stuck/error; video/music L1 ambient; game pinned silent; download paused
    /// - `"observe_48h"`: silent observation across all categories (collects PostWatch missed-help anchors without popups)
    pub fn apply_init_profile(
        &mut self,
        preset: &str,
        dnd_categories: &[String],
        now_ms: i64,
    ) -> Result<u32, String> {
        use crate::dsl::{RuleAction, RuleCondition, RuleEntry, RuleOwner};
        use crate::triggers::TriggerStatus;

        let mut rules: Vec<RuleEntry> = Vec::new();
        // Always pause noisy download_burst by default in production cold-start
        if let Some(dl) = self
            .triggers
            .triggers
            .iter_mut()
            .find(|t| t.id == "trg_sys_download_burst")
        {
            dl.status = TriggerStatus::Paused;
            dl.cooldown_sec = 1800;
            dl.updated_at_ms = now_ms;
        }

        // User DND pinned rule (defaults to blocking `game` if none explicitly provided)
        let dnd_cats: Vec<String> = if dnd_categories.is_empty() {
            vec!["game".to_string()]
        } else {
            dnd_categories.to_vec()
        };
        rules.push(RuleEntry {
            id: "rb_user_pinned_dnd".to_string(),
            owner: RuleOwner::User,
            pinned: true,
            enabled: true,
            priority: 95,
            title: "用户指定勿扰场景绝对静默".to_string(),
            domain: "boundary".to_string(),
            rationale: "用户初始化勾选的绝对勿扰场景，模型不得修改或遮蔽".to_string(),
            created_at_ms: now_ms,
            hit_count: 0,
            helpful_count: 0,
            harmful_count: 0,
            evidence_run_ids: vec!["user_init".to_string()],
            when: RuleCondition {
                trigger_kind: vec![],
                app_category: dnd_cats,
                target_apps: vec![],
                signal_tags: vec![],
                rhythm: vec![],
                min_dwell_sec: None,
                time_bucket: vec![],
            },
            then: RuleAction {
                outreach: OutreachStage::OutSilent,
                tone_preset: TonePreset::SilentObserve,
                cooldown_multiplier: 1.0,
            },
        });

        match preset {
            "observe_48h" => {
                rules.push(RuleEntry {
                    id: "rb_init_observe_all".to_string(),
                    owner: RuleOwner::Model,
                    pinned: false,
                    enabled: true,
                    priority: 40,
                    title: "48小时静默观察学习基线".to_string(),
                    domain: "mixed".to_string(),
                    rationale: "先静默采集错失求助与节奏样本，48小时后再迭代放开出声".to_string(),
                    created_at_ms: now_ms,
                    hit_count: 0,
                    helpful_count: 0,
                    harmful_count: 0,
                    evidence_run_ids: vec!["init_observe_48h".to_string()],
                    when: RuleCondition {
                        trigger_kind: vec![],
                        app_category: vec![],
                        target_apps: vec![],
                        signal_tags: vec![],
                        rhythm: vec![],
                        min_dwell_sec: None,
                        time_bucket: vec![],
                    },
                    then: RuleAction {
                        outreach: OutreachStage::OutSilent,
                        tone_preset: TonePreset::SilentObserve,
                        cooldown_multiplier: 1.0,
                    },
                });
            }
            "troubleshoot_only" => {
                rules.push(RuleEntry {
                    id: "rb_init_ide_stuck_l2".to_string(),
                    owner: RuleOwner::Model,
                    pinned: false,
                    enabled: true,
                    priority: 60,
                    title: "开发与排障卡壳时发起帮忙邀请".to_string(),
                    domain: "task".to_string(),
                    rationale: "仅在写代码、查文档或终端卡壳/报错且停留超过3分钟时发 L2 邀请".to_string(),
                    created_at_ms: now_ms,
                    hit_count: 0,
                    helpful_count: 0,
                    harmful_count: 0,
                    evidence_run_ids: vec!["init_troubleshoot".to_string()],
                    when: RuleCondition {
                        trigger_kind: vec!["stuck_bounce".to_string(), "error_dialog".to_string()],
                        app_category: vec![
                            "ide".to_string(),
                            "browser_docs".to_string(),
                            "terminal".to_string(),
                            "modding".to_string(),
                        ],
                        target_apps: vec![],
                        signal_tags: vec![],
                        rhythm: vec!["low_input_high_switch".to_string(), "paused".to_string()],
                        min_dwell_sec: Some(180),
                        time_bucket: vec![],
                    },
                    then: RuleAction {
                        outreach: OutreachStage::OutInvite,
                        tone_preset: TonePreset::DirectHelpful,
                        cooldown_multiplier: 1.0,
                    },
                });
                rules.push(RuleEntry {
                    id: "rb_init_leisure_silent".to_string(),
                    owner: RuleOwner::Model,
                    pinned: false,
                    enabled: true,
                    priority: 40,
                    title: "休闲娱乐时段保持静默".to_string(),
                    domain: "life".to_string(),
                    rationale: "纯排障档位下，休闲与收尾场景默认不主动搭话".to_string(),
                    created_at_ms: now_ms,
                    hit_count: 0,
                    helpful_count: 0,
                    harmful_count: 0,
                    evidence_run_ids: vec!["init_troubleshoot".to_string()],
                    when: RuleCondition {
                        trigger_kind: vec!["leisure_steady".to_string(), "session_wrap".to_string()],
                        app_category: vec![],
                        target_apps: vec![],
                        signal_tags: vec![],
                        rhythm: vec![],
                        min_dwell_sec: None,
                        time_bucket: vec![],
                    },
                    then: RuleAction {
                        outreach: OutreachStage::OutSilent,
                        tone_preset: TonePreset::SilentObserve,
                        cooldown_multiplier: 1.5,
                    },
                });
            }
            _ => {
                // Default: "companion_balanced" (empirically optimal: narrow L2 + split media L1 + DND pinned silent)
                rules.push(RuleEntry {
                    id: "rb_init_ide_stuck_l2".to_string(),
                    owner: RuleOwner::Model,
                    pinned: false,
                    enabled: true,
                    priority: 60,
                    title: "开发与MOD调试卡壳时发帮忙邀请".to_string(),
                    domain: "task".to_string(),
                    rationale: "在 IDE、文档、终端或 MOD 调试工具里来回切窗卡壳时提供精准文字排障".to_string(),
                    created_at_ms: now_ms,
                    hit_count: 0,
                    helpful_count: 0,
                    harmful_count: 0,
                    evidence_run_ids: vec!["init_balanced".to_string()],
                    when: RuleCondition {
                        trigger_kind: vec!["stuck_bounce".to_string(), "error_dialog".to_string()],
                        app_category: vec![
                            "ide".to_string(),
                            "browser_docs".to_string(),
                            "terminal".to_string(),
                            "modding".to_string(),
                        ],
                        target_apps: vec![],
                        signal_tags: vec![],
                        rhythm: vec!["low_input_high_switch".to_string(), "paused".to_string()],
                        min_dwell_sec: Some(180),
                        time_bucket: vec![],
                    },
                    then: RuleAction {
                        outreach: OutreachStage::OutInvite,
                        tone_preset: TonePreset::DirectHelpful,
                        cooldown_multiplier: 1.0,
                    },
                });
                rules.push(RuleEntry {
                    id: "rb_init_media_ambient_l1".to_string(),
                    owner: RuleOwner::Model,
                    pinned: false,
                    enabled: true,
                    priority: 45,
                    title: "看视频或听歌平稳态发轻松短气泡".to_string(),
                    domain: "life".to_string(),
                    rationale: "休闲看片/听歌超过5分钟时，用轻松不催促的 L1 气泡轻陪伴".to_string(),
                    created_at_ms: now_ms,
                    hit_count: 0,
                    helpful_count: 0,
                    harmful_count: 0,
                    evidence_run_ids: vec!["init_balanced".to_string()],
                    when: RuleCondition {
                        trigger_kind: vec!["leisure_steady".to_string()],
                        app_category: vec!["video".to_string(), "music".to_string()],
                        target_apps: vec![],
                        signal_tags: vec![],
                        rhythm: vec!["steady".to_string(), "scrolling_review".to_string()],
                        min_dwell_sec: Some(300),
                        time_bucket: vec![],
                    },
                    then: RuleAction {
                        outreach: OutreachStage::OutAmbient,
                        tone_preset: TonePreset::PlayfulBrief,
                        cooldown_multiplier: 1.0,
                    },
                });
                rules.push(RuleEntry {
                    id: "rb_init_wrap_ambient_l1".to_string(),
                    owner: RuleOwner::Model,
                    pinned: false,
                    enabled: true,
                    priority: 40,
                    title: "长任务收尾时发温和简短问候".to_string(),
                    domain: "mixed".to_string(),
                    rationale: "长工作段告一段落时发 L1 轻气泡，不催休息也不强行总结".to_string(),
                    created_at_ms: now_ms,
                    hit_count: 0,
                    helpful_count: 0,
                    harmful_count: 0,
                    evidence_run_ids: vec!["init_balanced".to_string()],
                    when: RuleCondition {
                        trigger_kind: vec!["session_wrap".to_string()],
                        app_category: vec![],
                        target_apps: vec![],
                        signal_tags: vec![],
                        rhythm: vec![],
                        min_dwell_sec: Some(300),
                        time_bucket: vec![],
                    },
                    then: RuleAction {
                        outreach: OutreachStage::OutAmbient,
                        tone_preset: TonePreset::GentleShort,
                        cooldown_multiplier: 1.0,
                    },
                });
            }
        }

        // Validate every generated rule before committing
        for r in &mut rules {
            crate::dsl::validate_condition_and_action(&r.when, &mut r.then)?;
        }
        if let Some(shadow) = crate::dsl::find_rule_shadowing(&rules) {
            return Err(shadow);
        }

        self.rulebook.rules = rules;
        self.rulebook.version += 1;
        self.rulebook.updated_at_ms = now_ms;
        self.persist_rulebook()?;
        self.persist_triggers()?;
        Ok(self.rulebook.version)
    }
}
