//! 跨语言（Node HTTP ↔ Rust `models.rs`）API 契约自动化测试门禁（v2.5 扩展版）。
//!
//! 职责：
//! 1. **离线常态回归（`cargo test --offline` 默认必跑）**：
//!    - 用真实非空 JSON 样本 + 显式 `null` 抗性样本校验核心 API 契约（含 `/api/health`、
//!      `/api/status`、`/api/update/check`、`/api/update/download-status`、`/api/update/apply`、
//!      `/api/themes`、`/api/sessions`、`/api/swarms`、`/api/committee/graph`、`/api/team/instances`），
//!      杜绝空数组 `[]` 假绿；
//!    - 反证 `#[serde(alias = "...")]` 在主字段与别名双键共存时触发 `duplicate field`，锁死跨语言守卫。
//! 2. **端到端真机契约联调**：
//!    - 当环境变量 `AGENT_SOUL_API_CONTRACT_BUNDLE` 指向 Node 真实 HTTP 采样契约包时，逐条执行
//!      真实 `serde_json::from_str::<ExactModel>` 校验。

use crate::models::{
    AutonomyResponse, AvatarsListResponse, CleanupResponse, CodexActionResponse,
    CodexChatMessageDto, CodexDeckOverviewResponse, CodexDiffResponse, CodexReportResponse,
    CodexSessionsResponse, CommitteeGraphResponse, CommitteeOverviewResponse, ConfigViewResponse,
    ContextHuanqiResponse, ContextVitalsResponse, DualBatchSpawnResponse, EventsResponse,
    HarnessStatusResponse, HarnessesResponse, HealthResponse, LlmModelsResponse,
    LlmProvidersResponse, MicroRigValidateResponse, OrgansResponse, OutboxResponse,
    PairingStatusResponse, PluginSnapshotsResponse, PluginsViewResponse, ProbeModelsResponse,
    ProviderModelProfile, QuestionsResponse, SessionFramesResponse, SessionsListResponse,
    SetupStatusResponse, SoulTeamSpawnResponse, StatusResponse, SwarmKnockResponse,
    SwarmMemberModelSwitchResponse, SwarmMemberSeatResponse, SwarmOverviewResponse,
    SwarmStallCheckResponse, TeamInstanceDetailResponse, TeamInstancesResponse,
    TeamOverviewResponse, ThemeDeleteResponse, ThemeImportResponse, ThemePackageResponse,
    ThemePreparePrResponse, ThemesCatalogResponse, UpdateApplyResponse, UpdateCheckResponse,
    UpdateDownloadStatus, VitalsResponse, WakerResponse,
};
use serde::Deserialize;
use std::env;
use std::fs;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContractBundle {
    ok: bool,
    samples: Vec<ContractSample>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContractSample {
    id: String,
    route: String,
    rust_type: String,
    raw_json: String,
    #[serde(default)]
    null_stress_json: Option<String>,
}

fn deserialize_by_model_name(rust_type: &str, raw_json: &str) -> Result<(), String> {
    macro_rules! check_type {
        ($ty:ty) => {
            serde_json::from_str::<$ty>(raw_json)
                .map(|_| ())
                .map_err(|e| format!("{rust_type}: {e}"))
        };
    }

    match rust_type {
        "HealthResponse" => check_type!(HealthResponse),
        "StatusResponse" => check_type!(StatusResponse),
        "HarnessesResponse" => check_type!(HarnessesResponse),
        "SessionsListResponse" => check_type!(SessionsListResponse),
        "SessionFramesResponse" => check_type!(SessionFramesResponse),
        "EventsResponse" => check_type!(EventsResponse),
        "OutboxResponse" => check_type!(OutboxResponse),
        "QuestionsResponse" => check_type!(QuestionsResponse),
        "WakerResponse" => check_type!(WakerResponse),
        "ConfigViewResponse" => check_type!(ConfigViewResponse),
        "LlmProvidersResponse" => check_type!(LlmProvidersResponse),
        "LlmModelsResponse" => check_type!(LlmModelsResponse),
        "SetupStatusResponse" => check_type!(SetupStatusResponse),
        "PairingStatusResponse" => check_type!(PairingStatusResponse),
        "AvatarsListResponse" => check_type!(AvatarsListResponse),
        "VitalsResponse" => check_type!(VitalsResponse),
        "OrgansResponse" => check_type!(OrgansResponse),
        "AutonomyResponse" => check_type!(AutonomyResponse),
        "CleanupResponse" => check_type!(CleanupResponse),
        "PluginsViewResponse" => check_type!(PluginsViewResponse),
        "PluginSnapshotsResponse" => check_type!(PluginSnapshotsResponse),
        "HarnessStatusResponse" => check_type!(HarnessStatusResponse),
        "SwarmOverviewResponse" => check_type!(SwarmOverviewResponse),
        "CommitteeOverviewResponse" => check_type!(CommitteeOverviewResponse),
        "CommitteeGraphResponse" => check_type!(CommitteeGraphResponse),
        "TeamInstancesResponse" => check_type!(TeamInstancesResponse),
        "TeamOverviewResponse" => check_type!(TeamOverviewResponse),
        "CodexDeckOverviewResponse" => check_type!(CodexDeckOverviewResponse),
        "CodexDiffResponse" => check_type!(CodexDiffResponse),
        "CodexSessionsResponse" => check_type!(CodexSessionsResponse),
        "CodexReportResponse" => check_type!(CodexReportResponse),
        "CodexActionResponse" => check_type!(CodexActionResponse),
        "SoulTeamSpawnResponse" => check_type!(SoulTeamSpawnResponse),
        "DualBatchSpawnResponse" => check_type!(DualBatchSpawnResponse),
        "SwarmKnockResponse" => check_type!(SwarmKnockResponse),
        "SwarmMemberModelSwitchResponse" => check_type!(SwarmMemberModelSwitchResponse),
        "SwarmMemberSeatResponse" => check_type!(SwarmMemberSeatResponse),
        "SwarmStallCheckResponse" => check_type!(SwarmStallCheckResponse),
        "ThemesCatalogResponse" => check_type!(ThemesCatalogResponse),
        "ProviderModelProfile" => check_type!(ProviderModelProfile),
        "ProbeModelsResponse" => check_type!(ProbeModelsResponse),
        "ContextVitalsResponse" => check_type!(ContextVitalsResponse),
        "ContextHuanqiResponse" => check_type!(ContextHuanqiResponse),
        "ThemePackageResponse" => check_type!(ThemePackageResponse),
        "ThemeImportResponse" => check_type!(ThemeImportResponse),
        "ThemePreparePrResponse" => check_type!(ThemePreparePrResponse),
        "MicroRigValidateResponse" => check_type!(MicroRigValidateResponse),
        "ThemeDeleteResponse" => check_type!(ThemeDeleteResponse),
        "UpdateCheckResponse" => check_type!(UpdateCheckResponse),
        "UpdateDownloadStatus" => check_type!(UpdateDownloadStatus),
        "UpdateApplyResponse" => check_type!(UpdateApplyResponse),
        other => Err(format!(
            "unregistered contract rustType '{other}' in api_contract_gate.rs"
        )),
    }
}

#[test]
fn api_contract_gate_offline_core_v25_and_null_resilience() {
    // 1. /api/health（含 kernel / federation / control / 显式 null 字段）
    let health_json = r#"{
        "ok": true,
        "service": "agent-soul",
        "version": "2.5.0",
        "pid": 14820,
        "port": 7310,
        "kernel": {
            "available": true,
            "ready": true,
            "pid": 14901,
            "port": 7311,
            "rssMB": 42.5,
            "sessions": 18,
            "rows": 32410,
            "built": true,
            "building": false,
            "lastError": null
        },
        "federation": { "peers": 3, "online": 2 },
        "llmReady": true,
        "llmUsable": true,
        "llmLastError": null,
        "model": "deepseek-chat",
        "sessions": 18,
        "control": {
            "ok": true,
            "hostCount": 1,
            "hosts": [{ "id": "h1", "host": "antigravity", "caps": ["exec", "memory"] }]
        }
    }"#;
    let health: HealthResponse =
        serde_json::from_str(health_json).expect("/api/health contract parse");
    assert!(health.ok);
    assert_eq!(health.kernel.as_ref().and_then(|k| k.rows), Some(32410));
    assert_eq!(health.federation.as_ref().map(|f| f.online), Some(2));

    // 2. /api/status（含六层指标与 Capability 超长值）
    let status_json = r#"{
        "at": "2026-12-08T16:30:00Z",
        "tookMs": 12,
        "core": { "pid": 14820, "uptimeSec": 3620, "node": "v22.22.2", "port": 7310, "rssMB": 128.4 },
        "watermarks": {
            "lead": { "ok": true, "pct": 34.5, "used": 69000, "window": 200000, "source": "live" },
            "active": { "ok": true, "count": 2, "scanned": 12, "top": { "title": "v2.5 更新联调", "pct": 34.5 } },
            "mirror": null
        },
        "layers": {
            "capability": {
                "key": "capability",
                "name": "Capability",
                "level": "ok",
                "ms": 4,
                "note": "动态工具总线健康",
                "items": [
                    { "label": "动态工具", "value": "tool_a, tool_b, tool_c", "unit": "", "na": false, "why": null, "sub": "已注册 3 项" }
                ]
            }
        }
    }"#;
    let status: StatusResponse =
        serde_json::from_str(status_json).expect("/api/status contract parse");
    assert_eq!(status.layers.len(), 1);
    assert_eq!(status.layers["capability"].items.len(), 1);

    // 3. /api/update/check（正常 + 显式 null 抗性）
    let update_check_json = r#"{
        "ok": true,
        "hasUpdate": true,
        "currentVersion": "2.4.3",
        "latestVersion": "2.5.0",
        "tagName": "v2.5.0",
        "publishedAt": "2026-12-08T16:00:00Z",
        "releaseUrl": "https://github.com/agentsoul/agent-soul/releases/tag/v2.5.0",
        "releaseName": "AgentSoul v2.5.0",
        "highlights": ["星系退役与灵境遥测无损迁移", "无痛热更新支持"],
        "notes": null,
        "assets": [
            { "kind": "portable", "name": "AgentSoul-2.5.0-win-x64.zip", "url": "https://example.com/a.zip", "size": 24000000, "sha256": "abc123", "recommended": true }
        ],
        "recommendedAssetKind": "auto",
        "cached": false,
        "checkedAt": "2026-12-08T16:35:00Z",
        "error": null
    }"#;
    let upd_check: UpdateCheckResponse =
        serde_json::from_str(update_check_json).expect("/api/update/check contract parse");
    assert!(upd_check.ok && upd_check.has_update && upd_check.latest_version == "2.5.0");
    assert_eq!(upd_check.highlights.len(), 2);
    assert_eq!(upd_check.assets.len(), 1);

    let update_check_nulls = r#"{"ok":true,"hasUpdate":false,"currentVersion":null,"latestVersion":null,"highlights":null,"assets":null,"error":null}"#;
    let upd_null: UpdateCheckResponse =
        serde_json::from_str(update_check_nulls).expect("/api/update/check null resilience");
    assert!(upd_null.ok && !upd_null.has_update);

    // 4. /api/update/download-status & /api/update/apply
    let dl_json = r#"{
        "ok": true,
        "state": "downloading",
        "version": "2.5.0",
        "assetKind": "auto",
        "assetName": "AgentSoul-2.5.0-win-x64.zip",
        "filePath": null,
        "downloadedBytes": 10000000,
        "totalBytes": 20000000,
        "progressPct": 50.0,
        "sha256Verified": null,
        "error": null
    }"#;
    let dl: UpdateDownloadStatus =
        serde_json::from_str(dl_json).expect("/api/update/download-status contract parse");
    assert!(dl.ok && dl.is_active());
    assert!((dl.effective_pct() - 50.0).abs() < 0.01);

    let apply_json = r#"{
        "ok": true,
        "mode": "in_place",
        "version": "2.5.0",
        "launched": true,
        "shouldExitDesktop": true,
        "targetPath": "C:\\ProgramData\\AgentSoul\\updates\\AgentSoul-2.5.0.zip",
        "message": "更新程序已拉起",
        "error": null
    }"#;
    let apply: UpdateApplyResponse =
        serde_json::from_str(apply_json).expect("/api/update/apply contract parse");
    assert!(apply.ok && apply.should_exit_desktop);

    // 5. /api/themes
    let themes_json = r#"{
        "ok": true,
        "state": {
            "activeThemeId": "obsidian_prism",
            "overrides": { "backdropMode": "image", "backdropOpacity": 0.9, "syncAvatarOnThemeChange": true },
            "updatedAt": null
        },
        "themes": [{ "id": "obsidian_prism", "name": "玄曜棱镜" }],
        "error": null
    }"#;
    let themes: ThemesCatalogResponse =
        serde_json::from_str(themes_json).expect("/api/themes contract parse");
    assert!(themes.ok && themes.themes.len() == 1);

    // 6. 非空会话列表 / Swarm / Committee / TeamInstances + 显式 null 字段
    let sessions_json = r#"{
        "ok": true,
        "sessions": [
            {
                "id": "s_contract_1",
                "title": "Contract Session",
                "cwd": null,
                "preset": "default",
                "frames": 2,
                "bytes": 512,
                "archived": false,
                "updatedAt": null
            }
        ],
        "error": null
    }"#;
    let parsed_sessions: SessionsListResponse =
        serde_json::from_str(sessions_json).expect("SessionsListResponse with explicit nulls");
    assert_eq!(parsed_sessions.sessions.len(), 1);
    assert_eq!(parsed_sessions.sessions[0].id, "s_contract_1");

    let swarm_json = r#"{
        "ok": true,
        "hosts": {},
        "swarms": [
            {
                "id": "sw_contract_1",
                "title": "Contract Swarm",
                "status": "active",
                "membersCount": 2,
                "workingCount": 0,
                "queuedCount": 0,
                "boardSeq": 3,
                "openAttentions": 0
            }
        ],
        "error": null
    }"#;
    let parsed_swarm: SwarmOverviewResponse =
        serde_json::from_str(swarm_json).expect("SwarmOverviewResponse with explicit nulls");
    assert_eq!(parsed_swarm.swarms.len(), 1);

    let graph_json = r#"{
        "ok": true,
        "rev": 7,
        "generatedAt": null,
        "stateMachine": { "current": "REVIEWING", "states": ["CONVENED", "REVIEWING"] },
        "committee": {
            "committeeId": "cm_contract_1",
            "topic": "Contract Verification",
            "phase": "REVIEWING"
        },
        "discussion": null,
        "sessions": [
            {
                "key": "member-a",
                "alias": "M1",
                "role": "architect",
                "status": "waiting"
            }
        ],
        "dag": null,
        "forensic": null,
        "board": [],
        "attentions": [],
        "hosts": {},
        "error": null
    }"#;
    let parsed_graph: CommitteeGraphResponse =
        serde_json::from_str(graph_json).expect("CommitteeGraphResponse with explicit nulls");
    assert_eq!(parsed_graph.rev, "7");
    assert_eq!(parsed_graph.sessions.len(), 1);

    let team_json = r#"{
        "ok": true,
        "instances": [{
            "kind": "swarm",
            "id": "sw-1",
            "title": "Wave 1",
            "status": "running",
            "membersCount": 2,
            "workingCount": 1,
            "workers": [{
                "name": "desktop-eng",
                "role": "rust",
                "status": "working"
            }]
        }]
    }"#;
    let team: TeamInstancesResponse =
        serde_json::from_str(team_json).expect("/api/team/instances contract parse");
    assert!(team.ok && team.instances.len() == 1);
}

