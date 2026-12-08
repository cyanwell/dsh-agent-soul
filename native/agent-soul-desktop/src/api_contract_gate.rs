//! 跨语言（Node HTTP ↔ Rust `models.rs`）API 契约自动化测试门禁。
//!
//! 职责：
//! 1. **离线常态回归（`cargo test` 默认必跑）**：用包含非空列表元素与显式 `null` 可选字段的样本
//!    校验核心 `models.rs` 响应类型，禁止空数组 `[]` 假绿；同时反证 `#[serde(alias = "...")]`
//!    在双键并存时确实会触发 `duplicate field`，锁死跨语言回归守卫。
//! 2. **端到端真机契约联调（由 `node tools/verify-api-contract.mjs` 驱动）**：
//!    当环境变量 `AGENT_SOUL_API_CONTRACT_BUNDLE` 指向 Node 真实 HTTP Server 采样的 JSON 契约包时，
//!    逐条对服务端原始 JSON 响应及 `null` 抗性变体执行真实 `serde_json::from_str::<ExactModel>` 校验。

use crate::models::{
    AutonomyResponse, AvatarsListResponse, CleanupResponse, CommitteeGraphResponse,
    CommitteeOverviewResponse, ConfigViewResponse, EventsResponse, HarnessStatusResponse,
    HarnessesResponse, HealthResponse, LlmModelsResponse, LlmProvidersResponse, OrgansResponse,
    OutboxResponse, PairingStatusResponse, PluginSnapshotsResponse, PluginsViewResponse,
    QuestionsResponse, SessionFramesResponse, SessionsListResponse, SetupStatusResponse,
    StatusResponse, SwarmOverviewResponse, VitalsResponse, WakerResponse,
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
        other => Err(format!(
            "unregistered contract rustType '{other}' in api_contract_gate.rs"
        )),
    }
}

#[test]
fn api_contract_gate_offline_non_empty_and_null_resilience() {
    // 1. 非空会话列表 + 显式 null 可选字段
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

    // 2. 非空 Swarm 总览 + 显式 null 可选字段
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
    assert_eq!(parsed_swarm.swarms[0].id, "sw_contract_1");

    // 3. 非空委员会图谱 + 显式 null 嵌套块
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
}

#[test]
fn api_contract_gate_alias_duplicate_field_hazard_proof() {
    #[derive(Debug, Deserialize)]
    struct AliasProbe {
        #[serde(default, alias = "id")]
        name: String,
    }

    // 正证：仅含 name 或仅含 id 均可通过
    let ok_name: AliasProbe = serde_json::from_str(r#"{"name":"worker-a"}"#).unwrap();
    assert_eq!(ok_name.name, "worker-a");
    let ok_id: AliasProbe = serde_json::from_str(r#"{"id":"worker-a"}"#).unwrap();
    assert_eq!(ok_id.name, "worker-a");

    // 反证：同时包含 name 与 alias("id") 必然触发 duplicate field（正是 2.4.0 二次报错根因）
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
        // 普通 `cargo test` 模式下未传入 Node 实时契约包时直接放行（由 offline 测试兜底）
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
    assert!(
        bundle.samples.len() >= 20,
        "expected >= 20 live HTTP samples, got {}",
        bundle.samples.len()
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
