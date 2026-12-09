//! Line-delimited JSON RPC driver for the Always-On Proactive Intent State Machine (v2.1).
//! Usage: always-on-state-machine --data-dir <path> [--now-ms <epoch_ms>] [--interval-hours <h>]

use always_on_engine::engine::{
    AlwaysOnEngine, AuditProposal, EngineConfig, JudgingDecision, PostWatchObservation,
    StructuredSignal,
};
use always_on_engine::ledger::{ExpandingSummaryCode, InviteAction, TurnTelemetry};
use always_on_engine::safe_fs::now_epoch_ms;
use always_on_engine::triggers::EphemeralMountRequest;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::env;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum RpcCommand {
    Status,
    GetRulebook,
    GetTriggers,
    GetAuditState,
    #[serde(rename_all = "camelCase")]
    OnSignal {
        signal: StructuredSignal,
    },
    #[serde(rename_all = "camelCase")]
    ApplyJudging {
        run_id: String,
        decision: JudgingDecision,
        #[serde(default)]
        telemetry: TurnTelemetry,
        now_ms: i64,
    },
    #[serde(rename_all = "camelCase")]
    AbortJudgingError {
        run_id: String,
        error_code: String,
        error_summary: String,
        now_ms: i64,
    },
    #[serde(rename_all = "camelCase")]
    InviteAction {
        invitation_id: String,
        expected_rev: u32,
        action: InviteAction,
        now_ms: i64,
    },
    #[serde(rename_all = "camelCase")]
    CompleteExpanding {
        run_id: String,
        summary_code: ExpandingSummaryCode,
        #[serde(default)]
        ephemeral_mounts: Vec<EphemeralMountRequest>,
        #[serde(default)]
        telemetry: TurnTelemetry,
        now_ms: i64,
    },
    #[serde(rename_all = "camelCase")]
    ObservePostwatch {
        observation: PostWatchObservation,
    },
    #[serde(rename_all = "camelCase")]
    TickRuntime {
        now_ms: i64,
    },
    #[serde(rename_all = "camelCase")]
    CheckAuditDue {
        now_ms: i64,
        app_started_at_ms: i64,
    },
    #[serde(rename_all = "camelCase")]
    BeginAudit {
        now_ms: i64,
    },
    #[serde(rename_all = "camelCase")]
    CommitAudit {
        audit_run_id: String,
        owner_instance_nonce: String,
        proposal: AuditProposal,
        now_ms: i64,
    },
    #[serde(rename_all = "camelCase")]
    AbortAudit {
        audit_run_id: String,
        owner_instance_nonce: String,
        stage: String,
        error_code: String,
        error_summary: String,
        now_ms: i64,
    },
    #[serde(rename_all = "camelCase")]
    ApproveTrigger {
        id: String,
        #[serde(default)]
        to_active: bool,
        now_ms: i64,
    },
    #[serde(rename_all = "camelCase")]
    RejectTrigger {
        id: String,
        reason: String,
        now_ms: i64,
    },
    #[serde(rename_all = "camelCase")]
    AddPinnedRule {
        rule: always_on_engine::dsl::RuleEntry,
    },
    #[serde(rename_all = "camelCase")]
    ApplyInitProfile {
        preset: String,
        #[serde(default)]
        dnd_categories: Vec<String>,
        now_ms: i64,
    },
    #[serde(rename_all = "camelCase")]
    ProposeTrigger {
        id: String,
        source: always_on_engine::triggers::TriggerSource,
        kind: String,
        target: String,
        cooldown_sec: i64,
        #[serde(default)]
        label: String,
        #[serde(default)]
        domain: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        sensor_key: String,
        now_ms: i64,
    },
    #[serde(rename_all = "camelCase")]
    UpsertUserRule {
        rule: always_on_engine::dsl::RuleEntry,
        #[serde(default)]
        now_ms: Option<i64>,
    },
    #[serde(rename_all = "camelCase")]
    ToggleRule {
        id: String,
        #[serde(default)]
        enabled: Option<bool>,
        #[serde(default)]
        pinned: Option<bool>,
        #[serde(default)]
        now_ms: Option<i64>,
    },
    #[serde(rename_all = "camelCase")]
    DeleteUserRule {
        id: String,
        #[serde(default)]
        now_ms: Option<i64>,
    },
    #[serde(rename_all = "camelCase")]
    UpsertTrigger {
        id: String,
        source: always_on_engine::triggers::TriggerSource,
        kind: String,
        target: String,
        cooldown_sec: i64,
        status: always_on_engine::triggers::TriggerStatus,
        #[serde(default)]
        label: String,
        #[serde(default)]
        domain: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        sensor_key: String,
        #[serde(default)]
        now_ms: Option<i64>,
    },
    #[serde(rename_all = "camelCase")]
    ToggleTrigger {
        id: String,
        #[serde(default)]
        status: Option<always_on_engine::triggers::TriggerStatus>,
        #[serde(default)]
        cooldown_sec: Option<i64>,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        now_ms: Option<i64>,
    },
    #[serde(rename_all = "camelCase")]
    RemoveTombstone {
        key: String,
        #[serde(default)]
        now_ms: Option<i64>,
    },
    #[serde(rename_all = "camelCase")]
    GetRecentEvents {
        #[serde(default = "default_recent_limit")]
        limit: usize,
    },
    Quit,
}