#[test]
fn api_contract_gate_wave2_wave4_models_vitals_themes_and_microrig() {
    // 1. ProviderModelProfile + ProbeModelsResponse + LlmProvidersResponse.modelProfiles
    let probe_json = r#"{
        "ok": true,
        "models": ["claude-sonnet-4", "deepseek-chat"],
        "modelProfiles": [
            {
                "id": "claude-sonnet-4",
                "label": "Claude Sonnet 4",
                "inputModalities": ["text", "image"],
                "supportsVision": true,
                "contextWindow": 200000,
                "contextWindowSource": "upstream",
                "maxTokens": 16384,
                "supportsReasoning": true,
                "reasoningEfforts": ["low", "medium", "high", "max"],
                "defaultReasoningEffort": "medium",
                "disableThinkingCompat": false,
                "hasCustomOverride": true
            }
        ],
        "count": 2,
        "endpoint": "https://api.example.com/v1/models"
    }"#;
    let probe: ProbeModelsResponse =
        serde_json::from_str(probe_json).expect("/api/llm/probe-models contract parse");
    assert!(probe.ok && probe.count == 2 && probe.model_profiles.len() == 1);
    let p0: &ProviderModelProfile = &probe.model_profiles[0];
    assert!(p0.effective_supports_vision());
    assert_eq!(p0.context_window, 200_000);
    assert_eq!(p0.max_tokens, 16_384);
    assert_eq!(p0.default_reasoning_effort, "medium");

    // 2. ContextVitalsResponse & ContextHuanqiResponse (提案 C)
    let vitals_json = r#"{
        "ok": true,
        "sessionId": "sess-vitals-1",
        "model": "deepseek-chat",
        "contextWindowSource": "upstream",
        "estimatedTokens": 44200,
        "windowTokens": 131072,
        "frameCount": 18,
        "maxFrames": 60,
        "usageRatio": 0.3372,
        "watermark": { "warn": 0.55, "alert": 0.75, "emergency": 0.90, "compact": 0.72 },
        "level": "ok"
    }"#;
    let vitals: ContextVitalsResponse =
        serde_json::from_str(vitals_json).expect("/api/context/vitals contract parse");
    assert!(vitals.ok && vitals.level == "ok");
    assert_eq!(vitals.window_tokens, 131_072);
    assert!((vitals.watermark.compact - 0.72).abs() < 1e-6);

    let huanqi_json = r#"{
        "ok": true,
        "sessionId": "sess-vitals-1",
        "compacted": true,
        "droppedFrames": 10,
        "keptFrames": 8,
        "beforeTokens": 98000,
        "afterTokens": 32000,
        "summary": "已压缩早期探索帧"
    }"#;
    let huanqi: ContextHuanqiResponse =
        serde_json::from_str(huanqi_json).expect("/api/context/huanqi contract parse");
    assert!(huanqi.ok && huanqi.compacted && huanqi.dropped_frames == 10);

    // 3. ThemePackageResponse / ThemeImportResponse / ThemePreparePrResponse / ThemeDeleteResponse (Wave 4 · Track 5)
    let pkg_json = r#"{
        "ok": true,
        "id": "aurora-custom",
        "filePath": "C:\\ProgramData\\AgentSoul\\themes\\aurora-custom.soultheme",
        "fileName": "aurora-custom.soultheme",
        "sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        "sizeBytes": 14820,
        "maxPrBytes": 2097152,
        "prEligible": true,
        "prHint": "符合 <=2MB PR 门禁",
        "wcag": { "pass": true, "level": "AA", "minRatio": 7.12 }
    }"#;
    let pkg: ThemePackageResponse =
        serde_json::from_str(pkg_json).expect("/api/themes/package contract parse");
    assert!(pkg.ok && pkg.pr_eligible && pkg.size_bytes == 14_820);

    let pr_json = r#"{
        "ok": true,
        "id": "aurora-custom",
        "submissionDir": "C:\\ProgramData\\AgentSoul\\pr\\aurora-custom",
        "themeDir": "C:\\ProgramData\\AgentSoul\\pr\\aurora-custom\\themes\\aurora-custom",
        "prTemplatePath": "C:\\ProgramData\\AgentSoul\\pr\\aurora-custom\\PR_BODY.md",
        "files": ["manifest.json", "PR_BODY.md"],
        "sizeBytes": 14820,
        "withinGitLimit": true,
        "wcag": { "pass": true },
        "prTitle": "feat(themes): add community theme aurora-custom",
        "prBody": "WCAG AA verified",
        "githubPrUrl": "https://github.com/example/agent-soul/compare/v4main...feat-theme-aurora-custom",
        "ghCommand": "gh pr create --base v4main --title \"feat(themes): add aurora-custom\""
    }"#;
    let pr: ThemePreparePrResponse =
        serde_json::from_str(pr_json).expect("/api/themes/prepare-pr contract parse");
    assert!(pr.ok && pr.within_git_limit && pr.files.len() == 2);

    let imp_json = r#"{
        "ok": true,
        "id": "aurora-custom",
        "themes": [{ "id": "aurora-custom", "name": "极光定制", "builtin": false }]
    }"#;
    let imp: ThemeImportResponse =
        serde_json::from_str(imp_json).expect("/api/themes/import contract parse");
    assert!(imp.ok && imp.id == "aurora-custom" && imp.themes.len() == 1);

    let del_json = r#"{"ok": true, "id": "aurora-custom", "deleted": true, "themes": []}"#;
    let del: ThemeDeleteResponse =
        serde_json::from_str(del_json).expect("DELETE /api/themes/:id contract parse");
    assert!(del.ok && del.deleted);

    // 4. MicroRigValidateResponse (提案 D)
    let mr_json = r#"{
        "ok": true,
        "fileName": "starcat.microrig",
        "sizeBytes": 3145728,
        "formatVersion": 4,
        "schemaVersion": 2,
        "crcVerified": true,
        "blobCount": 18,
        "poseCount": 4,
        "poses": ["idle", "happy", "think", "alert"],
        "transitionClipCount": 12,
        "privacyClean": true,
        "requiresExternalHosting": true
    }"#;
    let mr: MicroRigValidateResponse =
        serde_json::from_str(mr_json).expect("/api/themes/validate-microrig contract parse");
    assert!(mr.ok && mr.crc_verified && mr.privacy_clean && mr.requires_external_hosting);
    assert_eq!(mr.pose_count, 4);
    assert_eq!(mr.transition_clip_count, 12);

    // 5. 辅助函数与工坊 Manifest 生成验证
    assert_eq!(
        crate::settings_panel::parse_token_shorthand("256K"),
        Some(262_144)
    );
    assert_eq!(
        crate::settings_panel::parse_token_shorthand("1M"),
        Some(1_048_576)
    );
    assert_eq!(
        crate::settings_panel::format_token_shorthand(131_072),
        "128K"
    );

    let draft = crate::theme_center::ThemeWorkshopDraft::default();
    let mf = draft.build_manifest_value();
    assert_eq!(mf["schema"], "agentsoul.theme/v1");
    assert!(mf.pointer("/tokens/surface/canvas").is_some());
    assert!(mf.pointer("/tokens/text/primary").is_some());
    assert!(mf.pointer("/tokens/accent/primary").is_some());
    assert!(draft.wcag_preview().is_some());

    // 6. 真实生产 /api/team/overview（含整数 tier: 2 与大量 null 字段）抗性回归
    let team_overview_json = r#"{
        "ok": true,
        "generatedAt": "2026-12-08T19:50:00Z",
        "engines": { "swarmReady": true, "committeeReady": true },
        "summary": {
            "totalInstances": 1,
            "activeInstances": 1,
            "swarmCount": 1,
            "activeSwarmCount": 1,
            "committeeCount": 0,
            "activeCommitteeCount": 0,
            "onlineMembers": 1,
            "workingMembers": 0,
            "waitingMembers": 1,
            "queuedMembers": 0,
            "openAttentions": 0,
            "activeDagWaves": 0,
            "dagNodesTotal": 0,
            "dagNodesRunning": 0,
            "dagNodesVerified": 0
        },
        "activeDagWaves": [],
        "openAttentions": [],
        "instances": [
            {
                "kind": "swarm",
                "id": "swarm-prod-1",
                "title": "Prod Swarm",
                "status": "active",
                "phase": 1,
                "sealed": false,
                "owner": null,
                "membersCount": 1,
                "workingCount": 0,
                "waitingCount": 1,
                "queuedCount": 0,
                "openAttentions": 0,
                "workers": [
                    {
                        "name": "c1",
                        "role": "member",
                        "tier": 2,
                        "parent": null,
                        "host": "soul",
                        "provider": null,
                        "model": null,
                        "preset": null,
                        "sessionId": "swarm-prod-c1",
                        "status": "waiting",
                        "killed": false,
                        "killedAt": null,
                        "createdAt": "2026-12-08T19:00:00Z",
                        "lastActivityAt": "2026-12-08T19:10:00Z",
                        "elapsedMs": 175826830,
                        "lastReadSeq": 1,
                        "budget": { "maxTurns": 5 }
                    }
                ]
            }
        ],
        "error": null
    }"#;
    let ov: TeamOverviewResponse = serde_json::from_str(team_overview_json)
        .expect("/api/team/overview with integer tier: 2 must deserialize cleanly");
    assert!(ov.ok && ov.instances.len() == 1);
    assert_eq!(ov.instances[0].phase.as_deref(), Some("1"));
    assert_eq!(ov.instances[0].workers.len(), 1);
    assert_eq!(ov.instances[0].workers[0].tier.as_deref(), Some("2"));

    // 7. 脏模型 ID 过滤 & 旧 Core 404 更新错误友好翻译回归
    assert!(crate::settings_panel::is_clean_model_id("deepseek-chat"));
    assert!(!crate::settings_panel::is_clean_model_id(""));
    assert!(!crate::settings_panel::is_clean_model_id("  "));
    assert!(!crate::settings_panel::is_clean_model_id("[object Object]"));
    assert!(!crate::settings_panel::is_clean_model_id(
        " [OBJECT object] "
    ));
    let friendly = crate::update_ui::friendly_update_check_error("HTTP 404: 没有这个路由");
    assert!(friendly.contains("当前后台 Core 版本偏旧"));
    assert!(friendly.contains("重启 Core"));
}

