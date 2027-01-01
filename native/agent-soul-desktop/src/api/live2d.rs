// Auto-split domain module from api.rs — live2d
#![allow(unused_imports, dead_code)]
use super::*;
use super::client::*;

impl ApiHub {

    pub fn fetch_avatar_asset_fallback(&self, key: &'static str, filename: &'static str) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let path = format!("/api/avatars/asset/default/{filename}");
            if let Ok((st, bytes)) =
                http_request(&cfg, Method::GET, &path, None, Duration::from_secs(4)).await
            {
                if st.is_success() && bytes.len() > 256 {
                    let _ = tx.send(ApiEvent::AvatarAsset { key, bytes });
                }
            }
        });
    }


    /// 读取 Wave 10 Live2D 与桌宠统一配置（`GET /api/live2d/config`，自动附带鉴权头）。
    #[allow(dead_code)]
    pub fn fetch_live2d_config(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = get_json::<Live2dPetConfigResponse>(
                &cfg,
                "/api/live2d/config",
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::Live2dConfigLoaded(res));
        });
    }


    /// 更新 Wave 10 Live2D 与桌宠统一配置（`PUT /api/live2d/config`，自动附带鉴权头）。
    #[allow(dead_code)]
    pub fn save_live2d_config(&self, patch: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&patch).unwrap_or_default();
            let res = request_json_lenient::<Live2dPetConfigResponse>(
                &cfg,
                Method::PUT,
                "/api/live2d/config",
                Some(body),
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::Live2dConfigSaved(res));
        });
    }


    /// 获取全部内置 + 用户导入 Live2D 形象列表与当前激活偏好（`GET /api/avatars`）。
    #[allow(dead_code)]
    pub fn fetch_avatars(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res =
                get_json::<AvatarsListResponse>(&cfg, "/api/avatars", Duration::from_secs(5)).await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::Avatars(res));
        });
    }


    /// 切换当前激活 Live2D 形象与可选默认舞台模式（`POST /api/avatars/active`）。
    #[allow(dead_code)]
    pub fn select_avatar(&self, id: String, stage_mode: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            obj.insert("activeId".into(), json!(id));
            if let Some(m) = stage_mode.filter(|s| s == "galaxy" || s == "live2d") {
                obj.insert("stageMode".into(), json!(m));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_default();
            let res = request_json_lenient::<AvatarsListResponse>(
                &cfg,
                Method::POST,
                "/api/avatars/active",
                Some(body),
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AvatarSelected(res));
        });
    }


    /// 按指定角色 id 异步拉取立绘贴图资产（`GET /api/avatars/asset/:id/:filename`），回送到既有 `ApiEvent::AvatarAsset`。
    #[allow(dead_code)]
    pub fn fetch_avatar_asset_for(&self, avatar_id: String, key: &'static str, filename: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let path = format!(
                "/api/avatars/asset/{}/{}",
                encode_segment(&avatar_id),
                encode_segment(&filename)
            );
            if let Ok((st, bytes)) =
                http_request(&cfg, Method::GET, &path, None, Duration::from_secs(5)).await
            {
                if st.is_success() && bytes.len() > 256 {
                    let _ = tx.send(ApiEvent::AvatarAsset { key, bytes });
                    notify_repaint(&repaint);
                }
            }
        });
    }


    /// 校验 `.microrig` 活体动作容器（`POST /api/themes/validate-microrig`）。
    pub fn validate_microrig(&self, file_path: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({ "filePath": file_path }))
                .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<MicroRigValidateResponse>(
                &cfg,
                Method::POST,
                "/api/themes/validate-microrig",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::MicroRigValidated(res));
        });
    }

    fn live2d_request(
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
                ApiExtEvent::Live2dRouteResult {
                    route: route.to_string(),
                    result: res,
                },
            );
        });
    }

    /// `GET /api/live2d/models`
    pub fn fetch_live2d_models(&self) {
        self.live2d_request("models", Method::GET, "/api/live2d/models".into(), None, Duration::from_secs(6));
    }

    /// `POST /api/live2d/active`
    pub fn select_live2d_active(&self, model_id: String) {
        self.live2d_request(
            "active",
            Method::POST,
            "/api/live2d/active".into(),
            Some(json!({ "modelId": model_id })),
            Duration::from_secs(6),
        );
    }

    /// `POST /api/live2d/import`
    pub fn start_live2d_import(&self, payload: Value) {
        self.live2d_request("import_start", Method::POST, "/api/live2d/import".into(), Some(payload), Duration::from_secs(20));
    }

    /// `GET /api/live2d/import/:jobId`
    pub fn fetch_live2d_import_job(&self, job_id: String) {
        let ep = format!("/api/live2d/import/{}", encode_segment(&job_id));
        self.live2d_request("import_status", Method::GET, ep, None, Duration::from_secs(6));
    }

    /// `POST /api/live2d/import/:jobId/cancel`
    pub fn cancel_live2d_import_job(&self, job_id: String) {
        let ep = format!("/api/live2d/import/{}/cancel", encode_segment(&job_id));
        self.live2d_request("import_cancel", Method::POST, ep, Some(json!({})), Duration::from_secs(8));
    }

    /// `GET /api/live2d/runtime-status`
    pub fn fetch_live2d_runtime_status(&self) {
        self.live2d_request("runtime_status", Method::GET, "/api/live2d/runtime-status".into(), None, Duration::from_secs(6));
    }
}