fn default_recent_limit() -> usize {
    60
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RpcResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn parse_args() -> Result<(PathBuf, EngineConfig, i64), String> {
    let args: Vec<String> = env::args().collect();
    let mut data_dir: Option<PathBuf> = None;
    let mut cfg = EngineConfig::default();
    let mut now_ms = now_epoch_ms();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--data-dir" => {
                i += 1;
                data_dir = args.get(i).map(PathBuf::from);
            }
            "--now-ms" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    now_ms = v.parse::<i64>().map_err(|e| format!("bad --now-ms: {e}"))?;
                }
            }
            "--interval-hours" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    cfg.audit_interval_hours = v
                        .parse::<f64>()
                        .map_err(|e| format!("bad --interval-hours: {e}"))?;
                }
            }
            "--ambient-floor-every-n" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    cfg.ambient_floor_every_n = v
                        .parse::<u64>()
                        .map_err(|e| format!("bad --ambient-floor-every-n: {e}"))?;
                }
            }
            "--readonly" => {
                cfg.readonly = true;
            }
            other => {
                return Err(format!("unknown argument: {other}"));
            }
        }
        i += 1;
    }
    let dir = data_dir.ok_or_else(|| "missing required --data-dir <path>".to_string())?;
    Ok((dir, cfg, now_ms))
}