#[test]
fn api_contract_gate_alias_duplicate_field_hazard_proof() {
    #[derive(Debug, Deserialize)]
    struct AliasProbe {
        #[serde(default, alias = "id")]
        name: String,
    }

    let ok_name: AliasProbe = serde_json::from_str(r#"{"name":"worker-a"}"#).unwrap();
    assert_eq!(ok_name.name, "worker-a");
    let ok_id: AliasProbe = serde_json::from_str(r#"{"id":"worker-a"}"#).unwrap();
    assert_eq!(ok_id.name, "worker-a");

    // 反证：主字段与 #[serde(alias)] 同键并存必定触发 duplicate field
    let err = serde_json::from_str::<AliasProbe>(r#"{"name":"worker-a","id":"worker-a"}"#)
        .expect_err("coexisting canonical key and serde alias must fail deserialization");
    assert!(
        err.to_string().contains("duplicate field"),
        "expected duplicate field error, got: {err}"
    );
}

#[test]
fn api_contract_gate_verify_live_node_bundle_if_provided() {
    let Ok(bundle_path) = env::var("AGENT_SOUL_API_CONTRACT_BUNDLE") else {
        return;
    };
    let trimmed = bundle_path.trim();
    if trimmed.is_empty() {
        return;
    }

    let raw = fs::read_to_string(trimmed).unwrap_or_else(|e| {
        panic!("failed to read AGENT_SOUL_API_CONTRACT_BUNDLE ({trimmed}): {e}")
    });
    let bundle: ContractBundle = serde_json::from_str(&raw)
        .unwrap_or_else(|e| panic!("invalid contract bundle JSON ({trimmed}): {e}"));
    assert!(
        bundle.ok,
        "Node side contract sampling reported errors before Rust verification"
    );

    let mut failures = Vec::new();
    for sample in &bundle.samples {
        if let Err(err) = deserialize_by_model_name(&sample.rust_type, &sample.raw_json) {
            let preview: String = sample.raw_json.chars().take(240).collect();
            failures.push(format!(
                "[RAW] id={} route={} -> {} | body_head={}",
                sample.id, sample.route, err, preview
            ));
        }
        if let Some(ref null_json) = sample.null_stress_json {
            if let Err(err) = deserialize_by_model_name(&sample.rust_type, null_json) {
                failures.push(format!(
                    "[NULL_STRESS] id={} route={} -> {}",
                    sample.id, sample.route, err
                ));
            }
        }
    }

    assert!(
        failures.is_empty(),
        "Cross-language API contract deserialization failed ({} failures):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn api_contract_gate_aurabot_rust_v25_routes() {
    use crate::aurabot_ui::{
        AurabotLogEntry, AurabotPersonaView, AurabotPublicConfigView, AurabotRustStatus,
        AurabotSimulateResult, AurabotUsageSummaryView,
    };

    // 1. /api/aurabot/rust/status（纯 Rust 控制面，含顶层字段与嵌套 config/snowluma 回落）
    let status_json = r#"{
        "ok": true,
        "engine": "rust-v2.5",
        "version": "0.1.0",
        "enabled": true,
        "dryRun": false,
        "online": true,
        "mode": "standby",
        "gateway": "onebot",
        "botQq": "1000000001",
        "allowedGroupsCount": 2,
        "activeSessions": 3,
        "outboxDepth": 1,
        "snowlumaRunning": true,
        "snowlumaAttached": true,
        "titleFilterStats": { "blocked": 12, "allowedAt": 2, "cachedEntries": 8 },
        "usage": {
            "totalCalls": 15,
            "promptTokens": 12400,
            "completionTokens": 3100,
            "cachedTokens": 5000,
            "totalTokens": 15500,
            "totalCostUsd": 0.0185
        }
    }"#;
    let st: AurabotRustStatus =
        serde_json::from_str(status_json).expect("AurabotRustStatus contract");
    assert!(st.is_rust_engine());
    assert_eq!(st.outbox_depth, 1);
    assert_eq!(st.title_filter_stats.blocked, 12);

    // 2. /api/aurabot/rust/api/config（脱敏配置，物理不含明文密钥）
    let cfg_json = r#"{
        "enabled": true,
        "dryRun": false,
        "botQq": "1000000001",
        "ownerQq": "1000000002",
        "ownerName": "主人",
        "gateway": "snowluma",
        "allow": { "private": ["1000000002"], "groups": ["800000001"] },
        "onebot": { "httpUrl": "http://127.0.0.1:3002", "wsUrl": "ws://127.0.0.1:3003/", "accessTokenSet": true, "timeoutMs": 30000 },
        "snowluma": { "autoStart": true, "webuiPort": 5099, "webuiPasswordSet": true, "autoAttach": true, "httpTokenSet": true, "wsTokenSet": true },
        "compactionThreshold": 0.82,
        "group": { "engageSec": 0, "quietHours": [23, 7], "interjectChance": 0.02, "minRelevance": 0.92 },
        "titleFilter": { "enabled": true, "title": "鱼", "allAllowedGroups": true, "allowAt": true, "atCooldownSec": 300, "groupAtCooldownSec": 180 },
        "imageGen": { "enabled": true, "provider": "codex", "apiKeySet": true, "ownerOnly": false, "groupCooldownSec": 300 }
    }"#;
    let pub_cfg: AurabotPublicConfigView =
        serde_json::from_str(cfg_json).expect("AurabotPublicConfigView contract");
    assert!(pub_cfg.onebot.access_token_set);
    assert_eq!(pub_cfg.group.engage_sec, 0);
    assert_eq!(pub_cfg.title_filter.at_cooldown_sec, 300);
    assert_eq!(pub_cfg.image_gen.group_cooldown_sec, 300);

    // 3. /api/aurabot/rust/api/simulate
    let sim_json = r#"{
        "ok": true,
        "groupId": "800000001",
        "relevance": 0.75,
        "reply": true,
        "mode": "must",
        "reason": "被 @",
        "cleanedReplyPreview": "晚上好呀"
    }"#;
    let sim: AurabotSimulateResult =
        serde_json::from_str(sim_json).expect("AurabotSimulateResult contract");
    assert!(sim.reply);
    assert_eq!(sim.cleaned_reply_preview.as_deref(), Some("晚上好呀"));

    // 4. /api/aurabot/rust/api/personas, /logs, /usage
    let personas: Vec<AurabotPersonaView> = serde_json::from_str(
        r#"[{"id":"assistant","name":"小鲸","tags":["温和"],"body":"我是小鲸","chars":4}]"#,
    )
    .expect("AurabotPersonaView contract");
    assert_eq!(personas.len(), 1);

    let logs: Vec<AurabotLogEntry> = serde_json::from_str(
        r#"[{"id":1,"chatId":"group:800000001","senderId":"1000000002","senderName":"主人","role":"user","content":"你好","createdAtMs":1700000000000}]"#,
    )
    .expect("AurabotLogEntry contract");
    assert_eq!(logs[0].sender_name, "主人");

    let usage: AurabotUsageSummaryView = serde_json::from_str(
        r#"{"totalCalls":5,"promptTokens":2000,"completionTokens":500,"cachedTokens":800,"totalTokens":2500,"totalCostUsd":0.004}"#,
    )
    .expect("AurabotUsageSummaryView contract");
    assert_eq!(usage.total_tokens, 2500);

    // 5. 纯 Rust 路由守门：严禁 src/api.rs 残留任何遗留 "/aurabot/api/" URL
    let api_src = load_all_api_sources();
    assert!(
        !api_src.contains("\"/aurabot/api/"),
        "src/api.rs must contain ZERO legacy /aurabot/api/* URLs"
    );
    for required_route in [
        "/api/aurabot/rust/status",
        "/api/aurabot/rust/api/config",
        "/api/aurabot/rust/api/personas",
        "/api/aurabot/rust/api/groups/policy",
        "/api/aurabot/rust/api/title-filter",
        "/api/aurabot/rust/api/simulate",
        "/api/aurabot/rust/api/logs",
        "/api/aurabot/rust/api/usage",
        "/api/aurabot/rust/api/backup",
        "/api/aurabot/rust/api/stickers",
        "/api/aurabot/rust/api/modules",
        "/api/aurabot/rust/api/modules/reload",
        "/api/aurabot/rust/api/snowluma/",
        "/api/aurabot/rust/api/test-send",
        "/api/aurabot/rust/api/tts/test",
    ] {
        assert!(
            api_src.contains(required_route),
            "src/api.rs missing required pure-Rust route: {required_route}"
        );
    }

    // 6. Status 嵌套 config/snowluma 回落解析、Usage 分窗解析、Stickers/Modules 解析
    let nested_status_val: serde_json::Value = serde_json::from_str(
        r#"{
            "ok": true,
            "available": true,
            "status": {
                "version": "0.2.0",
                "online": true,
                "outboxQueued": 3,
                "snowluma": { "running": true, "attached": true },
                "titleFilter": { "stats": { "blocked": 9, "allowedAt": 1, "cachedEntries": 4 } },
                "config": {
                    "enabled": true,
                    "dryRun": false,
                    "gateway": "snowluma",
                    "botQq": "1000000099",
                    "allow": { "groups": ["8001", "8002", "8003"] }
                }
            }
        }"#,
    )
    .unwrap();
    let parsed_nested = crate::events_panel::parse_aurabot_rust_status_value(&nested_status_val)
        .expect("parse nested status");
    assert_eq!(parsed_nested.bot_qq, "1000000099");
    assert_eq!(parsed_nested.gateway, "snowluma");
    assert_eq!(parsed_nested.allowed_groups_count, 3);
    assert!(parsed_nested.enabled);
    assert!(!parsed_nested.dry_run);
    assert_eq!(parsed_nested.outbox_depth, 3);
    assert_eq!(parsed_nested.title_filter_stats.blocked, 9);
    assert!(parsed_nested.snowluma_running && parsed_nested.snowluma_attached);

    let usage_windowed_val: serde_json::Value = serde_json::from_str(
        r#"{
            "ok": true,
            "today": { "totalCalls": 2, "totalTokens": 900, "totalCostUsd": 0.001 },
            "last7d": { "totalCalls": 14, "totalTokens": 12800, "totalCostUsd": 0.021 },
            "last30d": { "totalCalls": 33, "totalTokens": 31000, "totalCostUsd": 0.052 }
        }"#,
    )
    .unwrap();
    let u_win = crate::events_panel::parse_aurabot_rust_usage_value(&usage_windowed_val)
        .expect("parse windowed usage");
    assert_eq!(u_win.effective_today().total_tokens, 900);
    assert_eq!(u_win.effective_7d().total_tokens, 12800);
    assert_eq!(u_win.effective_30d().total_tokens, 31000);

    let usage_summary_only_val: serde_json::Value = serde_json::from_str(
        r#"{"ok": true, "summary": { "totalCalls": 7, "totalTokens": 4200, "totalCostUsd": 0.006 }}"#,
    )
    .unwrap();
    let u_fb = crate::events_panel::parse_aurabot_rust_usage_value(&usage_summary_only_val)
        .expect("parse summary fallback usage");
    assert_eq!(u_fb.effective_today().total_tokens, 4200);
    assert_eq!(u_fb.effective_7d().total_tokens, 4200);
    assert_eq!(u_fb.effective_30d().total_tokens, 4200);

    let stickers_val: serde_json::Value = serde_json::from_str(
        r#"{"ok":true,"stickers":[{"id":"s1","name":"猫猫点赞","tags":["开心","点赞"],"useCount":11}]}"#,
    )
    .unwrap();
    let stickers = crate::events_panel::parse_aurabot_stickers_value(&stickers_val);
    assert_eq!(stickers.len(), 1);
    assert_eq!(stickers[0].name, "猫猫点赞");
    assert_eq!(stickers[0].use_count, 11);

    let modules_val: serde_json::Value = serde_json::from_str(
        r#"{"ok":true,"modules":[{"id":"voice","name":"语音合成","description":"BreezeBlue/HTTP","enabled":true,"builtin":true}]}"#,
    )
    .unwrap();
    let modules = crate::events_panel::parse_aurabot_modules_value(&modules_val);
    assert_eq!(modules.len(), 1);
    assert_eq!(modules[0].id, "voice");
    assert!(modules[0].enabled);

    // 7. BreezeBlue 三语配置 + Simulate 请求/响应 + aurabot.engine 严格对齐 rust|auto
    let voice_cfg: AurabotPublicConfigView = serde_json::from_str(
        r#"{
            "voice": {
                "engine": "breeze",
                "breezeVoiceId": "zh-v1",
                "breezeVoiceIdEn": "en-v1",
                "breezeVoiceIdJa": "ja-v1",
                "breezeKeyFile": "C:\\keys\\breeze.key"
            }
        }"#,
    )
    .expect("BreezeBlue trilingual voice config contract");
    assert_eq!(voice_cfg.voice.breeze_voice_id_en, "en-v1");
    assert_eq!(voice_cfg.voice.breeze_voice_id_ja, "ja-v1");
    assert_eq!(voice_cfg.voice.breeze_key_file, r"C:\keys\breeze.key");
    let voice_patch = voice_cfg.to_panel_patch_json();
    assert_eq!(voice_patch["voice"]["breezeVoiceIdEn"], "en-v1");
    assert_eq!(voice_patch["voice"]["breezeVoiceIdJa"], "ja-v1");
    assert_eq!(voice_patch["voice"]["breezeKeyFile"], r"C:\keys\breeze.key");

    let sim_req = crate::aurabot_ui::AurabotSimulateRequest {
        scene: "group".to_string(),
        group_id: "800000001".to_string(),
        user_id: "200000001".to_string(),
        text: "你好".to_string(),
        mentioned: true,
        replied_to_bot: false,
        from_owner: false,
        hour: 15,
        sample_reply: Some("回复测试".to_string()),
        sender_name: "测试员".to_string(),
        sender_title: "鱼".to_string(),
        is_group: true,
    };
    let sim_req_val = serde_json::to_value(&sim_req).unwrap();
    assert_eq!(sim_req_val["scene"], "group");
    assert_eq!(sim_req_val["isGroup"], true);
    assert_eq!(sim_req_val["senderTitle"], "鱼");
    assert_eq!(sim_req_val["userId"], "200000001");

    let mech_default = crate::settings_panel::SoulMechanismsDraft::default();
    assert_eq!(mech_default.aurabot_engine, "rust");
    let mech_patch = mech_default.build_patch();
    assert_eq!(mech_patch["aurabot.engine"], "rust");
}

