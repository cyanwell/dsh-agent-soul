use super::echo_doctor_panel::{summarize_deprecated_vectors, summarize_fts_health};
use super::echo_panel::{
    classify_star_node, compute_starmap_layout, hit_test_projected_stars, project_star_3d,
    ProjectedStar, StarNodeClass,
};
use super::*;
use crate::api::ApiHub;
use crate::models::{
    AvatarInfo, DiagnoseItem, DiaryEntry, DiaryState, EchoAuthoritySourceCounts,
    EchoAuthoritySourceRow, EchoAuthoritySources, EchoDoctorCheck, GraphEdgeKindStat,
    GraphEnrichTotals, GraphTopologyEdge, GraphTopologyNode, GraphTopologyStats, HmmCandidateItem,
    HmmPushedItem, HuanqiPanelSession, McpServerView, McpToolBrief, OrganCard,
    StorageAnalyzeHealth, StorageArchiveShardInfo, StorageArchivesDomain, StorageDomainsBreakdown,
    StorageGraphDomain, StorageHotMetaDomain, StorageLegacyGraphHealth, StorageReclaimEstimate,
    StorageRecommendation, StorageVectorsDomain, StorageVectorsHealth,
};
use crate::theme::{set_active_theme, ThemeId};
use crate::ui_kit::check_text_no_tofu_symbols;
use serde_json::json;
use std::collections::HashMap;

fn sample_topology_response() -> GraphTopologyResponse {
    let mut edges_by_kind = HashMap::new();
    edges_by_kind.insert(
        "mo_anchor".into(),
        GraphEdgeKindStat {
            count: 10,
            ratio: 0.25,
            cross_platform: 8,
        },
    );
    edges_by_kind.insert(
        "semantic_bridge".into(),
        GraphEdgeKindStat {
            count: 18,
            ratio: 0.45,
            cross_platform: 18,
        },
    );
    edges_by_kind.insert(
        "co_entity".into(),
        GraphEdgeKindStat {
            count: 12,
            ratio: 0.30,
            cross_platform: 2,
        },
    );
    GraphTopologyResponse {
        ok: true,
        engine: Some("echo-graph-v2".into()),
        graph_ready: true,
        degraded: false,
        nodes: vec![
            GraphTopologyNode {
                id: "mo::mo:1".into(),
                kind: "mo".into(),
                source: "mo".into(),
                calls: 8,
                damping: 1.0,
                degree: 6,
                weight: 1.8,
                label: "[gain] 星图恒星锚点".into(),
                ptr: "墨:1".into(),
                active_pulse: 0.92,
                is_primary_chain: true,
                ..Default::default()
            },
            GraphTopologyNode {
                id: "dsh::w:10".into(),
                kind: "word".into(),
                source: "dsh".into(),
                calls: 3,
                damping: 1.0,
                degree: 4,
                weight: 1.2,
                label: "DSH 极速星团节点".into(),
                ptr: "log:dsh-s1#seq=10".into(),
                active_pulse: 0.55,
                is_primary_chain: false,
                ..Default::default()
            },
            GraphTopologyNode {
                id: "agy::w:22".into(),
                kind: "word".into(),
                source: "antigravity".into(),
                calls: 2,
                damping: 1.0,
                degree: 3,
                weight: 1.0,
                label: "Antigravity 极光节点".into(),
                ptr: "log:agy-s2#seq=22".into(),
                active_pulse: 0.0,
                is_primary_chain: false,
                ..Default::default()
            },
            GraphTopologyNode {
                id: "native::w:35".into(),
                kind: "summary".into(),
                source: "native".into(),
                calls: 1,
                damping: 1.0,
                degree: 2,
                weight: 0.9,
                label: "Native 外环星带".into(),
                ptr: "idx:cmp-35".into(),
                active_pulse: 0.0,
                is_primary_chain: false,
                ..Default::default()
            },
        ],
        edges: vec![
            GraphTopologyEdge {
                src: "mo::mo:1".into(),
                dst: "dsh::w:10".into(),
                kind: "mo_anchor".into(),
                weight: 0.9,
                cross_session: true,
                cross_platform: true,
                ..Default::default()
            },
            GraphTopologyEdge {
                src: "dsh::w:10".into(),
                dst: "agy::w:22".into(),
                kind: "semantic_bridge".into(),
                weight: 0.85,
                cross_session: true,
                cross_platform: true,
                ..Default::default()
            },
            GraphTopologyEdge {
                src: "agy::w:22".into(),
                dst: "native::w:35".into(),
                kind: "co_entity".into(),
                weight: 0.65,
                cross_session: true,
                cross_platform: false,
                ..Default::default()
            },
        ],
        stats: GraphTopologyStats {
            total_nodes: 120,
            total_edges: 40,
            sampled_nodes: 4,
            sampled_edges: 3,
            cross_platform_edges: 26,
            sampled_cross_platform_edges: 2,
            active_session_id: Some("desktop-live".into()),
            active_pulse_nodes: 2,
            damped_nodes: 0,
            edges_by_kind,
            ..Default::default()
        },
        ms: Some(11),
        ..Default::default()
    }
}

fn sample_storage_health_response() -> TieredStorageHealthResponse {
    TieredStorageHealthResponse {
        ok: true,
        readonly: true,
        tier_status: Some("partially-tiered".into()),
        domains: Some(StorageDomainsBreakdown {
            hot_meta: StorageHotMetaDomain {
                bytes: 80 * 1024 * 1024,
                wal_bytes: 128 * 1024,
                shm_bytes: 32 * 1024,
                total_bytes: 80 * 1024 * 1024 + 160 * 1024,
                page_size: 4096,
                page_count: 20480,
                freelist_count: 64,
                freelist_bytes: 262_144,
                journal_mode: Some("wal".into()),
            },
            vectors: StorageVectorsDomain {
                exists: true,
                bytes: 40 * 1024 * 1024,
                wal_bytes: 0,
                total_bytes: 40 * 1024 * 1024,
                isolated: true,
            },
            graph: StorageGraphDomain {
                exists: true,
                bytes: 16 * 1024 * 1024,
                wal_bytes: 0,
                total_bytes: 16 * 1024 * 1024,
                external_present: true,
            },
            archives: StorageArchivesDomain {
                exists: true,
                shard_count: 2,
                total_bytes: 12 * 1024 * 1024,
                shards: vec![
                    StorageArchiveShardInfo {
                        quarter: "2026Q1".into(),
                        shard_id: "echo-2026Q1".into(),
                        file_name: "echo-2026Q1.sqlite".into(),
                        bytes: 6 * 1024 * 1024,
                        words_count: 15000,
                        frames_count: 400,
                        ..Default::default()
                    },
                    StorageArchiveShardInfo {
                        quarter: "2026Q2".into(),
                        shard_id: "echo-2026Q2".into(),
                        file_name: "echo-2026Q2.sqlite".into(),
                        bytes: 6 * 1024 * 1024,
                        words_count: 18000,
                        frames_count: 520,
                        ..Default::default()
                    },
                ],
            },
            total_library_bytes: 148 * 1024 * 1024 + 160 * 1024,
        }),
        vectors_health: Some(StorageVectorsHealth {
            embedded_vectors_in_meta: true,
            meta_window_rows: 10000,
            meta_word_rows: 20000,
            active_model_keys: vec!["bge-m3".into()],
            deprecated_models_count: 2,
            deprecated_rows_in_meta: 12000,
            ..Default::default()
        }),
        legacy_graph_health: Some(StorageLegacyGraphHealth {
            has_legacy_graph_tables: true,
            lag_rows: 0,
            external_graph_present: true,
            can_safely_retire: true,
            ..Default::default()
        }),
        fts_health: Some(json!({"externalContent": true})),
        analyze_health: Some(StorageAnalyzeHealth {
            analyzed: false,
            has_stat1_table: false,
            stat1_rows: 0,
        }),
        reclaim_estimate: Some(StorageReclaimEstimate {
            estimated_hot_meta_shrink_bytes: 48 * 1024 * 1024,
            estimated_net_disk_savings_bytes: 32 * 1024 * 1024,
            ..Default::default()
        }),
        recommendations: vec![StorageRecommendation {
            severity: "high".into(),
            code: "DEPRECATED_VECTOR_MODELS".into(),
            message: "存在 2 个废弃向量模型，可安全回收".into(),
        }],
        ..Default::default()
    }
}

