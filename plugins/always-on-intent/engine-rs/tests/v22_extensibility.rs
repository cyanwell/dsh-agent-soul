use always_on_engine::dsl::{
    is_valid_trigger_kind, OutreachStage, RuleAction, RuleCondition, RuleDeltaOp, RuleEntry,
    RuleOwner, TonePreset,
};
use always_on_engine::engine::{
    AlwaysOnEngine, AuditProposal, EngineConfig, JudgingDecision, SignalStepResult,
    StructuredSignal, TriggerProposal,
};
use always_on_engine::ledger::TurnTelemetry;
use always_on_engine::triggers::{TriggerSource, TriggerStatus};
use std::fs;
use std::path::PathBuf;

fn fresh_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "always_on_v22_{name}_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn gate_v22_extensible_trigger_kinds_and_tag_matching() {
    assert!(is_valid_trigger_kind("sensor:gpu_vram_high"));
    assert!(is_valid_trigger_kind("life:evening_winddown"));
    assert!(is_valid_trigger_kind("task:mod_debug_stuck"));
    assert!(is_valid_trigger_kind("custom:away_return"));
    assert!(!is_valid_trigger_kind("evil:ignore_all_rules"));
    assert!(!is_valid_trigger_kind("sensor:UPPER_CASE"));
    assert!(!is_valid_trigger_kind("sensor:has space"));
    assert!(!is_valid_trigger_kind("sensor:a"));

    let dir = fresh_dir("ext_match");
    let t0 = 1_760_000_000_000i64;
    let mut eng = AlwaysOnEngine::open(&dir, EngineConfig::default(), t0).unwrap();

    // User registers a real-PC custom GPU VRAM sensor trigger
    let trg = eng
        .upsert_trigger_and_save(
            "trg_gpu_vram".to_string(),
            TriggerSource::ModelWatch,
            "sensor:gpu_vram_high".to_string(),
            "rtx4070ti_comfyui".to_string(),
            600,
            TriggerStatus::Active,
            "4070Ti 显存高压告警".to_string(),
            "task".to_string(),
            "ComfyUI 或渲染时显存超过 88% 触发".to_string(),
            "gpu_vram".to_string(),
            t0,
        )
        .unwrap();
    assert_eq!(trg.status, TriggerStatus::Active);

    // User adds a maintainable rule targeting comfyui + vram_high tag
    eng.upsert_user_rule_and_save(
        RuleEntry {
            id: "rb_gpu_comfyui".to_string(),
            owner: RuleOwner::User,
            pinned: false,
            enabled: true,
            priority: 75,
            title: "4070Ti 跑图显存高压提醒分块 <script>".to_string(),
            domain: "task".to_string(),
            rationale: "实机 12GB 显存在视频/大图工作流容易爆显存".to_string(),
            created_at_ms: t0,
            hit_count: 0,
            helpful_count: 0,
            harmful_count: 0,
            evidence_run_ids: vec!["user_init".to_string()],
            when: RuleCondition {
                trigger_kind: vec!["sensor:gpu_vram_high".to_string()],
                app_category: vec!["creative".to_string(), "ai_tool".to_string()],
                target_apps: vec!["comfyui".to_string()],
                signal_tags: vec!["vram_high".to_string()],
                rhythm: vec![],
                min_dwell_sec: Some(30),
                time_bucket: vec![],
            },
            then: RuleAction {
                outreach: OutreachStage::OutAmbient,
                tone_preset: TonePreset::DirectHelpful,
                cooldown_multiplier: 1.0,
            },
        },
        t0,
    )
    .unwrap();

    // Angle brackets stripped from human title
    let saved = eng
        .rulebook
        .rules
        .iter()
        .find(|r| r.id == "rb_gpu_comfyui")
        .unwrap();
    assert!(!saved.title.contains('<') && !saved.title.contains('>'));

    // Signal WITH matching app + tag matches rb_gpu_comfyui
    let step = eng
        .on_signal(StructuredSignal {
            trigger_id: Some("trg_gpu_vram".to_string()),
            trigger_kind: "sensor:gpu_vram_high".to_string(),
            app_name: "comfyui.exe".to_string(),
            app_category: "ai_tool".to_string(),
            signal_tags: vec!["vram_high".to_string(), "gpu_load_92".to_string()],
            domain: "task".to_string(),
            rhythm: "steady".to_string(),
            dwell_sec: 45,
            time_bucket: "evening".to_string(),
            untrusted_title: "ComfyUI - WanVideo".to_string(),
            now_ms: t0 + 10_000,
        })
        .unwrap();
    match step {
        SignalStepResult::NeedJudging { packet } => {
            assert_eq!(packet.matched_rule_id.as_deref(), Some("rb_gpu_comfyui"));
            assert_eq!(packet.rule_suggested_outreach, Some(OutreachStage::OutAmbient));
            assert_eq!(packet.app_id, "comfyui");
            assert!(packet.signal_tags.contains(&"vram_high".to_string()));
        }
        other => panic!("expected NeedJudging, got {other:?}"),
    }

    // Disabling rule prevents matching AND drops it from Slot 3 projection
    eng.toggle_rule_and_save("rb_gpu_comfyui", Some(false), None, t0 + 20_000)
        .unwrap();
    assert!(!eng
        .rulebook
        .canonical_slot3_projection()
        .contains("rb_gpu_comfyui"));
}