#[test]
fn api_contract_gate_codex_deck_v3_and_null_resilience() {
    // 1. 升级版 /api/team/overview（含 codexReady / codexTotal / codexRunning / codexSavedCny / codexPool）
    let team_ov_json = r#"{
        "ok": true,
        "generatedAt": "2026-12-16T08:45:00Z",
        "engines": { "swarmReady": true, "committeeReady": true, "codexReady": true },
        "summary": {
            "totalInstances": 3,
            "activeInstances": 2,
            "swarmCount": 1,
            "committeeCount": 1,
            "codexTotal": 2,
            "codexRunning": 1,
            "codexSavedCny": 4.25
        },
        "codexPool": {
            "available": true,
            "codexBinaryFound": true,
            "routingMode": "smart",
            "autoThresholdPct": 95,
            "officialQuota": { "primaryUsedPct": 38.0, "secondaryUsedPct": 19.5, "coolingDown": false },
            "deepseekPricing": {
                "tier": "offpeak",
                "window": "offpeak",
                "multiplier": 0.5,
                "label": "闲时 0.5x",
                "nextSwitchText": "3h后进早间高峰"
            },
            "totals": { "totalAgents": 2, "runningAgents": 1, "totalTokens": 28000, "totalCostCny": 0.08, "totalSavedCny": 4.25 }
        },
        "instances": [
            { "kind": "codex", "id": "cx-1", "title": "蓝方总师", "status": "running", "membersCount": 1, "workingCount": 1 }
        ]
    }"#;
    let ov: TeamOverviewResponse =
        serde_json::from_str(team_ov_json).expect("/api/team/overview with codex extension");
    assert!(ov.ok && ov.engines.codex_ready);
    assert_eq!(ov.summary.codex_total, 2);
    assert_eq!(ov.summary.codex_running, 1);
    assert!((ov.summary.codex_saved_cny - 4.25).abs() < 1e-6);
    assert!(ov.codex_pool.as_ref().is_some_and(|p| p.deepseek_pricing.is_offpeak()));

    // 2. /api/team/codex/overview 完整样本（含 insertions+added 共存不触发 duplicate field）
    let codex_ov_json = r#"{
        "ok": true,
        "generatedAt": "2026-12-16T08:45:00Z",
        "pool": {
            "available": true,
            "codexBinaryFound": true,
            "routingMode": "smart",
            "autoThresholdPct": 95,
            "officialCoolingDown": true,
            "officialExhaustedReason": "5h 额度达到阈值",
            "officialQuota": { "primaryUsedPct": 96.0, "secondaryUsedPct": 44.0, "coolingDown": true },
            "deepseekPricing": {
                "tier": "offpeak",
                "multiplier": 0.5,
                "label": "闲时 0.5x",
                "ratesPerMillionCny": { "cacheHit": 0.02, "cacheMiss": 1.0, "output": 4.0 }
            },
            "totals": { "totalAgents": 1, "runningAgents": 1, "totalTokens": 12000, "totalCostCny": 0.02, "totalSavedCny": 1.15 }
        },
        "rolePresets": [
            {
                "id": "architect",
                "name": "架构总师",
                "description": "第一性架构设计",
                "defaultProvider": "auto",
                "defaultPermission": "full",
                "defaultReasoning": "xhigh"
            }
        ],
        "agents": [
            {
                "id": "cx-1",
                "name": "蓝方总师",
                "rolePreset": "architect",
                "provider": "deepseek",
                "model": "deepseek-v4.1-flash",
                "reasoningEffort": "xhigh",
                "permissionPreset": "full",
                "cwd": "/workspace/agent-soul",
                "status": "running",
                "phase": "tool:rg",
                "sessionId": "11111111-2222-3333-4444-555555555555",
                "startedAt": 1765845000000,
                "finishedAt": null,
                "durationMs": 32000,
                "stallWarning": true,
                "stallSeconds": 94,
                "budgetExceeded": false,
                "tokens": { "input": 10000, "cachedInput": 8500, "output": 2000, "total": 12000 },
                "tokPerSec": 48.2,
                "cacheHitPct": 85.0,
                "costCny": 0.02,
                "savedCny": 1.15,
                "lastMessage": "已定位竞态根因",
                "outputTail": "checking...",
                "timeline": [{ "at": 1765845001234, "kind": "tool", "title": "rg", "detail": "ok" }],
                "diffSummary": {
                    "isRepo": true,
                    "branch": "main",
                    "changedFiles": 1,
                    "insertions": 12,
                    "deletions": 3,
                    "totalAdded": 12,
                    "totalDeleted": 3,
                    "files": [{ "path": "src/a.rs", "status": "M", "insertions": 12, "deletions": 3, "added": 12, "deleted": 3, "binary": false }]
                },
                "pipelineId": "pipe-1",
                "councilId": "council-1"
            }
        ],
        "activePipelines": [
            {
                "id": "pipe-1",
                "preset": "build_audit_fix",
                "goal": "群聊融合",
                "status": "running",
                "currentStageIdx": 0,
                "stages": [{ "id": "s1", "name": "实现", "rolePreset": "coder", "status": "running", "agentId": "cx-1" }]
            }
        ]
    }"#;
    let codex_ov: CodexDeckOverviewResponse =
        serde_json::from_str(codex_ov_json).expect("/api/team/codex/overview contract parse");
    assert!(codex_ov.ok && codex_ov.agents.len() == 1);
    assert!(codex_ov.agents[0].stall_warning.is_some());
    assert_eq!(codex_ov.agents[0].diff_summary.as_ref().unwrap().files[0].insertions, 12);
    assert_eq!(codex_ov.effective_pipelines().len(), 1);

    // 3. 显式 null 极端压力测试（全部可选与基础字段均传 null）
    let codex_null_stress = r#"{
        "ok": true,
        "generatedAt": null,
        "pool": {
            "available": null,
            "codexBinaryFound": null,
            "routingMode": null,
            "autoThresholdPct": null,
            "officialQuota": { "primaryUsedPct": null, "secondaryUsedPct": null, "coolingDown": null },
            "deepseekPricing": { "tier": null, "multiplier": null, "label": null },
            "totals": { "totalAgents": null, "runningAgents": null, "totalCostCny": null, "totalSavedCny": null }
        },
        "rolePresets": null,
        "agents": [
            {
                "id": "cx-null",
                "name": null,
                "rolePreset": null,
                "provider": null,
                "model": null,
                "status": null,
                "phase": null,
                "stallWarning": false,
                "stallSeconds": null,
                "budgetExceeded": null,
                "tokens": null,
                "tokPerSec": null,
                "cacheHitPct": null,
                "costCny": null,
                "savedCny": null,
                "lastMessage": null,
                "outputTail": null,
                "timeline": null,
                "diffSummary": null
            }
        ],
        "activePipelines": null,
        "error": null
    }"#;
    let parsed_null: CodexDeckOverviewResponse =
        serde_json::from_str(codex_null_stress).expect("/api/team/codex/overview null resilience");
    assert!(parsed_null.ok && parsed_null.agents.len() == 1);
    assert!(parsed_null.agents[0].stall_warning.is_none());

    // 2. GET /api/team/codex/overview 真实后端契约（含 pipelines Object Map + used5hPct/providers 冷却 + currentStageIndex/title）
    let codex_ov: CodexDeckOverviewResponse = serde_json::from_str(
        r#"{
          "ok": true,
          "generatedAt": "2026-12-16T08:40:00Z",
          "pool": {
            "available": true,
            "codexBinaryFound": true,
            "routingMode": "smart",
            "autoThresholdPct": 98,
            "providers": {
              "official": { "configured": true, "available": true, "coolingDown": true, "cooldownReason": "5h 额度达到 98%" },
              "ssll": { "configured": true, "available": true, "coolingDown": false },
              "deepseek": { "configured": true, "available": true, "coolingDown": false }
            },
            "officialQuota": { "used5hPct": 42.5, "used7dPct": 68.0, "cooldownUntil": "2026-12-16T09:00:00Z", "cooldownReason": "limit" },
            "deepseekPricing": { "tier": "offpeak", "multiplier": 0.5, "label": "闲时 0.5x" },
            "totals": { "totalAgents": 2, "runningAgents": 1, "totalTokens": 12000, "totalCostCny": 0.08, "totalSavedCny": 1.35 }
          },
          "pipelines": {
            "build_audit_fix": { "id": "build_audit_fix", "name": "实现→红队审计→修复" },
            "research_build_verify": { "id": "research_build_verify", "name": "调研→实现→补测" }
          },
          "activePipelines": [
            {
              "id": "pipe-1",
              "preset": "build_audit_fix",
              "name": "实现与红队审计",
              "status": "running",
              "currentStageIndex": 1,
              "stages": [
                { "id": "s1", "title": "1/3 实现", "rolePreset": "coder", "status": "done", "agentId": "cx-1" },
                { "id": "s2", "title": "2/3 审计", "rolePreset": "auditor", "status": "running", "agentId": "cx-2" }
              ]
            }
          ],
          "agents": [
            {
              "id": "cx-1",
              "name": "蓝方·架构总师",
              "rolePreset": "architect",
              "provider": "official",
              "model": "gpt-5.3",
              "status": "running",
              "phase": "thinking",
              "stallWarning": true,
              "stallSeconds": 95,
              "tokens": { "input": 1000, "cachedInput": 800, "output": 200, "total": 1200 },
              "tokPerSec": 36.4,
              "cacheHitPct": 80.0,
              "costCny": 0.0,
              "savedCny": 0.55
            }
          ]
        }"#,
    )
    .expect("CodexDeckOverviewResponse real backend contract");
    assert!(codex_ov.ok);
    assert_eq!(codex_ov.pool.official_quota.primary_used_pct, Some(42.5));
    assert_eq!(codex_ov.pool.official_quota.secondary_used_pct, Some(68.0));
    assert!(codex_ov.pool.is_official_cooling_down());
    assert_eq!(codex_ov.effective_pipelines().len(), 1);
    assert_eq!(codex_ov.effective_pipelines()[0].current_stage_idx, 1);
    assert_eq!(codex_ov.effective_pipelines()[0].goal, "实现与红队审计");
    assert_eq!(codex_ov.effective_pipelines()[0].stages[1].name, "2/3 审计");
    assert!(codex_ov.agents[0].stall_warning.is_some());

    // 4. Diff / Sessions / Report / Action 响应契约（1:1 真实后端嵌套 fileDiff & removed 字段）
    let diff_res: CodexDiffResponse = serde_json::from_str(
        r#"{"ok":true,"agentId":"cx-1","summary":{"isRepo":true,"branch":"v4main","changedFiles":1,"insertions":5,"deletions":2,"files":[{"path":"src/x.rs","status":"M","insertions":5,"deletions":2}]},"fileDiff":{"ok":true,"repoRoot":"/workspace/agent-soul","file":"src/x.rs","diff":"@@ -1 +1 @@\n-old\n+new","truncated":false},"error":null}"#,
    )
    .expect("CodexDiffResponse real nested fileDiff contract");
    assert!(diff_res.ok && diff_res.effective_files().len() == 1);
    assert!(diff_res.effective_diff_text().contains("+new"));

    let sess_res: CodexSessionsResponse = serde_json::from_str(
        r#"{"ok":true,"count":1,"sessions":[{"sessionId":"11111111-2222-3333-4444-555555555555","cwd":"/workspace/demo","model":"gpt-5.3","providerGuess":"official","firstPrompt":"hello","lastMessage":"done","totalTokens":4096,"updatedAt":1765845000000}],"error":null}"#,
    )
    .expect("CodexSessionsResponse contract");
    assert!(sess_res.ok && sess_res.sessions.len() == 1);

    let report_res: CodexReportResponse = serde_json::from_str(
        r##"{"ok":true,"markdown":"# Codex 战报\n- 累计省钱 ¥4.25","generatedAt":"2026-12-16T08:45:00Z","error":null}"##,
    )
    .expect("CodexReportResponse contract");
    assert!(report_res.ok && report_res.effective_markdown().contains("Codex 战报"));

    let act_res: CodexActionResponse = serde_json::from_str(
        r#"{"ok":true,"message":"已清理","removed":3,"agent":{"id":"cx-9","name":"test"},"pipeline":{"id":"pipe-9","preset":"build_audit_fix","name":"p"},"error":null}"#,
    )
    .expect("CodexActionResponse contract");
    assert!(act_res.ok && act_res.cleared == Some(3));
    assert_eq!(act_res.agent.as_ref().map(|a| a.id.as_str()), Some("cx-9"));
    assert_eq!(act_res.pipeline.as_ref().map(|p| p.id.as_str()), Some("pipe-9"));

    // 5. src/api.rs Codex 专家台路由完备性守门
    let api_src = load_all_api_sources();
    for required in [
        "/api/team/codex/overview",
        "/api/team/codex/pool",
        "/api/team/codex/spawn",
        "/api/team/codex/council",
        "/api/team/codex/pipeline",
        "/api/team/codex/clear",
        "/api/team/codex/sessions",
        "/api/team/codex/sessions/resume",
        "/api/team/codex/report",
        "/steer",
        "/switch-provider",
        "/stop",
        "/diff",
        "/api/team/soul/spawn",
    ] {
        assert!(
            api_src.contains(required),
            "src/api.rs missing required codex route fragment: {required}"
        );
    }
}