#[test]
fn test_01_starmap_3d_layout_projection_and_hit_testing() {
    let topo = sample_topology_response();
    assert_eq!(classify_star_node(&topo.nodes[0]), StarNodeClass::MoAnchor);
    assert_eq!(classify_star_node(&topo.nodes[1]), StarNodeClass::Dsh);
    assert_eq!(
        classify_star_node(&topo.nodes[2]),
        StarNodeClass::Antigravity
    );
    assert_eq!(
        classify_star_node(&topo.nodes[3]),
        StarNodeClass::NativeOther
    );

    let positions = compute_starmap_layout(&topo.nodes, &topo.edges);
    assert_eq!(positions.len(), 4);
    for p in &positions {
        assert!(p[0].is_finite() && p[1].is_finite() && p[2].is_finite());
    }

    // mo_anchor 恒星锚点应更靠近球心，平台星团节点位于外层球壳
    let r_mo = (positions[0][0].powi(2) + positions[0][1].powi(2) + positions[0][2].powi(2)).sqrt();
    let r_dsh =
        (positions[1][0].powi(2) + positions[1][1].powi(2) + positions[1][2].powi(2)).sqrt();
    assert!(
        r_mo < r_dsh,
        "mo anchor radius {r_mo} should be inner to dsh {r_dsh}"
    );

    // 验证 3D 透视投影与旋转 180° 深度翻转
    let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 500.0));
    let (p_front, z_front, persp_front) = project_star_3d([0.0, 0.0, 1.0], 0.0, 0.0, 1.0, rect);
    let (p_back, z_back, persp_back) = project_star_3d([0.0, 0.0, 1.0], PI, 0.0, 1.0, rect);
    assert!(z_front > 0.9 && z_back < -0.9);
    assert!(persp_front > persp_back);
    assert!((p_front.x - rect.center().x).abs() < 1e-3);
    assert!((p_back.x - rect.center().x).abs() < 1e-3);

    // 验证点击命中测试在重叠点处优先选中最靠前（depth_z 更大）的星点
    let stars = vec![
        ProjectedStar {
            index: 0,
            screen: pos2(200.0, 200.0),
            depth_z: -0.6,
            persp: 0.8,
            radius: 6.0,
        },
        ProjectedStar {
            index: 1,
            screen: pos2(201.0, 200.5),
            depth_z: 0.85,
            persp: 1.3,
            radius: 7.0,
        },
    ];
    assert_eq!(
        hit_test_projected_stars(&stars, pos2(200.5, 200.0)),
        Some(1)
    );
    assert_eq!(hit_test_projected_stars(&stars, pos2(450.0, 450.0)), None);
}

#[test]
fn test_02_hmm_candidates_state_transitions_and_promise_guard() {
    let mut state = PanelsState::default();
    let list_ev = ApiExtEvent::HmmCandidates(Ok(HmmCandidatesResponse {
        ok: true,
        engine: Some("echo-graph-hmm".into()),
        count: 3,
        total_matched: 3,
        pending_count: 3,
        candidates: vec![
            HmmCandidateItem {
                id: "cand-gain".into(),
                session_id: "s1".into(),
                r#type: "gain".into(),
                text: "完成 3D 星图跨平台联调".into(),
                status: "pending".into(),
                confidence: Some(0.93),
                primary_ptr: Some("log:s1#seq=12".into()),
                cross_platform: true,
                source_terms: vec!["星图".into(), "跨平台".into()],
                ..Default::default()
            },
            HmmCandidateItem {
                id: "cand-fact".into(),
                session_id: "s1".into(),
                r#type: "fact".into(),
                text: "测试搁置条目".into(),
                status: "pending".into(),
                confidence: Some(0.71),
                ..Default::default()
            },
            HmmCandidateItem {
                id: "cand-promise".into(),
                session_id: "s1".into(),
                r#type: "promise".into(),
                text: "承诺类条目不得自动写入".into(),
                status: "pending".into(),
                confidence: Some(0.88),
                ..Default::default()
            },
        ],
        ..Default::default()
    }));
    assert!(state.apply_ext_event(&list_ev).is_none());
    assert_eq!(state.hmm_candidates.as_ref().unwrap().pending_count, 3);

    // 1. 一键采纳落库
    let accept_ev = ApiExtEvent::HmmCandidateDecided {
        candidate_id: "cand-gain".into(),
        action: "accept".into(),
        result: Ok(HmmCandidateDecideResponse {
            ok: true,
            decision: Some("accept".into()),
            candidate: Some(HmmCandidateItem {
                id: "cand-gain".into(),
                status: "accepted".into(),
                ledger_row_id: Some(901),
                ..Default::default()
            }),
            ledger_row: Some(LedgerItem {
                row_id: 901,
                r#type: "gain".into(),
                text: "完成 3D 星图跨平台联调".into(),
                ..Default::default()
            }),
            ..Default::default()
        }),
    };
    let toast_ok = state.apply_ext_event(&accept_ev).unwrap();
    assert!(toast_ok.1 && toast_ok.0.contains("901"));
    assert_eq!(state.hmm_candidates.as_ref().unwrap().pending_count, 2);
    assert_eq!(
        state.hmm_candidates.as_ref().unwrap().candidates[0].status,
        "accepted"
    );
    assert_eq!(
        state.hmm_candidates.as_ref().unwrap().candidates[0].ledger_row_id,
        Some(901)
    );

    // 2. 搁置忽略
    let dismiss_ev = ApiExtEvent::HmmCandidateDecided {
        candidate_id: "cand-fact".into(),
        action: "dismiss".into(),
        result: Ok(HmmCandidateDecideResponse {
            ok: true,
            decision: Some("dismiss".into()),
            ..Default::default()
        }),
    };
    assert!(state.apply_ext_event(&dismiss_ev).unwrap().1);
    assert_eq!(state.hmm_candidates.as_ref().unwrap().pending_count, 1);
    assert_eq!(
        state.hmm_candidates.as_ref().unwrap().candidates[1].status,
        "dismissed"
    );

    // 3. promise 被后端安全红线硬拒，状态保持 pending 且原样展示错误码
    let promise_ev = ApiExtEvent::HmmCandidateDecided {
        candidate_id: "cand-promise".into(),
        action: "accept".into(),
        result: Ok(HmmCandidateDecideResponse {
            ok: false,
            code: Some("PROMISE_HUMAN_REQUIRED".into()),
            error: Some("候选《墨》决策接口硬拒 promise".into()),
            ..Default::default()
        }),
    };
    let toast_err = state.apply_ext_event(&promise_ev).unwrap();
    assert!(!toast_err.1 && toast_err.0.contains("PROMISE_HUMAN_REQUIRED"));
    assert_eq!(state.hmm_candidates.as_ref().unwrap().pending_count, 1);
    assert_eq!(
        state.hmm_candidates.as_ref().unwrap().candidates[2].status,
        "pending"
    );
}