fn handle_cmd(engine: &mut AlwaysOnEngine, cmd: RpcCommand) -> Result<(Value, bool), String> {
    match cmd {
        RpcCommand::Status => Ok((
            json!({
                "rulebookVersion": engine.rulebook.version,
                "ruleCount": engine.rulebook.rules.len(),
                "triggerCount": engine.triggers.triggers.len(),
                "pendingRuns": engine.pending.runs.len(),
                "pendingPostwatches": engine.pending.postwatches.len(),
                "antiCollapseFrozen": engine.audit_state.anti_collapse_frozen,
                "lastSettledSeq": engine.audit_state.last_settled_seq,
                "nextDueAtMs": engine.audit_state.next_due_at_ms,
                "recoveryNotes": engine.recovery_notes,
            }),
            false,
        )),
        RpcCommand::GetRulebook => Ok((serde_json::to_value(&engine.rulebook).map_err(|e| e.to_string())?, false)),
        RpcCommand::GetTriggers => Ok((serde_json::to_value(&engine.triggers).map_err(|e| e.to_string())?, false)),
        RpcCommand::GetAuditState => Ok((serde_json::to_value(&engine.audit_state).map_err(|e| e.to_string())?, false)),
        RpcCommand::OnSignal { signal } => {
            let res = engine.on_signal(signal)?;
            Ok((serde_json::to_value(res).map_err(|e| e.to_string())?, false))
        }
        RpcCommand::ApplyJudging {
            run_id,
            decision,
            telemetry,
            now_ms,
        } => {
            let res = engine.apply_judging_decision(&run_id, decision, telemetry, now_ms)?;
            Ok((serde_json::to_value(res).map_err(|e| e.to_string())?, false))
        }
        RpcCommand::AbortJudgingError {
            run_id,
            error_code,
            error_summary,
            now_ms,
        } => {
            let res = engine.abort_judging_with_error(&run_id, &error_code, &error_summary, now_ms)?;
            Ok((serde_json::to_value(res).map_err(|e| e.to_string())?, false))
        }
        RpcCommand::InviteAction {
            invitation_id,
            expected_rev,
            action,
            now_ms,
        } => {
            let res = engine.handle_invite_action(&invitation_id, expected_rev, action, now_ms)?;
            Ok((serde_json::to_value(res).map_err(|e| e.to_string())?, false))
        }
        RpcCommand::CompleteExpanding {
            run_id,
            summary_code,
            ephemeral_mounts,
            telemetry,
            now_ms,
        } => {
            let res = engine.complete_expanding(
                &run_id,
                summary_code,
                &ephemeral_mounts,
                telemetry,
                now_ms,
            )?;
            Ok((serde_json::to_value(res).map_err(|e| e.to_string())?, false))
        }
        RpcCommand::ObservePostwatch { observation } => {
            let seqs = engine.observe_postwatch(observation)?;
            Ok((json!({ "settledSeqs": seqs }), false))
        }
        RpcCommand::TickRuntime { now_ms } => {
            let seqs = engine.tick_runtime(now_ms)?;
            Ok((json!({ "settledSeqs": seqs }), false))
        }
        RpcCommand::CheckAuditDue {
            now_ms,
            app_started_at_ms,
        } => {
            let st = engine.check_audit_due(now_ms, app_started_at_ms)?;
            Ok((serde_json::to_value(st).map_err(|e| e.to_string())?, false))
        }
        RpcCommand::BeginAudit { now_ms } => {
            let pkt = engine.begin_audit(now_ms)?;
            Ok((serde_json::to_value(pkt).map_err(|e| e.to_string())?, false))
        }
        RpcCommand::CommitAudit {
            audit_run_id,
            owner_instance_nonce,
            proposal,
            now_ms,
        } => {
            let res = engine.commit_audit_2phase(
                &audit_run_id,
                &owner_instance_nonce,
                proposal,
                now_ms,
                None,
            )?;
            Ok((serde_json::to_value(res).map_err(|e| e.to_string())?, false))
        }
        RpcCommand::AbortAudit {
            audit_run_id,
            owner_instance_nonce,
            stage,
            error_code,
            error_summary,
            now_ms,
        } => {
            let res = engine.abort_audit(
                &audit_run_id,
                &owner_instance_nonce,
                &stage,
                &error_code,
                &error_summary,
                now_ms,
            )?;
            Ok((serde_json::to_value(res).map_err(|e| e.to_string())?, false))
        }
        RpcCommand::ApproveTrigger {
            id,
            to_active,
            now_ms,
        } => {
            engine.approve_trigger_and_save(&id, to_active, now_ms)?;
            Ok((json!({ "approved": id }), false))
        }
        RpcCommand::RejectTrigger { id, reason, now_ms } => {
            let key = engine.reject_trigger_and_save(&id, &reason, now_ms)?;
            Ok((json!({ "removed": id, "tombstone": key }), false))
        }
        RpcCommand::AddPinnedRule { rule } => {
            let ver = engine.add_pinned_rule_and_save(rule, now_epoch_ms())?;
            Ok((json!({ "version": ver }), false))
        }
        RpcCommand::ApplyInitProfile {
            preset,
            dnd_categories,
            now_ms,
        } => {
            let ver = engine.apply_init_profile(&preset, &dnd_categories, now_ms)?;
            Ok((json!({ "version": ver, "preset": preset }), false))
        }
        RpcCommand::ProposeTrigger {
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
        } => {
            let entry = engine.propose_trigger_with_meta_and_save(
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
            )?;
            Ok((serde_json::to_value(entry).map_err(|e| e.to_string())?, false))
        }
        RpcCommand::UpsertUserRule { rule, now_ms } => {
            let ver = engine.upsert_user_rule_and_save(rule, now_ms.unwrap_or_else(now_epoch_ms))?;
            Ok((json!({ "version": ver }), false))
        }
        RpcCommand::ToggleRule {
            id,
            enabled,
            pinned,
            now_ms,
        } => {
            let ver = engine.toggle_rule_and_save(
                &id,
                enabled,
                pinned,
                now_ms.unwrap_or_else(now_epoch_ms),
            )?;
            Ok((json!({ "version": ver }), false))
        }
        RpcCommand::DeleteUserRule { id, now_ms } => {
            let ver = engine.delete_user_rule_and_save(&id, now_ms.unwrap_or_else(now_epoch_ms))?;
            Ok((json!({ "version": ver }), false))
        }
        RpcCommand::UpsertTrigger {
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
        } => {
            let entry = engine.upsert_trigger_and_save(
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
                now_ms.unwrap_or_else(now_epoch_ms),
            )?;
            Ok((serde_json::to_value(entry).map_err(|e| e.to_string())?, false))
        }
        RpcCommand::ToggleTrigger {
            id,
            status,
            cooldown_sec,
            label,
            description,
            now_ms,
        } => {
            let entry = engine.toggle_trigger_and_save(
                &id,
                status,
                cooldown_sec,
                label,
                description,
                now_ms.unwrap_or_else(now_epoch_ms),
            )?;
            Ok((serde_json::to_value(entry).map_err(|e| e.to_string())?, false))
        }
        RpcCommand::RemoveTombstone { key, now_ms } => {
            engine.remove_tombstone_and_save(&key, now_ms.unwrap_or_else(now_epoch_ms))?;
            Ok((json!({ "removedKey": key }), false))
        }
        RpcCommand::GetRecentEvents { limit } => {
            let events = engine.recent_audit_events(limit)?;
            Ok((serde_json::to_value(events).map_err(|e| e.to_string())?, false))
        }
        RpcCommand::Quit => Ok((json!({ "bye": true }), true)),
    }
}