#[test]
fn api_contract_gate_v428_codex_messages_and_soul_team_spawn() {
    // 1. CodexAgentDto.messages 多轮结构（user / assistant / system + 数字时间戳/ID + 显式 null 抗性）
    let ov_with_messages: CodexDeckOverviewResponse = serde_json::from_str(
        r#"{
            "ok": true,
            "agents": [
                {
                    "id": "cx-multi-1",
                    "name": "蓝方总师",
                    "rolePreset": "architect",
                    "provider": "deepseek",
                    "model": "deepseek-v4.1-flash",
                    "status": "running",
                    "messages": [
                        {
                            "id": 101,
                            "role": "user",
                            "text": "请评估方案一的并发安全",
                            "at": 1765845001000,
                            "turnIndex": 1,
                            "provider": null,
                            "model": null
                        },
                        {
                            "id": "m-102",
                            "role": "assistant",
                            "text": "已定位两处锁顺序问题，建议统一按 ID 排序加锁。",
                            "at": "2026-12-16T08:50:12Z",
                            "turnIndex": 1,
                            "provider": "deepseek",
                            "model": "deepseek-v4.1-flash"
                        },
                        {
                            "id": "m-103",
                            "role": "system",
                            "text": "已切至官方池继续深挖",
                            "at": "2026-12-16T08:51:00Z",
                            "turnIndex": 2,
                            "provider": "official",
                            "model": "gpt-5.3"
                        }
                    ]
                },
                {
                    "id": "cx-null-msgs",
                    "messages": null
                }
            ]
        }"#,
    )
    .expect("CodexAgentDto.messages multi-turn contract parse");
    assert!(ov_with_messages.ok && ov_with_messages.agents.len() == 2);
    let msgs: &[CodexChatMessageDto] = &ov_with_messages.agents[0].messages;
    assert_eq!(msgs.len(), 3);
    assert_eq!(msgs[0].id, "101");
    assert_eq!(msgs[0].role, "user");
    assert_eq!(msgs[0].turn_index, 1);
    assert_eq!(msgs[1].role, "assistant");
    assert_eq!(msgs[1].provider, "deepseek");
    assert_eq!(msgs[2].role, "system");
    assert_eq!(msgs[2].turn_index, 2);
    assert!(ov_with_messages.agents[1].messages.is_empty());

    // 2. SoulTeamSpawnResponse 正常样本与显式 null 抗性
    let spawn_ok: SoulTeamSpawnResponse = serde_json::from_str(
        r#"{
            "ok": true,
            "swarmId": "sw-soul-01",
            "title": "Soul 架构协作群",
            "memberName": "架构总师",
            "host": "soul",
            "message": "已唤起 Soul 本体会话专家入群",
            "error": null
        }"#,
    )
    .expect("SoulTeamSpawnResponse normal contract parse");
    assert!(spawn_ok.ok);
    assert_eq!(spawn_ok.swarm_id, "sw-soul-01");
    assert_eq!(spawn_ok.title, "Soul 架构协作群");
    assert_eq!(spawn_ok.member_name, "架构总师");
    assert_eq!(spawn_ok.host, "soul");
    assert_eq!(
        spawn_ok.message.as_deref(),
        Some("已唤起 Soul 本体会话专家入群")
    );
    assert!(spawn_ok.error.is_none());

    let spawn_null: SoulTeamSpawnResponse = serde_json::from_str(
        r#"{"ok":null,"swarmId":null,"title":null,"memberName":null,"host":null,"message":null,"error":{"code":"BUSY","message":"队列满"}}"#,
    )
    .expect("SoulTeamSpawnResponse null stress parse");
    assert!(!spawn_null.ok);
    assert!(spawn_null.swarm_id.is_empty());
    assert!(spawn_null.error.as_deref().is_some_and(|e| e.contains("队列满")));

    // 3. DualBatchSpawnResponse 正常样本与显式 null 抗性
    let dual_ok: DualBatchSpawnResponse = serde_json::from_str(
        r#"{
            "ok": true,
            "swarmId": "sw-dual-01",
            "title": "双引擎架构联合作战群",
            "cliCount": 2,
            "soulCount": 2,
            "codexAgents": [
                {
                    "id": "cx-dual-1",
                    "name": "CLI-1",
                    "provider": "deepseek",
                    "status": "running",
                    "messages": [{ "id": "u1", "role": "user", "text": "评估架构", "turnIndex": 1 }]
                }
            ],
            "soulMembers": [{ "name": "soul-1", "role": "architect", "status": "working" }],
            "errors": [],
            "message": "已同时拉起 CLI + Soul 两批专家入群",
            "error": null
        }"#,
    )
    .expect("DualBatchSpawnResponse normal contract parse");
    assert!(dual_ok.ok);
    assert_eq!(dual_ok.swarm_id, "sw-dual-01");
    assert_eq!(dual_ok.cli_count, 2);
    assert_eq!(dual_ok.soul_count, 2);
    assert_eq!(dual_ok.codex_agents.len(), 1);
    assert!(dual_ok.codex_agents[0].is_active());
    assert_eq!(dual_ok.soul_members.len(), 1);
    assert!(dual_ok.errors.is_empty());

    let dual_null: DualBatchSpawnResponse = serde_json::from_str(
        r#"{"ok":null,"swarmId":null,"title":null,"cliCount":null,"soulCount":null,"codexAgents":null,"soulMembers":null,"errors":null,"message":null,"error":"并发上限已满"}"#,
    )
    .expect("DualBatchSpawnResponse null stress parse");
    assert!(!dual_null.ok && dual_null.error.as_deref() == Some("并发上限已满"));
    assert!(dual_null.errors.is_empty());

    // 3b. DualBatchSpawnResponse.errors 真实后端对象数组回归样本（防部分失败触发反序列化崩盘）
    let dual_partial_err: DualBatchSpawnResponse = serde_json::from_str(
        r#"{
            "ok": true,
            "swarmId": "sw-dual-partial",
            "title": "部分成功联合作战群",
            "cliCount": 0,
            "soulCount": 1,
            "codexAgents": [],
            "soulMembers": [{ "name": "soul-1", "role": "architect" }],
            "errors": [
                {"side":"cli","index":0,"rolePreset":"coder","code":"CLI_SPAWN_FAILED","error":"binary missing"},
                "plain warning string"
            ],
            "message": "部分拉起成功",
            "error": {"code":"PARTIAL_FAILURE","message":"1 个 CLI 席位未启动"}
        }"#,
    )
    .expect("DualBatchSpawnResponse structured errors array parse");
    assert!(dual_partial_err.ok);
    assert_eq!(dual_partial_err.errors.len(), 2);
    assert!(dual_partial_err.errors[0].contains("cli"));
    assert!(dual_partial_err.errors[0].contains("coder"));
    assert!(dual_partial_err.errors[0].contains("binary missing"));
    assert_eq!(dual_partial_err.errors[1], "plain warning string");
    assert!(dual_partial_err
        .error
        .as_deref()
        .is_some_and(|e| e.contains("CLI 席位未启动")));

    // 4. TeamInstanceItem.linkedCodexCount / lastMessagePreview 与 TeamInstanceDetailResponse.linkedCodexAgents / worker.lastMessage
    let list_with_preview: TeamInstancesResponse = serde_json::from_str(
        r#"{
            "ok": true,
            "count": 1,
            "instances": [{
                "kind": "swarm",
                "id": "sw-dual-01",
                "title": "双引擎架构联合作战群",
                "status": "running",
                "membersCount": 2,
                "workingCount": 1,
                "linkedCodexCount": 2,
                "lastMessagePreview": "CLI 侧已提交初步方案"
            }]
        }"#,
    )
    .expect("TeamInstancesResponse with linkedCodexCount & lastMessagePreview");
    assert_eq!(list_with_preview.instances[0].linked_codex_count, 2);
    assert_eq!(
        list_with_preview.instances[0].last_message_preview,
        "CLI 侧已提交初步方案"
    );

    let detail_with_linked: TeamInstanceDetailResponse = serde_json::from_str(
        r#"{
            "ok": true,
            "kind": "swarm",
            "id": "sw-dual-01",
            "title": "双引擎架构联合作战群",
            "status": "running",
            "workers": [{
                "name": "soul-1",
                "role": "architect",
                "host": "soul",
                "status": "working",
                "lastMessage": "已同步书房架构笔记",
                "lastMessageAt": "2026-12-16T08:55:00Z"
            }],
            "linkedCodexAgents": [{
                "id": "cx-dual-1",
                "name": "CLI-1",
                "provider": "official",
                "status": "running",
                "messages": [{ "id": "m1", "role": "assistant", "text": "已完成接口核对", "turnIndex": 1 }]
            }]
        }"#,
    )
    .expect("TeamInstanceDetailResponse with linkedCodexAgents");
    assert_eq!(detail_with_linked.linked_codex_agents.len(), 1);
    assert!(detail_with_linked.linked_codex_agents[0].is_active());
    assert_eq!(detail_with_linked.linked_codex_agents[0].messages.len(), 1);
    assert_eq!(
        detail_with_linked.workers[0].last_message,
        "已同步书房架构笔记"
    );
    assert_eq!(
        detail_with_linked.workers[0].last_message_at,
        "2026-12-16T08:55:00Z"
    );

    // 5. 路由守门：确保 src/api.rs 已接通 POST /api/team/soul/spawn、POST /api/team/dual-spawn 与 targetCodexId
    let api_src = load_all_api_sources();
    for required in ["/api/team/soul/spawn", "/api/team/dual-spawn", "targetCodexId"] {
        assert!(
            api_src.contains(required),
            "src/api.rs must contain {required}"
        );
    }
}