#[test]
fn test_03_storage_health_maintain_and_enrich_readonly_feedback() {
    let mut state = PanelsState::default();
    let sh = sample_storage_health_response();
    let (dep_txt, _) = summarize_deprecated_vectors(&sh);
    assert!(dep_txt.contains("40.0%") && dep_txt.contains("2 模型"));
    let (fts_txt, _) = summarize_fts_health(&sh);
    assert!(fts_txt.contains("外置内容"));

    assert!(state
        .apply_ext_event(&ApiExtEvent::StorageHealth(Ok(sh)))
        .is_none());
    assert!(
        !state
            .storage_health
            .as_ref()
            .unwrap()
            .analyze_health
            .as_ref()
            .unwrap()
            .analyzed
    );

    let maint_ev = ApiExtEvent::StorageMaintain(Ok(StorageMaintainResponse {
        ok: true,
        readonly: false,
        skipped: false,
        actions: vec!["ANALYZE".into(), "PRAGMA optimize".into()],
        stat1_rows: 28,
        db_bytes: 80 * 1024 * 1024,
        ..Default::default()
    }));
    let toast = state.apply_ext_event(&maint_ev).unwrap();
    assert!(toast.1 && toast.0.contains("ANALYZE") && toast.0.contains("28"));
    assert!(
        state
            .storage_health
            .as_ref()
            .unwrap()
            .analyze_health
            .as_ref()
            .unwrap()
            .analyzed
    );

    // 织网只读拦截也必须诚实回显 false toast，绝不静默吞错
    let enrich_ro = ApiExtEvent::GraphEnrich(Ok(GraphEnrichResponse {
        ok: true,
        dry_run: false,
        readonly: true,
        written: false,
        reason: Some("只读模式禁止实网写边".into()),
        totals: Some(GraphEnrichTotals {
            nodes_upserted: 0,
            edges_upserted: 0,
            cross_platform_edges: 0,
        }),
        ..Default::default()
    }));
    let ro_toast = state.apply_ext_event(&enrich_ro).unwrap();
    assert!(!ro_toast.1 && ro_toast.0.contains("只读"));
}

