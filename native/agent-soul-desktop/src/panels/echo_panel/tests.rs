use super::*;

#[test]
fn topology_fingerprint_changes_for_edge_endpoint_type_and_weight_updates() {
    let nodes = vec![
        GraphTopologyNode { id: "a".into(), kind: "summary".into(), ..Default::default() },
        GraphTopologyNode { id: "b".into(), kind: "summary".into(), ..Default::default() },
    ];
    let base_edge = GraphTopologyEdge {
        src: "a".into(),
        dst: "b".into(),
        kind: "adjacent".into(),
        weight: 0.5,
        ..Default::default()
    };
    let base = topology_fingerprint(&nodes, std::slice::from_ref(&base_edge));
    for changed in [
        GraphTopologyEdge { src: "b".into(), ..base_edge.clone() },
        GraphTopologyEdge { dst: "a".into(), ..base_edge.clone() },
        GraphTopologyEdge { kind: "co_entity".into(), ..base_edge.clone() },
        GraphTopologyEdge { weight: 0.75, ..base_edge.clone() },
    ] {
        assert_ne!(base, topology_fingerprint(&nodes, &[changed]));
    }
}

#[test]
fn barnes_hut_large_graph_layout_is_deterministic_and_finite() {
    let nodes = (0..240)
        .map(|index| GraphTopologyNode {
            id: format!("node-{index:03}"),
            kind: if index % 2 == 0 { "summary" } else { "memory" }.into(),
            source: if index % 3 == 0 { "moanchor" } else { "native" }.into(),
            degree: index % 19,
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let edges = (0..120)
        .map(|index| GraphTopologyEdge {
            src: format!("node-{index:03}"),
            dst: format!("node-{:03}", (index + 17) % nodes.len()),
            kind: if index % 2 == 0 { "semantic_bridge" } else { "adjacent" }.into(),
            weight: (index % 7) as f64 * 0.2 + 0.1,
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let primary = infer_node_primary_relations(&nodes, &edges);
    let first = compute_starmap_layout_for_mode(
        &nodes,
        &edges,
        StarMapViewMode::RelationConstellation,
        &primary,
    );
    let second = compute_starmap_layout_for_mode(
        &nodes,
        &edges,
        StarMapViewMode::RelationConstellation,
        &primary,
    );
    assert_eq!(first, second);
    assert!(first.iter().flatten().all(|value| value.is_finite()));
}

#[test]
fn jouska_round_receipt_is_honest_when_empty() {
    let st = PanelsState::default();
    let r = extract_jouska_round_receipt(&st);
    assert!(!r.search_verified);
    assert!(!r.context_verified);
    assert!(!r.citation_verified);
    assert!(r.search_badge.contains("暂无回执"));
    assert!(r.context_badge.contains("暂无回执"));
    assert!(r.citation_badge.contains("暂无回执"));
    assert!(r.search_hits.is_empty());
    assert!(r.citations.is_empty());
}

#[test]
fn jouska_round_receipt_extracts_real_hits_and_citations() {
    let mut st = PanelsState::default();
    st.echo_v3.recall_result = Some(serde_json::json!({
        "stage": "L1",
        "verdict": "high",
        "abstained": false,
        "results": [
            {
                "ptr": "v4log:sess-1#12",
                "echoSourceId": "native",
                "snippet": "周三晚七点复核门禁矩阵"
            }
        ]
    }));
    let r = extract_jouska_round_receipt(&st);
    assert!(r.search_verified);
    assert_eq!(r.search_hits.len(), 1);
    assert_eq!(r.search_hits[0].ptr, "v4log:sess-1#12");
    assert!(r.citation_verified);
    assert_eq!(r.citations.len(), 1);
    // 尚无 HMM 窗口注入证据时，第二段依然诚实标未取证
    assert!(!r.context_verified);
}

#[test]
fn jouska_round_receipt_prioritizes_real_last_turn_receipt_api() {
    let mut st = PanelsState::default();
    st.echo_last_turn_receipt = Some(serde_json::json!({
        "ok": true,
        "available": true,
        "turnId": "turn-42",
        "sessionId": "sess-main",
        "recallStage": "L1",
        "ms": 14,
        "query": "上次复核门禁是什么结论",
        "retrieved": [
            { "ptr": "v4log:sess-main#88", "sourceId": "native", "snippet": "六大最终发布门均需实测" }
        ],
        "injected": [
            { "ptr": "v4log:sess-main#88" }
        ],
        "cited": [
            { "ptr": "v4log:sess-main#88", "snippet": "引用门禁结论" }
        ]
    }));
    let r = extract_jouska_round_receipt(&st);
    assert!(r.search_verified);
    assert!(r.context_verified);
    assert!(r.citation_verified);
    assert_eq!(r.search_hits[0].ptr, "v4log:sess-main#88");
    assert!(r.context_detail.contains("turn-42"));
    assert_eq!(r.citations.len(), 1);

    // available: false 诚实降级为未取证
    st.echo_last_turn_receipt = Some(serde_json::json!({
        "ok": true,
        "available": false,
        "reason": "no_turn_recorded"
    }));
    let r2 = extract_jouska_round_receipt(&st);
    assert!(!r2.search_verified);
    assert!(!r2.context_verified);
    assert!(!r2.citation_verified);
}

#[test]
fn topic_card_view_parses_parallel_conflict_statuses() {
    let raw = serde_json::json!({
        "ok": true,
        "source": "mo_ledger",
        "readOnly": true,
        "counts": { "active": 1, "proposed": 0, "withdrawn": 0, "unresolved": 0, "conflict": 1 },
        "items": [
            {
                "topic": "部署窗口",
                "state": "conflict",
                "values": ["周三晚", "周五晚"],
                "pointers": ["v4log:s1#1", "墨:9"],
                "byStatus": {
                    "active": [{ "value": "周三晚", "pointers": ["v4log:s1#1"] }],
                    "proposed": [{ "value": "周五晚", "pointers": ["墨:9"] }],
                    "withdrawn": [],
                    "unresolved": []
                }
            }
        ]
    });
    let (views, counts) = extract_topic_card_views(Some(&raw)).expect("valid topic card");
    assert_eq!(counts[4], 1);
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].state, "conflict");
    assert_eq!(views[0].active_items.len(), 1);
    assert_eq!(views[0].proposed_items.len(), 1);
}

#[test]
fn echo_pulse_atlas_redacts_permission_denied_ids_and_enforces_bounds() {
    let mut st = PanelsState::default();
    let mut nodes = Vec::new();
    for i in 0..40 {
        nodes.push(serde_json::json!({
            "id": format!("node-{i:02}"),
            "label": format!("Item {i}"),
            "group": i % 4,
            "slot": i / 4,
            "epistemicState": "active"
        }));
    }
    st.echo_last_turn_receipt = Some(serde_json::json!({
        "ok": true,
        "available": true,
        "pulseProjection": {
            "nodes": nodes,
            "supplement": [
                { "id": "secret-denied-id-99", "pulseTag": "review", "reason": "permission_denied", "allowed": false },
                { "id": "public-spill-01", "pulseTag": "review", "reason": "spillover_review", "allowed": true }
            ],
            "pulseSummary": {
                "redactedReviewCount": 1,
                "spilloverReviewIds": ["secret-denied-id-99", "public-spill-01"],
                "failClosed": true
            },
            "coverage": { "totalScope": 42 }
        }
    }));

    let atlas = extract_echo_pulse_atlas_lens(&st);
    assert!(atlas.available);
    assert!(!atlas.grants_permission);
    assert!(atlas.displayed_count <= ECHO_PULSE_MAX_VISIBLE_NODES);
    for q in &atlas.quadrants {
        assert!(q.slots.len() <= ECHO_PULSE_MAX_QUADRANT_SLOTS);
        for slot in &q.slots {
            assert_ne!(slot.id, "secret-denied-id-99");
        }
    }
    assert_eq!(atlas.redacted_review_count, 1);
    assert_eq!(atlas.spillover_review_ids, vec!["public-spill-01".to_string()]);
    assert!(!atlas.spillover_review_ids.iter().any(|id| id == "secret-denied-id-99"));
    assert!(atlas.fail_closed);
}

#[test]
fn huanqi_epoch_handoff_strip_enforces_monotone_denied_and_zero_resurrection() {
    let (next_p, next_d, resurrected) = reconcile_compaction_epoch_handoff(
        &["src-keep", "src-denied-old", "src-evicted"],
        &["src-denied-old"],
        &["src-keep", "src-denied-old", "src-new-denied"],
        &["src-new-denied"],
    );
    assert_eq!(resurrected, 0);
    assert_eq!(next_p, vec!["src-keep".to_string()]);
    assert_eq!(
        next_d,
        vec!["src-denied-old".to_string(), "src-new-denied".to_string()]
    );

    let mut st = PanelsState::default();
    st.echo_last_turn_receipt = Some(serde_json::json!({
        "ok": true,
        "available": true,
        "huanqiEpoch": {
            "epochFrom": 4,
            "epochTo": 5,
            "prevPresented": ["a", "b"],
            "prevDenied": ["b"],
            "nextHotWindow": ["a", "b", "c"],
            "newDenied": ["c"],
            "lineageRejectedCount": 2
        },
        "lineageGuard": { "status": "ok" }
    }));
    let strip = extract_huanqi_epoch_handoff(&st);
    assert!(strip.available);
    assert_eq!(strip.epoch_from, 4);
    assert_eq!(strip.epoch_to, 5);
    assert_eq!(strip.lineage_status, "ok");
    assert_eq!(strip.lineage_rejected_count, 2);
    assert_eq!(strip.presented_count, 1);
    assert_eq!(strip.denied_count, 2);
    assert_eq!(strip.resurrected_denied_count, 0);
    assert!(!strip.grants_permission);
}

#[test]
fn jouska_echo_panel_v452_lenses_headless_render_and_ring_progress() {
    let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
    let prev = crate::theme::active_theme();
    crate::theme::set_active_theme(crate::theme::ThemeId::IonTide);
    let ctx = egui::Context::default();
    crate::theme::apply_theme_for(&ctx, crate::theme::ThemeId::IonTide);

    let mut st = PanelsState::default();
    st.echo_last_turn_receipt = Some(serde_json::json!({
        "ok": true,
        "available": true,
        "turnId": "turn-99",
        "sessionId": "sess-v452",
        "recallStage": "L1",
        "retrieved": [{ "ptr": "v4log:sess-v452#1", "snippet": "ECHO v4.5.2 回执" }],
        "injected": [{ "ptr": "v4log:sess-v452#1" }],
        "cited": [{ "ptr": "v4log:sess-v452#1", "snippet": "引用回执" }],
        "lineageGuard": { "status": "ok", "lineageRejectedCount": 1 },
        "huanqiEpoch": { "epochFrom": 1, "epochTo": 2, "presentedCount": 1, "deniedCount": 1 }
    }));

    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1080.0, 800.0),
        )),
        ..Default::default()
    };
    st.echo_jouska_active = Some(JouskaMemoryAxis::RoundRecall);
    let out_recall = ctx.run(raw.clone(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            render_echo_panel(ui, &api, &mut st, 0.5);
        });
    });
    assert!(!out_recall.shapes.is_empty());
    assert_eq!(
        st.echo_memory_receipt.status,
        crate::panels::MemoryReceiptStatus::Remembered
    );
    assert!(!st.echo_memory_receipt.grants_permission);

    st.echo_jouska_active = Some(JouskaMemoryAxis::Handoff);
    let out_handoff = ctx.run(raw, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            render_echo_panel(ui, &api, &mut st, 0.8);
        });
    });
    assert!(!out_handoff.shapes.is_empty());
    crate::theme::set_active_theme(prev);
}