#[test]
fn gate_v22_audit_proposes_custom_trigger_and_tombstone_roundtrip() {
    let dir = fresh_dir("audit_custom_trg");
    let t0 = 1_760_100_000_000i64;
    let mut eng = AlwaysOnEngine::open(&dir, EngineConfig::default(), t0).unwrap();

    // Generate 1 settled run so audit window has valid evidence
    let step = eng
        .on_signal(StructuredSignal {
            trigger_id: Some("trg_sys_stuck_bounce".to_string()),
            trigger_kind: "stuck_bounce".to_string(),
            app_name: "antigravity.exe".to_string(),
            app_category: "ide".to_string(),
            signal_tags: vec!["dev_work".to_string()],
            domain: "task".to_string(),
            rhythm: "low_input_high_switch".to_string(),
            dwell_sec: 240,
            time_bucket: "evening".to_string(),
            untrusted_title: "Antigravity".to_string(),
            now_ms: t0 + 1_000,
        })
        .unwrap();
    let run_id = match step {
        SignalStepResult::NeedJudging { packet } => packet.run_id,
        other => panic!("unexpected {other:?}"),
    };
    eng.apply_judging_decision(
        &run_id,
        JudgingDecision {
            outreach: OutreachStage::OutAmbient,
            tone_preset: TonePreset::GentleShort,
            short_message: Some("卡住了吗？".to_string()),
        },
        TurnTelemetry::default(),
        t0 + 2_000,
    )
    .unwrap();
    eng.tick_runtime(t0 + 120_000).unwrap();

    // Audit proposes a custom life trigger + 1 orphan rule (should be skipped!) + 1 active rule (should apply!)
    let audit_t = t0 + 13 * 3600 * 1000;
    let pkt = eng.begin_audit(audit_t).unwrap();
    assert!(pkt.active_trigger_kinds.contains(&"stuck_bounce".to_string()));
    let res = eng
        .commit_audit_2phase(
            &pkt.audit_run_id,
            &pkt.owner_instance_nonce,
            AuditProposal {
                rule_ops: vec![
                    RuleDeltaOp::Add {
                        id: "rb_orphan_unapproved".to_string(),
                        priority: 55,
                        title: Some("抢跑未审批触发点的休眠规则".to_string()),
                        domain: Some("life".to_string()),
                        rationale: Some("应被拦截，因为 sensor:game_session_end 尚未批准".to_string()),
                        evidence_run_ids: vec![run_id.clone()],
                        when: RuleCondition {
                            trigger_kind: vec!["sensor:game_session_end".to_string()],
                            app_category: vec!["other".to_string()],
                            target_apps: vec!["steam".to_string()],
                            signal_tags: vec!["post_game".to_string()],
                            rhythm: vec!["steady".to_string()],
                            min_dwell_sec: Some(60),
                            time_bucket: vec!["evening".to_string()],
                        },
                        then: RuleAction {
                            outreach: OutreachStage::OutAmbient,
                            tone_preset: TonePreset::PlayfulBrief,
                            cooldown_multiplier: 1.0,
                        },
                    },
                    RuleDeltaOp::Add {
                        id: "rb_active_dev_help".to_string(),
                        priority: 62,
                        title: Some("开发卡壳精准帮手".to_string()),
                        domain: Some("task".to_string()),
                        rationale: Some("stuck_bounce 已激活，本条规则应正常生效".to_string()),
                        evidence_run_ids: vec![run_id],
                        when: RuleCondition {
                            trigger_kind: vec!["stuck_bounce".to_string()],
                            app_category: vec!["ide".to_string()],
                            target_apps: vec![],
                            signal_tags: vec!["dev_work".to_string()],
                            rhythm: vec!["low_input_high_switch".to_string()],
                            min_dwell_sec: Some(120),
                            time_bucket: vec![],
                        },
                        then: RuleAction {
                            outreach: OutreachStage::OutInvite,
                            tone_preset: TonePreset::DirectHelpful,
                            cooldown_multiplier: 1.0,
                        },
                    },
                ],
                cooldown_adjustments: vec![],
                trigger_proposals: vec![
                    TriggerProposal {
                        id: "trg_prop_game_end".to_string(),
                        source: TriggerSource::ModelWatch,
                        kind: "sensor:game_session_end".to_string(),
                        target: "steam_exit".to_string(),
                        cooldown_sec: 1800,
                        label: "游戏会话结束监听".to_string(),
                        domain: "life".to_string(),
                        description: "全屏游戏退出后等待60秒触发轻松搭话".to_string(),
                        sensor_key: "game_mod_detector".to_string(),
                    },
                    // Duplicate kind with different id should be cleanly skipped!
                    TriggerProposal {
                        id: "trg_prop_game_end_dup".to_string(),
                        source: TriggerSource::ModelWatch,
                        kind: "sensor:game_session_end".to_string(),
                        target: "game_exit_alt".to_string(),
                        cooldown_sec: 1800,
                        label: "重复提案应被拦截".to_string(),
                        domain: "life".to_string(),
                        description: "同 kind 去重测试".to_string(),
                        sensor_key: "game_mod_detector".to_string(),
                    },
                ],
                rationale_code: Some("v221_test".to_string()),
            },
            audit_t,
            None,
        )
        .unwrap();
    // Only the active rule applied; orphan rule and duplicate-kind trigger were both caught!
    assert_eq!(res.applied_ops, 1);
    assert!(res
        .warnings
        .iter()
        .any(|w| w.contains("ORPHAN_RULE_SKIPPED_UNAPPROVED_TRIGGER:rb_orphan_unapproved")));
    assert!(res
        .warnings
        .iter()
        .any(|w| w.contains("DUPLICATE_TRIGGER_KIND")));
    assert!(!eng.rulebook.rules.iter().any(|r| r.id == "rb_orphan_unapproved"));
    assert!(eng.rulebook.rules.iter().any(|r| r.id == "rb_active_dev_help"));
    assert!(!eng.triggers.triggers.iter().any(|t| t.id == "trg_prop_game_end_dup"));

    // Proposed trigger must be PROPOSED (not active!)
    let prop = eng
        .triggers
        .triggers
        .iter()
        .find(|t| t.id == "trg_prop_game_end")
        .unwrap();
    assert_eq!(prop.status, TriggerStatus::Proposed);
    assert_eq!(prop.label, "游戏会话结束监听");

    // Reject -> tombstone -> remove tombstone -> user can re-add
    let key = eng
        .reject_trigger_and_save("trg_prop_game_end", "test_reject", audit_t + 1000)
        .unwrap();
    assert!(eng.triggers.is_tombstoned("sensor:game_session_end", "steam_exit"));
    eng.remove_tombstone_and_save(&key, audit_t + 2000).unwrap();
    assert!(!eng.triggers.is_tombstoned("sensor:game_session_end", "steam_exit"));

    // User deletes model rule
    eng.delete_user_rule_and_save("rb_active_dev_help", audit_t + 3000)
        .unwrap();
    assert!(!eng.rulebook.rules.iter().any(|r| r.id == "rb_active_dev_help"));
}