#[test]
fn test_04_dual_theme_headless_all_panels_and_no_tofu_labels() {
    // 1. 审计全部 PANEL_UI_LABELS 零豆腐块
    for lbl in PANEL_UI_LABELS {
        assert!(
            check_text_no_tofu_symbols(lbl),
            "PANEL_UI_LABELS 包含高风险易乱码字符: {lbl}"
        );
    }
    assert_eq!(EchoSubTab::ALL.len(), 8);
    for sub in EchoSubTab::ALL {
        assert!(check_text_no_tofu_symbols(sub.label_zh()));
    }

    let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
    let mut state = PanelsState::default();
    // 预先标记已加载，避免无头测试期间发网络懒加载请求
    state.graph_topology_loaded = true;
    state.hmm_candidates_loaded = true;
    state.echo_v3.loaded = true;
    state.storage_health_loaded = true;

    // 注入核心数据
    state.apply_ext_event(&ApiExtEvent::GraphTopology(Ok(sample_topology_response())));
    state.apply_ext_event(&ApiExtEvent::StorageHealth(Ok(
        sample_storage_health_response(),
    )));
    state.apply_ext_event(&ApiExtEvent::HmmCandidates(Ok(HmmCandidatesResponse {
        ok: true,
        pending_count: 1,
        candidates: vec![HmmCandidateItem {
            id: "c1".into(),
            session_id: "s1".into(),
            r#type: "gain".into(),
            text: "双主题无头渲染验收".into(),
            status: "pending".into(),
            confidence: Some(0.95),
            cross_platform: true,
            primary_ptr: Some("log:s1#seq=1".into()),
            source_terms: vec!["双主题".into()],
            ..Default::default()
        }],
        ..Default::default()
    })));

    let auth_ev = ApiExtEvent::EchoAuthority(Ok(EchoAuthorityViewResponse {
        ok: Some(true),
        sources: Some(EchoAuthoritySources {
            available: Some(true),
            aligned: Some(true),
            truncated: Some(false),
            rows: Some(vec![EchoAuthoritySourceRow {
                source_id: Some("v4log".into()),
                namespace: Some("main".into()),
                generation: Some(4),
                state: Some("active".into()),
                counts: Some(EchoAuthoritySourceCounts {
                    words: Some(12800),
                    words_fts: Some(12800),
                    summaries: Some(320),
                    summaries_fts: Some(320),
                    ..Default::default()
                }),
                aligned: Some(true),
                ..Default::default()
            }]),
        }),
        ..Default::default()
    }));
    state.apply_ext_event(&auth_ev);

    state.apply_ext_event(&ApiExtEvent::EchoDoctor(Ok(EchoDoctorResponse {
        ok: true,
        overall: Some("healthy".into()),
        checks: vec![EchoDoctorCheck {
            id: Some("fts5".into()),
            name: Some("FTS5 对齐".into()),
            status: Some("ok".into()),
            ok: Some(true),
            message: Some("索引表与词表完全一致".into()),
            ms: Some(12),
            ..Default::default()
        }],
        ..Default::default()
    })));
    state.apply_ext_event(&ApiExtEvent::EchoSentinel(Ok(EchoSentinelResponse {
        ok: true,
        state: Some("healthy".into()),
        stale: Some(false),
        age_ms: Some(2500),
        ..Default::default()
    })));
    state.apply_ext_event(&ApiExtEvent::DiaryList(Ok(DiaryListResponse {
        at: Some("2026-12-03T00:00:00Z".into()),
        state: DiaryState {
            ok: true,
            code: "OK".into(),
            ..Default::default()
        },
        entries: vec![DiaryEntry {
            name: "2026-12-03.md".into(),
            title: "星系观测笔记".into(),
            size: 1024,
            mtime: Some(1764720000000.0),
        }],
    })));
    state.apply_ext_event(&ApiExtEvent::DiaryDoc {
        name: "2026-12-03.md".into(),
        result: Ok(DiaryDocResponse {
            ok: true,
            name: Some("2026-12-03.md".into()),
            title: Some("星系观测笔记".into()),
            text: Some("# 今日记事\n\n> 墨曜极光平稳运行\n\n- 完成了 7 子页模块化".into()),
            size: Some(1024),
            ..Default::default()
        }),
    });
    state.apply_ext_event(&ApiExtEvent::HuanqiPanel(Ok(HuanqiPanelResponse {
        ok: true,
        scanned: 3,
        judged: 3,
        sessions: vec![HuanqiPanelSession {
            session_id: "s_demo".into(),
            level: Some("watch".into()),
            median: Some(0.42),
            long_turns: 1,
            total_turns: 8,
            age_minutes: Some(2.5),
            ..Default::default()
        }],
        ..Default::default()
    })));
    state.apply_ext_event(&ApiExtEvent::Diagnose(Ok(DiagnoseResponse {
        ok: true,
        session: Some("s_demo".into()),
        frames: Some(48),
        total: 1,
        items: vec![DiagnoseItem {
            kind: "repeat".into(),
            from: Some(10),
            to: Some(14),
            door: vec!["log:s_demo#seq=10".into()],
            count: Some(3),
            why: Some("重复片段示例".into()),
            sample: Some("示例片段文本".into()),
            alive: Some(true),
        }],
        ..Default::default()
    })));
    state.apply_ext_event(&ApiExtEvent::Autonomy(Ok(AutonomyResponse {
        ok: true,
        resolved: true,
        phase: Some("idle".into()),
        idle_minutes: Some(5.0),
        lead_source: Some("ledger".into()),
        verdict: Some(json!({"enabled": true, "todayRuns": 1, "dailyBudget": 6})),
        ..Default::default()
    })));
    state.apply_ext_event(&ApiExtEvent::Organs(Ok(OrgansResponse {
        at: Some("2026-12-03T00:00:00Z".into()),
        organs: vec![OrganCard {
            name: "换气".into(),
            key: Some("huanqi".into()),
            value: json!("0 / 3"),
            note: Some("运行平稳".into()),
            level: Some("ok".into()),
            error: None,
        }],
    })));
    state.apply_ext_event(&ApiExtEvent::McpHubStatus(Ok(McpHubStatusResponse {
        ok: true,
        total: 1,
        connected: 1,
        error: json!(0),
        disconnected: 0,
        total_tools: 3,
        servers: vec![McpServerView {
            id: "fs-tools".into(),
            name: "Local FS MCP".into(),
            transport: "stdio".into(),
            enabled: true,
            status: "connected".into(),
            tool_count: 3,
            tools: vec![McpToolBrief {
                name: "read_text".into(),
                ..Default::default()
            }],
            ..Default::default()
        }],
    })));
    state.apply_ext_event(&ApiExtEvent::Avatars(Ok(AvatarsListResponse {
        ok: true,
        active_id: "default".into(),
        stage_mode: "live2d".into(),
        avatars: vec![AvatarInfo {
            id: "default".into(),
            name: "默认".into(),
            builtin: true,
            ..Default::default()
        }],
        error: None,
    })));

    // 验证 HMM 独立会话窗口 5 态演进
    state.record_hmm_observe(&HmmObserveResponse {
        ok: true,
        session_id: "win-s1".into(),
        turn: 1,
        topic_epoch: 1,
        continuity: 0.3,
        active_node_count: 5,
        ..Default::default()
    });
    assert_eq!(state.hmm_windows["win-s1"].phase, HmmWindowPhase::Observing);
    state.record_hmm_observe(&HmmObserveResponse {
        ok: true,
        session_id: "win-s1".into(),
        turn: 2,
        topic_epoch: 1,
        continuity: 0.85,
        active_node_count: 9,
        pushed: Some(HmmPushedItem {
            node_id: "w:10".into(),
            ptr: Some("log:win-s1#seq=2".into()),
            ephemeral_weight: 0.88,
            turns_accumulated: 2,
            snippet: Some("装载首链".into()),
            reasoning_trace: vec![HmmTraceStep {
                turn: 1,
                node_id: "w:10".into(),
                ptr: Some("log:win-s1#seq=2".into()),
                kind: "seed".into(),
                ..Default::default()
            }],
            ..Default::default()
        }),
        ..Default::default()
    });
    assert_eq!(state.hmm_windows["win-s1"].phase, HmmWindowPhase::Loaded);

    let ctx = egui::Context::default();
    crate::theme::apply_theme_for(&ctx, crate::theme::active_theme());
    let latency_hist = vec![12.0_f32, 16.0, 14.0];

    // 在「墨曜蝶影」与「大肥鱼·深海鲸歌」双主题下全量无头渲染验证
    for theme in ThemeId::ALL {
        set_active_theme(theme);
        for sub in EchoSubTab::ALL {
            state.echo_sub_tab = sub;
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_echo_panel(ui, &api, &mut state, 1.5);
                });
            });
            assert!(
                !out.shapes.is_empty(),
                "theme {:?} ECHO subtab {:?} rendered empty",
                theme,
                sub
            );
        }

        for vsub in VitalSubTab::ALL {
            state.vital_sub_tab = vsub;
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_vital_panel_with_state(
                        ui,
                        &api,
                        &mut state,
                        true,
                        Some(14),
                        &latency_hist,
                        None,
                        None,
                        None,
                        1.5,
                    );
                });
            });
            assert!(
                !out.shapes.is_empty(),
                "theme {:?} Vital subtab {:?} rendered empty",
                theme,
                vsub
            );
        }

        let out_pl = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_plugins_panel(ui, &api, &mut state, 1.5);
            });
        });
        assert!(!out_pl.shapes.is_empty());

        let out_dc = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_dualcore_panel(ui, &api, &mut state, 1.5);
            });
        });
        assert!(!out_dc.shapes.is_empty());

        let out_fed = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_federation_panel(ui, &api, &mut state, 1.5);
            });
        });
        assert!(!out_fed.shapes.is_empty());
    }
    // 恢复默认主题，避免影响同进程其它单元测试
    set_active_theme(ThemeId::AstralLiquidGlass);
}

#[test]
fn test_05_panels_source_zero_tofu_symbols() {
    let sources: &[(&str, &str)] = &[
        ("panels/mod.rs", include_str!("mod.rs")),
        ("panels/echo_panel.rs", include_str!("echo_panel.rs")),
        (
            "panels/echo_v3_observatory.rs",
            include_str!("echo_v3_observatory.rs"),
        ),
        (
            "panels/echo_hmm_panel.rs",
            include_str!("echo_hmm_panel.rs"),
        ),
        (
            "panels/echo_doctor_panel.rs",
            include_str!("echo_doctor_panel.rs"),
        ),
        ("panels/vital_panel.rs", include_str!("vital_panel.rs")),
        ("panels/plugins_panel.rs", include_str!("plugins_panel.rs")),
        (
            "panels/federation_panel.rs",
            include_str!("federation_panel.rs"),
        ),
        ("panels/dejavu_panel.rs", include_str!("dejavu_panel.rs")),
        (
            "panels/committee_panel.rs",
            include_str!("committee_panel.rs"),
        ),
        (
            "panels/cognitive_panel.rs",
            include_str!("cognitive_panel.rs"),
        ),
    ];
    for &(file_name, src) in sources {
        for (line_no, line) in src.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            assert!(
                check_text_no_tofu_symbols(line),
                "{} 第 {} 行检出易乱码 Unicode/Emoji/箭头符号: {}",
                file_name,
                line_no + 1,
                trimmed
            );
        }
    }
}