#[test]
fn v462_starmap_zero_alloc_case_insensitive_search_and_throughput() {
    assert!(contains_case_insensitive("AgentSoul-ECHO", "echo"));
    assert!(contains_case_insensitive("Antigravity-Hub", "antigravity"));
    assert!(contains_case_insensitive("墨:记忆锚点_V3", "记忆锚点_v3"));
    assert!(contains_case_insensitive("İstanbul_Node", "i\u{307}stanbul"));
    assert!(!contains_case_insensitive("short", "longer_needle"));
    assert!(contains_case_insensitive("anything", ""));

    let nodes: Vec<GraphTopologyNode> = (0..180)
        .map(|i| GraphTopologyNode {
            id: format!("node_{i:03}_Antigravity"),
            label: format!("记忆星点 #{i} · ECHO Graph"),
            kind: if i % 9 == 0 {
                "MO_ANCHOR".to_string()
            } else {
                "topic".to_string()
            },
            source: if i % 3 == 0 {
                "DSH-Core".to_string()
            } else if i % 3 == 1 {
                "Antigravity".to_string()
            } else {
                "native".to_string()
            },
            ptr: format!("墨:star/{i:04}"),
            ..Default::default()
        })
        .collect();

    let needle = "echo";
    let iters = 200usize;

    let t0 = std::time::Instant::now();
    let mut hits_alloc = 0usize;
    for _ in 0..iters {
        for n in &nodes {
            if n.label.to_lowercase().contains(needle)
                || n.id.to_lowercase().contains(needle)
                || n.ptr.to_lowercase().contains(needle)
                || n.source.to_lowercase().contains(needle)
            {
                hits_alloc += 1;
            }
        }
    }
    let d_alloc = t0.elapsed();

    let t1 = std::time::Instant::now();
    let mut hits_zero = 0usize;
    for _ in 0..iters {
        for n in &nodes {
            if contains_case_insensitive(&n.label, needle)
                || contains_case_insensitive(&n.id, needle)
                || contains_case_insensitive(&n.ptr, needle)
                || contains_case_insensitive(&n.source, needle)
            {
                hits_zero += 1;
            }
        }
    }
    let d_zero = t1.elapsed();

    assert_eq!(hits_alloc, hits_zero);
    assert_eq!(classify_star_node(&nodes[0]), StarNodeClass::MoAnchor);
    assert_eq!(classify_star_node(&nodes[1]), StarNodeClass::MoAnchor);
    eprintln!(
        "starmap search bench ({} frames x {} nodes): to_lowercase={:?}, zero_alloc={:?}",
        iters,
        nodes.len(),
        d_alloc,
        d_zero
    );
}
