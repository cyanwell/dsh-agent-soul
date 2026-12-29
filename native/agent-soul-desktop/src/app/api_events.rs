#[allow(unused_imports)]
use crate::*;
impl crate::AgentSoulApp {
    pub(crate) fn drain_api_events(&mut self, ctx: &egui::Context) {
        self.api.begin_repaint_batch();
        while let Some(ev) = self.api.try_recv() {
            let api_success = matches!(
                &ev,
                ApiEvent::Status(Ok(_))
                    | ApiEvent::Harnesses(Ok(_))
                    | ApiEvent::Search { result: Ok(_), .. }
                    | ApiEvent::EchoSearch { result: Ok(_), .. }
                    | ApiEvent::EchoGraph { result: Ok(_), .. }
                    | ApiEvent::EchoOpen { result: Ok(_), .. }
                    | ApiEvent::LedgerStats(Ok(_))
                    | ApiEvent::LedgerList(Ok(_))
                    | ApiEvent::LedgerAppend(Ok(_))
                    | ApiEvent::LedgerTrace { result: Ok(_), .. }
                    | ApiEvent::HmmState(Ok(_))
                    | ApiEvent::HmmObserve(Ok(_))
                    | ApiEvent::HmmAck(Ok(_))
                    | ApiEvent::HmmReset(Ok(_))
                    | ApiEvent::Plugins(Ok(_))
                    | ApiEvent::PluginSnapshots(Ok(_))
                    | ApiEvent::PluginAction { ok: true, .. }
                    | ApiEvent::HarnessStatus(Ok(_))
                    | ApiEvent::DshTurboStatus(Ok(_))
                    | ApiEvent::DshTurboAction { ok: true, .. }
                    | ApiEvent::DualCoreStatus(Ok(_))
                    | ApiEvent::DualCoreProbe { ok: true, .. }
                    | ApiEvent::FederationPeers(Ok(_))
                    | ApiEvent::FederationInbox { result: Ok(_), .. }
                    | ApiEvent::FederationMessages(Ok(_))
                    | ApiEvent::FederationSend { ok: true, .. }
                    | ApiEvent::AvatarAsset { .. }
                    | ApiEvent::RerankerStatus { result: Ok(_), .. }
                    | ApiEvent::RerankerInstall { result: Ok(_), .. }
                    | ApiEvent::RerankerCancel(Ok(_))
                    | ApiEvent::RerankerUninstall { result: Ok(_), .. }
                    | ApiEvent::EchoV3ObservatorySnapshot(Ok(_))
                    | ApiEvent::EchoV3Recall(Ok(_))
                    | ApiEvent::EchoV3Action(Ok(_))
                    | ApiEvent::GenesisReport(Ok(_))
                    | ApiEvent::GenesisResearch(Ok(_))
                    | ApiEvent::EchoV31Overview(Ok(_))
                    | ApiEvent::EchoV31HygieneScan(Ok(_))
                    | ApiEvent::EchoV31HygienePurify(Ok(_))
                    | ApiEvent::EchoV31HygieneRestore(Ok(_))
                    | ApiEvent::EchoV31SetCondition(Ok(_))
                    | ApiEvent::EchoV31ResolveBlindspot { result: Ok(_), .. }
                    | ApiEvent::EchoEmbedderStatus(Ok(_))
                    | ApiEvent::EchoEmbedderInstall { result: Ok(_), .. }
                    | ApiEvent::EchoEmbedderActivate { result: Ok(_), .. }
                    | ApiEvent::EchoEmbedderBuildWindows { result: Ok(_), .. }
                    | ApiEvent::EchoV4Governance(Ok(_))
                    | ApiEvent::EchoVaultRollback { result: Ok(_), .. }
                    | ApiEvent::CodexOverview(Ok(_))
                    | ApiEvent::CodexAction { result: Ok(_), .. }
                    | ApiEvent::CodexDiff { result: Ok(_), .. }
                    | ApiEvent::CodexSessions(Ok(_))
                    | ApiEvent::CodexReport(Ok(_))
                    | ApiEvent::SoulTeamSpawned(Ok(_))
                    | ApiEvent::DualBatchSpawned(Ok(_))
            );
            if api_success {
                let transition = self.recovery.on_any_api_success();
                self.online = self.recovery.is_online();
                if let HealthTransition::BecameOnline { cold_start } = transition {
                    self.refresh_active_page(true);
                    self.show_toast(reconnect_toast_text(cold_start), true);
                    ctx.request_repaint();
                }
            }
            match ev {
                ApiEvent::AvatarAsset { key, bytes } => {
                    if self.avatar_custom_active {
                        self.live2d_bank.replace_http_texture(ctx, key, &bytes);
                    } else {
                        self.live2d_bank.ingest_http_texture(ctx, key, &bytes);
                    }
                }
                ApiEvent::Health { result, latency_ms } => match result {
                    Ok(h) => {
                        let healthy = h.ok;
                        self.last_latency_ms = Some(latency_ms);
                        self.latency_history.push(latency_ms as f32);
                        if self.latency_history.len() > 24 {
                            let overflow = self.latency_history.len() - 24;
                            self.latency_history.drain(0..overflow);
                        }
                        self.health = Some(h);
                        let transition = self.recovery.on_health_probe(
                            if healthy {
                                HealthProbeOutcome::Healthy
                            } else {
                                HealthProbeOutcome::Disconnected
                            },
                            self.chat.streaming,
                            self.panels.search_busy || self.panels.echo_v3.loading,
                        );
                        self.online = self.recovery.is_online();
                        if healthy && self.cfg.token.is_none() {
                            if let Some(tok) = self.api.refresh_token() {
                                self.cfg.token = Some(tok);
                            }
                        }
                        if let HealthTransition::BecameOnline { cold_start } = transition {
                            if let Some(tok) = self.api.refresh_token() {
                                self.cfg.token = Some(tok);
                            }
                            self.refresh_active_page(true);
                            self.api.fetch_live2d_config();
                            self.api.fetch_themes();
                            if self.tab != WorkspaceTab::Chat {
                                self.api.fetch_sessions();
                            }
                            if !self.setup_wizard_auto_prompted {
                                if self.latest_setup_status.is_some() {
                                    self.maybe_auto_open_setup_wizard();
                                } else {
                                    self.api.fetch_setup_status();
                                }
                            }
                            self.show_toast(reconnect_toast_text(cold_start), true);
                            ctx.request_repaint();
                        }
                    }
                    Err(error) => {
                        let outcome = if error.to_ascii_lowercase().contains("timeout")
                            || error.to_ascii_lowercase().contains("timed out")
                            || error.contains("超时")
                        {
                            HealthProbeOutcome::TimeoutBusy
                        } else {
                            HealthProbeOutcome::Disconnected
                        };
                        let _ = self.recovery.on_health_probe(
                            outcome,
                            self.chat.streaming,
                            self.panels.search_busy || self.panels.echo_v3.loading,
                        );
                        self.online = self.recovery.is_online();
                    }
                },
                ApiEvent::Status(Ok(st)) => {
                    self.status = Some(st);
                }
                ApiEvent::Status(Err(_)) => {}
                ApiEvent::Harnesses(Ok(hr)) => {
                    self.harnesses = Some(hr);
                }
                ApiEvent::Harnesses(Err(_)) => {}
                ApiEvent::Search {
                    endpoint,
                    result,
                    client_ms,
                } => {
                    self.panels.search_busy = false;
                    self.panels.search_endpoint = endpoint;
                    self.panels.search_client_ms = Some(client_ms);
                    match result {
                        Ok(r) => {
                            self.panels.search_error = None;
                            self.panels.search_result = Some(r);
                        }
                        Err(e) => {
                            self.panels.search_error = Some(e);
                        }
                    }
                }
                ApiEvent::EchoSearch {
                    endpoint,
                    result,
                    client_ms,
                } => {
                    self.panels.search_busy = false;
                    self.panels.search_endpoint = endpoint;
                    self.panels.search_client_ms = Some(client_ms);
                    match result {
                        Ok(r) => {
                            self.panels.search_error = None;
                            self.panels.echo_search_result = Some(r);
                        }
                        Err(e) => {
                            self.panels.search_error = Some(e);
                        }
                    }
                }
                ApiEvent::EchoGraph {
                    endpoint,
                    result,
                    client_ms,
                } => {
                    self.panels.search_busy = false;
                    self.panels.search_endpoint = endpoint;
                    self.panels.search_client_ms = Some(client_ms);
                    match result {
                        Ok(r) => {
                            self.panels.search_error = None;
                            self.panels.echo_graph_result = Some(r);
                        }
                        Err(e) => {
                            self.panels.search_error = Some(e);
                        }
                    }
                }
                ApiEvent::EchoOpen {
                    ptr,
                    source_id,
                    result,
                } => {
                    if !self.panels.accepts_echo_reply(&ptr, source_id.as_deref()) {
                        continue;
                    }
                    self.panels.open_busy = false;
                    self.panels.open_ptr = Some(ptr);
                    match result {
                        Ok(r) => {
                            self.panels.open_error = None;
                            self.panels.open_result = Some(r);
                        }
                        Err(e) => {
                            self.panels.open_error = Some(e);
                        }
                    }
                }
                ApiEvent::LedgerStats(Ok(st)) => {
                    self.panels.ledger_total = st.total;
                    self.panels.ledger_readonly = st.readonly;
                    self.panels.ledger_stats = Some(st);
                }
                ApiEvent::LedgerStats(Err(_)) => {}
                ApiEvent::LedgerList(Ok(list)) => {
                    self.panels.ledger_loading = false;
                    self.panels.ledger_error = None;
                    self.panels.ledger_items = list.items;
                    self.panels.ledger_total = list.total;
                    self.panels.ledger_readonly = list.readonly;
                    if let Some(st) = list.stats {
                        self.panels.ledger_stats = Some(st);
                    }
                }
                ApiEvent::LedgerList(Err(e)) => {
                    self.panels.ledger_loading = false;
                    self.panels.ledger_error = Some(e);
                }
                ApiEvent::LedgerAppend(Ok(resp)) => {
                    self.panels.ledger_appending = false;
                    self.panels.ledger_append_error = None;
                    if resp.ok {
                        self.panels.ledger_new_text.clear();
                        self.panels.ledger_new_ref.clear();
                        self.panels.ledger_new_feel.clear();
                        let rid = resp
                            .effective_row_id()
                            .map(|id| format!("墨:{id}"))
                            .unwrap_or_else(|| "成功".to_string());
                        self.show_toast(format!("已记入《墨》SQLite ({rid})"), true);
                        self.api.fetch_ledger_stats();
                        self.api.fetch_ledger_list(
                            30,
                            self.panels.ledger_filter_type.clone(),
                            None,
                        );
                    } else {
                        let code = resp
                            .code
                            .as_deref()
                            .or(resp.sqlite_code.as_deref())
                            .unwrap_or("REJECTED");
                        self.show_toast(format!("《墨》写入被拒: {code}"), false);
                    }
                    self.panels.ledger_last_append = Some(resp);
                }
                ApiEvent::LedgerAppend(Err(e)) => {
                    self.panels.ledger_appending = false;
                    self.panels.ledger_append_error = Some(e.clone());
                    self.show_toast(e, false);
                }
                ApiEvent::LedgerTrace { row_id, result } => {
                    self.panels.ledger_trace_busy = false;
                    self.panels.ledger_trace_row_id = Some(row_id);
                    match result {
                        Ok(tr) => {
                            self.panels.ledger_trace_error = None;
                            self.panels.ledger_trace_result = Some(tr);
                        }
                        Err(e) => {
                            self.panels.ledger_trace_error = Some(e);
                        }
                    }
                }
                ApiEvent::HmmState(Ok(st)) => {
                    self.panels.hmm_state = Some(st);
                    self.panels.sync_hmm_windows();
                }
                ApiEvent::HmmState(Err(_)) => {}
                ApiEvent::HmmObserve(Ok(obs)) => {
                    self.panels.hmm_busy = false;
                    self.panels.hmm_error = None;
                    if obs.ok {
                        self.panels.record_hmm_observe(&obs);
                        if let Some(p) = &obs.pushed {
                            self.show_toast(
                                format!(
                                    "HMM 触发 Top-1 推送: {}",
                                    p.ptr.as_deref().unwrap_or(&p.node_id)
                                ),
                                true,
                            );
                            self.live2d_state.set_action(Live2DAction::Think);
                            let summary = p
                                .snippet
                                .clone()
                                .filter(|s| !s.trim().is_empty())
                                .or_else(|| p.ptr.clone())
                                .unwrap_or_else(|| p.node_id.clone());
                            self.live2d_state.trigger_proactive_memory(
                                "主动记忆联想",
                                summary,
                                p.ptr.clone(),
                            );
                        } else if obs.topic_shifted {
                            self.show_toast(
                                format!("HMM 检测到话题转移，已回收 {} 个旧节点", obs.reclaimed),
                                true,
                            );
                        }
                        self.api.fetch_hmm_state(None);
                    } else if let Some(err) = obs.error.as_deref() {
                        self.panels.hmm_error = Some(err.to_string());
                    }
                    self.panels.hmm_last_observe = Some(obs);
                }
                ApiEvent::HmmObserve(Err(e)) => {
                    self.panels.hmm_busy = false;
                    self.panels.hmm_error = Some(e.clone());
                    self.show_toast(e, false);
                }
                ApiEvent::HmmAck(Ok(act)) => {
                    self.panels.hmm_ack_busy = false;
                    if act.ok {
                        if let Some(obs) = self.panels.hmm_last_observe.as_mut() {
                            if let Some(p) = obs.pushed.as_mut() {
                                p.acknowledged = true;
                            }
                        }
                        self.show_toast("已显式采纳该记忆节点 (gn.calls + 1)", true);
                        self.live2d_state.set_action(Live2DAction::Happy);
                        self.api.fetch_hmm_state(None);
                    } else {
                        self.show_toast(
                            act.error
                                .clone()
                                .unwrap_or_else(|| "采纳操作被拒绝".to_string()),
                            false,
                        );
                    }
                    self.panels.hmm_last_action = Some(act);
                }
                ApiEvent::HmmAck(Err(e)) => {
                    self.panels.hmm_ack_busy = false;
                    self.show_toast(e, false);
                }
                ApiEvent::HmmReset(Ok(act)) => {
                    if act.ok {
                        self.panels.hmm_last_observe = None;
                        self.show_toast(
                            format!(
                                "已重置会话临时权重（回收 {} 个节点）",
                                act.reclaimed_count.unwrap_or(0)
                            ),
                            true,
                        );
                        self.api.fetch_hmm_state(None);
                    } else {
                        self.show_toast(
                            act.error.clone().unwrap_or_else(|| "重置失败".to_string()),
                            false,
                        );
                    }
                    self.panels.hmm_last_action = Some(act);
                }
                ApiEvent::HmmReset(Err(e)) => {
                    self.show_toast(e, false);
                }
                ApiEvent::Plugins(Ok(pv)) => {
                    self.panels.plugins_error = None;
                    if !pv.snapshots.is_empty() {
                        self.panels.snapshots = pv.snapshots.clone();
                    }
                    self.panels.plugins = Some(pv);
                }
                ApiEvent::Plugins(Err(e)) => {
                    self.panels.plugins_error = Some(e);
                }
                ApiEvent::PluginSnapshots(Ok(sn)) => {
                    self.panels.snapshots = sn.snapshots;
                }
                ApiEvent::PluginSnapshots(Err(_)) => {}
                ApiEvent::PluginAction { ok, message } => {
                    self.panels.plugin_busy = false;
                    self.show_toast(message, ok);
                    self.api.fetch_plugins();
                    self.api.fetch_plugin_snapshots();
                }
                ApiEvent::HarnessStatus(Ok(hs)) => {
                    self.panels.harness_status = Some(hs);
                }
                ApiEvent::HarnessStatus(Err(_)) => {}
                ApiEvent::DshTurboStatus(Ok(dt)) => {
                    if dt.listen_port > 0 {
                        self.panels.turbo_listen_port = dt.listen_port;
                    }
                    self.panels.dsh_turbo = Some(dt);
                }
                ApiEvent::DshTurboStatus(Err(_)) => {}
                ApiEvent::DshTurboAction { ok, message } => {
                    self.show_toast(message, ok);
                    self.api.fetch_dsh_turbo_status();
                }
                ApiEvent::DualCoreStatus(Ok(dc)) => {
                    self.panels.dualcore_error = None;
                    self.panels.dualcore = Some(dc);
                }
                ApiEvent::DualCoreStatus(Err(e)) => {
                    self.panels.dualcore_error = Some(e);
                }
                ApiEvent::DualCoreProbe {
                    ok,
                    latency_ms,
                    message,
                } => {
                    self.panels.dualcore_probing = false;
                    self.show_toast(format!("{message} ({latency_ms}ms)"), ok);
                    self.api.fetch_dualcore_status();
                }
                ApiEvent::FederationPeers(Ok(fp)) => {
                    self.panels.fed_error = None;
                    self.panels.fed_peers = fp.peers;
                }
                ApiEvent::FederationPeers(Err(e)) => {
                    self.panels.fed_error = Some(e);
                }
                ApiEvent::FederationInbox { peer, result } => {
                    if peer == self.panels.fed_inbox_peer {
                        if let Ok(r) = result {
                            self.panels.fed_inbox = r.messages;
                        }
                    }
                }
                ApiEvent::FederationMessages(Ok(r)) => {
                    self.panels.fed_messages = r.messages;
                }
                ApiEvent::FederationMessages(Err(_)) => {}
                ApiEvent::FederationSend { ok, message } => {
                    self.panels.fed_sending = false;
                    if ok {
                        self.panels.fed_title.clear();
                        self.panels.fed_body.clear();
                        // 在 Live2D 舞台触发蝶讯响应
                        self.live2d_state.set_action(Live2DAction::Butterfly);
                    }
                    self.show_toast(message, ok);
                    self.api.fetch_federation_peers();
                    self.api.fetch_federation_messages();
                    self.api
                        .fetch_federation_inbox(self.panels.fed_inbox_peer.clone());
                }
                ev @ (ApiEvent::RerankerStatus { .. }
                | ApiEvent::RerankerInstall { .. }
                | ApiEvent::RerankerCancel(_)
                | ApiEvent::RerankerUninstall { .. }) => {
                    if let ApiEvent::RerankerStatus {
                        result: Ok(ref st), ..
                    } = ev
                    {
                        if let Some(ref hw) = st.hardware {
                            self.sync_hardware_from_reranker(hw);
                        }
                    }
                    let should_refresh = matches!(
                        ev,
                        ApiEvent::RerankerInstall { .. }
                            | ApiEvent::RerankerCancel(_)
                            | ApiEvent::RerankerUninstall { .. }
                    );
                    if let Some((msg, ok)) = self.setup_wizard.apply_api_event(&ev) {
                        self.show_toast(msg, ok);
                    }
                    if should_refresh {
                        self.api.fetch_reranker_status(false);
                    }
                }
                ApiEvent::EchoV3ObservatorySnapshot(res) => {
                    self.panels.echo_v3.loading = false;
                    match res {
                        Ok(v) => {
                            self.panels.echo_v3.snapshot = Some(v);
                            self.panels.echo_v3.last_error = None;
                        }
                        Err(e) => {
                            self.panels.echo_v3.last_error = Some(e);
                        }
                    }
                }
                ApiEvent::PulseReview(res) => {
                    self.panels.apply_pulse_review_result(res);
                }
                ApiEvent::EchoV3Recall(res) => {
                    self.panels.echo_v3.recall_busy = false;
                    self.panels.echo_v3.recall_result = None;
                    match res {
                        Ok(v) => {
                            self.panels.echo_v3.recall_result = Some(v);
                            self.panels.echo_v3.last_error = None;
                            self.api.fetch_echo_v3_observatory();
                        }
                        Err(e) => {
                            self.panels.echo_v3.last_error = Some(e);
                        }
                    }
                }
                ApiEvent::GenesisResearch(res) => self.panels.echo_v3.research.receive(res),
                ApiEvent::GenesisReport(res) => {
                    let lab = &mut self.panels.echo_v3;
                    lab.genesis_busy = false;
                    lab.genesis_message = match res {
                        Ok(mut v) if v["ok"] == true && v["report"].is_object() => {
                            lab.genesis_report = Some(v["report"].take());
                            None
                        }
                        Ok(v) if v["ok"] == true && v["report"].is_null() => {
                            lab.genesis_report = None;
                            Some("暂无实验报告，请先运行一次对照。".into())
                        }
                        Ok(v) => Some(v["error"].as_str().unwrap_or("报告格式异常").to_owned()),
                        Err(err) => Some(err),
                    };
                }
                ApiEvent::EchoV3Action(res) => {
                    self.panels.echo_v3.action_busy = false;
                    match res {
                        Ok(v) => {
                            let ok = v.get("ok").and_then(|b| b.as_bool()).unwrap_or(true);
                            let msg = if let Some(err) = v.get("error").and_then(|s| s.as_str()) {
                                err.to_string()
                            } else if v.get("promoted").and_then(|b| b.as_bool()) == Some(true) {
                                let delta = v
                                    .get("objectiveDelta")
                                    .and_then(|x| x.as_f64())
                                    .unwrap_or(0.0);
                                format!("Darwin-ECHO 进化晋级成功！Objective Δ=+{delta:.2}")
                            } else {
                                "ECHO v3 操作已生效".to_string()
                            };
                            self.panels.echo_v3.action_message = Some(msg.clone());
                            self.show_toast(msg, ok);
                            self.api.fetch_echo_v3_observatory();
                        }
                        Err(e) => {
                            self.panels.echo_v3.last_error = Some(e.clone());
                            self.show_toast(format!("ECHO v3 操作失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::EchoV31Overview(res) => {
                    self.panels.echo_v3.v31_loading = false;
                    match res {
                        Ok(ov) => {
                            if ov.ok {
                                self.panels.echo_v3.v31_error = None;
                            } else if let Some(err) = ov.error.clone() {
                                self.panels.echo_v3.v31_error = Some(err);
                            }
                            self.panels.echo_v3.v31_overview = Some(ov);
                        }
                        Err(e) => {
                            self.panels.echo_v3.v31_error = Some(e);
                        }
                    }
                }
                ApiEvent::EchoV31HygieneScan(res) => {
                    self.panels.echo_v3.v31_busy = false;
                    match res {
                        Ok(scan) => {
                            if scan.ok {
                                self.panels.echo_v3.v31_scan_samples = scan.samples.clone();
                                let hits = scan.findings.injection
                                    + scan.findings.secondhand_transcript
                                    + scan.findings.duplicate_mo;
                                let msg = format!(
                                    "脏库扫描完成：扫描 {} 行，检出疑似污染 {} 条",
                                    scan.scanned_rows, hits
                                );
                                self.panels.echo_v3.v31_message = Some(msg.clone());
                                self.panels.echo_v3.v31_error = None;
                                self.show_toast(msg, true);
                                self.panels.echo_v3.v31_loading = true;
                                self.api.fetch_echo_v31_overview();
                            } else {
                                let err = scan.error.unwrap_or_else(|| "扫描脏库失败".to_string());
                                self.panels.echo_v3.v31_error = Some(err.clone());
                                self.show_toast(format!("脏库扫描失败：{err}"), false);
                            }
                        }
                        Err(e) => {
                            self.panels.echo_v3.v31_error = Some(e.clone());
                            self.show_toast(format!("脏库扫描失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::EchoV31HygienePurify(res) => {
                    self.panels.echo_v3.v31_busy = false;
                    match res {
                        Ok(pur) => {
                            if pur.ok {
                                let msg = format!(
                                    "可逆自净完成：新增隔离 {} 条，降权 {} 条（当前总隔离 {} 条）",
                                    pur.quarantined_added, pur.demoted_count, pur.total_quarantined
                                );
                                self.panels.echo_v3.v31_message = Some(msg.clone());
                                self.panels.echo_v3.v31_error = None;
                                self.show_toast(msg, true);
                                self.panels.echo_v3.v31_loading = true;
                                self.api.fetch_echo_v31_overview();
                            } else {
                                let err = pur.error.unwrap_or_else(|| "可逆自净失败".to_string());
                                self.panels.echo_v3.v31_error = Some(err.clone());
                                self.show_toast(format!("可逆自净失败：{err}"), false);
                            }
                        }
                        Err(e) => {
                            self.panels.echo_v3.v31_error = Some(e.clone());
                            self.show_toast(format!("可逆自净失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::EchoV31HygieneRestore(res) => {
                    self.panels.echo_v3.v31_busy = false;
                    match res {
                        Ok(rst) => {
                            if rst.ok {
                                self.panels.echo_v3.v31_scan_samples.clear();
                                let msg = format!(
                                    "已恢复隔离条目 {} 条（剩余隔离 {} 条）",
                                    rst.restored_count, rst.total_quarantined
                                );
                                self.panels.echo_v3.v31_message = Some(msg.clone());
                                self.panels.echo_v3.v31_error = None;
                                self.show_toast(msg, true);
                                self.panels.echo_v3.v31_loading = true;
                                self.api.fetch_echo_v31_overview();
                            } else {
                                let err = rst.error.unwrap_or_else(|| "恢复隔离失败".to_string());
                                self.panels.echo_v3.v31_error = Some(err.clone());
                                self.show_toast(format!("恢复隔离失败：{err}"), false);
                            }
                        }
                        Err(e) => {
                            self.panels.echo_v3.v31_error = Some(e.clone());
                            self.show_toast(format!("恢复隔离失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::EchoV31SetCondition(res) => {
                    self.panels.echo_v3.v31_busy = false;
                    match res {
                        Ok(cond) => {
                            if cond.ok {
                                let mo_id = cond.item.as_ref().map(|i| i.mo_id).unwrap_or(0);
                                self.panels.echo_v3.v31_cond_mo_id.clear();
                                self.panels.echo_v3.v31_cond_not_applicable.clear();
                                self.panels.echo_v3.v31_cond_note.clear();
                                let msg = format!("已为 moId #{mo_id} 挂载负路由条件");
                                self.panels.echo_v3.v31_message = Some(msg.clone());
                                self.panels.echo_v3.v31_error = None;
                                self.show_toast(msg, true);
                                self.panels.echo_v3.v31_loading = true;
                                self.api.fetch_echo_v31_overview();
                            } else {
                                let err =
                                    cond.error.unwrap_or_else(|| "挂载负路由失败".to_string());
                                self.panels.echo_v3.v31_error = Some(err.clone());
                                self.show_toast(format!("挂载负路由失败：{err}"), false);
                            }
                        }
                        Err(e) => {
                            self.panels.echo_v3.v31_error = Some(e.clone());
                            self.show_toast(format!("挂载负路由失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::EchoV31ResolveBlindspot { topic, result } => {
                    self.panels.echo_v3.v31_busy = false;
                    match result {
                        Ok(resp) => {
                            if resp.ok && resp.is_resolved() {
                                let msg = format!("已将盲区「{topic}」标记为已补齐");
                                self.panels.echo_v3.v31_message = Some(msg.clone());
                                self.panels.echo_v3.v31_error = None;
                                self.show_toast(msg, true);
                                self.panels.echo_v3.v31_loading = true;
                                self.api.fetch_echo_v31_overview();
                            } else {
                                let err = resp.error.unwrap_or_else(|| "标记盲区失败".to_string());
                                self.panels.echo_v3.v31_error = Some(err.clone());
                                self.show_toast(format!("标记盲区失败：{err}"), false);
                            }
                        }
                        Err(e) => {
                            self.panels.echo_v3.v31_error = Some(e.clone());
                            self.show_toast(format!("标记盲区失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::EchoEmbedderStatus(res) => {
                    self.panels.echo_v3.embedder_loading = false;
                    if let Some((msg, ok)) = self
                        .setup_wizard
                        .apply_api_event(&ApiEvent::EchoEmbedderStatus(res.clone()))
                    {
                        self.show_toast(msg, ok);
                    }
                    match res {
                        Ok(st) => {
                            if st.ok {
                                self.panels.echo_v3.embedder_error = None;
                            } else if let Some(err) = st.error.clone() {
                                self.panels.echo_v3.embedder_error = Some(err);
                            }
                            if st.download.state.eq_ignore_ascii_case("downloading")
                                || st.build_job.running
                            {
                                self.panels.echo_v3.last_embedder_poll = Instant::now();
                            }
                            self.panels.echo_v3.embedder_status = Some(st);
                        }
                        Err(e) => {
                            self.panels.echo_v3.embedder_error = Some(e);
                        }
                    }
                }
                ApiEvent::EchoEmbedderInstall {
                    tier,
                    use_mirror,
                    result,
                } => {
                    self.panels.echo_v3.embedder_busy = false;
                    if let Some((msg, ok)) =
                        self.setup_wizard
                            .apply_api_event(&ApiEvent::EchoEmbedderInstall {
                                tier: tier.clone(),
                                use_mirror,
                                result: result.clone(),
                            })
                    {
                        self.panels.echo_v3.embedder_message = Some(msg.clone());
                        if ok {
                            self.panels.echo_v3.embedder_error = None;
                        } else {
                            self.panels.echo_v3.embedder_error = Some(msg.clone());
                        }
                        self.show_toast(msg, ok);
                    }
                    if let Ok(ref r) = result {
                        if r.ok {
                            if let (Some(st), Some(dl)) = (
                                self.panels.echo_v3.embedder_status.as_mut(),
                                r.download.as_ref(),
                            ) {
                                st.download = dl.clone();
                            }
                            self.panels.echo_v3.last_embedder_poll = Instant::now();
                            self.api.fetch_echo_embedder_status();
                        }
                    }
                }
                ApiEvent::EchoEmbedderActivate { tier, result } => {
                    self.panels.echo_v3.embedder_busy = false;
                    match result {
                        Ok(resp) if resp.ok => {
                            let active = resp.active_tier.as_deref().unwrap_or(tier.as_str());
                            let eff = resp.effective_search_tier.as_deref().unwrap_or(active);
                            let suffix = if resp.build_started {
                                "，后台已自动开始增量建窗"
                            } else {
                                ""
                            };
                            let msg =
                                format!("已切换向量底座至 {active}（实际热检索: {eff}）{suffix}");
                            self.panels.echo_v3.embedder_message = Some(msg.clone());
                            self.panels.echo_v3.embedder_error = None;
                            self.show_toast(msg, true);
                            self.panels.echo_v3.embedder_loading = true;
                            self.api.fetch_echo_embedder_status();
                        }
                        Ok(resp) => {
                            let err = resp
                                .error
                                .unwrap_or_else(|| format!("切换向量底座 {tier} 失败"));
                            self.panels.echo_v3.embedder_error = Some(err.clone());
                            self.show_toast(format!("切换向量底座失败：{err}"), false);
                        }
                        Err(e) => {
                            self.panels.echo_v3.embedder_error = Some(e.clone());
                            self.show_toast(format!("切换向量底座失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::EchoEmbedderBuildWindows { tier, result } => {
                    self.panels.echo_v3.embedder_busy = false;
                    match result {
                        Ok(resp) if resp.ok => {
                            let msg = resp
                                .message
                                .unwrap_or_else(|| format!("已启动 {tier} 后台增量建窗任务"));
                            self.panels.echo_v3.embedder_message = Some(msg.clone());
                            self.panels.echo_v3.embedder_error = None;
                            self.panels.echo_v3.last_embedder_poll = Instant::now();
                            self.show_toast(msg, true);
                            self.api.fetch_echo_embedder_status();
                        }
                        Ok(resp) => {
                            let err = resp
                                .error
                                .unwrap_or_else(|| format!("启动 {tier} 后台增量建窗失败"));
                            self.panels.echo_v3.embedder_error = Some(err.clone());
                            self.show_toast(format!("启动增量建窗失败：{err}"), false);
                        }
                        Err(e) => {
                            self.panels.echo_v3.embedder_error = Some(e.clone());
                            self.show_toast(format!("启动增量建窗失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::EchoV4Governance(res) => {
                    self.panels.echo_v3.v4_gov_loading = false;
                    match res {
                        Ok(bundle) => {
                            if bundle.errors.is_empty() {
                                self.panels.echo_v3.v4_gov_error = None;
                            } else {
                                self.panels.echo_v3.v4_gov_error = Some(bundle.errors.join(" · "));
                            }
                            self.panels.echo_v3.v4_governance = Some(bundle);
                        }
                        Err(e) => {
                            self.panels.echo_v3.v4_gov_error = Some(e);
                        }
                    }
                }
                ApiEvent::EchoVaultRollback { version_id, result } => {
                    self.panels.echo_v3.v4_vault_busy = false;
                    match result {
                        Ok(resp) if resp.ok => {
                            let target = resp
                                .active_version_id
                                .as_deref()
                                .unwrap_or(version_id.as_str());
                            let epoch_note = resp
                                .activation_epoch
                                .map(|e| format!(" · Epoch #{e}"))
                                .unwrap_or_default();
                            let msg = format!("GeneVault 已回滚至版本 {target}{epoch_note}");
                            self.panels.echo_v3.v4_vault_message = Some(msg.clone());
                            self.panels.echo_v3.v4_gov_error = None;
                            self.show_toast(msg, true);
                            self.panels.echo_v3.v4_gov_loading = true;
                            self.api.fetch_echo_v4_governance();
                        }
                        Ok(resp) => {
                            let err = resp
                                .error
                                .or(resp.reason)
                                .unwrap_or_else(|| format!("回滚版本 {version_id} 失败"));
                            self.panels.echo_v3.v4_gov_error = Some(err.clone());
                            self.show_toast(format!("GeneVault 回滚失败：{err}"), false);
                        }
                        Err(e) => {
                            self.panels.echo_v3.v4_gov_error = Some(e.clone());
                            self.show_toast(format!("GeneVault 回滚失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::CodexOverview(res) => {
                    self.panels.codex_deck.loaded = true;
                    match res {
                        Ok(ov) => {
                            self.panels.codex_deck.error = ov.error.clone();
                            if self.panels.codex_deck.selected_agent_id.is_none() {
                                if let Some(first) = ov
                                    .agents
                                    .iter()
                                    .find(|a| a.is_running())
                                    .or_else(|| ov.agents.first())
                                {
                                    self.panels.codex_deck.selected_agent_id =
                                        Some(first.id.clone());
                                }
                            }
                            self.panels.codex_deck.overview = Some(ov);
                        }
                        Err(e) => {
                            self.panels.codex_deck.error = Some(e);
                        }
                    }
                }
                ApiEvent::CodexAction { op, result } => {
                    self.panels.codex_deck.busy = false;
                    match result {
                        Ok(resp) if resp.ok => {
                            self.panels.codex_deck.error = None;
                            let next_pipeline_id = resp
                                .pipeline_id
                                .as_deref()
                                .filter(|s| !s.trim().is_empty())
                                .or_else(|| {
                                    resp.pipeline
                                        .as_ref()
                                        .map(|p| p.id.as_str())
                                        .filter(|s| !s.trim().is_empty())
                                });
                            let next_agent_id = resp
                                .agent_id
                                .as_deref()
                                .filter(|s| !s.trim().is_empty())
                                .or_else(|| {
                                    resp.agent
                                        .as_ref()
                                        .map(|a| a.id.as_str())
                                        .filter(|s| !s.trim().is_empty())
                                });
                            if let Some(cid) = resp
                                .council_id
                                .as_deref()
                                .filter(|s| !s.trim().is_empty())
                            {
                                self.panels.team_active_room =
                                    TeamRoomId::CodexCouncil(cid.to_string());
                            } else if let Some(pid) = next_pipeline_id {
                                self.panels.team_active_room =
                                    TeamRoomId::CodexPipeline(pid.to_string());
                            } else if let Some(aid) = next_agent_id {
                                self.panels.codex_deck.selected_agent_id = Some(aid.to_string());
                                if matches!(op.as_str(), "spawn" | "resume") {
                                    self.panels.team_active_room =
                                        TeamRoomId::CodexAgent(aid.to_string());
                                }
                            }
                            let default_msg = match op.as_str() {
                                "pool_update" => "已切换 Codex 三池路由模式",
                                "pool_clear_cooldown" => "已清除官方池冷却状态",
                                "spawn" => "已派发 Codex 专家入群",
                                "council" => "已拉起红蓝对抗议会",
                                "pipeline" => "已启动串联接力流水线",
                                "steer" => "已向 Codex 专家发送追问指令",
                                "switch_provider" => "已跨池热切算力池",
                                "stop" => "已停止 Codex 专家",
                                "clear" => "已清理结束的 Codex 专家记录",
                                "resume" => "已打捞并续跑历史 Codex 会话",
                                _ => "Codex 操作已执行",
                            };
                            let msg = resp
                                .message
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or_else(|| default_msg.to_string());
                            self.show_toast(msg, true);
                            self.api.fetch_codex_overview();
                            self.api.fetch_team_overview();
                            self.api.fetch_team_instances(
                                self.panels.team_filter.as_param().map(str::to_string),
                            );
                        }
                        Ok(resp) => {
                            let err = resp
                                .error
                                .or(resp.message)
                                .unwrap_or_else(|| format!("Codex 操作 ({op}) 未生效"));
                            self.panels.codex_deck.error = Some(err.clone());
                            self.show_toast(err, false);
                        }
                        Err(e) => {
                            self.panels.codex_deck.error = Some(e.clone());
                            self.show_toast(format!("Codex 操作 ({op}) 失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::CodexDiff {
                    agent_id,
                    file,
                    result,
                } => {
                    self.panels.codex_deck.diff_loading = false;
                    match result {
                        Ok(resp) => {
                            self.panels.codex_deck.diff_agent_id = Some(agent_id);
                            if file.is_some() {
                                self.panels.codex_deck.diff_file_content = Some(resp);
                            } else {
                                self.panels.codex_deck.diff_summary = Some(resp);
                            }
                        }
                        Err(e) => {
                            self.show_toast(format!("加载源码 Diff 失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::CodexSessions(res) => {
                    self.panels.codex_deck.sessions_loading = false;
                    match res {
                        Ok(resp) => {
                            self.panels.codex_deck.sessions = resp.sessions;
                            if let Some(err) = resp.error {
                                self.show_toast(format!("扫描历史会话提示：{err}"), false);
                            }
                        }
                        Err(e) => {
                            self.show_toast(format!("扫描历史 Codex 会话失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::CodexReport(res) => match res {
                    Ok(resp) if resp.ok => {
                        let md = resp.effective_markdown().trim();
                        if md.is_empty() {
                            self.show_toast("当前暂无可导出的 Codex 战报内容", false);
                        } else {
                            ctx.copy_text(md.to_string());
                            self.show_toast("已复制 Codex 专家台 Markdown 战报至剪贴板", true);
                        }
                    }
                    Ok(resp) => {
                        let err = resp
                            .error
                            .unwrap_or_else(|| "导出 Codex 战报失败".to_string());
                        self.show_toast(err, false);
                    }
                    Err(e) => {
                        self.show_toast(format!("导出 Codex 战报失败：{e}"), false);
                    }
                },
                ApiEvent::SoulTeamSpawned(res) => {
                    self.panels.codex_deck.busy = false;
                    self.panels.team_action_busy = false;
                    match res {
                        Ok(resp) if resp.ok => {
                            self.panels.codex_deck.error = None;
                            self.panels.team_error = None;
                            let sid = resp.swarm_id.trim().to_string();
                            if !sid.is_empty() {
                                self.panels.team_active_room = TeamRoomId::Swarm(sid.clone());
                                self.panels.team_selected = Some(("swarm".to_string(), sid.clone()));
                                self.panels.team_steer_target = None;
                                self.panels.codex_deck.swarm_steer_codex_id = None;
                                self.panels.codex_deck.spawn_target_swarm_id = Some(sid.clone());
                                self.api.fetch_team_detail("swarm".to_string(), sid);
                            }
                            self.api.fetch_team_overview();
                            self.api.fetch_team_instances(
                                self.panels.team_filter.as_param().map(str::to_string),
                            );
                            let toast = resp
                                .message
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or_else(|| {
                                    if resp.member_name.trim().is_empty() {
                                        "已唤起 Soul 本体会话专家入群".to_string()
                                    } else {
                                        format!(
                                            "已唤起 Soul 本体会话专家 {} 入群",
                                            resp.member_name.trim()
                                        )
                                    }
                                });
                            self.show_toast(toast, true);
                        }
                        Ok(resp) => {
                            let err = resp
                                .error
                                .or(resp.message)
                                .unwrap_or_else(|| "唤起 Soul 本体会话专家失败".to_string());
                            self.panels.codex_deck.error = Some(err.clone());
                            self.show_toast(err, false);
                        }
                        Err(e) => {
                            self.panels.codex_deck.error = Some(e.clone());
                            self.show_toast(format!("唤起 Soul 本体会话专家失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::DualBatchSpawned(res) => {
                    self.panels.codex_deck.busy = false;
                    self.panels.team_action_busy = false;
                    match res {
                        Ok(resp) if resp.ok => {
                            self.panels.codex_deck.error = None;
                            self.panels.team_error = None;
                            let sid = resp.swarm_id.trim().to_string();
                            if !sid.is_empty() {
                                self.panels.team_active_room = TeamRoomId::Swarm(sid.clone());
                                self.panels.team_selected = Some(("swarm".to_string(), sid.clone()));
                                self.panels.team_steer_target = None;
                                self.panels.codex_deck.swarm_steer_codex_id = None;
                                self.panels.codex_deck.spawn_target_swarm_id = Some(sid.clone());
                                self.api.fetch_team_detail("swarm".to_string(), sid);
                            }
                            self.api.fetch_team_overview();
                            self.api.fetch_codex_overview();
                            self.api.fetch_team_instances(
                                self.panels.team_filter.as_param().map(str::to_string),
                            );
                            let base_toast = if !resp.message.trim().is_empty() {
                                resp.message.trim().to_string()
                            } else {
                                format!(
                                    "已同时拉起 CLI ({}) + Soul ({}) 两批专家入群",
                                    resp.cli_count, resp.soul_count
                                )
                            };
                            let toast = if resp.errors.is_empty() {
                                base_toast
                            } else {
                                format!(
                                    "{base_toast}（部分失败 {}: {}）",
                                    resp.errors.len(),
                                    resp.errors[0]
                                )
                            };
                            self.show_toast(toast, true);
                        }
                        Ok(resp) => {
                            let err = resp
                                .error
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                                .or_else(|| {
                                    if resp.errors.is_empty() {
                                        None
                                    } else {
                                        Some(resp.errors.join("; "))
                                    }
                                })
                                .or_else(|| {
                                    let m = resp.message.trim();
                                    if m.is_empty() {
                                        None
                                    } else {
                                        Some(m.to_string())
                                    }
                                })
                                .unwrap_or_else(|| "双引擎并发拉起专家失败".to_string());
                            self.panels.codex_deck.error = Some(err.clone());
                            self.show_toast(err, false);
                        }
                        Err(e) => {
                            self.panels.codex_deck.error = Some(e.clone());
                            self.show_toast(format!("双引擎并发拉起专家失败：{e}"), false);
                        }
                    }
                }
            }
        }

        // ── 全量扩展事件泵（真 SSE 对话 / 事件与 Aurabot / 设置与向导 / ECHO / Vital / Live2D） ──
        for ev in self.api.drain_ext_events() {
            let stream_event_ok = matches!(
                &ev,
                ApiExtEvent::TurnStream(te)
                    | ApiExtEvent::TurnStreamSession { event: te, .. }
                    if !matches!(te, TurnStreamEvent::Error { .. })
            );
            let ext_api_success = stream_event_ok
                || matches!(
                    &ev,
                    ApiExtEvent::SetupStatus(Ok(_))
                        | ApiExtEvent::Avatars(Ok(_))
                        | ApiExtEvent::AvatarSelected(Ok(_))
                        | ApiExtEvent::Sessions(Ok(_))
                        | ApiExtEvent::SessionsArchived(Ok(_))
                        | ApiExtEvent::SessionCreated(Ok(_))
                        | ApiExtEvent::HarnessEngine { result: Ok(_), .. }
                        | ApiExtEvent::GraphTopology(Ok(_))
                        | ApiExtEvent::GraphEnrich(Ok(_))
                        | ApiExtEvent::HmmCandidates(Ok(_))
                        | ApiExtEvent::StorageHealth(Ok(_))
                        | ApiExtEvent::DejaVuStatus(Ok(_))
                        | ApiExtEvent::DejaVuCards(Ok(_))
                        | ApiExtEvent::DejaVuRecall(Ok(_))
                        | ApiExtEvent::CommitteeOverview(Ok(_))
                        | ApiExtEvent::SwarmOverview(Ok(_))
                        | ApiExtEvent::CognitiveOverview(Ok(_))
                        | ApiExtEvent::CognitiveQuery(Ok(_))
                        | ApiExtEvent::ThemesCatalog(Ok(_))
                        | ApiExtEvent::EchoLastTurnReceipt(Ok(_))
                        | ApiExtEvent::EchoTopicCard(Ok(_))
                        | ApiExtEvent::ChatRoomsList(Ok(_))
                        | ApiExtEvent::ChatRoomDetail(Ok(_))
                        | ApiExtEvent::ThemeSynced {
                            result: Ok(_), ..
                        }
                );
            if ext_api_success {
                let transition = self.recovery.on_any_api_success();
                self.online = self.recovery.is_online();
                if let HealthTransition::BecameOnline { cold_start } = transition {
                    self.refresh_active_page(true);
                    self.show_toast(reconnect_toast_text(cold_start), true);
                    ctx.request_repaint();
                }
            }
            // 收到活跃 SSE 流式 chunk 说明本机 Core 正在输出，立即归零健康滞回失败计数
            if matches!(
                ev,
                ApiExtEvent::TurnStream(ref te) | ApiExtEvent::TurnStreamSession { event: ref te, .. }
                    if !matches!(te, TurnStreamEvent::Error { .. })
            ) {
                self.recovery.on_active_stream_activity();
            }
            if let Some((msg, ok)) = self.chat.apply_ext_event(&ev) {
                self.show_toast(msg, ok);
            }
            if let Some((msg, ok)) = self.events.apply_ext_event(&ev) {
                self.show_toast(msg, ok);
            }
            if let Some((msg, ok)) = self.settings.apply_ext_event(&ev) {
                self.show_toast(msg, ok);
            }
            if let Some((msg, ok)) = self.panels.apply_ext_event(&ev) {
                self.show_toast(msg, ok);
            }
            self.setup_wizard.apply_ext_event(&ev);

            match ev {
                ApiExtEvent::SetupStatus(Ok(st)) => {
                    self.latest_setup_status = Some(st);
                    self.maybe_auto_open_setup_wizard();
                }
                ApiExtEvent::Avatars(Ok(resp)) => {
                    self.live2d_state.apply_avatars_list(&resp);
                    if !self.initial_avatar_synced {
                        self.initial_avatar_synced = true;
                        let aid = resp.active_id.trim();
                        if !aid.is_empty()
                            && !matches!(aid, "default" | "yanqing-obsidian" | "deepseek-whale")
                        {
                            self.reload_avatar_textures_from_response(&resp);
                        }
                    }
                }
                ApiExtEvent::AvatarSelected(Ok(resp)) => {
                    self.live2d_state.apply_avatars_list(&resp);
                    if resp.ok {
                        let aid = resp.active_id.trim();
                        if aid == "yanqing-obsidian" {
                            self.apply_and_persist_theme(ctx, ThemeId::AstralLiquidGlass);
                        } else if aid == "deepseek-whale" {
                            self.apply_and_persist_theme(ctx, ThemeId::DeepSeekWhale);
                        } else {
                            self.reload_avatar_textures_from_response(&resp);
                        }
                        self.live2d_state.set_action(Live2DAction::Happy);
                    }
                }
                ApiExtEvent::TurnStream(TurnStreamEvent::End { .. })
                | ApiExtEvent::TurnStreamSession {
                    event: TurnStreamEvent::End { .. },
                    ..
                } => {
                    self.api.fetch_echo_last_turn_receipt();
                }
                ApiExtEvent::TurnStream(TurnStreamEvent::HmmPush { ptr, snippet, .. })
                | ApiExtEvent::TurnStreamSession {
                    event: TurnStreamEvent::HmmPush { ptr, snippet, .. },
                    ..
                } => {
                    let clean_ptr = ptr.trim().to_string();
                    let summary = if snippet.trim().is_empty() {
                        clean_ptr.clone()
                    } else {
                        snippet
                    };
                    self.live2d_state.trigger_proactive_memory(
                        "对话图脉冲线索",
                        summary,
                        if clean_ptr.is_empty() {
                            None
                        } else {
                            Some(clean_ptr)
                        },
                    );
                }
                ApiExtEvent::ConfigSaved(Ok(ref save)) if save.ok => {
                    self.api.fetch_config();
                    self.api.fetch_health();
                    self.api.fetch_llm_providers();
                    self.api.fetch_models();
                }
                ApiExtEvent::CustomProviderSaved(Ok(ref v))
                | ApiExtEvent::ProviderModelsSaved(Ok(ref v))
                    if v.get("ok").and_then(|x| x.as_bool()) == Some(true) =>
                {
                    self.settings.flush_pending_requests(&self.api);
                    self.api.fetch_llm_providers();
                    self.api.fetch_models();
                    if !self.settings.selected_provider.trim().is_empty() {
                        self.api
                            .fetch_llm_models(Some(self.settings.selected_provider.clone()));
                    }
                }
                ApiExtEvent::SessionArchived {
                    result: Ok(ref v), ..
                }
                | ApiExtEvent::SessionRestored {
                    result: Ok(ref v), ..
                }
                | ApiExtEvent::SessionDeleted {
                    result: Ok(ref v), ..
                }
                | ApiExtEvent::SessionUpdated {
                    result: Ok(ref v), ..
                } if v.get("ok").and_then(|x| x.as_bool()) == Some(true) => {
                    self.api.fetch_sessions();
                    if self.chat.show_archived {
                        self.api.fetch_archived_sessions();
                    }
                }
                ApiExtEvent::LlmProviders(Ok(_)) => {
                    self.settings.flush_pending_requests(&self.api);
                }
                ApiExtEvent::DevEcosystem { .. } => {
                    self.settings.flush_pending_requests(&self.api);
                }
                ApiExtEvent::QqConnect(Ok(ref r)) if r.ok => {
                    self.events.flush_pending_refresh(&self.api);
                }
                ApiExtEvent::AurabotRustConfigSaved(Ok(_))
                | ApiExtEvent::AurabotRustPersonaSaved(Ok(_))
                | ApiExtEvent::AurabotAction { .. } => {
                    self.events.flush_pending_refresh(&self.api);
                }
                ApiExtEvent::SetupSaved(Ok(ref s)) if s.ok => {
                    self.api.fetch_health();
                }
                ApiExtEvent::SetupCompleted(Ok(ref s)) if s.ok => {
                    self.api.fetch_health();
                }
                ApiExtEvent::FederationDeliver(Ok(ref v)) if v.ok => {
                    self.live2d_state.set_action(Live2DAction::Butterfly);
                    self.api.fetch_federation_messages();
                }
                ApiExtEvent::WakerDecided {
                    result: Ok(ref r), ..
                } if r.ok => {
                    self.api.fetch_waker();
                }
                ApiExtEvent::QuestionAnswered {
                    result: Ok(ref r), ..
                } if r.ok => {
                    self.api.fetch_questions();
                }
                ApiExtEvent::McpHubAction {
                    result: Ok(ref r), ..
                } if r.ok => {
                    self.api.fetch_mcp_hub_status();
                }
                ApiExtEvent::DejaVuAction {
                    result: Ok(ref r), ..
                } if r.ok => {
                    self.api.fetch_dejavu_status();
                    self.api.fetch_dejavu_cards();
                    self.api.fetch_dejavu_continuity_status();
                    self.api.fetch_dejavu_seeds();
                    self.api.fetch_dejavu_events(80);
                }
                ApiExtEvent::TeamSteered {
                    kind,
                    id,
                    result: Ok(ref r),
                }
                | ApiExtEvent::TeamKilled {
                    kind,
                    id,
                    result: Ok(ref r),
                } if r.ok => {
                    let should_refresh_codex = kind.eq_ignore_ascii_case("swarm")
                        || matches!(self.panels.team_active_room, TeamRoomId::Swarm(_))
                        || self
                            .panels
                            .team_detail
                            .as_ref()
                            .is_some_and(|d| !d.linked_codex_agents.is_empty());
                    self.api.fetch_team_overview();
                    self.api.fetch_team_instances(
                        self.panels.team_filter.as_param().map(str::to_string),
                    );
                    self.api.fetch_team_detail(kind, id);
                    if should_refresh_codex {
                        self.api.fetch_codex_overview();
                    }
                }
                ApiExtEvent::CognitiveFeedback(Ok(ref r)) if r.ok => {
                    self.api.fetch_cognitive_overview(None);
                    self.api.fetch_cognitive_timeline(
                        None,
                        self.panels.cognitive_timeline_source.clone(),
                        50,
                    );
                }
                ApiExtEvent::Live2dConfigLoaded(Ok(resp)) => {
                    if resp.ok {
                        if let Some(ref cfg) = resp.config {
                            self.apply_remote_live2d_config(cfg);
                        }
                    }
                }
                ApiExtEvent::Live2dConfigSaved(Ok(resp)) => {
                    if resp.ok {
                        if let Some(ref cfg) = resp.config {
                            self.apply_remote_live2d_config(cfg);
                        }
                    } else {
                        // 若写入冲突（如 expectedRevision 过期），立即重新拉取最新权威配置
                        self.api.fetch_live2d_config();
                    }
                }
                ApiExtEvent::ThemesCatalog(res) => {
                    if let Ok(cat) = res {
                        if cat.ok {
                            let active_id = cat.state.as_ref().map(|s| s.active_theme_id.as_str());
                            self.theme_center
                                .update_remote_themes_from_values(&cat.themes, active_id);

                            // Wave 9 P1-16/P1-17：记录最新已知 revision 并缓存全部主题条目的真实 snapshot DTO
                            let mut snapshot_dto_opt = cat.snapshot.as_ref().and_then(|v| {
                                serde_json::from_value::<theme_runtime_v11::ThemeSnapshotRemoteDto>(
                                    v.clone(),
                                )
                                .ok()
                            });
                            let max_rev = cat
                                .revision
                                .max(cat.state.as_ref().map_or(0, |s| s.revision))
                                .max(snapshot_dto_opt.as_ref().map_or(0, |d| d.revision));
                            self.remote_theme_known_revision = Some(max_rev);
                            if let Some(dto) = snapshot_dto_opt.as_mut() {
                                if dto.revision == 0 && max_rev > 0 {
                                    dto.revision = max_rev;
                                }
                            }
                            for raw_entry in &cat.themes {
                                if let Some(tid) = raw_entry
                                    .get("id")
                                    .and_then(|v| v.as_str())
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                {
                                    if let Some(entry_dto) =
                                        extract_snapshot_dto_from_catalog_entry(tid, raw_entry)
                                    {
                                        self.remote_theme_snapshots
                                            .insert(tid.to_string(), entry_dto);
                                    } else if catalog_entry_audit_rejected(raw_entry) {
                                        self.remote_theme_snapshots.remove(tid);
                                    }
                                }
                            }
                            if let Some(ref dto) = snapshot_dto_opt {
                                let top_rejected = cat
                                    .snapshot
                                    .as_ref()
                                    .is_some_and(catalog_entry_audit_rejected);
                                if !top_rejected {
                                    self.remote_theme_snapshots
                                        .insert(dto.active_theme_id.clone(), dto.clone());
                                }
                            }

                            // Desktop <-> Web 双向热同步（Wave 9 P1-16/P1-17/P1-19）：
                            // 优先消费 `cat.snapshot`（`ThemeSnapshotRemoteDto`），按 `(revision, effective_digest)` 变化触发热应用，
                            // 确保同 ID 更新资产立即热刷新且绝不用本地默认值覆写 manifest。
                            if self.pending_core_theme_intent.is_some() {
                                let backoff_active = self
                                    .core_theme_sync_next_retry_at
                                    .is_some_and(|next_at| Instant::now() < next_at);
                                if !backoff_active {
                                    self.theme_center.remote_sync_status = Some((
                                        "本地已保存主题等待同步到 Core".to_string(),
                                        false,
                                    ));
                                    self.send_pending_core_theme_sync();
                                }
                            } else if !self.theme_center.is_previewing()
                                && !is_core_theme_revision_stale(
                                    self.confirmed_core_theme_revision,
                                    max_rev,
                                )
                            {
                                self.confirm_core_theme_revision(max_rev);
                                if let Some(dto) = snapshot_dto_opt {
                                    let rev_digest = (dto.revision, dto.effective_digest());
                                    if self.last_remote_theme_rev_digest.as_ref()
                                        != Some(&rev_digest)
                                    {
                                        if let Some(ref ts) = dto.updated_at {
                                            if !ts.trim().is_empty() {
                                                self.last_remote_theme_updated_at =
                                                    Some(ts.trim().to_string());
                                            }
                                        }
                                        if self
                                            .apply_remote_theme_snapshot_dto(ctx, &dto, None, true)
                                        {
                                            self.theme_center.remote_sync_status = Some((
                                                "已从 Core 热同步动态主题".to_string(),
                                                true,
                                            ));
                                        }
                                    }
                                } else if let Some(ref remote_state) = cat.state {
                                    let remote_id = remote_state.active_theme_id.trim();
                                    let rev = remote_state.revision.max(cat.revision);
                                    let dig = remote_state
                                        .digest
                                        .clone()
                                        .or_else(|| cat.digest.clone())
                                        .or_else(|| remote_state.updated_at.clone())
                                        .unwrap_or_default();
                                    let rev_digest = (rev, format!("{remote_id}:{dig}"));
                                    let changed = !remote_id.is_empty()
                                        && self.last_remote_theme_rev_digest.as_ref()
                                            != Some(&rev_digest);
                                    if changed {
                                        self.last_remote_theme_rev_digest = Some(rev_digest);
                                        if let Some(ts) = remote_state
                                            .updated_at
                                            .as_deref()
                                            .map(str::trim)
                                            .filter(|s| !s.is_empty())
                                        {
                                            self.last_remote_theme_updated_at =
                                                Some(ts.to_string());
                                        }
                                        let is_custom_v11 =
                                            theme_runtime_v11::ThemeKey::parse(remote_id)
                                                .map(|k| k.is_custom())
                                                .unwrap_or(false);
                                        if is_custom_v11 {
                                            let dto_opt = self
                                                .remote_theme_snapshots
                                                .get(remote_id)
                                                .cloned()
                                                .or_else(|| {
                                                    cat.active_theme.as_ref().and_then(|mf| {
                                                        extract_snapshot_dto_from_catalog_entry(
                                                            remote_id, mf,
                                                        )
                                                    })
                                                });
                                            if let Some(mut dto) = dto_opt {
                                                if dto.revision == 0 && rev > 0 {
                                                    dto.revision = rev;
                                                }
                                                if dto.updated_at.is_none() {
                                                    dto.updated_at =
                                                        remote_state.updated_at.clone();
                                                }
                                                if self.apply_remote_theme_snapshot_dto(
                                                    ctx, &dto, None, true,
                                                ) {
                                                    self.theme_center.remote_sync_status = Some((
                                                        "已从 Core 热同步动态主题".to_string(),
                                                        true,
                                                    ));
                                                }
                                            }
                                        } else {
                                            let cur_ov = active_theme_overrides();
                                            let merged_ov = remote_state
                                                .overrides
                                                .apply_to_local(&ThemeOverrides::default());
                                            let remote_theme = ThemeId::from_str_id(remote_id);
                                            if remote_theme != active_theme()
                                                || merged_ov != cur_ov
                                                || theme::active_custom_theme_id().is_some()
                                            {
                                                self.committed_custom_snapshot = None;
                                                self.apply_theme_live(
                                                    ctx,
                                                    remote_theme,
                                                    &merged_ov,
                                                );
                                                if remote_theme == ThemeId::TideLetterR2 {
                                                    self.prepare_shell_for_theme(remote_theme);
                                                }
                                                if merged_ov.sync_avatar_on_theme_change {
                                                    self.avatar_custom_active = false;
                                                }
                                                self.theme_center.sync_external_committed(
                                                    remote_theme,
                                                    merged_ov.clone(),
                                                );
                                                let _ = save_desktop_theme_pref(
                                                    &self.prefs_dir,
                                                    remote_theme,
                                                );
                                                let _ = save_desktop_theme_overrides_in_dir(
                                                    &self.prefs_dir,
                                                    &merged_ov,
                                                );
                                                self.theme_center.remote_sync_status =
                                                    Some(("已从 Core 热同步".to_string(), true));
                                                ctx.request_repaint();
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                ApiExtEvent::ThemeSynced { request_id, result } => {
                    self.handle_core_theme_sync_result(ctx, request_id, result);
                }
                ApiExtEvent::ThemePackaged(res) => {
                    self.theme_center.package_busy = false;
                    match res {
                        Ok(pkg) => {
                            let ok = pkg.ok;
                            let msg = if ok {
                                format!("已打包 .soultheme：{}", pkg.file_name)
                            } else {
                                pkg.error
                                    .clone()
                                    .unwrap_or_else(|| "打包 .soultheme 失败".to_string())
                            };
                            self.theme_center.last_package = Some(pkg);
                            self.theme_center
                                .set_feedback(msg.clone(), ok, self.elapsed);
                            self.show_toast(msg, ok);
                        }
                        Err(e) => {
                            let msg = format!("打包请求失败: {e}");
                            self.theme_center
                                .set_feedback(msg.clone(), false, self.elapsed);
                            self.show_toast(msg, false);
                        }
                    }
                }
                ApiExtEvent::ThemeImported(res) => match res {
                    Ok(imp) => {
                        let ok = imp.ok;
                        if ok && !imp.themes.is_empty() {
                            let active_id = imp.state.as_ref().map(|s| s.active_theme_id.as_str());
                            self.theme_center
                                .update_remote_themes_from_values(&imp.themes, active_id);
                        }
                        let msg = if ok {
                            format!("已导入社区主题「{}」到本地主题库", imp.id)
                        } else {
                            imp.error
                                .clone()
                                .unwrap_or_else(|| "导入主题失败".to_string())
                        };
                        self.theme_center
                            .set_feedback(msg.clone(), ok, self.elapsed);
                        self.show_toast(msg, ok);
                    }
                    Err(e) => {
                        let msg = format!("导入请求失败: {e}");
                        self.theme_center
                            .set_feedback(msg.clone(), false, self.elapsed);
                        self.show_toast(msg, false);
                    }
                },
                ApiExtEvent::ThemePrPrepared(res) => {
                    self.theme_center.pr_busy = false;
                    match res {
                        Ok(pr) => {
                            let ok = pr.ok;
                            let msg = if ok {
                                format!("社区 PR 投稿包已生成（{} 个文件）", pr.files.len())
                            } else {
                                pr.error
                                    .clone()
                                    .unwrap_or_else(|| "生成社区 PR 投稿包失败".to_string())
                            };
                            self.theme_center.last_pr = Some(pr);
                            self.theme_center
                                .set_feedback(msg.clone(), ok, self.elapsed);
                            self.show_toast(msg, ok);
                        }
                        Err(e) => {
                            let msg = format!("生成投稿包请求失败: {e}");
                            self.theme_center
                                .set_feedback(msg.clone(), false, self.elapsed);
                            self.show_toast(msg, false);
                        }
                    }
                }
                ApiExtEvent::MicroRigValidated(res) => {
                    self.theme_center.microrig_busy = false;
                    match res {
                        Ok(mr) => {
                            let ok = mr.ok && mr.crc_verified && mr.privacy_clean;
                            let msg = if ok {
                                format!(
                                    "MicroRig 校验通过：{} 姿态 / {} 过渡视频",
                                    mr.pose_count, mr.transition_clip_count
                                )
                            } else {
                                mr.error
                                    .clone()
                                    .unwrap_or_else(|| "MicroRig 校验未通过".to_string())
                            };
                            self.theme_center.last_microrig = Some(mr);
                            self.theme_center
                                .set_feedback(msg.clone(), ok, self.elapsed);
                            self.show_toast(msg, ok);
                        }
                        Err(e) => {
                            let msg = format!("MicroRig 校验请求失败: {e}");
                            self.theme_center
                                .set_feedback(msg.clone(), false, self.elapsed);
                            self.show_toast(msg, false);
                        }
                    }
                }
                ApiExtEvent::ThemeDeleted { id, result } => match result {
                    Ok(del) if del.ok => {
                        self.theme_center
                            .update_remote_themes_from_values(&del.themes, None);
                        let msg = format!("已删除社区主题「{id}」");
                        self.theme_center
                            .set_feedback(msg.clone(), true, self.elapsed);
                        self.show_toast(msg, true);
                    }
                    Ok(del) => {
                        let msg = del
                            .error
                            .unwrap_or_else(|| format!("删除社区主题「{id}」失败"));
                        self.theme_center
                            .set_feedback(msg.clone(), false, self.elapsed);
                        self.show_toast(msg, false);
                    }
                    Err(e) => {
                        let msg = format!("删除主题请求失败: {e}");
                        self.theme_center
                            .set_feedback(msg.clone(), false, self.elapsed);
                        self.show_toast(msg, false);
                    }
                },
                ApiExtEvent::UpdateChecked { force, result } => {
                    let acts = self.update_ui.on_check_result(force, result);
                    self.apply_update_ui_actions(ctx, acts);
                }
                ApiExtEvent::UpdateDownloadStarted(res)
                | ApiExtEvent::UpdateDownloadStatus(res) => {
                    let acts = self.update_ui.on_download_event(res);
                    self.apply_update_ui_actions(ctx, acts);
                }
                ApiExtEvent::UpdateApplied(res) => {
                    let acts = self.update_ui.on_apply_result(res);
                    self.apply_update_ui_actions(ctx, acts);
                }
                ApiExtEvent::DualUpdatePrefsLoaded(res) => {
                    self.dual_updater.on_prefs_loaded(res);
                }
                ApiExtEvent::DualUpdatePrefsSaved(res) => {
                    let err_opt = res.as_ref().err().cloned();
                    self.dual_updater.on_prefs_loaded(res);
                    if let Some(err) = err_opt {
                        self.show_toast(format!("保存更新偏好失败：{err}"), false);
                    }
                }
                ApiExtEvent::DualUpdateChecked { force, result } => {
                    let acts = self.dual_updater.on_check_result(force, result);
                    if !acts.is_empty() {
                        self.apply_dual_updater_actions(acts);
                    }
                }
                ApiExtEvent::DualUpdateDismissed(res) => match res {
                    Ok(ver) => {
                        let cleared = ver.is_none();
                        self.dual_updater.on_dismiss_completed(ver);
                        self.show_toast(
                            if cleared {
                                "已恢复更新版本提醒".to_string()
                            } else {
                                "已忽略该版本的更新提醒".to_string()
                            },
                            true,
                        );
                    }
                    Err(err) => {
                        self.show_toast(format!("更新忽略状态失败：{err}"), false);
                    }
                },
                ApiExtEvent::GithubStatus(res) => {
                    self.github_feedback.busy = false;
                    match res {
                        Ok(val) => self.github_feedback.apply_status_json(&val),
                        Err(e) => {
                            self.github_feedback.notice =
                                Some((format!("探测 GitHub CLI 失败: {e}"), false));
                        }
                    }
                }
                ApiExtEvent::GithubInstallHint(res) => {
                    self.github_feedback.busy = false;
                    if let Ok(val) = res {
                        self.github_feedback.apply_status_json(&val);
                    }
                }
                ApiExtEvent::GithubAuthLogin(res) => {
                    self.github_feedback.busy = false;
                    match res {
                        Ok(val) => {
                            self.github_feedback.apply_auth_login_json(&val);
                            self.api.fetch_github_status(true);
                        }
                        Err(e) => {
                            self.github_feedback.notice =
                                Some((format!("唤起 OAuth 登录失败: {e}"), false));
                        }
                    }
                }
                ApiExtEvent::GithubDiagnostics(res) => {
                    self.github_feedback.busy = false;
                    match res {
                        Ok(val) => self.github_feedback.apply_diagnostics_json(&val),
                        Err(e) => {
                            self.github_feedback.notice =
                                Some((format!("收集脱敏诊断包失败: {e}"), false));
                        }
                    }
                }
                ApiExtEvent::GithubIssueCreated(res) => {
                    let was_preview = self.github_feedback.previewing;
                    self.github_feedback.submitting = false;
                    self.github_feedback.previewing = false;
                    match res {
                        Ok(val) => {
                            let is_preview =
                                val.get("dryRun").and_then(|v| v.as_bool()).unwrap_or(false);
                            self.github_feedback.apply_issue_submit_json(&val);
                            let created = val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                            if created && !is_preview {
                                if let Some(url) = self.github_feedback.last_issue_url.clone() {
                                    self.show_toast(format!("Issue 已提交成功: {url}"), true);
                                }
                            }
                        }
                        Err(e) if was_preview => {
                            self.github_feedback.preview_request_fp = None;
                            self.github_feedback.notice =
                                Some((format!("生成预览失败: {e}"), false));
                        }
                        Err(e) => {
                            // 预览保留：同一份内容 10 分钟内再点确认，服务端按幂等返回上次结果，不会重复建 Issue
                            self.github_feedback.notice = Some((
                                format!("提交 Issue 失败: {e}。可直接再点一次确认，同一份内容不会重复创建。"),
                                false,
                            ));
                        }
                    }
                }
                ApiExtEvent::GithubThemePrCreated(res) => {
                    self.theme_center.gh_pr_busy = false;
                    match res {
                        Ok(val) => {
                            let ok = val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                            let url = val
                                .get("prUrl")
                                .or_else(|| val.get("webPrUrl"))
                                .or_else(|| val.get("url"))
                                .and_then(|v| v.as_str())
                                .map(str::to_string);
                            if let Some(u) = url.clone() {
                                self.theme_center.last_gh_pr_url = Some(u);
                            }
                            let msg = val
                                .get("message")
                                .or_else(|| val.get("error"))
                                .and_then(|v| v.as_str())
                                .map(str::to_string)
                                .unwrap_or_else(|| {
                                    if ok {
                                        "主题 PR 流程已完成".to_string()
                                    } else {
                                        "主题 PR 门禁未通过或提交失败".to_string()
                                    }
                                });
                            self.theme_center.last_gh_pr_msg = Some(msg.clone());
                            self.theme_center
                                .set_feedback(msg.clone(), ok, self.elapsed);
                            self.show_toast(msg, ok);
                        }
                        Err(e) => {
                            let msg = format!("通过 GitHub CLI 提 PR 失败: {e}");
                            self.theme_center.last_gh_pr_msg = Some(msg.clone());
                            self.theme_center
                                .set_feedback(msg.clone(), false, self.elapsed);
                            self.show_toast(msg, false);
                        }
                    }
                }
                ApiExtEvent::ThemeStoreCatalog(res) => {
                    self.theme_center.store_busy = false;
                    match res {
                        Ok(val) => {
                            self.theme_center.update_store_catalog_from_value(&val);
                        }
                        Err(e) => {
                            self.theme_center.store_loaded = true;
                            self.theme_center.store_error =
                                Some(format!("拉取在线主题商店失败: {e}"));
                        }
                    }
                }
                ApiExtEvent::ThemeStoreInstalled { id, result } => {
                    self.theme_center.store_installing_id = None;
                    match result {
                        Ok(val) => {
                            let ok = val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                            let msg = val
                                .get("error")
                                .and_then(|v| v.as_str())
                                .map(str::to_string)
                                .unwrap_or_else(|| {
                                    if ok {
                                        format!("已安装社区主题「{id}」")
                                    } else {
                                        format!("安装社区主题「{id}」失败")
                                    }
                                });
                            self.theme_center
                                .set_feedback(msg.clone(), ok, self.elapsed);
                            self.show_toast(msg, ok);
                            if ok {
                                self.api.fetch_themes();
                                self.api.fetch_theme_store(false);
                                // 安装成功后若 ID 对应 P3R 角色主题，则切换到该角色。
                                self.try_apply_p3r_cast_theme_by_id(ctx, &id);
                            }
                        }
                        Err(e) => {
                            let msg = format!("安装社区主题「{id}」失败: {e}");
                            self.theme_center
                                .set_feedback(msg.clone(), false, self.elapsed);
                            self.show_toast(msg, false);
                        }
                    }
                }
                ApiExtEvent::ThemeStoreUninstalled { id, result } => {
                    self.theme_center.store_installing_id = None;
                    match result {
                        Ok(val) => {
                            let ok = val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                            let msg = val
                                .get("error")
                                .and_then(|v| v.as_str())
                                .map(str::to_string)
                                .unwrap_or_else(|| {
                                    if ok {
                                        format!("已卸载社区主题「{id}」")
                                    } else {
                                        format!("卸载社区主题「{id}」失败")
                                    }
                                });
                            self.theme_center
                                .set_feedback(msg.clone(), ok, self.elapsed);
                            self.show_toast(msg, ok);
                            if ok {
                                self.api.fetch_themes();
                                self.api.fetch_theme_store(false);
                            }
                        }
                        Err(e) => {
                            let msg = format!("卸载社区主题「{id}」失败: {e}");
                            self.theme_center
                                .set_feedback(msg.clone(), false, self.elapsed);
                            self.show_toast(msg, false);
                        }
                    }
                }
                ApiExtEvent::ThemeStoreExternalAsset { theme_id, result } => {
                    self.theme_center.external_asset_busy_id = None;
                    match result {
                        Ok(val) => {
                            let ok = val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                            let msg = val
                                .get("error")
                                .and_then(|v| v.as_str())
                                .map(str::to_string)
                                .unwrap_or_else(|| {
                                    if ok {
                                        format!("已按需下载并校验「{theme_id}」4K 资源包")
                                    } else {
                                        format!("下载「{theme_id}」外置资源失败")
                                    }
                                });
                            if ok {
                                self.p3r_wallpapers = P3rWallpaperCatalog::discover();
                                self.v22_tex_cache.clear_p3r_wallpaper_full_cache();
                            }
                            self.theme_center
                                .set_feedback(msg.clone(), ok, self.elapsed);
                            self.show_toast(msg, ok);
                        }
                        Err(e) => {
                            let msg = format!("下载「{theme_id}」外置资源失败: {e}");
                            self.theme_center
                                .set_feedback(msg.clone(), false, self.elapsed);
                            self.show_toast(msg, false);
                        }
                    }
                }
                ApiExtEvent::AlwaysOnStatus(res) => {
                    self.panels.always_on_intent.busy = false;
                    self.panels.always_on_intent.calibration_busy = false;
                    match res {
                        Ok(val) => self.panels.always_on_intent.apply_status_json(&val),
                        Err(e) => self.panels.always_on_intent.mark_offline(e),
                    }
                }
                ApiExtEvent::AlwaysOnEmotion(res) => {
                    self.panels.always_on_intent.busy = false;
                    self.panels.always_on_intent.calibration_busy = false;
                    match res {
                        Ok(val) => self.panels.always_on_intent.apply_emotion_json(&val),
                        Err(e) => self.panels.always_on_intent.mark_offline(e),
                    }
                }
                ApiExtEvent::AlwaysOnAction { action, result } => {
                    self.panels.always_on_intent.busy = false;
                    self.panels.always_on_intent.calibration_busy = false;
                    match result {
                        Ok(val) => {
                            let ok = val
                                .get("ok")
                                .and_then(|v| v.as_bool())
                                .unwrap_or_else(|| val.get("error").is_none());
                            if !ok {
                                let err = val
                                    .get("error")
                                    .or_else(|| val.get("message"))
                                    .and_then(|v| v.as_str())
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_string)
                                    .unwrap_or_else(|| format!("执行 {action} 未成功"));
                                self.panels.always_on_intent.notice = Some((err.clone(), false));
                                self.show_toast(err, false);
                            } else {
                                let msg = val
                                    .get("message")
                                    .and_then(|v| v.as_str())
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_string)
                                    .unwrap_or_else(|| match action.as_str() {
                                        "init_profile" => "已完成冷启动初始化".to_string(),
                                        "toggle_sensor" => "桌面传感器状态已更新".to_string(),
                                        "toggle_emotion" => "情绪引擎开关已更新".to_string(),
                                        "set_emotion_preset" => "情绪气质预设已生效".to_string(),
                                        "calibrate" => "历史情绪校准已完成".to_string(),
                                        "desktop_sample" => "桌面传感器实时探测成功".to_string(),
                                        "toggle_rule" => "主动意图规则状态已更新".to_string(),
                                        "delete_rule" => "主动意图规则已删除".to_string(),
                                        "toggle_rule_lock" => {
                                            "规则情绪池锁定状态已更新".to_string()
                                        }
                                        "reset_rule_pool" => "规则情绪池已重置".to_string(),
                                        _ => format!("主动意图动作 ({action}) 已生效"),
                                    });
                                if val.get("emotion").is_some_and(serde_json::Value::is_object) {
                                    self.panels.always_on_intent.apply_emotion_json(&val);
                                }
                                self.panels.always_on_intent.notice = Some((msg.clone(), true));
                                self.show_toast(msg, true);
                                self.api.fetch_always_on_status();
                                self.api.fetch_always_on_emotion();
                            }
                        }
                        Err(e) => {
                            let err = format!("执行 {action} 失败: {e}");
                            self.panels.always_on_intent.notice = Some((err.clone(), false));
                            self.show_toast(err, false);
                        }
                    }
                }
                ApiExtEvent::ChatRoomDiscoveredAgents(res) => {
                    self.panels.chat_room.on_discovered_agents(res);
                }
                ApiExtEvent::ChatRoomsList(res) => {
                    self.panels.chat_room.on_rooms_list(res, &self.api);
                }
                ApiExtEvent::ChatRoomDetail(res) => {
                    self.panels.chat_room.on_room_detail(res);
                }
                ApiExtEvent::ChatRoomAction(label, res) => {
                    self.panels.chat_room.on_room_action(label, res, &self.api);
                }
                ApiExtEvent::EchoLastTurnReceipt(res) => {
                    self.panels.echo_last_turn_receipt = res.ok();
                    self.panels.refresh_memory_receipt();
                }
                ApiExtEvent::EchoTopicCard(res) => {
                    self.panels.echo_topic_card = res.ok();
                    self.panels.refresh_memory_receipt();
                }
                _ => {}
            }
        }
    }
}