#[test]
fn test_06_dejavu_and_committee_models_layout_and_dual_theme_render() {
    use super::committee_panel::{compute_state_machine_rects, COMMITTEE_MAIN_STATES};
    use crate::models::{
        CommitteeGraphResponse, CommitteeOverviewResponse, DejaVuCardsResponse,
        DejaVuContinuityStatusResponse, DejaVuStatusResponse,
    };

    // 1. 验证既视感 3.0 与智能体委员会 JSON 反序列化
    let dv_st: DejaVuStatusResponse = serde_json::from_str(
        r#"{"ok":true,"engine":{"ready":true,"device":"dml","activeCardsLoaded":36},"worker":{"enabled":true,"running":false,"llmReady":true,"stats":{"rounds":5}},"counts":{"active":36,"archived":2,"seeds":1,"events":12}}"#,
    )
    .unwrap();
    assert!(dv_st.ok && dv_st.counts.active == 36);

    let dv_cards: DejaVuCardsResponse = serde_json::from_str(
        r#"{"ok":true,"count":1,"cards":[{"cardId":"bc:demo","topic":"测试主题","scope":"仅测试","cardKind":"status","status":"active","currentText":"现状测试文本","updatedAt":"2026-12-04T00:00:00Z","confirmCount":2,"conflictScore":1.2,"threshold":3.5,"pendingText":"待定新动向","evidencePtrs":["log:s1#seq=1"],"history":[{"id":1,"cardId":"bc:demo","text":"旧版","validFrom":"2026-12-01","validUntil":"2026-12-04","reason":"flip"}]}]}"#,
    )
    .unwrap();
    assert_eq!(dv_cards.cards.len(), 1);

    let dv_cont: DejaVuContinuityStatusResponse = serde_json::from_str(
        r#"{"ok":true,"arm":{"armed":true,"mode":"latest_tail","targetHost":"antigravity","sourceSummary":"最近主会话热尾","estTokens":620},"remainingSec":1200,"mainSessions":[{"sessionId":"agy-s1","host":"antigravity","cleanTurns":5,"lastAt":"2026-12-04T00:00:00Z","lastUserPreview":"继续推进"}],"logs":[]}"#,
    )
    .unwrap();
    assert!(dv_cont.arm.armed && dv_cont.main_sessions.len() == 1);

    let cm_ov: CommitteeOverviewResponse = serde_json::from_str(
        r#"{"ok":true,"total":1,"hosts":{"dsh":{"online":true},"antigravity":{"online":false}},"committees":[{"committeeId":"cm_1","swarmId":"sw_1","phase":"EXECUTING","deliberationMode":"blind_then_debate","acceptanceProfile":"standard","topic":"架构评审","memberCount":3}]}"#,
    )
    .unwrap();
    assert_eq!(cm_ov.committees.len(), 1);

    let cm_g: CommitteeGraphResponse = serde_json::from_str(
        r#"{"ok":true,"schemaVersion":1,"rev":"2026-12-03T15:07:06.341Z|0|89|0|24","generatedAt":"2026-12-04T04:17:42.905Z","stateMachine":{"states":["OPEN","EXECUTING"],"currentPhase":"EXECUTING","phaseHistory":[{"from":null,"to":"OPEN","reason":"convene","at":"2026-12-04T00:00:00Z"},{"from":"OPEN","to":"EXECUTING","reason":"start","at":"2026-12-04T00:05:00Z"}]},"committee":{"committeeId":"cm_1","swarmId":"sw_1","phase":"EXECUTING","sealed":false,"identityRevealed":true,"topic":"架构评审","question":"方案选择","deliberationMode":"blind_then_debate","acceptanceProfile":"standard","memberCount":3},"discussion":{"sealed":false,"phase":"EXECUTING","activeRound":1,"maxRounds":2,"claims":[{"claimId":"C1","status":"open","text":"采用独立插件方案"}],"warnings":[]},"sessions":[{"key":"chair","name":"chair","role":"chair","tier":1,"status":"waiting","host":"external","budget":{"usedTurns":1,"maxTurns":20},"placement":{"mainNode":"phase:EXECUTING"}},{"key":"anon-1","role":null,"tier":null,"status":null,"placement":{"mainNode":null}}],"dag":{"dagId":"dag_1","waves":[{"wave":0,"nodes":["n1"]}],"nodes":[{"id":"n1","title":"实现模块","status":"running","ownerMember":"m1","dependsOn":[],"readOnly":false,"writeScope":["src/"],"attempts":1,"reworkCount":0,"report":{"status":null,"summary":"进行中","handoffConclusion":null}}],"activeLocks":[{"nodeId":"n1","scopes":["src/"],"ownerMember":"m1","stale":false,"isWildcard":false}],"waitingLock":[{"nodeId":"n2","ownerMember":"m2","writeScope":["src/"],"blockedBy":["n1"],"since":"2026-12-04T00:05:00Z"}]},"forensic":{"passed":true,"changedFiles":["src/a.mjs"],"scopeViolations":[],"cheatSignals":[],"commandResults":[{"command":"node --test","ok":true,"exitCode":0,"durationMs":120}]},"board":[{"seq":1,"channel":null,"kind":null,"agent":"chair","text":"启动执行"}],"attentions":[{"id":"att1","kind":"stall","agent":"eng-1","summary":"无进展","acked":false}],"hosts":null}"#,
    )
    .unwrap();
    assert_eq!(cm_g.state_machine.current_phase, "EXECUTING");
    assert_eq!(cm_g.rev, "2026-12-03T15:07:06.341Z|0|89|0|24");
    assert_eq!(cm_g.dag.as_ref().unwrap().waves.len(), 1);
    assert_eq!(
        cm_g.dag.as_ref().unwrap().active_locks[0].display_scope(),
        "src/"
    );
    assert_eq!(cm_g.dag.as_ref().unwrap().waiting_lock.len(), 1);
    assert_eq!(cm_g.attentions[0].member.as_deref(), Some("eng-1"));

    // 2. 验证 14 态矢量状态机布局坐标有限且无负宽高
    let rects =
        compute_state_machine_rects(Rect::from_min_size(pos2(0.0, 0.0), vec2(760.0, 162.0)));
    assert_eq!(rects.len(), COMMITTEE_MAIN_STATES.len());
    for (_, r) in &rects {
        assert!(r.width() > 20.0 && r.height() >= 36.0);
    }

    // 3. 双主题无头渲染既视感 3.0 与智能体委员会全子页
    let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
    let mut state = PanelsState::default();
    state.dejavu_loaded = true;
    state.committee_loaded = true;
    state.apply_ext_event(&ApiExtEvent::DejaVuStatus(Ok(dv_st)));
    state.apply_ext_event(&ApiExtEvent::DejaVuCards(Ok(dv_cards)));
    state.apply_ext_event(&ApiExtEvent::DejaVuContinuityStatus(Ok(dv_cont)));
    state.apply_ext_event(&ApiExtEvent::CommitteeOverview(Ok(cm_ov)));
    state.committee_selected_id = Some("cm_1".to_string());
    state.apply_ext_event(&ApiExtEvent::CommitteeGraph {
        committee_id: "cm_1".to_string(),
        result: Ok(cm_g),
    });

    let ctx = egui::Context::default();
    crate::theme::apply_theme_for(&ctx, crate::theme::active_theme());
    for theme in ThemeId::ALL {
        set_active_theme(theme);
        for sub in DejaVuSubTab::ALL {
            assert!(check_text_no_tofu_symbols(sub.label_zh()));
            state.dejavu_sub_tab = sub;
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_dejavu_panel(ui, &api, &mut state, 1.2);
                });
            });
            assert!(!out.shapes.is_empty());
        }
        for sub in CommitteeSubTab::ALL {
            assert!(check_text_no_tofu_symbols(sub.label_zh()));
            state.committee_sub_tab = sub;
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_committee_panel(ui, &api, &mut state, 1.2);
                });
            });
            assert!(!out.shapes.is_empty());
        }
    }
    set_active_theme(ThemeId::AstralLiquidGlass);
}

