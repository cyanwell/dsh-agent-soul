// models/mod.rs — Domain-split DTOs (formerly monolithic models.rs)
//! Re-exports all domain DTO modules so `crate::models::*` stays stable.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

mod core;
pub use core::*;
mod echo;
pub use echo::*;
mod aurabot;
pub use aurabot::*;
mod presence;
pub use presence::*;
mod theme;
pub use theme::*;
mod team;
pub use team::*;
mod onechat;
pub use onechat::*;
mod live2d;
pub use live2d::*;


#[cfg(test)]
mod v160_model_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_turn_stream_event_parse_all_variants() {
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "start",
                "sessionId": "s_abc",
                "maxSteps": 120,
                "continueTurn": false
            })),
            Some(TurnStreamEvent::Start {
                session_id: "s_abc".into(),
                max_steps: Some(120),
                continue_turn: false,
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "step",
                "step": 2,
                "maxSteps": 0,
                "unlimited": true,
                "safetyCap": 500
            })),
            Some(TurnStreamEvent::Step {
                step: 2,
                max_steps: 0,
                unlimited: true,
                safety_cap: Some(500),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "delta",
                "type": "reasoning",
                "delta": "先分析上下文"
            })),
            Some(TurnStreamEvent::Delta {
                delta_type: "reasoning".into(),
                delta: "先分析上下文".into(),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "delta",
                "type": "text",
                "delta": "你好"
            })),
            Some(TurnStreamEvent::Delta {
                delta_type: "text".into(),
                delta: "你好".into(),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({"kind": "text", "text": "完整回答"})),
            Some(TurnStreamEvent::Text {
                text: "完整回答".into(),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "tool",
                "callId": "call_1",
                "name": "soul_echo_search",
                "args": {"q": "星系"},
                "parallel": true
            })),
            Some(TurnStreamEvent::Tool {
                call_id: Some("call_1".into()),
                name: "soul_echo_search".into(),
                args: json!({"q": "星系"}),
                parallel: true,
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "tool_result",
                "callId": "call_1",
                "name": "soul_echo_search",
                "ok": true,
                "content": "命中 3 条",
                "parallel": true,
                "durationMs": 42,
                "truncated": true,
                "fullLength": 9800,
                "outputRef": "out_ref_1"
            })),
            Some(TurnStreamEvent::ToolResult {
                call_id: Some("call_1".into()),
                name: "soul_echo_search".into(),
                ok: true,
                content: "命中 3 条".into(),
                parallel: true,
                duration_ms: Some(42),
                truncated: true,
                full_length: Some(9800),
                output_ref: Some("out_ref_1".into()),
                context_folded: None,
                pinned: None,
                preview_truncated: None,
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "context_compacted",
                "sessionId": "s_abc",
                "beforeChars": 82000,
                "afterChars": 24000,
                "savedChars": 58000,
                "reason": "watermark"
            })),
            Some(TurnStreamEvent::ContextCompacted {
                session_id: Some("s_abc".into()),
                before_chars: Some(82000),
                after_chars: Some(24000),
                saved_chars: Some(58000),
                reason: Some("watermark".into()),
                summary: None,
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "focus_update",
                "sessionId": "s_abc",
                "focus": "重构设计系统",
                "stage": "Wave 1",
                "detail": "WCAG 校验中"
            })),
            Some(TurnStreamEvent::FocusUpdate {
                session_id: Some("s_abc".into()),
                focus: "重构设计系统".into(),
                stage: Some("Wave 1".into()),
                detail: Some("WCAG 校验中".into()),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "steps_update",
                "sessionId": "s_abc",
                "currentStep": 1,
                "steps": [
                    {"id": "s1", "title": "统一色板", "status": "done"},
                    {"id": "s2", "title": "GL 液态玻璃", "status": "running"}
                ]
            })),
            Some(TurnStreamEvent::StepsUpdate {
                session_id: Some("s_abc".into()),
                current_step: Some(1),
                steps: vec![
                    PlanStepItem {
                        id: "s1".into(),
                        title: "统一色板".into(),
                        status: "done".into(),
                        detail: None
                    },
                    PlanStepItem {
                        id: "s2".into(),
                        title: "GL 液态玻璃".into(),
                        status: "running".into(),
                        detail: None
                    },
                ],
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "artifact_event",
                "sessionId": "s_abc",
                "action": "created",
                "artifact": {
                    "artifactId": "art_01",
                    "kind": "plan",
                    "title": "v2.2 实施计划",
                    "status": "pending_review",
                    "relPath": "docs/plan.md"
                }
            })),
            Some(TurnStreamEvent::ArtifactEvent {
                session_id: Some("s_abc".into()),
                artifact_id: "art_01".into(),
                action: "created".into(),
                kind: Some("plan".into()),
                title: Some("v2.2 实施计划".into()),
                status: Some("pending_review".into()),
                rel_path: Some("docs/plan.md".into()),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "steer_applied",
                "step": 3,
                "count": 2,
                "texts": ["改用只读检索", "简短回答"]
            })),
            Some(TurnStreamEvent::SteerApplied {
                count: 2,
                texts: vec!["改用只读检索".into(), "简短回答".into()],
                step: Some(3),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "step_warning",
                "step": 117,
                "maxSteps": 120,
                "remaining": 3,
                "message": "剩余 3 步"
            })),
            Some(TurnStreamEvent::StepWarning {
                step: 117,
                max_steps: Some(120),
                remaining: 3,
                message: Some("剩余 3 步".into()),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "step_limit",
                "step": 120,
                "maxSteps": 120,
                "canContinue": true,
                "message": "已到步数上限"
            })),
            Some(TurnStreamEvent::StepLimit {
                step: 120,
                max_steps: 120,
                can_continue: true,
                message: Some("已到步数上限".into()),
            })
        );
        // 真实后端 loop.mjs 的 echo_proactive_push（使用 type 而非 kind）
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "type": "echo_proactive_push",
                "sessionId": "s_abc",
                "topicShifted": false,
                "pushed": {
                    "nodeId": "w:101",
                    "ptr": "log:s_abc#seq=9",
                    "snippet": "主动联想原文",
                    "ephemeralWeight": 0.88
                }
            })),
            Some(TurnStreamEvent::HmmPush {
                ptr: "log:s_abc#seq=9".into(),
                snippet: "主动联想原文".into(),
                weight: 0.88,
                node_id: Some("w:101".into()),
                topic_shifted: false,
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "huanqi-break",
                "reason": "推理收敛重复",
                "chars": 2400
            })),
            Some(TurnStreamEvent::HuanqiBreak {
                reason: "推理收敛重复".into(),
                chars: Some(2400),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({"kind": "error", "message": "HTTP 402"})),
            Some(TurnStreamEvent::Error {
                message: "HTTP 402".into(),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "end",
                "sessionId": "s_abc",
                "steps": 4,
                "maxSteps": 120,
                "maxStepsReached": false,
                "canContinue": false,
                "aborted": false,
                "loopGuardTriggered": false
            })),
            Some(TurnStreamEvent::End {
                session_id: Some("s_abc".into()),
                steps: Some(4),
                max_steps: Some(120),
                max_steps_reached: false,
                can_continue: false,
                aborted: false,
                loop_guard_triggered: false,
            })
        );
    }

    #[test]
    fn test_v160_all_backend_contracts_deserialize() {
        // 1. Sessions & Frames & Prompt & Steer & Abort
        let sess: SessionsListResponse = serde_json::from_str(
            r#"{"sessions":[{"id":"s_1234","cwd":"workspace","createdAt":1764720000123,"mtime":1764720000456.75,"bytes":4096}]}"#,
        )
        .unwrap();
        assert_eq!(sess.sessions.len(), 1);
        assert_eq!(sess.sessions[0].id, "s_1234");

        let frames: SessionFramesResponse = serde_json::from_str(
            r#"{"header":{"id":"s_1234","type":"session","seq":0},"frames":[{"seq":1,"t":1764720001000,"type":"user","text":"你好"},{"seq":2,"t":1764720002000,"type":"assistant","text":"收到","reasoning":"思考"}],"tail":50,"engine":"rust"}"#,
        )
        .unwrap();
        assert_eq!(frames.frames.len(), 2);
        assert_eq!(frames.frames[0].content_text(), "你好");

        let prompt: PromptPreviewResponse = serde_json::from_str(
            r#"{"ok":true,"sessionId":"s_1234","chars":3200,"head":"你是一个持续存在的 agent。"}"#,
        )
        .unwrap();
        assert!(prompt.ok && prompt.chars == 3200);

        let steer: HarnessSteerResponse = serde_json::from_str(
            r#"{"ok":true,"mode":"injected","sessionId":"s_1234","steerId":"steer_1","queueDepth":1}"#,
        )
        .unwrap();
        assert!(steer.ok && steer.mode.as_deref() == Some("injected"));

        let abort: HarnessAbortResponse = serde_json::from_str(
            r#"{"ok":true,"active":true,"aborted":true,"sessionId":"s_1234","reason":"user_aborted"}"#,
        )
        .unwrap();
        assert!(abort.ok && abort.aborted);

        // 2. Events / Outbox / Questions / Waker / Aurabot
        let events: EventsResponse = serde_json::from_str(
            r#"{"bus":{"emitted":10},"scheduler":{"ticks":5},"recent":[],"ingress":{"port":"events-ingress-core","v":1,"mode":"off","ready":false,"enabled":false,"connected":false,"dedupCount":0,"events":{"count":1,"total":1,"items":[{"seq":1,"event_id":"ev_123","source":"onebot","type":"message","chatId":"group:100","raw_ptr":"onebot:ws#1"}]}}}"#,
        )
        .unwrap();
        assert_eq!(
            events
                .ingress
                .as_ref()
                .unwrap()
                .events
                .as_ref()
                .unwrap()
                .items
                .len(),
            1
        );

        let outbox: OutboxResponse = serde_json::from_str(
            r#"{"port":"outbox-core","v":1,"mode":"off","egressMode":"off","configured":false,"closed":false,"tokenSet":false,"actions":["send_group_msg"],"stats":{"sent":0,"deduped":0,"failed":0},"recent":[]}"#,
        )
        .unwrap();
        assert_eq!(outbox.actions.len(), 1);

        let qs: QuestionsResponse = serde_json::from_str(
            r#"{"ok":true,"open":[{"id":"q-1","sessionId":"s_1","question":"继续吗？","options":["是","否"],"urgency":"block","status":"open","delivered":true}],"answered":[]}"#,
        )
        .unwrap();
        assert!(qs.ok && qs.open.len() == 1 && qs.open[0].urgency == "block");

        let waker: WakerResponse = serde_json::from_str(
            r#"{"ok":true,"badge":1,"total":2,"counts":{"act":1,"done":1,"audit":0,"auto":0,"blocked":0},"views":{"act":[{"key":"k1","title":"待拍板","tier":"decide","stage":"pending"}],"done":[],"audit":[],"auto":[],"blocked":[]}}"#,
        )
        .unwrap();
        assert!(waker.ok && waker.views.act.len() == 1);

        let ab: AurabotStatusResponse = serde_json::from_str(
            r#"{"ok":true,"builtin":true,"state":"mounted","ready":true,"mode":"native","reason":"Aurabot 已挂载并运行中","error":""}"#,
        )
        .unwrap();
        assert!(ab.ok && ab.ready && ab.mode.as_deref() == Some("native"));

        // 3. Config / LLM / Setup / Pairing
        let cfg_view: ConfigViewResponse = serde_json::from_str(
            r#"{"ok":true,"exists":true,"groups":[{"id":"llm","name":"模型接入","fields":[{"key":"llm.apiKey","label":"API Key","type":"secret","hasKey":true,"keySource":"dpapi:deepseek-official","display":"已配置"}]}],"stats":{"total":1,"changed":0,"env":0,"restart":1,"unwired":0}}"#,
        )
        .unwrap();
        assert!(cfg_view.ok && cfg_view.groups[0].fields[0].has_key == Some(true));

        let cfg_save: ConfigSaveResponse = serde_json::from_str(
            r#"{"ok":true,"written":true,"changed":[{"key":"llm.model","label":"模型名","before":"a","after":"b","restart":true}],"restartRequired":[],"readBack":{"checked":1,"match":true}}"#,
        )
        .unwrap();
        assert!(cfg_save.ok && cfg_save.written && cfg_save.read_back.unwrap().matched);

        let provs: LlmProvidersResponse = serde_json::from_str(
            r#"{"ok":true,"activeProvider":"deepseek-official","activeModel":"deepseek-chat","providers":[{"id":"deepseek-official","name":"DeepSeek 官方","protocol":"openai","baseUrl":"https://api.deepseek.com","defaultModel":"deepseek-chat","models":["deepseek-chat","deepseek-reasoner"],"configured":true,"keyless":false,"active":true,"preset":true}]}"#,
        )
        .unwrap();
        assert!(provs.ok && provs.providers.len() == 1);

        let models: LlmModelsResponse = serde_json::from_str(
            r#"{"ok":true,"models":[{"id":"deepseek-chat","provider":"deepseek-official","protocol":"openai","model":"deepseek-chat","name":"DeepSeek Chat","configured":true,"inputModalities":["text"],"contextWindow":131072}]}"#,
        )
        .unwrap();
        assert!(models.ok && models.models[0].context_window == Some(131072));

        let setup: SetupStatusResponse = serde_json::from_str(
            r#"{"ok":true,"completed":true,"llm":{"configured":true,"keyless":false,"hasKey":true,"protocol":"openai"},"restartRequired":false,"v4Sessions":12,"host":{"connected":true,"hosts":[{"host":"dsh","caps":["agent"]}],"supported":[]},"dsh":{"enabled":true,"candidates":[]}}"#,
        )
        .unwrap();
        assert!(setup.ok && setup.completed && setup.v4_sessions == 12);

        let pairing: PairingStatusResponse = serde_json::from_str(
            r#"{"ok":true,"enabled":true,"started":true,"auth":"pair","port":7311,"urls":["http://127.0.0.1:7311"],"devices":[{"id":"dev1","label":"Phone","createdAt":"2026-12-03T00:00:00Z"}],"pendingCode":{"expiresAt":"2026-12-03T00:10:00Z","attemptsLeft":30}}"#,
        )
        .unwrap();
        assert!(pairing.ok && pairing.started && pairing.devices.len() == 1);

        let pair_code: PairingCodeResponse = serde_json::from_str(
            r#"{"ok":true,"code":"482910","expiresAt":"2026-12-03T00:10:00Z","ttlSec":600,"urls":["http://127.0.0.1:7311"]}"#,
        )
        .unwrap();
        assert!(pair_code.ok && pair_code.code.as_deref() == Some("482910"));

        // 4. ECHO Authority / Live / IndexSync / Doctor / Sentinel / Diary
        let auth_v: EchoAuthorityViewResponse = serde_json::from_str(
            r#"{"sync":{"configured":true,"enabled":true,"running":false,"stats":{"rounds":3,"imported":2}},"sources":{"available":true,"aligned":true,"rows":[{"sourceId":"s1","namespace":"main","state":"active","counts":{"words":1000,"summaries":20},"aligned":true}]},"issue":null}"#,
        )
        .unwrap();
        assert_eq!(auth_v.sources.as_ref().unwrap().aligned, Some(true));

        let idx_st: IndexSyncStatusResponse = serde_json::from_str(
            r#"{"ok":true,"enabled":true,"intervalMin":10,"running":false,"runs":2,"dbExists":true,"dbBytes":1048576,"writeLock":{"locked":false,"holder":null}}"#,
        )
        .unwrap();
        assert!(idx_st.ok && idx_st.db_exists);

        let doc: EchoDoctorResponse = serde_json::from_str(
            r#"{"ok":true,"cached":true,"ageMs":1200,"overall":"healthy","checks":[{"id":"c1","name":"FTS5","status":"ok","ok":true}]}"#,
        )
        .unwrap();
        assert!(doc.ok && doc.checks.len() == 1);

        let diary_list: DiaryListResponse = serde_json::from_str(
            r#"{"at":"2026-12-03T00:00:00Z","state":{"ok":true,"code":"OK"},"entries":[{"name":"2026-12-03.md","title":"今日记事","size":512,"mtime":1764720000123.5}]}"#,
        )
        .unwrap();
        assert!(diary_list.state.ok && diary_list.entries.len() == 1);

        // 5. Vitals / Organs / Autonomy / Diagnose / Cleanup / HuanqiPanel / Avatars / McpHub
        let vitals: VitalsResponse = serde_json::from_str(
            r#"{"ok":true,"uptimeSec":420,"memMB":96,"heapMB":42,"kernelRssMB":15.4,"kernelReady":true,"sessions":18,"openQuestions":1,"persona":{"chars":12000,"budget":80000}}"#,
        )
        .unwrap();
        assert!(vitals.ok && vitals.kernel_ready && vitals.open_questions == 1);

        let organs: OrgansResponse = serde_json::from_str(
            r#"{"at":"2026-12-03T00:00:00Z","organs":[{"name":"换气","key":"huanqi","value":"0 / 3","note":"平稳","level":"ok"}]}"#,
        )
        .unwrap();
        assert_eq!(organs.organs[0].display_value(), "0 / 3");

        let auto_st: AutonomyResponse = serde_json::from_str(
            r#"{"ok":true,"resolved":true,"phase":"idle","idleMinutes":4.5,"leadSource":"ledger:last-lead","targetSession":"s_1234"}"#,
        )
        .unwrap();
        assert!(auto_st.ok && auto_st.resolved);

        let diag_r: DiagnoseResponse = serde_json::from_str(
            r#"{"ok":true,"session":"s_1234","frames":120,"total":1,"byKind":{"spin":1},"items":[{"kind":"spin","from":10,"to":14,"door":["log:s_1234#seq=10"],"count":3,"why":"绕圈"}]}"#,
        )
        .unwrap();
        assert!(diag_r.ok && diag_r.items.len() == 1);

        let avatars: AvatarsListResponse = serde_json::from_str(
            r#"{"ok":true,"activeId":"default","stageMode":"live2d","avatars":[{"id":"default","name":"默认","kind":"layered-2d","builtin":true,"layers":{"base":"/api/avatars/asset/default/base.png"}}]}"#,
        )
        .unwrap();
        assert!(avatars.ok && avatars.avatars.len() == 1);

        // McpHub 同时测试成功(数字 error)与 503 失败(字符串 error)
        let mcp_ok: McpHubStatusResponse = serde_json::from_str(
            r#"{"ok":true,"total":2,"connected":1,"error":1,"disconnected":0,"totalTools":6,"servers":[{"id":"fs","name":"FS","transport":"stdio","enabled":true,"status":"connected","toolCount":6,"tools":[{"name":"read","registeredName":"mcp_fs__read"}]}]}"#,
        )
        .unwrap();
        assert!(mcp_ok.ok && mcp_ok.error_count() == 1 && mcp_ok.error_message().is_none());

        let mcp_err: McpHubStatusResponse =
            serde_json::from_str(r#"{"ok":false,"error":"MCP Client Hub 未挂载"}"#).unwrap();
        assert!(!mcp_err.ok && mcp_err.error_message() == Some("MCP Client Hub 未挂载"));
    }

    #[test]
    fn test_v160_qq_compact_and_federation_workspace_models() {
        let probe: QqProbeResponse = serde_json::from_str(
            r#"{"ok":true,"status":"ready","http":{"url":"http://127.0.0.1:3000","reachable":true,"statusCode":200,"latencyMs":12},"ws":{"url":"ws://127.0.0.1:3001","reachable":true,"latencyMs":4},"login":{"loggedIn":true,"userId":"10001","nickname":"DemoBot"},"hasToken":true,"tokenEnv":"AGENT_SOUL_ONEBOT_TOKEN","tokenSource":"config-env","configSource":"config.json","hint":"QQ 网关已完全就绪","nextAction":"ready"}"#,
        )
        .unwrap();
        assert!(probe.ok && probe.status == "ready");
        assert!(probe.login.as_ref().unwrap().logged_in);

        let conn: QqConnectResponse = serde_json::from_str(
            r#"{"ok":true,"connected":true,"status":"ready","steps":[{"id":"probe_gateway","ok":true,"status":"ready","detail":"探测通过"},{"id":"reconnect_ingress","ok":true,"reconnected":true,"detail":"已重连"}],"config":{"ingressMode":"direct-ws","wsUrl":"ws://127.0.0.1:3001","egressMode":"onebot-http","httpUrl":"http://127.0.0.1:3000","tokenEnv":"AGENT_SOUL_ONEBOT_TOKEN","hasToken":true,"aurabotEnabled":true,"aurabotRuntime":"native"},"nextAction":"connected","hint":"已打通"}"#,
        )
        .unwrap();
        assert!(conn.ok && conn.connected && conn.steps.len() == 2);

        let compact: HarnessCompactResponse = serde_json::from_str(
            r#"{"ok":true,"mode":"native","sessionId":"s_1","compacted":true,"summarySeq":20,"compactedFrames":16,"keptTailFrames":8,"beforeTokens":14000,"afterTokens":4200,"savedTokens":9800,"ptr":"log:s_1#seq=1..16"}"#,
        )
        .unwrap();
        assert!(compact.ok && compact.compacted && compact.saved_tokens == 9800);

        let ws: FederationWorkspacesResponse = serde_json::from_str(
            r#"{"ok":true,"hostWorkspaces":{"antigravity":{"host":"antigravity","workspace":"workspace/demo","projectId":"proj-1","defaultSessionId":"sess-1","autoHeal":true,"online":true}},"routes":[{"routeKey":"antigravity::workspace/demo","host":"antigravity","workspace":"workspace/demo","lastResolvedSessionId":"sess-1","healedCount":1}],"stats":{"totalDeliveries":3,"succeeded":2,"healed":1,"queuedOffline":1,"failed":0}}"#,
        )
        .unwrap();
        assert!(ws.ok && ws.host_workspaces.contains_key("antigravity") && ws.routes.len() == 1);

        let generic: GenericActionResponse =
            serde_json::from_str(r#"{"ok":true,"host":"antigravity","message":"已保存"}"#).unwrap();
        assert!(generic.ok && generic.host.as_deref() == Some("antigravity"));

        let deliver: FederationDeliverResponse = serde_json::from_str(
            r#"{"ok":true,"delivered":true,"host":"dsh","channel":"chat/send","healed":true,"healAction":"spawned-dsh-session","resolvedSessionId":"session-new-1","redacted":false}"#,
        )
        .unwrap();
        assert!(deliver.ok && deliver.delivered && deliver.healed);
    }
}


#[cfg(test)]
mod v200_model_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_v200_selectable_models_all_shapes_and_set_session_model() {
        // 1. 标准 v2.0.0 对象形态
        let std_resp: SelectableModelsResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "active": {"provider": "anthropic", "protocol": "anthropic", "model": "claude-sonnet-4-5", "reasoningEffort": "high"},
                "reasoningLevels": ["off", "low", "medium", "high", "max"],
                "providers": [{
                    "id": "anthropic",
                    "name": "Anthropic Claude",
                    "protocol": "anthropic",
                    "configured": true,
                    "active": true,
                    "models": [{
                        "id": "anthropic/claude-sonnet-4-5",
                        "provider": "anthropic",
                        "providerName": "Anthropic Claude",
                        "protocol": "anthropic",
                        "model": "claude-sonnet-4-5",
                        "name": "Claude Sonnet 4.5",
                        "configured": true,
                        "active": true,
                        "supportsReasoning": true,
                        "reasoningEfforts": ["off", "low", "medium", "high", "max"],
                        "supportsCache": true,
                        "contextWindow": 200000,
                        "maxTokens": 16384,
                        "inputModalities": ["text", "image"]
                    }]
                }],
                "models": [{
                    "id": "anthropic/claude-sonnet-4-5",
                    "provider": "anthropic",
                    "providerName": "Anthropic Claude",
                    "protocol": "anthropic",
                    "model": "claude-sonnet-4-5",
                    "name": "Claude Sonnet 4.5",
                    "configured": true,
                    "active": true,
                    "supportsReasoning": true,
                    "reasoningEfforts": ["off", "low", "medium", "high", "max"],
                    "supportsCache": true,
                    "contextWindow": 200000,
                    "maxTokens": 16384,
                    "inputModalities": ["text", "image"]
                }]
            }"#,
        )
        .unwrap();
        assert!(std_resp.ok);
        assert_eq!(std_resp.reasoning_levels.len(), 5);
        assert_eq!(std_resp.providers.len(), 1);
        assert_eq!(std_resp.models.len(), 1);
        assert_eq!(std_resp.active.as_ref().unwrap().reasoning_effort, "high");

        // 2. 兼容数组 spread 展开形态 `{ "0": {...}, "1": {...}, "ok": true }`
        let spread_resp: SelectableModelsResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "0": {
                    "id": "deepseek-official/deepseek-chat",
                    "provider": "deepseek-official",
                    "providerName": "DeepSeek 官方",
                    "protocol": "openai",
                    "model": "deepseek-chat",
                    "name": "DeepSeek Chat (V3)",
                    "configured": true,
                    "active": true,
                    "supportsReasoning": true,
                    "reasoningEfforts": ["off", "low", "medium", "high", "max"],
                    "supportsCache": true,
                    "contextWindow": 131072,
                    "maxTokens": 8192,
                    "inputModalities": ["text"]
                },
                "1": {
                    "id": "openai/gpt-4.1",
                    "provider": "openai",
                    "providerName": "OpenAI 官方",
                    "protocol": "openai",
                    "model": "gpt-4.1",
                    "name": "GPT-4.1",
                    "configured": false,
                    "active": false,
                    "supportsReasoning": false,
                    "reasoningEfforts": ["off"],
                    "supportsCache": true,
                    "contextWindow": 1047576,
                    "maxTokens": 32768,
                    "inputModalities": ["text", "image"]
                }
            }"#,
        )
        .unwrap();
        assert!(spread_resp.ok);
        assert_eq!(spread_resp.models.len(), 2);
        assert_eq!(spread_resp.models[0].model, "deepseek-chat");
        assert_eq!(spread_resp.providers.len(), 2);
        assert_eq!(spread_resp.reasoning_levels.len(), 5);
        assert_eq!(spread_resp.active.as_ref().unwrap().model, "deepseek-chat");

        // 3. SetSessionModelRequest 序列化 & SetSessionModelResponse 单层/双层解包
        let set_req = SetSessionModelRequest {
            session_id: "s_v20".into(),
            provider: Some("anthropic".into()),
            model: Some("claude-sonnet-4-5".into()),
            reasoning_effort: Some("max".into()),
        };
        let req_val = serde_json::to_value(&set_req).unwrap();
        assert_eq!(req_val["sessionId"], "s_v20");
        assert_eq!(req_val["reasoningEffort"], "max");

        let flat_res: SetSessionModelResponse = serde_json::from_str(
            r#"{"ok":true,"sessionId":"s_v20","modelConfig":{"provider":"anthropic","protocol":"anthropic","model":"claude-sonnet-4-5","reasoningEffort":"max"}}"#,
        )
        .unwrap();
        assert!(flat_res.ok);
        assert_eq!(
            flat_res.model_config.as_ref().unwrap().reasoning_effort,
            "max"
        );

        let nested_res: SetSessionModelResponse = serde_json::from_str(
            r#"{"ok":true,"sessionId":"s_v20","modelConfig":{"ok":true,"sessionId":"s_v20","modelConfig":{"provider":"anthropic","protocol":"anthropic","model":"claude-sonnet-4-5","reasoningEffort":"high"}}}"#,
        )
        .unwrap();
        assert!(nested_res.ok);
        assert_eq!(
            nested_res.model_config.as_ref().unwrap().reasoning_effort,
            "high"
        );

        let inner_err: SetSessionModelResponse = serde_json::from_str(
            r#"{"ok":true,"sessionId":"s_v20","modelConfig":{"ok":false,"error":"无效的 reasoningEffort"}}"#,
        )
        .unwrap();
        assert!(!inner_err.ok);
        assert!(inner_err
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("reasoningEffort"));
    }

    #[test]
    fn test_v200_turn_request_and_cache_telemetry_and_engine_snapshot() {
        // TurnRequest 省略 None 字段，且精确序列化 reasoningEffort
        let base_req = TurnRequest::new("s_1".into(), Some("你好".into()), Some(60), false);
        let base_json = serde_json::to_value(&base_req).unwrap();
        assert!(base_json.get("provider").is_none());
        assert!(base_json.get("model").is_none());
        assert!(base_json.get("reasoningEffort").is_none());

        let ext_req = base_req.with_model_override(
            Some("deepseek-official".into()),
            Some("deepseek-reasoner".into()),
            Some("high".into()),
        );
        let ext_json = serde_json::to_value(&ext_req).unwrap();
        assert_eq!(ext_json["provider"], "deepseek-official");
        assert_eq!(ext_json["model"], "deepseek-reasoner");
        assert_eq!(ext_json["reasoningEffort"], "high");

        // SSE cache_telemetry：同时测试 kind 与 type 判别键 + usage 嵌套提取
        let sse_ev = TurnStreamEvent::parse_sse_json(&json!({
            "type": "cache_telemetry",
            "sessionId": "s_1",
            "step": 3,
            "provider": "anthropic",
            "protocol": "anthropic",
            "model": "claude-sonnet-4-5",
            "reasoningEffort": "high",
            "prefixCacheMode": "sticky-epoch",
            "prefixStable": true,
            "prefixMatchTokens": 4800,
            "prefixMatchRatio": 0.992,
            "currPrefixRatio": 0.96,
            "breakReason": null,
            "sixSlotBreakdown": {
                "persona": 1200,
                "manual": 400,
                "index": 300,
                "history": 2600,
                "material": 200,
                "input": 300
            },
            "usage": {
                "inputTokens": 5000,
                "outputTokens": 180,
                "cacheReadTokens": 4800,
                "cacheWriteTokens": 0,
                "cacheMissTokens": 200,
                "cacheHitRatio": 0.96
            },
            "cacheReadTokens": 4800,
            "cacheWriteTokens": 0,
            "cacheMissTokens": 200,
            "cacheHitRatio": 0.96
        }))
        .unwrap();

        match sse_ev {
            TurnStreamEvent::CacheTelemetry(snap) => {
                assert_eq!(snap.step, 3);
                assert!(snap.prefix_stable);
                assert_eq!(snap.prefix_match_tokens, 4800);
                assert!((snap.prefix_match_ratio - 0.992).abs() < 1e-6);
                assert_eq!(snap.cache_read_tokens, 4800);
                assert_eq!(snap.cache_miss_tokens, Some(200));
                assert_eq!(snap.input_tokens, Some(5000));
                assert_eq!(snap.output_tokens, Some(180));
                assert_eq!(snap.cache_hit_ratio, Some(0.96));
                let slots = snap.six_slot_breakdown.as_ref().unwrap();
                assert_eq!(slots.total_tokens(), 5000);
                assert_eq!(slots.persona, 1200);
            }
            other => panic!("expected CacheTelemetry, got {other:?}"),
        }

        // kind == "cache_telemetry" 单独形态
        let by_kind = TurnStreamEvent::parse_sse_json(&json!({
            "kind": "cache_telemetry",
            "step": 1,
            "prefixStable": false,
            "breakReason": "tools-changed"
        }));
        assert!(matches!(
            by_kind,
            Some(TurnStreamEvent::CacheTelemetry(ref s))
                if s.step == 1 && !s.prefix_stable && s.break_reason.as_deref() == Some("tools-changed")
        ));

        // SessionEngineSnapshot（验证 task/label 与 finishedAt/endedAt 别名兼容）
        let engine: SessionEngineSnapshot = serde_json::from_str(
            r#"{
                "ok": true,
                "sessionId": "s_v20",
                "active": true,
                "turn": {"turnId": "turn_1", "status": "running", "step": 2, "steps": 2, "maxSteps": 120, "elapsedMs": 1450},
                "modelConfig": {"provider": "anthropic", "protocol": "anthropic", "model": "claude-sonnet-4-5", "reasoningEffort": "high"},
                "sixSlotBreakdown": {"persona": 1000, "manual": 500, "index": 200, "history": 2800, "material": 150, "input": 350},
                "cache": {
                    "prefixCacheMode": "sticky-epoch",
                    "prefixStable": true,
                    "prefixMatchTokens": 4500,
                    "prefixMatchRatio": 0.99,
                    "currPrefixRatio": 0.95,
                    "cacheReadTokens": 4700,
                    "cacheWriteTokens": 0,
                    "cacheMissTokens": 300,
                    "cacheHitRatio": 0.94,
                    "inputTokens": 5000,
                    "outputTokens": 120
                },
                "subtasks": [{
                    "id": "subtask_1",
                    "parentSessionId": "s_v20",
                    "sessionId": "sub_1",
                    "depth": 1,
                    "task": "子调研任务",
                    "status": "done",
                    "startedAt": "2026-12-03T00:00:00Z",
                    "finishedAt": "2026-12-03T00:00:03Z",
                    "steps": 3,
                    "children": []
                }],
                "subtaskCounts": {"total": 1, "running": 0, "done": 1, "failed": 0}
            }"#,
        )
        .unwrap();
        assert!(engine.ok && engine.active);
        assert_eq!(engine.subtasks.len(), 1);
        assert_eq!(engine.subtasks[0].label, "子调研任务");
        assert_eq!(
            engine.subtasks[0].ended_at.as_deref(),
            Some("2026-12-03T00:00:03Z")
        );
        assert_eq!(engine.cache.as_ref().unwrap().cache_read_tokens, 4700);
        assert_eq!(
            engine.six_slot_breakdown.as_ref().unwrap().total_tokens(),
            5000
        );
    }

    #[test]
    fn test_v200_graph_topology_enrich_and_hmm_candidates() {
        let topo: GraphTopologyResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "engine": "echo-graph-v2",
                "graphReady": true,
                "nodes": [
                    {
                        "id": "mo::mo:1",
                        "sid": "mo",
                        "nodeId": "mo:1",
                        "kind": "mo",
                        "source": "mo",
                        "calls": 5,
                        "damping": 1.0,
                        "degree": 3,
                        "weight": 1.55,
                        "label": "[gain] 星图拓扑联通",
                        "ptr": "墨:1",
                        "activePulse": 0.88,
                        "isPrimaryChain": true
                    }
                ],
                "edges": [
                    {
                        "src": "mo::mo:1",
                        "dst": "dsh::w:10",
                        "kind": "mo_anchor",
                        "weight": 0.9,
                        "crossSession": true,
                        "crossPlatform": true
                    }
                ],
                "stats": {
                    "totalNodes": 120,
                    "totalEdges": 340,
                    "sampledNodes": 1,
                    "sampledEdges": 1,
                    "nodesByKind": {"mo": 10, "word": 110},
                    "nodesBySource": {"mo": 10, "dsh": 60, "antigravity": 50},
                    "edgesByKind": {
                        "mo_anchor": {"count": 18, "ratio": 0.0529, "crossPlatform": 18},
                        "semantic_bridge": {"count": 42, "ratio": 0.1235, "crossPlatform": 24}
                    },
                    "crossPlatformEdges": 42,
                    "sampledCrossPlatformEdges": 1,
                    "activeSessionId": "s_1",
                    "activePulseNodes": 4,
                    "dampedNodes": 2
                },
                "ms": 14
            }"#,
        )
        .unwrap();
        assert!(topo.ok && topo.graph_ready);
        assert_eq!(topo.nodes.len(), 1);
        assert!(topo.nodes[0].is_primary_chain);
        assert_eq!(topo.edges[0].kind, "mo_anchor");
        assert!(topo.edges[0].cross_platform);
        assert_eq!(topo.stats.cross_platform_edges, 42);
        assert_eq!(topo.stats.active_pulse_nodes, 4);
        assert_eq!(topo.stats.damped_nodes, 2);
        assert_eq!(topo.stats.edge_counts.get("mo_anchor"), Some(&18));
        assert_eq!(topo.stats.edge_counts.get("semantic_bridge"), Some(&42));

        let enrich: GraphEnrichResponse = serde_json::from_str(
            r#"{"ok":true,"engine":"echo-graph-v2","dryRun":true,"readonly":false,"written":false,"interrupted":false,"totals":{"nodesUpserted":2,"edgesUpserted":16,"crossPlatformEdges":12},"ms":32}"#,
        )
        .unwrap();
        assert!(enrich.ok && enrich.dry_run && !enrich.written);
        assert_eq!(enrich.totals.as_ref().unwrap().cross_platform_edges, 12);

        let cands: HmmCandidatesResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "engine": "echo-graph-hmm",
                "count": 1,
                "totalMatched": 1,
                "pendingCount": 1,
                "candidates": [{
                    "id": "cand-1",
                    "sessionId": "s_1",
                    "type": "gain",
                    "text": "完成 3D 星图拓扑 API 对接",
                    "ref": "log:s_1#seq=12",
                    "feel": "顺利",
                    "status": "pending",
                    "createdAt": "2026-12-03T00:00:00Z",
                    "confidence": 0.91
                }]
            }"#,
        )
        .unwrap();
        assert!(cands.ok && cands.pending_count == 1);
        assert_eq!(cands.candidates[0].r#type, "gain");
        assert_eq!(cands.candidates[0].r#ref.as_deref(), Some("log:s_1#seq=12"));
        assert_eq!(cands.candidates[0].confidence, Some(0.91));

        let decide_ok: HmmCandidateDecideResponse = serde_json::from_str(
            r#"{"ok":true,"decision":"accept","candidate":{"id":"cand-1","status":"accepted","ledgerRowId":88},"ledgerRow":{"rowId":88,"type":"gain","text":"完成 3D 星图拓扑 API 对接"}}"#,
        )
        .unwrap();
        assert!(decide_ok.ok && decide_ok.decision.as_deref() == Some("accept"));
        assert_eq!(decide_ok.ledger_row.as_ref().unwrap().row_id, 88);

        let decide_promise: HmmCandidateDecideResponse = serde_json::from_str(
            r#"{"ok":false,"code":"PROMISE_HUMAN_REQUIRED","error":"候选《墨》决策接口硬拒 promise"}"#,
        )
        .unwrap();
        assert!(!decide_promise.ok);
        assert_eq!(
            decide_promise.code.as_deref(),
            Some("PROMISE_HUMAN_REQUIRED")
        );
    }

    #[test]
    fn test_v200_storage_health_maintain_and_soul_ark() {
        let storage: TieredStorageHealthResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "readonly": true,
                "tierStatus": "partially-tiered",
                "domains": {
                    "hotMeta": {"bytes": 104857600, "walBytes": 4096, "shmBytes": 32768, "totalBytes": 104894464, "pageSize": 4096, "pageCount": 25600, "freelistCount": 120, "freelistBytes": 491520, "journalMode": "wal"},
                    "vectors": {"exists": true, "bytes": 52428800, "walBytes": 0, "totalBytes": 52428800, "isolated": true},
                    "graph": {"exists": true, "bytes": 16777216, "walBytes": 0, "totalBytes": 16777216, "externalPresent": true},
                    "archives": {"exists": true, "shardCount": 1, "totalBytes": 8388608, "shards": [{"quarter": "2026Q1", "shardId": "echo-2026Q1", "fileName": "echo-2026Q1.sqlite", "bytes": 8388608, "wordsCount": 20000, "framesCount": 500}]},
                    "totalLibraryBytes": 182489088
                },
                "vectorsHealth": {"embeddedVectorsInMeta": true, "deprecatedModelsCount": 2, "deprecatedRowsInMeta": 15000, "activeModelKeys": ["bge-m3"]},
                "legacyGraphHealth": {"hasLegacyGraphTables": true, "lagRows": 500, "externalGraphPresent": true, "canSafelyRetire": true},
                "analyzeHealth": {"analyzed": false, "hasStat1Table": false, "stat1Rows": 0},
                "reclaimEstimate": {"method": "row-metrics-estimate", "estimatedHotMetaShrinkBytes": 64000000, "estimatedNetDiskSavingsBytes": 42000000},
                "recommendations": [{"severity": "high", "code": "DEPRECATED_VECTOR_MODELS", "message": "存在 2 个废弃向量模型"}],
                "futureBackendMetric": {"note": "tolerate unknown fields"}
            }"#,
        )
        .unwrap();
        assert!(storage.ok && storage.readonly);
        assert_eq!(storage.domains.as_ref().unwrap().archives.shard_count, 1);
        assert_eq!(
            storage
                .vectors_health
                .as_ref()
                .unwrap()
                .deprecated_models_count,
            2
        );
        assert!(
            storage
                .legacy_graph_health
                .as_ref()
                .unwrap()
                .has_legacy_graph_tables
        );
        assert!(!storage.analyze_health.as_ref().unwrap().analyzed);
        assert_eq!(
            storage
                .reclaim_estimate
                .as_ref()
                .unwrap()
                .estimated_net_disk_savings_bytes,
            42_000_000
        );
        assert!(storage.extra.contains_key("futureBackendMetric"));

        let maint: StorageMaintainResponse = serde_json::from_str(
            r#"{"ok":true,"readonly":false,"skipped":false,"actions":["ANALYZE","PRAGMA optimize"],"stat1Rows":24,"pageSize":4096,"pageCount":1000,"freelistCount":0,"dbBytes":4096000}"#,
        )
        .unwrap();
        assert!(maint.ok && maint.actions.len() == 2 && maint.stat1_rows == 24);

        // Soul Ark export（从 manifest 提升 manifestSha256 / counts / credentialLeakCount）
        let ark_exp: SoulArkResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "exported": true,
                "arkId": "soul-ark-2026-12-03-demo-abc123",
                "arkPath": "ark/soul-ark-2026-12-03-demo-abc123",
                "manifest": {
                    "format": "agent-soul-ark/v1",
                    "arkId": "soul-ark-2026-12-03-demo-abc123",
                    "counts": {"ledgerRows": 42, "charterFiles": 6, "graphBridgeEdges": 120},
                    "credentialScan": {"passed": true, "findings": 0},
                    "manifestSha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                }
            }"#,
        )
        .unwrap();
        assert!(ark_exp.ok && ark_exp.exported);
        assert_eq!(ark_exp.valid, Some(true));
        assert_eq!(ark_exp.credential_leak_count, Some(0));
        assert_eq!(
            ark_exp.manifest_sha256.as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert_eq!(ark_exp.counts.as_ref().unwrap()["ledgerRows"], 42);

        // Soul Ark verify
        let ark_ver: SoulArkResponse = serde_json::from_str(
            r#"{"ok":true,"valid":true,"code":"OK","arkId":"soul-ark-1","arkPath":"ark/soul-ark-1","filesChecked":4,"credentialLeakCount":0,"counts":{"verifiedLedgerRows":42},"errors":[]}"#,
        )
        .unwrap();
        assert!(
            ark_ver.ok && ark_ver.valid == Some(true) && ark_ver.credential_leak_count == Some(0)
        );

        // Soul Ark verify 失败（自动归并 errors -> error）
        let ark_bad: SoulArkResponse = serde_json::from_str(
            r#"{"ok":false,"valid":false,"code":"ARK_CREDENTIAL_LEAK","credentialLeakCount":2,"errors":["检测到潜在凭据泄露"]}"#,
        )
        .unwrap();
        assert!(
            !ark_bad.ok && ark_bad.valid == Some(false) && ark_bad.credential_leak_count == Some(2)
        );
        assert!(ark_bad
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("凭据泄露"));
    }

    #[test]
    fn test_v22_team_and_cognitive_api_json_contracts() {
        // 1. /api/team/overview & /api/team/instances/:kind/:id
        let team_ov: TeamOverviewResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "generatedAt": "2026-12-06T07:00:00Z",
                "engines": { "swarmReady": true, "committeeReady": true },
                "summary": {
                    "totalInstances": 2,
                    "activeInstances": 1,
                    "swarmCount": 1,
                    "activeSwarmCount": 1,
                    "committeeCount": 1,
                    "activeCommitteeCount": 0,
                    "onlineMembers": 4,
                    "workingMembers": 2,
                    "openAttentions": 1,
                    "activeDagWaves": 1,
                    "dagNodesTotal": 6,
                    "dagNodesRunning": 2,
                    "dagNodesVerified": 3
                },
                "activeDagWaves": [{
                    "committeeId": "cm-1",
                    "title": "Wave 2 审校",
                    "phase": "EXECUTING",
                    "total": 6,
                    "running": 2,
                    "verified": 3,
                    "activeNodes": [{"id": "n1", "title": "桌面端拆分", "status": "running", "assignedEngineer": "eng-a"}]
                }],
                "openAttentions": [{
                    "id": "att-1",
                    "kind": "swarm",
                    "instanceId": "sw-1",
                    "severity": "warn",
                    "agent": "worker-2",
                    "summary": "等待人工确认接口变更",
                    "count": 1
                }],
                "instances": [{
                    "kind": "swarm",
                    "id": "sw-1",
                    "title": "前端并发军团",
                    "status": "active",
                    "membersCount": 4,
                    "workingCount": 2,
                    "elapsedMs": 14200,
                    "workers": [{
                        "name": "worker-1",
                        "role": "ui-architect",
                        "host": "native",
                        "model": "deepseek-chat",
                        "status": "working",
                        "elapsedMs": 8100,
                        "lastOutputSummary": "已完成三栏拆分"
                    }]
                }]
            }"#,
        )
        .unwrap();
        assert!(team_ov.ok);
        assert!(team_ov.engines.swarm_ready && team_ov.engines.committee_ready);
        assert_eq!(team_ov.summary.working_members, 2);
        assert_eq!(team_ov.active_dag_waves.len(), 1);
        assert_eq!(team_ov.open_attentions.len(), 1);
        assert_eq!(team_ov.instances[0].workers[0].name, "worker-1");

        let team_detail: TeamInstanceDetailResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "kind": "committee",
                "id": "cm-1",
                "title": "架构评审",
                "status": "executing",
                "phase": "EXECUTING",
                "sealed": false,
                "identityRevealed": true,
                "workers": [{"name": "chair", "role": "chair", "status": "idle"}],
                "board": [{"seq": 3, "channel": "general", "agent": "chair", "text": "推进 Wave 2"}]
            }"#,
        )
        .unwrap();
        assert!(team_detail.ok && team_detail.phase.as_deref() == Some("EXECUTING"));
        assert_eq!(team_detail.board.len(), 1);

        // 2. /api/cognitive/overview, /api/cognitive/query, /api/cognitive/timeline, /api/cognitive/feedback
        let cog_ov: CognitiveOverviewResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "hmm": {
                    "sessionId": "s-1",
                    "state": "focused",
                    "windowState": "held",
                    "confidence": 0.72,
                    "distribution": {
                        "idle": 0.03,
                        "exploring": 0.08,
                        "focused": 0.72,
                        "transitioning": 0.07,
                        "recall_ready": 0.10
                    },
                    "turn": 5,
                    "activeTopicTerms": ["液态玻璃", "WCAG", "workspace"],
                    "totals": {"sessions": 2, "totalPushes": 4, "totalAcks": 3, "totalTopicShifts": 1}
                },
                "dejavu": {
                    "ready": true,
                    "counts": {"active": 18, "archived": 2, "seeds": 5, "events": 44, "feedbacks": 6}
                },
                "fusion": {
                    "enabled": true,
                    "scoringMode": "vector+hmm",
                    "maxContextBoost": 0.25,
                    "totalFusionQueries": 9,
                    "totalBoostedHits": 6,
                    "feedbackStats": {"adopted": 5, "dismissed": 1}
                }
            }"#,
        )
        .unwrap();
        assert!(cog_ov.ok);
        assert_eq!(cog_ov.hmm.state, "focused");
        assert!((cog_ov.hmm.distribution.recall_ready - 0.10).abs() < 1e-6);
        assert_eq!(cog_ov.dejavu.counts.active, 18);
        assert_eq!(cog_ov.fusion.feedback_stats.adopted, 5);

        let cog_q: CognitiveQueryResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "query": "egui 圆角裁剪穿帮",
                "scoringMode": "lexical+hmm",
                "totalCandidates": 18,
                "matches": [{
                    "cardId": "card-1",
                    "topic": "egui 真圆角图片避坑",
                    "scope": "desktop",
                    "cardKind": "belief",
                    "currentText": "painter.image() 直角刺穿圆角，需用 UV Mesh 扇形裁切",
                    "baseScore": 0.64,
                    "hmmContextBoost": 0.14,
                    "finalScore": 0.78,
                    "matchedState": "focused",
                    "matchedTerms": ["圆角", "mesh"],
                    "isRisk": true,
                    "hint": "[既视感] 0.78 · egui 真圆角图片避坑"
                }],
                "riskHints": [{
                    "cardId": "card-1",
                    "topic": "egui 真圆角图片避坑",
                    "severity": "high",
                    "matchedState": "focused",
                    "summary": "避免直接 painter.image"
                }],
                "ms": 11
            }"#,
        )
        .unwrap();
        assert!(cog_q.ok && cog_q.matches.len() == 1);
        assert!((cog_q.matches[0].hmm_context_boost - 0.14).abs() < 1e-6);
        assert_eq!(cog_q.matches[0].matched_state.as_deref(), Some("focused"));

        let cog_tl: CognitiveTimelineResponse = serde_json::from_str(
            r#"{"ok":true,"count":1,"events":[{"id":"e1","at":"2026-12-06T07:00:00Z","source":"hmm","eventType":"hmm:loaded","state":"recall_ready","fromState":"exploring","title":"HMM 状态跃迁","summary":"threshold-reached"}]}"#,
        )
        .unwrap();
        assert!(cog_tl.ok && cog_tl.events.len() == 1);

        let cog_fb: CognitiveFeedbackResponse = serde_json::from_str(
            r#"{"ok":true,"action":"adopt","cardId":"card-1","persistedDejaVuEvent":true,"feedbackStats":{"adopted":6,"dismissed":1}}"#,
        )
        .unwrap();
        assert!(cog_fb.ok && cog_fb.persisted_dejavu_event && cog_fb.feedback_stats.adopted == 6);
    }

    #[test]
    fn v42_echo_and_telemetry_dtos_parse_actual_hybrid_fields() {
        let echo: EchoSearchResponse = serde_json::from_str(r#"{"ok":true,"crag":{"verdict":"pass","confidence":0.91,"abstained":false,"locks":["keep"]},"results":[{"channels":{"fts":0.2,"graph":0.4,"dense":0.8,"session":0.1},"evidenceScore":0.75,"temporalBoost":{"recent":0.1,"durable":0.2},"signedScore":0.6,"signedDelta":-0.2,"suppressedBy":["edge-1"]}]}"#).unwrap();
        assert_eq!(echo.crag.as_ref().unwrap().verdict.as_deref(), Some("pass"));
        assert_eq!(
            echo.results[0].channels.as_ref().unwrap()["dense"].as_f64(),
            Some(0.8)
        );
        assert_eq!(echo.results[0].signed_delta, Some(-0.2));
        assert_eq!(echo.results[0].channel_entries().len(), 4);
        assert!(echo.results[0]
            .temporal_boost_label()
            .unwrap()
            .contains("recent:0.10"));
        assert_eq!(
            echo.results[0].suppressed_by_label().as_deref(),
            Some("被抑制: edge-1")
        );
        let telemetry: SixSlotsTelemetry = serde_json::from_str(r#"{"sampled":true,"budgetTokens":100,"totalTokens":80,"watermarkRatio":0.8,"prefixCacheBoundary":{"lockedPrefixTokens":30,"lockedPrefixRatio":0.3,"boundarySlot":"history","prefixStable":true,"prefixMatchRatio":0.9,"prefixCacheMode":"locked"},"slots":{"system":10,"tools":10,"staticSkeleton":10,"history":20,"dynamicTail":20,"memory":10}}"#).unwrap();
        assert_eq!(telemetry.slots.history, 20);
        assert!(telemetry.prefix_cache_boundary.prefix_stable);
        let dsb: DsbDecisionSummary = serde_json::from_str(r#"{"ok":true,"mode":"budget","usedTokens":3,"budgetTokens":10,"counts":{"full":1,"pointer":1,"omitted":0,"conflictWarning":1},"decisions":[{"id":"x","ptr":"v4log:x","state":"pointer","label":"item","tokenCost":3,"score":0.7,"isHardConstraint":true,"warningLine":"conflict"}],"budgetCompliant":true,"zeroSilentDrop":true}"#).unwrap();
        assert_eq!(dsb.decisions[0].state_code(), Some(0));
        assert_eq!(dsb.decisions[0].display_state(), "0 门牌指针");
        assert_eq!(dsb.counts.conflict_warning, 1);
        let wd: WatchdogTelemetry = serde_json::from_str(r#"{"nudgeCount":2,"maxNudges":3,"writeCallsInWindow":1,"testCallsInWindow":4,"activeWriteStepBonus":5,"effectiveNoProgressStepLimit":12,"behaviorBroken":false,"activeSignals":["tests"]}"#).unwrap();
        assert_eq!(wd.nudge_count, 2);
        assert_eq!(wd.effective_no_progress_step_limit, 12);
    }

    #[test]
    fn v42_real_backend_six_slots_dsb_and_echo_hybrid_contract() {
        // 严格对齐 src/agent/context-manager.mjs 与 test/v42-harness-watchdog-vctx.test.mjs 真实输出
        let real_vitals_json = r#"{
            "ok": true,
            "sessionId": "sess-dsb-slots",
            "budgetTokens": 12000,
            "estimatedTokens": 12800,
            "sixSlots": {
                "sampled": true,
                "budgetTokens": 12000,
                "totalTokens": 12800,
                "watermarkRatio": 1.0667,
                "prefixCacheBoundary": {
                    "lockedPrefixTokens": 3840,
                    "lockedPrefixRatio": 0.3,
                    "lockedBudgetRatio": 0.32,
                    "boundarySlot": "staticSkeleton",
                    "dynamicTailExcludedFromPrefix": true,
                    "prefixStable": true,
                    "prefixMatchRatio": null,
                    "prefixCacheMode": "cache-aware-turn-fold"
                },
                "slots": {
                    "system": { "tokens": 2400, "ratio": 0.1875, "budgetRatio": 0.2, "locked": true },
                    "tools": { "tokens": 960, "ratio": 0.075, "budgetRatio": 0.08, "locked": true },
                    "staticSkeleton": { "tokens": 480, "ratio": 0.0375, "budgetRatio": 0.04, "locked": true },
                    "history": { "tokens": 7800, "ratio": 0.6094, "budgetRatio": 0.65, "locked": false },
                    "dynamicTail": { "tokens": 760, "ratio": 0.0594, "budgetRatio": 0.0633, "locked": false },
                    "memory": { "tokens": 400, "ratio": 0.0313, "budgetRatio": 0.0333, "locked": false }
                },
                "tokens": {
                    "system": 2400,
                    "tools": 960,
                    "staticSkeleton": 480,
                    "history": 7800,
                    "dynamicTail": 760,
                    "memory": 400,
                    "total": 12800
                }
            },
            "dsbDecisionSummary": {
                "ok": true,
                "mode": "dsb",
                "usedTokens": 140,
                "budgetTokens": 200,
                "counts": { "full": 2, "pointer": 2, "omitted": 0, "conflictWarning": 1 },
                "triStateCounts": { "+1": 2, "0": 2, "-1": 1 },
                "decisions": [
                    { "id": "hard-rule-1", "ptr": "v4log:s#seq=10", "state": 1, "label": "full", "tokenCost": 48, "score": 0.98, "isHardConstraint": true },
                    { "id": "tail-note-1", "ptr": "v4log:s#seq=50", "state": 0, "label": "pointer", "tokenCost": 18, "score": 0.22 },
                    { "id": "old-port", "ptr": "v4log:s#seq=3", "state": -1, "label": "conflict_warning", "tokenCost": 24, "score": 0.25, "warningLine": "端口 7300 已废弃" }
                ],
                "budgetCompliant": true,
                "zeroSilentDrop": true
            }
        }"#;
        let vitals: ContextVitalsResponse = serde_json::from_str(real_vitals_json).unwrap();
        let six = vitals.six_slots.expect("sixSlots must parse");
        assert_eq!(six.slots.system, 2400);
        assert_eq!(six.slots.tools, 960);
        assert_eq!(six.slots.static_skeleton, 480);
        assert_eq!(six.slots.history, 7800);
        assert_eq!(six.slots.dynamic_tail, 760);
        assert_eq!(six.slots.memory, 400);
        assert_eq!(six.effective_slots(), six.slots);
        assert_eq!(six.prefix_cache_boundary.prefix_match_ratio, 0.0);

        // 仅含嵌套 slots 对象（无 tokens 字段）同样正确提取
        let nested_only: SixSlotsTelemetry = serde_json::from_str(r#"{"sampled":true,"budgetTokens":1000,"totalTokens":600,"slots":{"system":{"tokens":100,"locked":true},"tools":{"tokens":50},"staticSkeleton":{"tokens":25},"history":{"tokens":300},"dynamicTail":{"tokens":75},"memory":{"tokens":50}}}"#).unwrap();
        assert_eq!(nested_only.slots.system, 100);
        assert_eq!(nested_only.slots.memory, 50);

        // dSB 整数三态 1 / 0 / -1 解析与展示校验
        let dsb = vitals
            .dsb_decision_summary
            .expect("dsbDecisionSummary must parse");
        assert_eq!(dsb.decisions.len(), 3);
        assert_eq!(dsb.decisions[0].state_code(), Some(1));
        assert_eq!(dsb.decisions[0].display_state(), "+1 全文");
        assert_eq!(dsb.decisions[1].state_code(), Some(0));
        assert_eq!(dsb.decisions[1].display_state(), "0 门牌指针");
        assert_eq!(dsb.decisions[2].state_code(), Some(-1));
        assert_eq!(dsb.decisions[2].display_state(), "-1 冲突警示");

        // 真实 echo-hybrid-search.mjs 数组 channels + 数字 temporalBoost + 字符串 suppressedBy
        let real_echo: EchoSearchResponse = serde_json::from_str(
            r#"{
            "ok": true,
            "engine": "echo-hybrid-p0",
            "crag": { "verdict": "high", "confidence": 0.88, "abstained": false },
            "results": [{
                "ptr": "v4log:s1#seq=12",
                "score": 0.72,
                "rrfScore": 0.031,
                "vectorScore": 0.81,
                "zScore": 4.9,
                "channels": ["fts", "vector", "ledger"],
                "ranks": { "fts": 1, "vector": 2 },
                "temporalBoost": 0.15,
                "signedScore": 0.65,
                "signedDelta": -0.07,
                "suppressedBy": "v4log:s1#seq=28",
                "snippet": "AgentSoul 7310"
            }]
        }"#,
        )
        .unwrap();
        let item = &real_echo.results[0];
        let chs = item.channel_entries();
        assert_eq!(chs.len(), 3);
        assert_eq!(chs[0].0, "fts");
        assert_eq!(chs[0].2, Some(1));
        assert_eq!(chs[1].0, "vector");
        assert_eq!(chs[1].1, Some(0.81));
        assert_eq!(chs[1].2, Some(2));
        assert_eq!(
            item.temporal_boost_label().as_deref(),
            Some("时序加成 +0.150")
        );
        assert_eq!(
            item.suppressed_by_label().as_deref(),
            Some("被抑制: v4log:s1#seq=28")
        );
    }

    #[test]
    fn v42_isotropy_vault_and_coding_cockpit_dtos_deserialize_real_payloads() {
        let iso: EchoIsotropyStatusResponse = serde_json::from_str(
            r#"{
            "ok": true,
            "state": "softwhite",
            "frameCount": 1,
            "activeFrame": {
                "frameId": "iso-f1",
                "modelKey": "bge-small-zh",
                "source": "windows",
                "dim": 512,
                "whitenK": 16,
                "whitenEps": 0.001,
                "noiseMean": 0.14,
                "noiseStd": 0.062,
                "sampleCount": 1200,
                "corpusCount": 4800,
                "currentCorpusCount": 4950,
                "isActive": true,
                "rebuildNeeded": false,
                "state": "softwhite",
                "computed": true,
                "projectable": true,
                "approvedForDeploy": true
            },
            "frames": []
        }"#,
        )
        .unwrap();
        assert!(iso.ok && iso.state == "softwhite");
        assert_eq!(iso.active_frame.as_ref().unwrap().dim, 512);

        let vault: EchoVaultStatusResponse = serde_json::from_str(r#"{
            "ok": true,
            "available": true,
            "mode": "gene_vault",
            "snapshot": { "versionId": "gv-003", "activationEpoch": 4, "corpusCompatEpoch": 1, "indexEpoch": 2 },
            "audit": { "ok": true, "pointerOk": true, "activeVersionId": "gv-003", "activationEpoch": 4, "transitionChainValid": true, "totalVersions": 3, "verifiedCompatibleCount": 2 },
            "compatibleFallbacks": [{ "versionId": "gv-002", "status": "verified", "compatible": true, "integrityOk": true }],
            "permissions": { "readonly": false, "canApprove": true, "canRollback": true }
        }"#).unwrap();
        assert!(vault.available && vault.permissions.can_rollback);

        let hist: EchoVaultHistoryResponse = serde_json::from_str(r#"{
            "ok": true,
            "available": true,
            "totalVersions": 2,
            "versions": [
                { "versionId": "gv-003", "status": "active", "compatible": true, "integrityOk": true },
                { "versionId": "gv-002", "status": "verified", "compatible": true, "integrityOk": true }
            ]
        }"#).unwrap();
        let bundle = EchoV4GovernanceBundle {
            isotropy: Some(iso),
            vault_status: Some(vault),
            vault_history: Some(hist),
            errors: Vec::new(),
        };
        assert_eq!(bundle.active_epoch(), 4);
        assert_eq!(bundle.active_version_id(), Some("gv-003"));
        assert_eq!(bundle.merged_versions().len(), 2);

        // 真实 /api/coding/* SQLite WAL 响应样板
        let runs: CodingRunsResponse = serde_json::from_str(r#"{
            "ok": true,
            "count": 1,
            "persistence": "sqlite-wal",
            "runs": [{
                "id": "run-abc123",
                "title": "Wave 6 Durable Backend Verification",
                "status": "running",
                "branch": "v4-dev",
                "activeAgents": 1,
                "maxAgents": 4,
                "checkpointSeq": 2,
                "checkpointsCount": 2,
                "persistence": "sqlite-wal",
                "steps": [
                    { "stepId": "plan", "title": "架构拆解", "ownerAgentId": "lead", "status": "done", "updatedSeq": 1 },
                    { "stepId": "build", "title": "SQLite 装配", "ownerAgentId": "worker-1", "dependsOn": ["plan"], "status": "running", "updatedSeq": 2 }
                ]
            }]
        }"#).unwrap();
        assert_eq!(runs.persistence.as_deref(), Some("sqlite-wal"));
        assert_eq!(runs.runs[0].steps.len(), 2);

        let rev: CodingReviewRunsResponse = serde_json::from_str(r#"{
            "ok": true,
            "count": 1,
            "runs": [{
                "id": "rev-1",
                "status": "changes_requested",
                "counts": { "P0": 1, "P1": 0, "P2": 0, "P3": 0 },
                "blocking": true,
                "snapshotHash": "abcdef1234567890abcdef",
                "receipt": { "receiptId": "rc-1", "snapshotHash": "abcdef1234567890abcdef", "passed": false, "digest": "d1" },
                "findings": [{ "id": "F1", "severity": "P0", "file": "src/app.mjs", "line": 42, "title": "安全检查", "status": "open" }]
            }]
        }"#).unwrap();
        assert!(!rev.runs[0].is_passed());
        assert_eq!(rev.runs[0].counts.p0, 1);

        let hook_res: CodingHookTestResponse = serde_json::from_str(
            r#"{
            "ok": true,
            "hookId": "privacy-preflight",
            "lifecycle": "pre-commit",
            "dryRun": true,
            "passed": true,
            "durationMs": 37,
            "checkedFiles": 5,
            "scanner": "privacy-guard",
            "message": "隐私预检通过"
        }"#,
        )
        .unwrap();
        assert!(
            hook_res.ok
                && hook_res.passed
                && hook_res.duration_ms == 37
                && hook_res.checked_files == Some(5)
        );
    }

    #[test]
    fn test_echo_v31_models_contract_and_compat() {
        let full_overview = r#"{
            "ok": true,
            "version": "echo/3.1",
            "hygiene": {
                "quarantinedCount": 7,
                "byKind": { "injection": 2, "secondhand_transcript": 3, "duplicate_mo": 2 },
                "lastScan": {
                    "scannedRows": 420,
                    "findings": { "injection": 2, "secondhand_transcript": 3, "duplicate_mo": 2 },
                    "at": "2026-12-11T02:00:00Z"
                }
            },
            "conditions": {
                "count": 1,
                "recentExcludedCount": 4,
                "items": [{
                    "id": 1,
                    "moId": 100,
                    "notApplicableWhen": ["测试环境"],
                    "applicableWhen": ["生产环境"],
                    "note": "仅生产有效"
                }]
            },
            "blindspots": {
                "openCount": 1,
                "resolvedCount": 2,
                "items": [{
                    "topic": "量子芯片参数",
                    "abstainCount": 3,
                    "status": "open",
                    "lastQueriedAt": "2026-12-11T01:55:00Z",
                    "sampleQueries": ["量子芯片退相干时间是多少"]
                }]
            }
        }"#;
        let ov: EchoV31OverviewResponse = serde_json::from_str(full_overview).unwrap();
        assert!(ov.ok);
        assert_eq!(ov.version, "echo/3.1");
        assert_eq!(ov.hygiene.quarantined_count, 7);
        assert_eq!(ov.hygiene.by_kind.injection, 2);
        assert_eq!(ov.hygiene.by_kind.secondhand_transcript, 3);
        assert_eq!(ov.hygiene.by_kind.duplicate_mo, 2);
        assert_eq!(ov.hygiene.last_scan.scanned_rows, 420);
        assert_eq!(ov.conditions.count, 1);
        assert_eq!(ov.conditions.recent_excluded_count, 4);
        assert_eq!(ov.conditions.items[0].mo_id, 100);
        assert_eq!(ov.conditions.items[0].not_applicable_when, vec!["测试环境"]);
        assert_eq!(ov.blindspots.open_count, 1);
        assert_eq!(ov.blindspots.resolved_count, 2);
        assert_eq!(ov.blindspots.items[0].topic, "量子芯片参数");
        assert_eq!(ov.blindspots.items[0].abstain_count, 3);

        // 旧 Core 缺失字段 + 显式 null 抗性验证
        let legacy: EchoV31OverviewResponse = serde_json::from_str("{}").unwrap();
        assert!(!legacy.ok);
        assert_eq!(legacy.hygiene.quarantined_count, 0);
        assert!(legacy.conditions.items.is_empty());
        assert!(legacy.blindspots.items.is_empty());

        let null_stress: EchoV31OverviewResponse = serde_json::from_str(
            r#"{"ok":null,"version":null,"hygiene":null,"conditions":null,"blindspots":null}"#,
        )
        .unwrap();
        assert!(!null_stress.ok);
        assert_eq!(null_stress.conditions.count, 0);

        // 5 个写/扫响应反序列化验证
        let scan: EchoV31HygieneScanResponse = serde_json::from_str(
            r#"{"ok":true,"scannedRows":120,"findings":{"injection":1,"secondhand_transcript":2,"duplicate_mo":0},"quarantinedCount":3,"samples":[{"ptr":"v4log:s1#seq=9","kind":"injection","snippet":"ignore previous"}]}"#,
        )
        .unwrap();
        assert!(
            scan.ok
                && scan.scanned_rows == 120
                && scan.findings.injection == 1
                && scan.samples.len() == 1
        );

        let purify: EchoV31HygienePurifyResponse = serde_json::from_str(
            r#"{"ok":true,"dryRun":false,"quarantinedAdded":4,"totalQuarantined":7,"demotedCount":2}"#,
        )
        .unwrap();
        assert!(
            purify.ok
                && !purify.dry_run
                && purify.quarantined_added == 4
                && purify.demoted_count == 2
        );

        let restore: EchoV31HygieneRestoreResponse =
            serde_json::from_str(r#"{"ok":true,"restoredCount":7,"totalQuarantined":0}"#).unwrap();
        assert!(restore.ok && restore.restored_count == 7 && restore.total_quarantined == 0);

        let cond: EchoV31SetConditionResponse = serde_json::from_str(
            r#"{"ok":true,"item":{"id":5,"moId":108,"notApplicableWhen":["沙盒"],"applicableWhen":[],"note":"测试"}}"#,
        )
        .unwrap();
        assert!(cond.ok && cond.item.as_ref().unwrap().mo_id == 108);

        let res_bool: EchoV31ResolveBlindspotResponse =
            serde_json::from_str(r#"{"ok":true,"resolved":true}"#).unwrap();
        assert!(res_bool.ok && res_bool.is_resolved());
        let res_obj: EchoV31ResolveBlindspotResponse = serde_json::from_str(
            r#"{"ok":true,"resolved":{"topic":"量子芯片参数","status":"resolved"}}"#,
        )
        .unwrap();
        assert!(res_obj.ok && res_obj.is_resolved());
    }

    #[test]
    fn test_echo_embedder_models_contract_and_null_compat() {
        let full_status = r#"{
            "ok": true,
            "activeTier": "bge-small-zh",
            "effectiveSearchTier": "bge-small-zh",
            "recommendedTier": "qwen3-0.6b",
            "hardware": { "gpuName": "NVIDIA RTX", "hasDiscreteGpu": true, "totalRamGb": 24.0 },
            "tiers": [
                {
                    "tier": "bge-small-zh",
                    "modelId": "BAAI/bge-small-zh-v1.5",
                    "displayName": "出厂轻量 · bge-small-zh (512d)",
                    "dimension": 512,
                    "approxSizeMb": 24,
                    "installed": true,
                    "active": true,
                    "bundled": true,
                    "windowCount": 477949,
                    "coveragePct": 100
                },
                {
                    "tier": "qwen3-0.6b",
                    "modelId": "onnx-community/Qwen3-Embedding-0.6B-ONNX",
                    "displayName": "高配旗舰 · Qwen3-Embedding-0.6B (1024d)",
                    "dimension": 1024,
                    "approxSizeMb": 596,
                    "installed": false,
                    "active": false,
                    "bundled": false,
                    "windowCount": 0,
                    "coveragePct": 0
                }
            ],
            "download": { "state": "idle", "activeTier": null, "pct": 0, "bytesDownloaded": 0, "bytesTotal": 0, "error": null },
            "buildJob": { "running": false, "tier": null, "processedWords": 0, "writtenWindows": 0, "lastError": null }
        }"#;
        let st: EchoEmbedderStatusResponse = serde_json::from_str(full_status).unwrap();
        assert!(st.ok);
        assert_eq!(st.active_tier, "bge-small-zh");
        assert_eq!(st.effective_search_tier, "bge-small-zh");
        assert_eq!(st.recommended_tier, "qwen3-0.6b");
        assert!(st.hardware.as_ref().unwrap().has_discrete_gpu);
        assert!((st.hardware.as_ref().unwrap().total_ram_gb - 24.0).abs() < 1e-6);
        assert_eq!(st.tiers.len(), 2);
        assert_eq!(st.tiers[0].dimension, 512);
        assert_eq!(st.tiers[0].window_count, 477949);
        assert_eq!(st.tiers[1].dimension, 1024);
        assert_eq!(st.tiers[1].approx_size_mb, 596);
        assert_eq!(st.download.state, "idle");
        assert!(!st.build_job.running);

        // 旧 Core 缺失字段 + 全 null 压力测试
        let empty: EchoEmbedderStatusResponse = serde_json::from_str("{}").unwrap();
        assert!(!empty.ok);
        assert!(empty.tiers.is_empty());

        let nulls: EchoEmbedderStatusResponse = serde_json::from_str(
            r#"{"ok":null,"activeTier":null,"effectiveSearchTier":null,"recommendedTier":null,"hardware":null,"tiers":null,"download":null,"buildJob":null}"#,
        )
        .unwrap();
        assert!(!nulls.ok);
        assert!(nulls.tiers.is_empty());
        assert_eq!(nulls.download.pct, 0);
        assert!(!nulls.build_job.running);

        // install / activate / build-windows 动作回执
        let inst: EchoEmbedderActionResponse = serde_json::from_str(
            r#"{"ok":true,"tier":"qwen3-0.6b","download":{"state":"downloading","activeTier":"qwen3-0.6b","pct":12,"bytesDownloaded":71303168,"bytesTotal":624951296,"error":null}}"#,
        )
        .unwrap();
        assert!(inst.ok && inst.tier.as_deref() == Some("qwen3-0.6b"));
        assert_eq!(inst.download.as_ref().unwrap().pct, 12);

        let act: EchoEmbedderActionResponse = serde_json::from_str(
            r#"{"ok":true,"activeTier":"qwen3-0.6b","effectiveSearchTier":"bge-small-zh","buildStarted":true}"#,
        )
        .unwrap();
        assert!(act.ok && act.build_started);
        assert_eq!(act.active_tier.as_deref(), Some("qwen3-0.6b"));
        assert_eq!(act.effective_search_tier.as_deref(), Some("bge-small-zh"));

        let bld: EchoEmbedderActionResponse = serde_json::from_str(
            r#"{"ok":true,"started":true,"tier":"qwen3-0.6b","message":"已启动后台增量建窗"}"#,
        )
        .unwrap();
        assert!(bld.ok && bld.started && bld.message.as_deref() == Some("已启动后台增量建窗"));
    }

    #[test]
    fn test_p0_1_presence_status_real_core_brand_object_and_transport_connected() {
        // 真实 Core `GET /api/presence/status` 返回样本（brand 为对象、lease 含 transportConnected）
        let core_real_json = r#"{
            "ok": true,
            "schema": "agentsoul.presence.config/v1",
            "brand": {
                "name": "灵犀",
                "subtitle": "原生事件与存在感",
                "module": "presence",
                "crate": "agent-soul-presence",
                "apiPrefix": "/api/presence"
            },
            "state": "running",
            "reason": "active_lease_connected",
            "configExists": true,
            "configVersion": 1,
            "leases": {
                "total": 1,
                "active": 1,
                "stale": 0,
                "items": [
                    {
                        "channelId": "qq_onebot",
                        "runtime": "rust_connector",
                        "owner": "rust_connector",
                        "state": "active",
                        "active": true,
                        "transportConnected": true,
                        "configVersion": 1,
                        "leaseEpoch": 9,
                        "acquiredAt": "2026-12-13T08:00:00.000Z",
                        "acquiredAtMs": 1797148800000,
                        "lastHeartbeatAt": "2026-12-13T08:05:00.000Z",
                        "lastHeartbeatAtMs": 1797149100000,
                        "expiresAt": "2026-12-13T08:05:30.000Z",
                        "expiresAtMs": 1797149130000,
                        "checkedAt": "2026-12-13T08:05:01.000Z",
                        "ttlMs": 30000
                    }
                ]
            },
            "outbox": {
                "total": 12,
                "counts": { "queued": 0, "sent": 10, "unconfirmed": 1, "failed": 1 }
            },
            "checkedAt": "2026-12-13T08:05:01.000Z"
        }"#;
        let parsed: PresenceStatusResponse =
            serde_json::from_str(core_real_json).expect("deserialize real /api/presence/status");
        assert!(parsed.ok);
        assert_eq!(parsed.brand.as_deref(), Some("灵犀"));
        assert_eq!(parsed.state, "running");
        let leases = parsed.leases.expect("leases present");
        assert_eq!(leases.items.len(), 1);
        assert_eq!(leases.items[0].channel_id, "qq_onebot");
        assert_eq!(leases.items[0].transport_connected, Some(true));
        assert_eq!(leases.items[0].effective_epoch(), 9);

        // 旧字符串形态 brand 同样兼容
        let legacy_brand: PresenceStatusResponse = serde_json::from_str(
            r#"{"ok":true,"brand":"灵犀","state":"offline","leases":{"total":1,"active":0,"stale":0,"items":[{"channelId":"qq_onebot","state":"active","transportConnected":false}]}}"#,
        )
        .expect("deserialize legacy string brand");
        assert_eq!(legacy_brand.brand.as_deref(), Some("灵犀"));
        assert_eq!(
            legacy_brand.leases.unwrap().items[0].transport_connected,
            Some(false)
        );
    }

    #[test]
    fn test_p0_2_events_ingress_last_error_object_string_and_null() {
        // 真实 Core `GET /api/events` 返回样本（ingress.lastError 为结构化对象）
        let real_events_obj_err = r#"{
            "bus": { "emitted": 42 },
            "scheduler": { "ticks": 12 },
            "recent": [],
            "ingress": {
                "port": "events-ingress-core",
                "v": 1,
                "mode": "direct-ws",
                "summary": "reconnecting",
                "ready": false,
                "enabled": true,
                "connected": false,
                "lastEventAt": "2026-12-13T07:59:10.000Z",
                "lastError": {
                    "code": "RECONNECT_GAVE_UP",
                    "detail": "已快速重连 3 次仍失败，转入每 30s 一次的低频复查",
                    "at": "2026-12-13T08:00:00.000Z"
                },
                "dedupCount": 4,
                "lastSource": "onebot",
                "events": { "count": 0, "total": 0, "items": [] }
            }
        }"#;
        let ev: EventsResponse =
            serde_json::from_str(real_events_obj_err).expect("deserialize real /api/events");
        let ig = ev.ingress.expect("ingress present");
        assert_eq!(
            ig.last_error.as_deref(),
            Some("[RECONNECT_GAVE_UP] 已快速重连 3 次仍失败，转入每 30s 一次的低频复查")
        );

        // String 型与 null 型同样 100% 兼容
        let ev_str: EventsResponse =
            serde_json::from_str(r#"{"ingress":{"lastError":"plain network error"}}"#).unwrap();
        assert_eq!(
            ev_str.ingress.unwrap().last_error.as_deref(),
            Some("plain network error")
        );

        let ev_null: EventsResponse =
            serde_json::from_str(r#"{"ingress":{"lastError":null}}"#).unwrap();
        assert_eq!(ev_null.ingress.unwrap().last_error, None);
    }

    #[test]
    fn test_v421_checkpoint_diff_real_backend_payload() {
        // 真实 Core `GET /api/sessions/:id/checkpoints/diff` 返回样本（from/to 对象 + kinds 计数表）
        let real_json = r#"{
            "ok": true,
            "diff": {
                "sessionId": "sess-v421-demo",
                "from": { "checkpointId": "cp_001", "frameCount": 4, "estimatedTokens": 320 },
                "to": { "checkpointId": "current", "frameCount": 7, "estimatedTokens": 610 },
                "deltaFrames": 3,
                "deltaTokens": 290,
                "addedKinds": { "user": 1, "assistant": 2 },
                "removedKinds": {},
                "addedPreviews": [
                    { "seq": 5, "kind": "user", "preview": "请帮我核对 v4.2.1 差异" }
                ]
            }
        }"#;
        let parsed: CheckpointDiff =
            serde_json::from_str(real_json).expect("deserialize real checkpoint diff");
        assert!(parsed.ok);
        assert_eq!(parsed.diff.session_id, "sess-v421-demo");
        assert_eq!(parsed.diff.from.checkpoint_id, "cp_001");
        assert_eq!(parsed.diff.from.frame_count, 4);
        assert_eq!(parsed.diff.to.checkpoint_id, "current");
        assert_eq!(parsed.diff.to.frame_count, 7);
        assert_eq!(parsed.diff.delta_frames, 3);
        assert_eq!(parsed.diff.delta_tokens, 290);
        assert_eq!(parsed.diff.added_kinds.get("assistant").copied(), Some(2));
        assert!(parsed.diff.removed_kinds.is_empty());
        assert_eq!(parsed.diff.added_previews.len(), 1);
    }

    #[test]
    fn test_v450_p3r_theme_overrides_remote_dto_roundtrip_and_preservation() {
        let local = crate::theme::ThemeOverrides {
            p3r_cast_id: Some("p3r-deepseek".to_string()),
            p3r_wallpaper_slug: Some("deepseek_s2".to_string()),
            ..crate::theme::ThemeOverrides::default()
        }
        .sanitized();
        assert_eq!(local.p3r_cast_id.as_deref(), Some("deepseek"));
        assert_eq!(local.p3r_wallpaper_slug.as_deref(), Some("deepseek_s2"));

        // 1. from_local_sparse 必须保真携带 p3rCastId / p3rWallpaperSlug，且 camelCase 序列化精确对齐 themes.mjs
        let sparse = ThemeOverridesRemoteDto::from_local_sparse(&local);
        assert_eq!(sparse.p3r_cast_id.as_deref(), Some("deepseek"));
        assert_eq!(sparse.p3r_wallpaper_slug.as_deref(), Some("deepseek_s2"));
        let json_val = serde_json::to_value(&sparse).expect("serialize sparse dto");
        assert_eq!(json_val.get("p3rCastId").and_then(|v| v.as_str()), Some("deepseek"));
        assert_eq!(
            json_val.get("p3rWallpaperSlug").and_then(|v| v.as_str()),
            Some("deepseek_s2")
        );

        // 2. JSON 反序列化往返与 apply_to_local 完整还原
        let wire = r#"{
            "p3rCastId": "claude",
            "p3rWallpaperSlug": "claude_s1",
            "syncAvatarOnThemeChange": true
        }"#;
        let decoded: ThemeOverridesRemoteDto =
            serde_json::from_str(wire).expect("deserialize p3r remote dto");
        assert_eq!(decoded.p3r_cast_id.as_deref(), Some("claude"));
        assert_eq!(decoded.p3r_wallpaper_slug.as_deref(), Some("claude_s1"));
        let applied = decoded.apply_to_local(&crate::theme::ThemeOverrides::default());
        assert_eq!(applied.p3r_cast_id.as_deref(), Some("claude"));
        assert_eq!(applied.p3r_wallpaper_slug.as_deref(), Some("claude_s1"));

        // 3. 远端缺失或 null 时绝不把本地 base 的 P3R 壁纸与角色覆盖成 None
        let empty_remote: ThemeOverridesRemoteDto =
            serde_json::from_str(r#"{"p3rCastId": null, "p3rWallpaperSlug": null}"#)
                .expect("deserialize null p3r fields");
        let preserved = empty_remote.apply_to_local(&local);
        assert_eq!(preserved.p3r_cast_id.as_deref(), Some("deepseek"));
        assert_eq!(preserved.p3r_wallpaper_slug.as_deref(), Some("deepseek_s2"));

        // 4. 恶意路径穿越 slug 与非法角色 ID 必须被清洗拦截
        let dirty_remote: ThemeOverridesRemoteDto = serde_json::from_str(
            r#"{"p3rCastId": "unknown-cast", "p3rWallpaperSlug": "../evil.png"}"#,
        )
        .expect("deserialize dirty remote");
        let sanitized = dirty_remote.apply_to_local(&crate::theme::ThemeOverrides::default());
        assert!(sanitized.p3r_cast_id.is_none());
        assert!(sanitized.p3r_wallpaper_slug.is_none());

        // 5. None 字段跳过序列化（skip_serializing_if = "Option::is_none"）
        let default_dto = ThemeOverridesRemoteDto::default();
        let default_json = serde_json::to_value(&default_dto).expect("serialize default dto");
        assert!(default_json.get("p3rCastId").is_none());
        assert!(default_json.get("p3rWallpaperSlug").is_none());
    }

    #[test]
    fn test_v450_swarm_v2_dtos_and_seat_state_deserialization() {
        let tpl_json = r#"{
            "ok": true,
            "templates": [{
                "id": "author-verifier",
                "name": "红队守门编队",
                "description": "Author + Verifier + Stall Monitor",
                "protocol": {
                    "enforceFileOwnership": true,
                    "autoTriggerVerifier": true,
                    "verifierReadOnly": true,
                    "stallWatchdog": true
                },
                "roles": [
                    { "role": "author", "readOnly": false, "workspaceMode": "share", "mentionsOnly": true, "channel": "main" },
                    { "role": "verifier", "readOnly": true, "workspaceMode": "inherit", "mentionsOnly": true, "channel": "main" }
                ]
            }]
        }"#;
        let tpls: SwarmTemplatesResponse =
            serde_json::from_str(tpl_json).expect("deserialize templates");
        assert!(tpls.ok);
        assert_eq!(tpls.templates.len(), 1);
        assert_eq!(tpls.templates[0].id, "author-verifier");
        assert!(tpls.templates[0].protocol.verifier_read_only);
        assert!(tpls.templates[0].roles[1].read_only);

        let plan_json = r#"{
            "ok": true,
            "swarmId": "sw-v2-1",
            "plan": {
                "version": 1,
                "revision": 4,
                "goal": { "title": "AgentSoul 4.5 桌面端融合", "line": "P3R + Swarm v2 + Live2D" },
                "tasks": { "author-1": "实现桌面端融合 UI" },
                "threads": [{
                    "id": "th-ui",
                    "title": "桌面端面板",
                    "goal": "渲染 Plan 与多频道板",
                    "status": "active",
                    "channel": "dev",
                    "tasks": [
                        { "id": "t1", "title": "DTO", "status": "done", "member": "author-1" },
                        { "id": "t2", "title": "UI", "status": "in_progress", "member": "author-1" }
                    ]
                }]
            }
        }"#;
        let plan_resp: SwarmPlanResponse =
            serde_json::from_str(plan_json).expect("deserialize plan");
        assert!(plan_resp.ok);
        let plan = plan_resp.plan.expect("plan doc");
        assert_eq!(plan.revision, 4);
        assert_eq!(plan.goal.title, "AgentSoul 4.5 桌面端融合");
        assert_eq!(plan.threads[0].progress_counts(), (1, 2));

        let board_json = r#"{
            "ok": true,
            "swarmId": "sw-v2-1",
            "latestSeq": 18,
            "head": 18,
            "totalMatched": 1,
            "entries": [{
                "seq": 18,
                "time": "2026-12-22T12:00:00Z",
                "channel": "dev",
                "agent": "author-1",
                "mentions": ["verifier"],
                "refs": [12, 15],
                "tags": ["done"],
                "kind": "post",
                "text": "@verifier [done] 请复核 #12 #15"
            }],
            "channels": [{ "channel": "main", "count": 5, "lastSeq": 10 }, { "channel": "dev", "count": 8, "lastSeq": 18 }]
        }"#;
        let board: SwarmBoardResponse =
            serde_json::from_str(board_json).expect("deserialize board");
        assert_eq!(board.latest_seq, 18);
        assert_eq!(board.entries[0].seq, Some(18));
        assert_eq!(board.entries[0].channel.as_deref(), Some("dev"));
        assert_eq!(board.entries[0].refs, vec![12, 15]);
        assert_eq!(board.entries[0].tags, vec!["done".to_string()]);
        assert_eq!(board.channels[1].effective_name(), "dev");

        // 四态 + away 判定
        let w_work: TeamWorkerInfo =
            serde_json::from_str(r#"{"name":"a","status":"working","away":false}"#).unwrap();
        let w_wait: TeamWorkerInfo =
            serde_json::from_str(r#"{"name":"b","status":"waiting","away":true,"readOnly":true}"#)
                .unwrap();
        let w_stop: TeamWorkerInfo =
            serde_json::from_str(r#"{"name":"c","status":"stopped"}"#).unwrap();
        let w_kill: TeamWorkerInfo =
            serde_json::from_str(r#"{"name":"d","status":"working","killed":true}"#).unwrap();
        assert_eq!(SwarmMemberSeatState::from_worker(&w_work), SwarmMemberSeatState::Working);
        assert_eq!(SwarmMemberSeatState::from_worker(&w_wait), SwarmMemberSeatState::Waiting);
        assert!(w_wait.away && w_wait.read_only);
        assert_eq!(SwarmMemberSeatState::from_worker(&w_stop), SwarmMemberSeatState::Stopped);
        assert_eq!(SwarmMemberSeatState::from_worker(&w_kill), SwarmMemberSeatState::Killed);
    }
}