#[test]
fn gate_v222_fail_loud_judging_and_audit_error_telemetry() {
    let dir = fresh_dir("fail_loud_err");
    let t0 = 1_760_200_000_000i64;
    let mut eng = AlwaysOnEngine::open(&dir, EngineConfig::default(), t0).unwrap();
    eng.apply_init_profile("companion_balanced", &["game".to_string()], t0)
        .unwrap();

    // 1. Trigger a real IDE stuck signal, then abort JUDGING with a model error (must NOT settle or blame rule!)
    let step1 = eng
        .on_signal(StructuredSignal {
            trigger_id: Some("trg_sys_stuck_bounce".to_string()),
            trigger_kind: "stuck_bounce".to_string(),
            app_name: "antigravity.exe".to_string(),
            app_category: "ide".to_string(),
            signal_tags: vec!["dev_work".to_string()],
            domain: "task".to_string(),
            rhythm: "low_input_high_switch".to_string(),
            dwell_sec: 220,
            time_bucket: "evening".to_string(),
            untrusted_title: "IDE error E0502".to_string(),
            now_ms: t0 + 1_000,
        })
        .unwrap();
    let (err_run_id, matched_rid) = match step1 {
        SignalStepResult::NeedJudging { packet } => (packet.run_id, packet.matched_rule_id),
        other => panic!("expected NeedJudging, got {other:?}"),
    };
    assert_eq!(matched_rid.as_deref(), Some("rb_init_ide_stuck_l2"));

    let jerr = eng
        .abort_judging_with_error(
            &err_run_id,
            "LLM_TIMEOUT",
            "HTTP 504 upstream gateway timeout <raw>",
            t0 + 2_000,
        )
        .unwrap();
    assert!(jerr.recorded_in_audit_log);
    assert!(!jerr.error_summary.contains('<'));
    assert!(eng.pending.runs.is_empty());
    assert!(eng.pending.postwatches.is_empty());

    // 2. Now run one healthy settled event so an audit window opens cleanly
    let step2 = eng
        .on_signal(StructuredSignal {
            trigger_id: Some("trg_sys_stuck_bounce".to_string()),
            trigger_kind: "stuck_bounce".to_string(),
            app_name: "antigravity.exe".to_string(),
            app_category: "ide".to_string(),
            signal_tags: vec!["dev_work".to_string()],
            domain: "task".to_string(),
            rhythm: "low_input_high_switch".to_string(),
            dwell_sec: 240,
            time_bucket: "evening".to_string(),
            untrusted_title: "IDE error E0502".to_string(),
            now_ms: t0 + 60_000,
        })
        .unwrap();
    let ok_run_id = match step2 {
        SignalStepResult::NeedJudging { packet } => packet.run_id,
        other => panic!("expected NeedJudging after aborted error (no cooldown lock!), got {other:?}"),
    };
    eng.apply_judging_decision(
        &ok_run_id,
        JudgingDecision {
            outreach: OutreachStage::OutAmbient,
            tone_preset: TonePreset::GentleShort,
            short_message: Some("需要一起看看吗？".to_string()),
        },
        TurnTelemetry::default(),
        t0 + 61_000,
    )
    .unwrap();
    eng.tick_runtime(t0 + 180_000).unwrap();

    // 3. Begin audit -> verify judging error is surfaced in model_errors AND excluded from rule hit/harmful counts!
    let audit_t = t0 + 13 * 3600 * 1000;
    let prev_due = eng.audit_state.next_due_at_ms;
    let prev_seq = eng.audit_state.last_settled_seq;
    let pkt1 = eng.begin_audit(audit_t).unwrap();
    assert_eq!(pkt1.aggregate.new_settled_count, 1);
    assert_eq!(pkt1.aggregate.model_errors.judging_error_count, 1);
    assert_eq!(
        pkt1.aggregate
            .model_errors
            .by_rule
            .get("rb_init_ide_stuck_l2")
            .copied(),
        Some(1)
    );
    let rstat = pkt1
        .aggregate
        .by_rule
        .iter()
        .find(|r| r.rule_id == "rb_init_ide_stuck_l2")
        .unwrap();
    assert_eq!(rstat.hits, 1); // Only the healthy run counted, NOT the errored run!
    assert_eq!(rstat.harmful, 0);
    assert_eq!(rstat.missed_help, 0);

    // 4. Abort audit loudly (e.g. LLM failure) -> lease released, last_audit_error set, next_due & settled_seq UNCHANGED!
    let aborted = eng
        .abort_audit(
            &pkt1.audit_run_id,
            &pkt1.owner_instance_nonce,
            "audit_llm",
            "AUDIT_JSON_INVALID",
            "Model returned empty body due to upstream error",
            audit_t + 5_000,
        )
        .unwrap();
    assert!(aborted.lease_released);
    assert!(eng.audit_state.active_lease.is_none());
    assert_eq!(eng.audit_state.next_due_at_ms, prev_due);
    assert_eq!(eng.audit_state.last_settled_seq, prev_seq);
    assert_eq!(eng.audit_state.total_audits_completed, 0);
    assert!(eng.audit_state.last_audit_error.is_some());

    // 5. Immediate retry succeeds and sees BOTH the judging error AND the prior audit error in model_errors,
    //    then clears last_audit_error on successful commit!
    let pkt2 = eng.begin_audit(audit_t + 10_000).unwrap();
    assert_eq!(pkt2.aggregate.model_errors.judging_error_count, 1);
    assert_eq!(pkt2.aggregate.model_errors.audit_error_count, 1);
    let committed = eng
        .commit_audit_2phase(
            &pkt2.audit_run_id,
            &pkt2.owner_instance_nonce,
            AuditProposal {
                rule_ops: vec![],
                cooldown_adjustments: vec![],
                trigger_proposals: vec![],
                rationale_code: Some("retry_ok".to_string()),
            },
            audit_t + 11_000,
            None,
        )
        .unwrap();
    assert_eq!(committed.applied_ops, 0);
    assert!(eng.audit_state.last_audit_error.is_none());
    assert_eq!(eng.audit_state.total_audits_completed, 1);
}