#[test]
fn test_07_echo_v31_observatory_contract_and_render() {
    use super::echo_v3_observatory::{
        parse_condition_terms, render_echo_v3_observatory_subtab, ECHO_V31_UI_LABELS,
    };
    use crate::models::EchoV31OverviewResponse;

    // 1. 零豆腐块：校验 v3.1 静态标签与条件词解析
    for label in ECHO_V31_UI_LABELS {
        assert!(
            check_text_no_tofu_symbols(label),
            "ECHO v3.1 标签检出易乱码符号: {label}"
        );
    }
    assert_eq!(
        parse_condition_terms(" 测试环境 , 旧架构，测试环境 ; 沙盒\n "),
        vec!["测试环境", "旧架构", "沙盒"]
    );

    // 2. 反序列化完整 ECHO v3.1 overview 并无头渲染双主题（暗色 + 瓷白浅色）
    let ov: EchoV31OverviewResponse = serde_json::from_str(
        r#"{
            "ok": true,
            "version": "echo/3.1",
            "hygiene": {
                "quarantinedCount": 5,
                "byKind": { "injection": 1, "secondhand_transcript": 2, "duplicate_mo": 2 },
                "lastScan": {
                    "scannedRows": 300,
                    "findings": { "injection": 1, "secondhand_transcript": 2, "duplicate_mo": 2 },
                    "at": "2026-12-11T02:10:00Z"
                }
            },
            "conditions": {
                "count": 1,
                "recentExcludedCount": 3,
                "items": [{ "id": 1, "moId": 100, "notApplicableWhen": ["测试环境"], "applicableWhen": [], "note": "测试排除" }]
            },
            "blindspots": {
                "openCount": 1,
                "resolvedCount": 1,
                "items": [
                    { "topic": "量子芯片参数", "abstainCount": 3, "status": "open", "lastQueriedAt": "2026-12-11T02:00:00Z", "sampleQueries": ["退相干时间"] },
                    { "topic": "已归档主题", "abstainCount": 2, "status": "resolved", "lastQueriedAt": "2026-12-10T10:00:00Z", "sampleQueries": [] }
                ]
            }
        }"#,
    )
    .unwrap();

    let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
    let mut state = PanelsState::default();
    state.echo_v3.loaded = true;
    state.echo_v3.v31_overview = Some(ov);
    state.echo_v3.v31_scan_samples = vec![serde_json::json!({
        "kind": "injection",
        "ptr": "v4log:demo#seq=3",
        "snippet": "sample injection snippet"
    })];

    let ctx = egui::Context::default();
    crate::theme::apply_theme_for(&ctx, crate::theme::active_theme());
    for theme in [ThemeId::AstralLiquidGlass, ThemeId::HorizonPorcelain] {
        set_active_theme(theme);
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_echo_v3_observatory_subtab(ui, &api, &mut state, 1.0);
            });
        });
        assert!(!out.shapes.is_empty());
    }
    set_active_theme(ThemeId::AstralLiquidGlass);
}

#[test]
fn test_08_echo_embedder_upgrade_contract_and_dual_theme_render() {
    use super::echo_v3_observatory::{render_echo_v3_observatory_subtab, ECHO_V31_UI_LABELS};
    use crate::models::EchoEmbedderStatusResponse;

    // 1. 零豆腐块：校验全部 Embedder + v3.1 静态标签
    for label in ECHO_V31_UI_LABELS {
        assert!(
            check_text_no_tofu_symbols(label),
            "ECHO v3.1 / Embedder 标签检出易乱码符号: {label}"
        );
    }

    // 2. 构造三组典型运行态：未安装推荐态、后台下载中、激活后后台增量建窗态
    let idle_rec: EchoEmbedderStatusResponse = serde_json::from_str(
        r#"{
            "ok": true,
            "activeTier": "bge-small-zh",
            "effectiveSearchTier": "bge-small-zh",
            "recommendedTier": "qwen3-0.6b",
            "hardware": { "gpuName": "NVIDIA RTX", "hasDiscreteGpu": true, "totalRamGb": 24.0 },
            "tiers": [
                { "tier": "bge-small-zh", "modelId": "BAAI/bge-small-zh-v1.5", "displayName": "出厂轻量 · bge-small-zh (512d)", "dimension": 512, "approxSizeMb": 24, "installed": true, "active": true, "bundled": true, "windowCount": 477949, "coveragePct": 100 },
                { "tier": "qwen3-0.6b", "modelId": "onnx-community/Qwen3-Embedding-0.6B-ONNX", "displayName": "高配旗舰 · Qwen3-Embedding-0.6B (1024d)", "dimension": 1024, "approxSizeMb": 596, "installed": false, "active": false, "bundled": false, "windowCount": 0, "coveragePct": 0 }
            ],
            "download": { "state": "idle", "activeTier": null, "pct": 0, "bytesDownloaded": 0, "bytesTotal": 0, "error": null },
            "buildJob": { "running": false, "tier": null, "processedWords": 0, "writtenWindows": 0, "lastError": null }
        }"#,
    )
    .unwrap();

    let mut downloading = idle_rec.clone();
    downloading.download.state = "downloading".to_string();
    downloading.download.active_tier = Some("qwen3-0.6b".to_string());
    downloading.download.pct = 48;
    downloading.download.bytes_downloaded = 290 * 1024 * 1024;
    downloading.download.bytes_total = 596 * 1024 * 1024;

    let mut building = idle_rec.clone();
    building.active_tier = "qwen3-0.6b".to_string();
    building.effective_search_tier = "bge-small-zh".to_string();
    building.tiers[0].active = false;
    building.tiers[1].installed = true;
    building.tiers[1].active = true;
    building.tiers[1].window_count = 3200;
    building.tiers[1].coverage_pct = 24.5;
    building.build_job.running = true;
    building.build_job.tier = Some("qwen3-0.6b".to_string());
    building.build_job.processed_words = 1200;
    building.build_job.written_windows = 3200;

    let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
    let ctx = egui::Context::default();
    crate::theme::apply_theme_for(&ctx, crate::theme::active_theme());

    for status in [idle_rec, downloading, building] {
        let mut state = PanelsState::default();
        state.echo_v3.loaded = true;
        state.echo_v3.embedder_status = Some(status);
        let expect_active = state.echo_v3.is_embedder_job_active();
        if expect_active {
            state.echo_v3.last_embedder_poll =
                std::time::Instant::now() - std::time::Duration::from_secs(3);
            assert!(state.echo_v3.should_poll_embedder_status());
            assert!(!state.echo_v3.should_poll_embedder_status());
        } else {
            assert!(!state.echo_v3.should_poll_embedder_status());
        }
        for theme in [ThemeId::AstralLiquidGlass, ThemeId::HorizonPorcelain] {
            set_active_theme(theme);
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_echo_v3_observatory_subtab(ui, &api, &mut state, 1.2);
                });
            });
            assert!(!out.shapes.is_empty());
        }
    }
    set_active_theme(ThemeId::AstralLiquidGlass);
}

