// Auto-split domain module from api.rs — presence
#![allow(unused_imports, dead_code)]
use super::*;
use super::client::*;

impl ApiHub {

    /// 非阻塞消费全部待处理的 GeneVault 候选提案与审批回传事件（供 `echo_v3_observatory.rs` 拉取）。
    pub fn drain_vault_proposals_events(&self) -> Vec<VaultProposalsEvent> {
        let mut out = Vec::new();
        if let Ok(rx) = self.rx_vault_proposals.lock() {
            while let Ok(ev) = rx.try_recv() {
                out.push(ev);
            }
        }
        out
    }


    /// 读取 Wave 8-B 灵犀（Presence）单通道租约与外联诚实状态（`GET /api/presence/status`），
    /// 严格按 HTTP 状态码分类：仅 404 返回 `PresenceFetchError::NotFound`。
    #[allow(dead_code)]
    pub fn fetch_presence_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = match http_request(
                &cfg,
                Method::GET,
                "/api/presence/status",
                None,
                Duration::from_secs(5),
            )
            .await
            {
                Ok((status, body)) => {
                    let code = status.as_u16();
                    if status.is_success() {
                        serde_json::from_slice::<PresenceStatusResponse>(&body)
                            .map_err(|e| PresenceFetchError::DecodeError(e.to_string()))
                    } else if code == 404 {
                        Err(PresenceFetchError::NotFound)
                    } else if code == 401 || code == 403 {
                        Err(PresenceFetchError::Unauthorized(
                            code,
                            extract_error_text(status, &body),
                        ))
                    } else {
                        Err(PresenceFetchError::HttpError(
                            code,
                            extract_error_text(status, &body),
                        ))
                    }
                }
                Err(err) => Err(PresenceFetchError::TransportOrTimeout(err)),
            };
            send_ext(&tx_ext, &repaint, ApiExtEvent::PresenceStatus(res));
        });
    }


    /// 拉取 ECHO GeneVault 待审候选提案列表（`GET /api/echo/vault/proposals?limit=20`）。
    pub fn fetch_echo_vault_proposals(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_vault_proposals.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/echo/vault/proposals?limit=20",
                None,
                Duration::from_secs(8),
            )
            .await;
            send_typed(&tx, &repaint, VaultProposalsEvent::List(res));
        });
    }


    /// 执行 GeneVault 本地人工签认审批（`POST /api/echo/vault/approve`，携带 `verifiedHumanAction=true` 与 CAS `expectedActiveEpoch`）。
    pub fn approve_echo_vault_proposal(
        &self,
        version_id: String,
        expected_active_epoch: u64,
        release_ticket: Option<Value>,
        approval_record: Option<Value>,
        reason: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_vault_proposals.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            obj.insert("versionId".to_string(), json!(version_id));
            obj.insert(
                "expectedActiveEpoch".to_string(),
                json!(expected_active_epoch.max(1)),
            );
            obj.insert("verifiedHumanAction".to_string(), json!(true));
            obj.insert("actor".to_string(), json!("desktop-operator"));
            obj.insert(
                "reason".to_string(),
                json!(reason
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("desktop_observatory_local_approve")),
            );
            if let Some(t) = release_ticket {
                obj.insert("releaseTicket".to_string(), t);
            }
            if let Some(r) = approval_record {
                obj.insert("approvalRecord".to_string(), r);
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/echo/vault/approve",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            send_typed(
                &tx,
                &repaint,
                VaultProposalsEvent::Approved {
                    version_id,
                    result: res,
                },
            );
        });
    }

    fn presence_request(
        &self,
        route: &'static str,
        method: Method,
        path: String,
        payload: Option<Value>,
        timeout: Duration,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = payload.map(|v| serde_json::to_vec(&v).unwrap_or_else(|_| b"{}".to_vec()));
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(&cfg, method, &path, body, timeout).await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::PresenceRouteResult {
                    route: route.to_string(),
                    result: res,
                },
            );
        });
    }

    /// `GET /api/presence/config`
    pub fn fetch_presence_config(&self) {
        self.presence_request("config_get", Method::GET, "/api/presence/config".into(), None, Duration::from_secs(6));
    }

    /// `PUT /api/presence/config`
    pub fn save_presence_config(&self, patch: Value) {
        self.presence_request("config_put", Method::PUT, "/api/presence/config".into(), Some(patch), Duration::from_secs(8));
    }

    /// `POST /api/presence/migrate`
    pub fn migrate_presence_config(&self, payload: Value) {
        self.presence_request("migrate", Method::POST, "/api/presence/migrate".into(), Some(payload), Duration::from_secs(12));
    }

    /// `POST /api/presence/migrate/rollback`
    pub fn rollback_presence_migration(&self, payload: Value) {
        self.presence_request("migrate_rollback", Method::POST, "/api/presence/migrate/rollback".into(), Some(payload), Duration::from_secs(12));
    }

    /// `GET /api/presence/leases`
    pub fn fetch_presence_leases(&self) {
        self.presence_request("leases_get", Method::GET, "/api/presence/leases".into(), None, Duration::from_secs(6));
    }

    /// `POST /api/presence/leases/release`
    pub fn release_presence_lease(&self, channel_id: String, instance_id: String, lease_epoch: u64) {
        self.presence_request(
            "leases_release",
            Method::POST,
            "/api/presence/leases/release".into(),
            Some(json!({
                "channelId": channel_id,
                "instanceId": instance_id,
                "leaseEpoch": lease_epoch,
            })),
            Duration::from_secs(8),
        );
    }

    /// `GET /api/presence/proposals`
    pub fn fetch_presence_proposals(&self) {
        self.presence_request("proposals_get", Method::GET, "/api/presence/proposals".into(), None, Duration::from_secs(6));
    }

    /// `POST /api/presence/proposals/:id/approve`
    pub fn approve_presence_proposal(&self, id: String, payload: Value) {
        let ep = format!("/api/presence/proposals/{}/approve", encode_segment(&id));
        self.presence_request("proposal_approve", Method::POST, ep, Some(payload), Duration::from_secs(10));
    }

    /// `POST /api/presence/proposals/:id/reject`
    pub fn reject_presence_proposal(&self, id: String, payload: Value) {
        let ep = format!("/api/presence/proposals/{}/reject", encode_segment(&id));
        self.presence_request("proposal_reject", Method::POST, ep, Some(payload), Duration::from_secs(10));
    }

    /// `POST /api/presence/outbox/dispatch`
    pub fn dispatch_presence_outbox(&self, payload: Value) {
        self.presence_request("outbox_dispatch", Method::POST, "/api/presence/outbox/dispatch".into(), Some(payload), Duration::from_secs(15));
    }

    /// `POST /api/presence/companion/evaluate`
    pub fn evaluate_presence_companion(&self, payload: Value) {
        self.presence_request("companion_evaluate", Method::POST, "/api/presence/companion/evaluate".into(), Some(payload), Duration::from_secs(10));
    }

    /// `GET /api/presence/outbox`
    pub fn fetch_presence_outbox(&self) {
        self.presence_request("outbox_get", Method::GET, "/api/presence/outbox".into(), None, Duration::from_secs(6));
    }

    /// `GET /api/presence/webhooks`
    pub fn fetch_presence_webhooks(&self) {
        self.presence_request("webhooks_get", Method::GET, "/api/presence/webhooks".into(), None, Duration::from_secs(6));
    }

    /// `GET /api/presence/webhooks/diagnostics`
    pub fn fetch_presence_webhook_diagnostics(&self) {
        self.presence_request("webhooks_diagnostics", Method::GET, "/api/presence/webhooks/diagnostics".into(), None, Duration::from_secs(6));
    }
}
