// Auto-split domain module from api.rs — team
#![allow(unused_imports, dead_code)]
use super::*;
use super::client::*;

impl ApiHub {

    /// 非阻塞消费全部待处理的 Swarm v2 异步回传事件（供 `team_panel.rs` 每帧拉取）。
    pub fn drain_swarm_v2_events(&self) -> Vec<SwarmV2Event> {
        let mut out = Vec::new();
        if let Ok(rx) = self.rx_swarm_v2.lock() {
            while let Ok(ev) = rx.try_recv() {
                out.push(ev);
            }
        }
        out
    }


    pub fn fetch_committee_overview(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<CommitteeOverviewResponse>(
                &cfg,
                Method::GET,
                "/api/p/agent-committee/overview",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CommitteeOverview(res));
        });
    }


    pub fn fetch_committee_graph(&self, committee_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let cid = committee_id.trim().to_string();
        let ep = format!("/api/p/agent-committee/committees/{cid}/graph");
        self.rt.spawn(async move {
            let res = request_json_lenient::<CommitteeGraphResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(8),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::CommitteeGraph {
                    committee_id: cid,
                    result: res,
                },
            );
        });
    }


    pub fn fetch_swarm_overview(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<SwarmOverviewResponse>(
                &cfg,
                Method::GET,
                "/api/p/soul-swarm/overview",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::SwarmOverview(res));
        });
    }


    // ── 10. v2.2 原生融合智能体团队 (/api/team/*) & 原生认知哨兵 (/api/cognitive/*) ──

    /// 读取融合团队总览（`GET /api/team/overview`）。
    pub fn fetch_team_overview(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<TeamOverviewResponse>(
                &cfg,
                Method::GET,
                "/api/team/overview",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::TeamOverview(res));
        });
    }


    /// 读取团队实例列表（`GET /api/team/instances?kind=swarm|committee`）。
    pub fn fetch_team_instances(&self, kind: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = match kind.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(k) => {
                    let qs = url::form_urlencoded::Serializer::new(String::new())
                        .append_pair("kind", k.trim())
                        .finish();
                    format!("/api/team/instances?{qs}")
                }
                None => "/api/team/instances".to_string(),
            };
            let res = request_json_lenient::<TeamInstancesResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::TeamInstances(res));
        });
    }


    /// 读取指定团队明细、DAG 节点与日志流（`GET /api/team/instances/:kind/:id`）。
    pub fn fetch_team_detail(&self, kind: String, id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/{}/{}",
                encode_segment(&kind),
                encode_segment(&id)
            );
            let res = request_json_lenient::<TeamInstanceDetailResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::TeamDetail {
                    kind,
                    id,
                    result: res,
                },
            );
        });
    }


    /// 向指定团队或分身发送 Steer 纠偏指令（`POST /api/team/instances/:kind/:id/steer`）。
    pub fn steer_team_instance(
        &self,
        kind: String,
        id: String,
        text: String,
        target: Option<String>,
        broadcast: bool,
    ) {
        self.steer_team_instance_ext(kind, id, text, target, None, broadcast);
    }


    /// 增强版团队群聊消息路由：支持定向 `@Soul`（`target`）、定向 `@CLI`（`targetCodexId`）与双引擎广播（`broadcast`）。
    pub fn steer_team_instance_ext(
        &self,
        kind: String,
        id: String,
        text: String,
        target: Option<String>,
        target_codex_id: Option<String>,
        broadcast: bool,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/{}/{}/steer",
                encode_segment(&kind),
                encode_segment(&id)
            );
            let mut map = serde_json::Map::new();
            map.insert("text".to_string(), Value::String(text));
            if let Some(t) = target.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                map.insert("target".to_string(), Value::String(t.to_string()));
            } else {
                map.insert("target".to_string(), Value::Null);
            }
            if let Some(cid) = target_codex_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                map.insert("targetCodexId".to_string(), Value::String(cid.to_string()));
            }
            map.insert("broadcast".to_string(), Value::Bool(broadcast));
            let body = serde_json::to_vec(&Value::Object(map)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<TeamActionResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::TeamSteered {
                    kind,
                    id,
                    result: res,
                },
            );
        });
    }


    /// 安全终止指定团队或分身（`POST /api/team/instances/:kind/:id/kill`）。
    pub fn kill_team_instance(&self, kind: String, id: String, target: Option<String>, all: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/{}/{}/kill",
                encode_segment(&kind),
                encode_segment(&id)
            );
            let body = serde_json::to_vec(&json!({
                "target": target,
                "all": all,
                "reason": "desktop-user-confirmed",
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<TeamActionResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::TeamKilled {
                    kind,
                    id,
                    result: res,
                },
            );
        });
    }


    // ── 10b. Swarm v2 深度融合原生 API（/api/team/swarm/templates & /api/team/instances/swarm/:id/*） ──

    /// 读取内置红队守门与多路编排模板列表（`GET /api/team/swarm/templates`）。
    pub fn fetch_swarm_templates(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<SwarmTemplatesResponse>(
                &cfg,
                Method::GET,
                "/api/team/swarm/templates",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_swarm_v2(&tx, &repaint, SwarmV2Event::Templates(res));
        });
    }


    /// 增量或按频道/序号拉取 Swarm v2 有序 `#seq` 消息板（`GET /api/team/instances/swarm/:id/board`）。
    pub fn fetch_swarm_board(
        &self,
        swarm_id: String,
        since: u64,
        seqs: Option<String>,
        channel: Option<String>,
        agent: Option<String>,
        limit: usize,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let req_channel = channel.clone();
        let mut qs = url::form_urlencoded::Serializer::new(String::new());
        qs.append_pair("since", &since.to_string());
        qs.append_pair("limit", &limit.clamp(1, 200).to_string());
        if let Some(s) = seqs.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            qs.append_pair("seqs", s);
        }
        if let Some(ch) = channel
            .as_deref()
            .map(|s| s.trim().trim_start_matches('#'))
            .filter(|s| !s.is_empty())
        {
            qs.append_pair("channel", ch);
        }
        if let Some(ag) = agent.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            qs.append_pair("agent", ag);
        }
        let ep = format!(
            "/api/team/instances/swarm/{}/board?{}",
            encode_segment(&swarm_id),
            qs.finish()
        );
        self.rt.spawn(async move {
            let res = request_json_lenient::<SwarmBoardResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_swarm_v2(
                &tx,
                &repaint,
                SwarmV2Event::Board {
                    swarm_id,
                    channel: req_channel,
                    since,
                    result: res,
                },
            );
        });
    }


    /// 向 Swarm v2 指定频道追加消息（`POST /api/team/instances/swarm/:id/board`）。
    pub fn post_swarm_board(
        &self,
        swarm_id: String,
        channel: String,
        text: String,
        agent: Option<String>,
        mentions: Vec<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let clean_ch = channel
            .trim()
            .trim_start_matches('#')
            .to_string();
        let eff_ch = if clean_ch.is_empty() {
            "main".to_string()
        } else {
            clean_ch
        };
        let eff_ch_for_ev = eff_ch.clone();
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/swarm/{}/board",
                encode_segment(&swarm_id)
            );
            let body = serde_json::to_vec(&json!({
                "agent": agent.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("team-mission-control"),
                "channel": eff_ch,
                "text": text,
                "mentions": mentions,
                "kind": "post",
                "autoWake": true,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SwarmBoardPostResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(10),
            )
            .await;
            send_swarm_v2(
                &tx,
                &repaint,
                SwarmV2Event::BoardPosted {
                    swarm_id,
                    channel: eff_ch_for_ev,
                    result: res,
                },
            );
        });
    }


    /// 读取 Swarm v2 结构化 `plan.json` 作战总览（`GET /api/team/instances/swarm/:id/plan`）。
    pub fn fetch_swarm_plan(&self, swarm_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/swarm/{}/plan",
                encode_segment(&swarm_id)
            );
            let res = request_json_lenient::<SwarmPlanResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_swarm_v2(&tx, &repaint, SwarmV2Event::Plan { swarm_id, result: res });
        });
    }


    /// 更新 Swarm v2 结构化 `plan.json` 作战总览（`PUT /api/team/instances/swarm/:id/plan`）。
    pub fn update_swarm_plan(&self, swarm_id: String, patch: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/swarm/{}/plan",
                encode_segment(&swarm_id)
            );
            let body = serde_json::to_vec(&patch).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SwarmPlanResponse>(
                &cfg,
                Method::PUT,
                &ep,
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_swarm_v2(&tx, &repaint, SwarmV2Event::Plan { swarm_id, result: res });
        });
    }


    /// 列出 Swarm v2 多频道清单（`GET /api/team/instances/swarm/:id/channels`）。
    pub fn fetch_swarm_channels(&self, swarm_id: String, include_archived: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = if include_archived {
                format!(
                    "/api/team/instances/swarm/{}/channels?includeArchived=1",
                    encode_segment(&swarm_id)
                )
            } else {
                format!(
                    "/api/team/instances/swarm/{}/channels",
                    encode_segment(&swarm_id)
                )
            };
            let res = request_json_lenient::<SwarmChannelsResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_swarm_v2(
                &tx,
                &repaint,
                SwarmV2Event::Channels { swarm_id, result: res },
            );
        });
    }


    /// 管理 Swarm v2 频道：创建 / 订阅 / 退订 / 归档（`POST /api/team/instances/swarm/:id/channels`）。
    pub fn manage_swarm_channel(&self, swarm_id: String, body: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/swarm/{}/channels",
                encode_segment(&swarm_id)
            );
            let bytes = serde_json::to_vec(&body).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SwarmChannelsResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(bytes),
                Duration::from_secs(8),
            )
            .await;
            send_swarm_v2(
                &tx,
                &repaint,
                SwarmV2Event::Channels { swarm_id, result: res },
            );
        });
    }


    /// 保上下文热切 Swarm 成员模型（`POST /api/team/instances/swarm/:id/members/:name/model`）。
    pub fn switch_swarm_member_model(
        &self,
        swarm_id: String,
        member_name: String,
        model: Option<String>,
        provider: Option<String>,
        pool: Option<String>,
        reason: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/swarm/{}/members/{}/model",
                encode_segment(&swarm_id),
                encode_segment(&member_name)
            );
            let mut obj = serde_json::Map::new();
            if let Some(m) = model.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                obj.insert("model".to_string(), Value::String(m.to_string()));
            }
            if let Some(p) = provider.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                obj.insert("provider".to_string(), Value::String(p.to_string()));
            }
            if let Some(pl) = pool.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                obj.insert("pool".to_string(), Value::String(pl.to_string()));
            }
            if let Some(r) = reason.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                obj.insert("reason".to_string(), Value::String(r.to_string()));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SwarmMemberModelSwitchResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            send_swarm_v2(
                &tx,
                &repaint,
                SwarmV2Event::MemberModelSwitched {
                    swarm_id,
                    member: member_name,
                    result: res,
                },
            );
        });
    }


    /// 控制 Swarm 成员四态与暂离/唤醒席位（`POST /api/team/instances/swarm/:id/members/:name/seat`）。
    pub fn manage_swarm_member_seat(
        &self,
        swarm_id: String,
        member_name: String,
        action: String,
        text: Option<String>,
        mentions_only: Option<bool>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let action_for_ev = action.clone();
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/swarm/{}/members/{}/seat",
                encode_segment(&swarm_id),
                encode_segment(&member_name)
            );
            let mut obj = serde_json::Map::new();
            obj.insert("action".to_string(), Value::String(action));
            if let Some(t) = text.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                obj.insert("text".to_string(), Value::String(t.to_string()));
            }
            if let Some(mo) = mentions_only {
                obj.insert("mentionsOnly".to_string(), Value::Bool(mo));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SwarmMemberSeatResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(10),
            )
            .await;
            send_swarm_v2(
                &tx,
                &repaint,
                SwarmV2Event::MemberSeatUpdated {
                    swarm_id,
                    member: member_name,
                    action: action_for_ev,
                    result: res,
                },
            );
        });
    }


    /// 定向敲门唤醒指定成员或全体成员（`POST /api/team/instances/swarm/:id/knock`）。
    pub fn knock_swarm_members(
        &self,
        swarm_id: String,
        targets: Vec<String>,
        all: bool,
        text: String,
        channel: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/swarm/{}/knock",
                encode_segment(&swarm_id)
            );
            let ch = channel
                .as_deref()
                .map(|s| s.trim().trim_start_matches('#'))
                .filter(|s| !s.is_empty())
                .unwrap_or("main");
            let body = serde_json::to_vec(&json!({
                "targets": targets,
                "all": all,
                "text": text,
                "channel": ch,
                "sender": "team-mission-control",
                "wake": true,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SwarmKnockResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(10),
            )
            .await;
            send_swarm_v2(&tx, &repaint, SwarmV2Event::Knocked { swarm_id, result: res });
        });
    }


    /// 触发静默破僵看门狗巡检（`POST /api/team/instances/swarm/:id/stall-check`）。
    pub fn check_swarm_stall(&self, swarm_id: String, force: bool, stall_ms: Option<u64>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/swarm/{}/stall-check",
                encode_segment(&swarm_id)
            );
            let mut obj = serde_json::Map::new();
            obj.insert("force".to_string(), Value::Bool(force));
            if let Some(ms) = stall_ms {
                obj.insert("stallMs".to_string(), Value::Number(ms.into()));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SwarmStallCheckResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_swarm_v2(
                &tx,
                &repaint,
                SwarmV2Event::StallChecked { swarm_id, result: res },
            );
        });
    }


    /// 按内置红队模板（`author-verifier` / `parallel-feature` / `research-review`）发起新 Swarm 并写入初始 `plan.json`。
    pub fn create_swarm_from_template(
        &self,
        title: String,
        goal_line: String,
        template_id: String,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let tpl_for_ev = template_id.clone();
        self.rt.spawn(async move {
            let clean_title = title.trim().to_string();
            let clean_goal = goal_line.trim().to_string();
            let eff_prompt = if clean_goal.is_empty() {
                format!("按模板 [{template_id}] 启动协作任务：{clean_title}")
            } else {
                format!("[模板:{template_id}] {clean_goal}")
            };
            let role = match template_id.as_str() {
                "research-review" => "investigator",
                _ => "author",
            };
            let spawn_body = serde_json::to_vec(&json!({
                "title": if clean_title.is_empty() { format!("Swarm · {template_id}") } else { clean_title.clone() },
                "prompt": eff_prompt,
                "role": role,
                "template": template_id,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let spawned = request_json_lenient::<SwarmCreateFromTemplateResponse>(
                &cfg,
                Method::POST,
                "/api/team/soul/spawn",
                Some(spawn_body),
                Duration::from_secs(12),
            )
            .await;

            // 创建成功后顺带写入初始结构化 plan.json（目标与按模板预置 threads）
            if let Ok(ref ok_resp) = spawned {
                if ok_resp.ok {
                    if let Some(sid) = ok_resp.swarm_id.as_deref().filter(|s| !s.is_empty()) {
                        let plan_ep = format!(
                            "/api/team/instances/swarm/{}/plan",
                            encode_segment(sid)
                        );
                        let preset_threads = match template_id.as_str() {
                            "parallel-feature" => json!([
                                { "id": "th-dev", "title": "并行实现切片", "goal": clean_goal, "status": "active", "channel": "dev", "tasks": [] },
                                { "id": "th-qa", "title": "只读交叉验真", "goal": "实跑构建、单测与隐私门禁", "status": "pending", "channel": "qa", "tasks": [] }
                            ]),
                            "research-review" => json!([
                                { "id": "th-research", "title": "只读并发调研", "goal": clean_goal, "status": "active", "channel": "research", "tasks": [] },
                                { "id": "th-review", "title": "汇总交叉审查", "goal": "形成终审结论", "status": "pending", "channel": "main", "tasks": [] }
                            ]),
                            _ => json!([
                                { "id": "th-author", "title": "作者实现与自测", "goal": clean_goal, "status": "active", "channel": "main", "tasks": [] },
                                { "id": "th-verify", "title": "只读红队 Verifier 守门", "goal": "复核改动与回归风险", "status": "pending", "channel": "main", "tasks": [] }
                            ]),
                        };
                        let plan_body = serde_json::to_vec(&json!({
                            "goal": {
                                "title": if clean_title.is_empty() { format!("Swarm · {template_id}") } else { clean_title },
                                "line": clean_goal,
                            },
                            "threads": preset_threads,
                        }))
                        .unwrap_or_else(|_| b"{}".to_vec());
                        let _ = request_json_lenient::<SwarmPlanResponse>(
                            &cfg,
                            Method::PUT,
                            &plan_ep,
                            Some(plan_body),
                            Duration::from_secs(6),
                        )
                        .await;
                    }
                }
            }

            send_swarm_v2(
                &tx,
                &repaint,
                SwarmV2Event::CreatedFromTemplate {
                    template: tpl_for_ev,
                    result: spawned,
                },
            );
        });
    }


    // ── 16d2. Codex 专家台 v3.0 (/api/team/codex/*) ──

    /// 读取 Codex 专家台总览（`GET /api/team/codex/overview`）。
    pub fn fetch_codex_overview(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<CodexDeckOverviewResponse>(
                &cfg,
                Method::GET,
                "/api/team/codex/overview",
                None,
                Duration::from_secs(8),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexOverview(res));
            notify_repaint(&repaint);
        });
    }


    /// 切换 Codex 三池路由模式或清除官方冷却状态（`POST /api/team/codex/pool`）。
    pub fn update_codex_pool(&self, routing_mode: Option<String>, clear_cooldown: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut map = serde_json::Map::new();
            if let Some(rm) = routing_mode.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                map.insert("routingMode".to_string(), Value::String(rm.to_string()));
                map.insert("routeMode".to_string(), Value::String(rm.to_string()));
            }
            if clear_cooldown {
                map.insert("clearCooldown".to_string(), Value::Bool(true));
            }
            let body = serde_json::to_vec(&Value::Object(map)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                "/api/team/codex/pool",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            let op = if clear_cooldown && routing_mode.is_none() {
                "pool_clear_cooldown".to_string()
            } else {
                "pool_update".to_string()
            };
            let _ = tx.send(ApiEvent::CodexAction { op, result: res });
            notify_repaint(&repaint);
        });
    }


    /// 派发单个 Codex 专家（`POST /api/team/codex/spawn`）。
    pub fn spawn_codex_agent(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                "/api/team/codex/spawn",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexAction {
                op: "spawn".to_string(),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }


    /// 一键发起红蓝对抗议会（`POST /api/team/codex/council`）。
    pub fn start_codex_council(&self, topic: String, cwd: String, include_researcher: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "topic": topic,
                "cwd": cwd,
                "includeResearcher": include_researcher,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                "/api/team/codex/council",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexAction {
                op: "council".to_string(),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }


    /// 一键启动串联自动接力流水线（`POST /api/team/codex/pipeline`）。
    pub fn start_codex_pipeline(&self, preset: String, goal: String, cwd: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "preset": preset,
                "goal": goal,
                "cwd": cwd,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                "/api/team/codex/pipeline",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexAction {
                op: "pipeline".to_string(),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }


    /// 向指定 Codex 专家追加中文追问/纠偏指令（`POST /api/team/codex/agents/:id/steer`）。
    pub fn steer_codex_agent(&self, agent_id: String, message: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/team/codex/agents/{}/steer", encode_segment(&agent_id));
            let body = serde_json::to_vec(&json!({
                "message": message,
                "text": message,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexAction {
                op: "steer".to_string(),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }


    /// 跨池热切指定 Codex 专家的算力池（`POST /api/team/codex/agents/:id/switch-provider`）。
    pub fn switch_codex_agent_provider(&self, agent_id: String, target_provider: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/codex/agents/{}/switch-provider",
                encode_segment(&agent_id)
            );
            let body = serde_json::to_vec(&json!({
                "provider": target_provider,
                "targetProvider": target_provider,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexAction {
                op: "switch_provider".to_string(),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }


    /// 停止运行中的指定 Codex 专家（`POST /api/team/codex/agents/:id/stop`）。
    pub fn stop_codex_agent(&self, agent_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/team/codex/agents/{}/stop", encode_segment(&agent_id));
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(b"{}".to_vec()),
                Duration::from_secs(10),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexAction {
                op: "stop".to_string(),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }


    /// 清理已结束的 Codex 专家记录（`POST /api/team/codex/clear`）。
    pub fn clear_codex_agents(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                "/api/team/codex/clear",
                Some(b"{}".to_vec()),
                Duration::from_secs(10),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexAction {
                op: "clear".to_string(),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }


    /// 读取指定 Codex 专家的源码 Diff 摘要或单文件 Diff（`GET /api/team/codex/agents/:id/diff`）。
    pub fn fetch_codex_diff(&self, agent_id: String, file: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let base = format!("/api/team/codex/agents/{}/diff", encode_segment(&agent_id));
            let ep = match file.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(f) => {
                    let qs = url::form_urlencoded::Serializer::new(String::new())
                        .append_pair("file", f)
                        .finish();
                    format!("{base}?{qs}")
                }
                None => base,
            };
            let res = request_json_lenient::<CodexDiffResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(10),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexDiff {
                agent_id,
                file,
                result: res,
            });
            notify_repaint(&repaint);
        });
    }


    /// 扫描 ~/.codex/sessions/ 近 14 天可打捞历史会话（`GET /api/team/codex/sessions`）。
    pub fn fetch_codex_sessions(&self, query: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = match query.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(q) => {
                    let qs = url::form_urlencoded::Serializer::new(String::new())
                        .append_pair("query", q)
                        .finish();
                    format!("/api/team/codex/sessions?{qs}")
                }
                None => "/api/team/codex/sessions".to_string(),
            };
            let res = request_json_lenient::<CodexSessionsResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(10),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexSessions(res));
            notify_repaint(&repaint);
        });
    }


    /// 打捞并续跑一条历史 Codex 会话（`POST /api/team/codex/sessions/resume`）。
    pub fn resume_codex_session(
        &self,
        session_id: String,
        prompt: String,
        cwd: String,
        provider: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut map = serde_json::Map::new();
            map.insert("sessionId".to_string(), Value::String(session_id));
            map.insert("prompt".to_string(), Value::String(prompt));
            if !cwd.trim().is_empty() {
                map.insert("cwd".to_string(), Value::String(cwd));
            }
            if let Some(p) = provider.as_deref().map(str::trim).filter(|s| !s.is_empty() && *s != "auto") {
                map.insert("provider".to_string(), Value::String(p.to_string()));
            }
            let body = serde_json::to_vec(&Value::Object(map)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                "/api/team/codex/sessions/resume",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexAction {
                op: "resume".to_string(),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }


    /// 导出 Codex 专家台 Markdown 战报（`GET /api/team/codex/report`）。
    pub fn fetch_codex_report(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<CodexReportResponse>(
                &cfg,
                Method::GET,
                "/api/team/codex/report",
                None,
                Duration::from_secs(10),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexReport(res));
            notify_repaint(&repaint);
        });
    }


    /// 唤起 Soul 本体会话分身加入 Swarm 群聊（`POST /api/team/soul/spawn`，自动携带 `X-Soul-Token`）。
    pub fn spawn_soul_team_member(
        &self,
        title: String,
        member_name: String,
        role: String,
        prompt: String,
        swarm_id: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut map = serde_json::Map::new();
            let t = title.trim();
            if !t.is_empty() {
                map.insert("title".to_string(), Value::String(t.to_string()));
            }
            let mn = member_name.trim();
            if !mn.is_empty() {
                map.insert("memberName".to_string(), Value::String(mn.to_string()));
            }
            let r = role.trim();
            if !r.is_empty() {
                map.insert("role".to_string(), Value::String(r.to_string()));
            }
            map.insert("prompt".to_string(), Value::String(prompt));
            if let Some(sid) = swarm_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                map.insert("swarmId".to_string(), Value::String(sid.to_string()));
            }
            let body = serde_json::to_vec(&Value::Object(map)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SoulTeamSpawnResponse>(
                &cfg,
                Method::POST,
                "/api/team/soul/spawn",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            let _ = tx.send(ApiEvent::SoulTeamSpawned(res));
            notify_repaint(&repaint);
        });
    }


    /// 双引擎并发同时拉起 CLI 侧 + Soul 本体侧专家入同一联合作战群（`POST /api/team/dual-spawn`，自动携带 `X-Soul-Token`）。
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_dual_batch_team(
        &self,
        title: String,
        goal: String,
        cwd: String,
        provider: String,
        cli_count: u64,
        soul_count: u64,
        swarm_id: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut map = serde_json::Map::new();
            let t = title.trim();
            if !t.is_empty() {
                map.insert("title".to_string(), Value::String(t.to_string()));
            }
            map.insert("goal".to_string(), Value::String(goal));
            let c = cwd.trim();
            if !c.is_empty() {
                map.insert("cwd".to_string(), Value::String(c.to_string()));
            }
            let p = provider.trim();
            if !p.is_empty() {
                map.insert("provider".to_string(), Value::String(p.to_string()));
            }
            map.insert("cliCount".to_string(), Value::Number(cli_count.into()));
            map.insert("soulCount".to_string(), Value::Number(soul_count.into()));
            if let Some(sid) = swarm_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                map.insert("swarmId".to_string(), Value::String(sid.to_string()));
            }
            let body = serde_json::to_vec(&Value::Object(map)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<DualBatchSpawnResponse>(
                &cfg,
                Method::POST,
                "/api/team/dual-spawn",
                Some(body),
                Duration::from_secs(20),
            )
            .await;
            let _ = tx.send(ApiEvent::DualBatchSpawned(res));
            notify_repaint(&repaint);
        });
    }
}