#[test]
fn test_always_on_v25_emotion_live_state_and_timeline_parsing() {
    let mut ao = super::AlwaysOnIntentState::default();
    let payload = serde_json::json!({
        "ok": true,
        "initialized": true,
        "autoBootstrapped": true,
        "sensorEnabled": true,
        "emotion": {
            "enabled": true,
            "dominantEmotion": "curious",
            "moodValence": 0.48,
            "moodArousal": 0.62,
            "intensity": 0.77,
            "liveState": {
                "dominantEmotion": "curious",
                "moodValence": 0.48,
                "moodArousal": 0.62,
                "intensity": 0.77,
                "lastSource": "chat_turn",
                "lastReason": "用户追问了架构设计细节",
                "lastUpdatedAtMs": 1733900000000u64
            },
            "profile": { "preset": "lively" },
            "emotionTimeline": [
                {
                    "atMs": 1733899900000u64,
                    "at": "2026-12-11T07:50:00Z",
                    "sessionId": "s_demo_1",
                    "emotion": "warm",
                    "emotionZh": "温柔关切",
                    "cluster": "care",
                    "moodValence": 0.61,
                    "moodArousal": 0.30,
                    "intensity": 0.55,
                    "source": "chat_turn",
                    "reason": "日常问候触发正向亲和"
                },
                {
                    "atMs": 1733900000000u64,
                    "at": "2026-12-11T08:00:00Z",
                    "sessionId": "s_demo_1",
                    "emotion": "curious",
                    "emotionZh": "好奇倾听",
                    "cluster": "explore",
                    "moodValence": 0.48,
                    "moodArousal": 0.62,
                    "intensity": 0.77,
                    "source": "chat_turn",
                    "reason": "用户追问了架构设计细节"
                }
            ],
            "effectiveRulePools": {}
        }
    });

    ao.apply_status_json(&payload);
    assert!(ao.initialized);
    assert!(ao.auto_bootstrapped);
    assert!(ao.sensor_enabled);
    assert!(ao.emotion_enabled);
    assert_eq!(ao.dominant_emotion, "curious");
    assert_eq!(ao.preset_label, "lively");
    assert!(
        (ao.mood_valence - 0.48).abs() < 1e-4,
        "must use real backend valence"
    );
    assert!(
        (ao.mood_arousal - 0.62).abs() < 1e-4,
        "must use real backend arousal"
    );
    assert!((ao.mood_intensity - 0.77).abs() < 1e-4);
    assert_eq!(ao.live_last_source.as_deref(), Some("chat_turn"));
    assert_eq!(
        ao.live_last_reason.as_deref(),
        Some("用户追问了架构设计细节")
    );
    assert_eq!(ao.emotion_timeline.len(), 2);
    assert_eq!(ao.emotion_timeline[0].emotion, "warm");
    assert_eq!(ao.emotion_timeline[1].emotion_zh, "好奇倾听");
    assert_eq!(ao.emotion_timeline[1].session_id, "s_demo_1");
}

#[test]
fn test_always_on_v25_rules_parsing_and_cognitive_subtab_render() {
    let mut state = PanelsState::default();
    state.cognitive_sub_tab = super::CognitiveSubTab::AlwaysOnIntent;
    let payload = serde_json::json!({
        "ok": true,
        "initialized": false,
        "autoBootstrapped": false,
        "sensorEnabled": false,
        "rules": [
            {
                "id": "rb_ambient_1",
                "title": "长时编码卡壳提醒",
                "domain": "task",
                "enabled": true,
                "pinned": false,
                "priority": 65,
                "outreach": "OUT_AMBIENT",
                "tonePreset": "gentle_short"
            },
            {
                "id": "rb_dnd_game",
                "title": "全屏游戏绝对勿扰",
                "domain": "boundary",
                "enabled": true,
                "pinned": true,
                "priority": 95,
                "outreach": "OUT_SILENT",
                "tonePreset": "silent_observe"
            },
            {
                "id": "rb_paused_life",
                "title": "深夜休息轻问候",
                "domain": "life",
                "enabled": false,
                "pinned": false,
                "priority": 40,
                "outreach": "OUT_INVITE",
                "tonePreset": "playful_brief"
            }
        ],
        "emotion": {
            "enabled": true,
            "dominantEmotion": "happy",
            "moodValence": 0.72,
            "moodArousal": 0.58,
            "intensity": 0.81,
            "emotionTimeline": []
        }
    });

    state.always_on_intent.apply_status_json(&payload);
    assert!(!state.always_on_intent.initialized);
    assert!(!state.always_on_intent.sensor_enabled);
    assert_eq!(state.always_on_intent.rules.len(), 3);
    assert_eq!(state.always_on_intent.rules_count, 2);
    // pinned 规则优先排首位
    assert_eq!(state.always_on_intent.rules[0].id, "rb_dnd_game");
    assert_eq!(state.always_on_intent.rules[0].outreach, "OUT_SILENT");
    assert!(state.always_on_intent.rules[0].pinned);
    assert_eq!(state.always_on_intent.rules[1].id, "rb_ambient_1");
    assert!(!state.always_on_intent.rules[2].enabled);

    // 验证未初始化引导卡片 + 规则列表 + 情绪演化轨无头双主题渲染不崩溃
    let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
    let ctx = egui::Context::default();
    crate::theme::apply_theme_for(&ctx, ThemeId::AstralLiquidGlass);
    let out = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let _ = super::render_cognitive_panel_with_actions(ui, &api, &mut state, 1.0);
        });
    });
    assert!(!out.shapes.is_empty());
}