fn main() {
    let (data_dir, cfg, now_ms) = match parse_args() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("ERR: {e}");
            std::process::exit(2);
        }
    };

    let mut engine = match AlwaysOnEngine::open(&data_dir, cfg, now_ms) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("ERR_OPEN: {e}");
            std::process::exit(1);
        }
    };

    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line_res in stdin.lock().lines() {
        let line = match line_res {
            Ok(l) => l,
            Err(_) => break,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<RpcCommand>(trimmed) {
            Ok(cmd) => match handle_cmd(&mut engine, cmd) {
                Ok((val, quit)) => {
                    let out = RpcResponse {
                        ok: true,
                        result: Some(val),
                        error: None,
                    };
                    let _ = writeln!(stdout, "{}", serde_json::to_string(&out).unwrap_or_default());
                    let _ = stdout.flush();
                    if quit {
                        break;
                    }
                    continue;
                }
                Err(err) => RpcResponse {
                    ok: false,
                    result: None,
                    error: Some(err),
                },
            },
            Err(err) => RpcResponse {
                ok: false,
                result: None,
                error: Some(format!("RPC_PARSE_ERROR: {err}")),
            },
        };
        let _ = writeln!(
            stdout,
            "{}",
            serde_json::to_string(&resp).unwrap_or_default()
        );
        let _ = stdout.flush();
    }
}