#[test]
fn v450_swarm_v2_real_backend_contracts_parse_cleanly() {
    // P0-1: POST /api/team/instances/swarm/:id/knock —— 真实后端 woke 为对象数组 [{ name, trigger, ok, delivered }]
    let knock_real: SwarmKnockResponse = serde_json::from_str(
        r#"{
            "ok": true,
            "swarmId": "sw_v450_01",
            "mode": "multi",
            "targets": ["alice", "bob"],
            "woke": [
                { "name": "alice", "trigger": "mention", "ok": true, "delivered": true },
                { "name": "bob", "trigger": "mention", "ok": true, "delivered": false }
            ],
            "entry": { "seq": 12, "channel": "main", "agent": "coordinator", "text": "@alice @bob 请同步进度" }
        }"#,
    )
    .expect("SwarmKnockResponse real backend object-array woke");
    assert!(knock_real.ok);
    assert_eq!(knock_real.woke, vec!["alice", "bob"]);
    assert_eq!(knock_real.targets, vec!["alice", "bob"]);

    // 兼容旧版字符串数组 & null 抗性
    let knock_legacy: SwarmKnockResponse = serde_json::from_str(
        r#"{ "ok": true, "targets": null, "woke": ["alice", { "memberName": "carol" }, ""] }"#,
    )
    .expect("SwarmKnockResponse legacy string + mixed woke");
    assert!(knock_legacy.targets.is_empty());
    assert_eq!(knock_legacy.woke, vec!["alice", "carol"]);

    // P0-2: POST /api/team/instances/swarm/:id/members/:name/model —— 真实后端 member 为完整对象 + contextPreserved + currentModel
    let switch_real: SwarmMemberModelSwitchResponse = serde_json::from_str(
        r#"{
            "ok": true,
            "swarmId": "sw_v450_01",
            "contextPreserved": true,
            "sessionId": "swarm-sw_v450_01-alice",
            "previousModel": "deepseek/deepseek-chat",
            "currentModel": "ssll/deepseek-v4.1-flash",
            "member": {
                "name": "alice",
                "role": "author",
                "host": "soul",
                "provider": "ssll",
                "model": "deepseek-v4.1-flash",
                "modelPool": "ssll",
                "status": "working"
            }
        }"#,
    )
    .expect("SwarmMemberModelSwitchResponse real backend object member");
    assert!(switch_real.ok);
    assert_eq!(switch_real.effective_member_name(), Some("alice"));
    assert_eq!(switch_real.effective_model(), Some("ssll/deepseek-v4.1-flash"));
    assert!(switch_real.effective_preserved_context());

    // 双键共存无 duplicate field 冲突 + 字符串兼容
    let switch_dual: SwarmMemberModelSwitchResponse = serde_json::from_str(
        r#"{
            "ok": true,
            "member": "bob",
            "model": "deepseek-chat",
            "currentModel": "deepseek/deepseek-v4.1",
            "preservedContext": false,
            "contextPreserved": true
        }"#,
    )
    .expect("SwarmMemberModelSwitchResponse dual-key coexistence");
    assert_eq!(switch_dual.effective_member_name(), Some("bob"));
    assert_eq!(switch_dual.effective_model(), Some("deepseek/deepseek-v4.1"));
    assert!(switch_dual.effective_preserved_context());

    // P0-3: POST /api/team/instances/swarm/:id/members/:name/seat —— 真实后端 member 为对象且无顶层 status/away
    let seat_away: SwarmMemberSeatResponse = serde_json::from_str(
        r#"{
            "ok": true,
            "swarmId": "sw_v450_01",
            "action": "away",
            "member": {
                "name": "verifier",
                "status": "stopped",
                "away": true,
                "readOnly": true
            }
        }"#,
    )
    .expect("SwarmMemberSeatResponse real backend away payload");
    assert!(seat_away.ok);
    assert_eq!(seat_away.effective_member_name(), Some("verifier"));
    assert_eq!(seat_away.effective_status(), Some("stopped"));
    assert!(seat_away.effective_away());

    let seat_return: SwarmMemberSeatResponse = serde_json::from_str(
        r#"{
            "ok": true,
            "swarmId": "sw_v450_01",
            "action": "wake",
            "member": {
                "name": "verifier",
                "status": "waiting",
                "away": false
            },
            "knockResult": { "ok": true, "woke": [{ "name": "verifier", "ok": true }] }
        }"#,
    )
    .expect("SwarmMemberSeatResponse real backend wake payload");
    assert_eq!(seat_return.effective_status(), Some("waiting"));
    assert!(!seat_return.effective_away());

    // P1-1: POST /api/team/instances/swarm/:id/stall-check —— 真实后端 boardSilentMs + reason + text + emitted 对象
    let stall_real: SwarmStallCheckResponse = serde_json::from_str(
        r#"{
            "ok": true,
            "swarmId": "sw_v450_01",
            "stalled": true,
            "deduped": false,
            "coordinator": "coordinator",
            "reason": "成员 @alice 处于 working 静默超时 (185s >= 120s)",
            "text": "@coordinator [stall] 蜂群静默超时破僵告警：成员 @alice 处于 working 静默超时",
            "boardSilentMs": 185000,
            "emitted": { "ok": true, "entry": { "seq": 19 } }
        }"#,
    )
    .expect("SwarmStallCheckResponse real backend stalled payload");
    assert!(stall_real.ok);
    assert!(stall_real.stalled);
    assert_eq!(stall_real.effective_idle_ms(), 185000);
    assert!(stall_real.is_alerted());
    assert!(!stall_real.deduped);
    assert!(stall_real
        .effective_message()
        .is_some_and(|m| m.contains("185s")));

    // 去重窗口返回 + 正常活跃无停滞返回
    let stall_ok: SwarmStallCheckResponse = serde_json::from_str(
        r#"{ "ok": true, "swarmId": "sw_v450_01", "stalled": false, "boardSilentMs": 4200, "reason": "no_active_members" }"#,
    )
    .expect("SwarmStallCheckResponse non-stalled payload");
    assert!(!stall_ok.stalled);
    assert_eq!(stall_ok.effective_idle_ms(), 4200);
    assert!(!stall_ok.is_alerted());
    assert_eq!(stall_ok.effective_message(), Some("no_active_members"));
}

fn load_all_api_sources() -> String {
    [
        include_str!("api/mod.rs"),
        include_str!("api/client.rs"),
        include_str!("api/echo.rs"),
        include_str!("api/aurabot.rs"),
        include_str!("api/presence.rs"),
        include_str!("api/theme.rs"),
        include_str!("api/team.rs"),
        include_str!("api/onechat.rs"),
        include_str!("api/live2d.rs"),
    ]
    .join("\n")
}