#[test]
fn v42_echo_observatory_isotropy_vault_and_hybrid_trace_dual_theme_headless() {
    use crate::models::{
        EchoIsotropyFrame, EchoIsotropyStatusResponse, EchoV4GovernanceBundle, EchoVaultAudit,
        EchoVaultHistoryResponse, EchoVaultPermissions, EchoVaultSnapshot, EchoVaultStatusResponse,
        EchoVaultVersionItem,
    };

    let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
    let prev = crate::theme::active_theme();

    let mut state = PanelsState::default();
    state.echo_v3.loaded = true;
    state.echo_v3.v4_governance = Some(EchoV4GovernanceBundle {
        isotropy: Some(EchoIsotropyStatusResponse {
            ok: true,
            state: "softwhite".to_string(),
            frame_count: 1,
            active_frame: Some(EchoIsotropyFrame {
                frame_id: "iso-01".to_string(),
                model_key: "bge-small-zh".to_string(),
                source: "windows".to_string(),
                dim: 512,
                whiten_k: 16,
                whiten_eps: 0.001,
                noise_mean: 0.13,
                noise_std: 0.055,
                sample_count: 1024,
                corpus_count: 4200,
                current_corpus_count: 4250,
                is_active: true,
                rebuild_needed: false,
                state: "softwhite".to_string(),
                computed: true,
                projectable: true,
                approved_for_deploy: true,
                created_at: None,
            }),
            frames: Vec::new(),
            ms: Some(3),
            error: None,
        }),
        vault_status: Some(EchoVaultStatusResponse {
            ok: true,
            available: true,
            mode: "gene_vault".to_string(),
            snapshot: Some(EchoVaultSnapshot {
                version_id: "gv-003".to_string(),
                activation_epoch: 3,
                ..Default::default()
            }),
            audit: Some(EchoVaultAudit {
                ok: true,
                pointer_ok: true,
                active_version_id: Some("gv-003".to_string()),
                activation_epoch: 3,
                transition_chain_valid: true,
                total_versions: 2,
                verified_compatible_count: 2,
                ..Default::default()
            }),
            compatible_fallbacks: vec![EchoVaultVersionItem {
                version_id: "gv-002".to_string(),
                status: "verified".to_string(),
                compatible: true,
                integrity_ok: true,
                ..Default::default()
            }],
            permissions: EchoVaultPermissions {
                readonly: false,
                can_approve: true,
                can_rollback: true,
            },
            ..Default::default()
        }),
        vault_history: Some(EchoVaultHistoryResponse {
            ok: true,
            available: true,
            total_versions: 2,
            versions: vec![
                EchoVaultVersionItem {
                    version_id: "gv-003".to_string(),
                    status: "active".to_string(),
                    compatible: true,
                    integrity_ok: true,
                    ..Default::default()
                },
                EchoVaultVersionItem {
                    version_id: "gv-002".to_string(),
                    status: "verified".to_string(),
                    compatible: true,
                    integrity_ok: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        }),
        errors: Vec::new(),
    });

    // 同时喂入数组形态和对象形态的 ECHO hybrid-search 归因结果
    let hybrid_resp: EchoSearchResponse = serde_json::from_str(
        r#"{
        "ok": true,
        "engine": "echo-hybrid-p0",
        "query": "7310",
        "crag": { "verdict": "high", "confidence": 0.92, "abstained": false },
        "results": [
            {
                "ptr": "v4log:s1#seq=10",
                "snippet": "生产端口 7310",
                "score": 0.88,
                "rrfScore": 0.032,
                "vectorScore": 0.84,
                "zScore": 5.1,
                "channels": ["fts", "vector"],
                "ranks": { "fts": 1, "vector": 2 },
                "temporalBoost": 0.15,
                "signedDelta": 0.04,
                "suppressedBy": null
            },
            {
                "ptr": "v4log:s1#seq=4",
                "snippet": "旧端口 7300",
                "score": 0.21,
                "channels": { "fts": 0.4, "dense": 0.25 },
                "temporalBoost": { "recent": 0.1 },
                "signedDelta": -0.18,
                "suppressedBy": ["v4log:s1#seq=10"],
                "superseded": true,
                "supersededBy": "v4log:s1#seq=10"
            }
        ]
    }"#,
    )
    .unwrap();
    state.echo_search_result = Some(hybrid_resp);
    state.echo_trace_expanded.insert(0);
    state.echo_trace_expanded.insert(1);

    for theme in [ThemeId::AbyssalBiolume, ThemeId::NeoCeladonEditorial] {
        set_active_theme(theme);
        let ctx = egui::Context::default();
        crate::theme::apply_theme_for(&ctx, theme);
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1280.0, 820.0),
            )),
            ..Default::default()
        };

        state.echo_sub_tab = EchoSubTab::Search;
        let out_search = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_echo_panel(ui, &api, &mut state, 1.0);
            });
        });
        assert!(!out_search.shapes.is_empty());

        state.echo_sub_tab = EchoSubTab::Observatory;
        let out_obs = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                super::render_echo_v3_observatory_subtab(ui, &api, &mut state, 1.0);
            });
        });
        assert!(!out_obs.shapes.is_empty());

        // 空态冒烟验证
        let mut empty_state = PanelsState::default();
        empty_state.echo_v3.loaded = true;
        let out_empty = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                super::render_echo_v3_observatory_subtab(ui, &api, &mut empty_state, 1.0);
            });
        });
        assert!(!out_empty.shapes.is_empty());
    }

    set_active_theme(prev);
}

#[test]
fn desktop_crash_killer_utf8_helpers_and_highlight_no_panic() {
    // 1. safe_char_slice: CJK, empty, reversed, out-of-range
    assert_eq!(super::safe_char_slice("", 0, 5), "");
    assert_eq!(super::safe_char_slice("你好世界测试", 1, 4), "好世界");
    assert_eq!(super::safe_char_slice("你好世界", 3, 99), "界");
    assert_eq!(super::safe_char_slice("你好世界", 4, 2), "");
    assert_eq!(super::safe_char_slice("你好世界", 10, 12), "");
    assert_eq!(super::safe_char_slice("2026-12-25T10:30:45Z", 11, 19), "10:30:45");
    assert_eq!(super::safe_char_slice("2026年12月25日T10:30:45", 5, 19), "12月25日T10:30:4");

    // 2. safe_truncate_bytes: every byte cut inside multi-byte CJK stays valid UTF-8
    let sample = "你好世界Agent";
    for max_b in 0..=sample.len() + 4 {
        let cut = super::safe_truncate_bytes(sample, max_b);
        assert!(cut.len() <= max_b);
        assert!(sample.starts_with(cut));
    }
    assert_eq!(super::safe_truncate_bytes("你好", 2), "");
    assert_eq!(super::safe_truncate_bytes("你好", 3), "你");
    assert_eq!(super::safe_truncate_bytes("你好", 5), "你");
    assert_eq!(super::safe_truncate_bytes("你好", 6), "你好");

    // 3. build_highlighted_job: case-folding length expansion ('İ' -> "i\u{307}") + CJK
    let tricky = "İstanbul ßeta 你好世界 İİİ";
    let job = super::build_highlighted_job(tricky, "你好");
    assert_eq!(job.text, tricky);
    let job2 = super::build_highlighted_job(tricky, "i");
    assert_eq!(job2.text, tricky);
    let job_empty = super::build_highlighted_job("中文测试", "   ");
    assert_eq!(job_empty.text, "中文测试");
}

#[test]
fn desktop_crash_killer_cjk_timestamps_and_empty_malformed_panels() {
    let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
    let ctx = egui::Context::default();
    crate::theme::apply_theme_for(&ctx, ThemeId::ObsidianPrism);
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1280.0, 820.0),
        )),
        ..Default::default()
    };

    // Empty / malformed JSON payloads across ECHO receipt & lenses
    let mut state = PanelsState::default();
    state.echo_v3.loaded = true;
    state.echo_v3.snapshot = Some(json!({ "traces": { "traces": "not-an-array" } }));
    state.echo_v3.recall_result = Some(json!({ "results": [123, null, {}], "counts": {} }));
    state.echo_last_turn_receipt = Some(json!({ "ok": true, "available": true, "retrieved": "bad" }));
    state.star_map.search_match_cursor = usize::MAX;
    state.star_map.selected_node_id = Some("nonexistent-node".to_string());
    state.dejavu_loaded = true;
    state.cognitive_loaded = true;
    state.committee_loaded = true;

    // Headless render smoke with empty/malformed state across panels
    let out = ctx.run(raw.clone(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            render_echo_panel(ui, &api, &mut state, 0.5);
        });
    });
    assert!(!out.shapes.is_empty());

    let out_cog = ctx.run(raw.clone(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let _ = render_cognitive_panel_with_actions(ui, &api, &mut state, 0.5);
        });
    });
    assert!(!out_cog.shapes.is_empty());

    let out_com = ctx.run(raw.clone(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            render_committee_panel(ui, &api, &mut state, 0.5);
        });
    });
    assert!(!out_com.shapes.is_empty());

    let out_djv = ctx.run(raw, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            render_dejavu_panel(ui, &api, &mut state, 0.5);
        });
    });
    assert!(!out_djv.shapes.is_empty());

    // Direct CJK timestamp rendering assertions via echo_panel/codex_deck/cognitive/committee/dejavu
    assert_eq!(super::safe_char_slice("测试时间T一二三四五六七八九十", 11, 19), "七八九十");
}

#[test]
fn desktop_crash_killer_echo_receipt_and_pulse_review_malformed_json() {
    let mut state = PanelsState::default();
    state.echo_v3.snapshot = Some(json!({ "traces": { "traces": [] } }));
    let receipt = super::echo_panel::extract_jouska_round_receipt(&state);
    assert!(!receipt.search_verified);
    assert!(!receipt.context_verified);
    assert!(!receipt.citation_verified);

    // Non-object / null snapshot never panics
    state.echo_v3.snapshot = Some(Value::Null);
    let receipt2 = super::echo_panel::extract_jouska_round_receipt(&state);
    assert!(!receipt2.search_verified);
}
