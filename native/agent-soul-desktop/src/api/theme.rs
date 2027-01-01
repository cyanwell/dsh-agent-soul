// Auto-split domain module from api.rs — theme
#![allow(unused_imports, dead_code)]
use super::*;
use super::client::*;

impl ApiHub {

    /// 校验并通过 GitHub CLI 一键提交主题 PR 到 v4main（`POST /api/github/theme-pr`）。
    ///
    /// 服务端依次 fork（30 秒）、clone（60 秒）、checkout / add / commit（各 15 秒）、push（60 秒）、
    /// `gh pr create`（30 秒），最坏接近 4 分钟；超时给 300 秒，避免客户端先超时、用户重试又开一个 PR。
    pub fn submit_github_theme_pr(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/github/theme-pr",
                Some(body),
                Duration::from_secs(300),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::GithubThemePrCreated(res));
        });
    }


    /// 拉取 v4main 在线社区主题商店清单（`GET /api/themes/store`）。
    pub fn fetch_theme_store(&self, force_refresh: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = if force_refresh {
                "/api/themes/store?fresh=1"
            } else {
                "/api/themes/store"
            };
            let res =
                request_json_lenient::<Value>(&cfg, Method::GET, ep, None, Duration::from_secs(20))
                    .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ThemeStoreCatalog(res));
        });
    }


    /// 一键安装商店主题到本地（`POST /api/themes/store/install`）。
    pub fn install_store_theme(&self, id: String, raw_manifest: Option<Value>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let payload = build_store_install_payload(&id, raw_manifest);
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/themes/store/install",
                Some(body),
                Duration::from_secs(25),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::ThemeStoreInstalled { id, result: res },
            );
        });
    }


    /// 一键卸载商店已安装主题（`POST /api/themes/store/uninstall`）。
    pub fn uninstall_store_theme(&self, id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({ "id": id })).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/themes/store/uninstall",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::ThemeStoreUninstalled { id, result: res },
            );
        });
    }


    /// 按需下载主题关联的大型外链 4K 壁纸/动效资源包（`POST /api/themes/store/external-asset`）。
    pub fn download_theme_external_asset(&self, theme_id: String, url: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let payload = build_theme_external_asset_payload(&theme_id, &url);
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/themes/store/external-asset",
                Some(body),
                Duration::from_secs(120),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::ThemeStoreExternalAsset {
                    theme_id,
                    result: res,
                },
            );
        });
    }


    // ── 11. v2.4 主题中心可选在线同步 (/api/themes & POST /api/themes/active) ──

    /// 拉取远端主题目录与当前激活状态（`GET /api/themes`，离线失败静默透传 Err）。
    /// 使用 `themes_fingerprint` 指纹去重，避免重复拉取相同目录时无条件 `notify_repaint` 轰炸主线程。
    #[allow(dead_code)]
    pub fn fetch_themes(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<ThemesCatalogResponse>(
                &cfg,
                Method::GET,
                "/api/themes",
                None,
                Duration::from_secs(4),
            )
            .await;
            let fp = stable_payload_fingerprint(&res);
            send_ext_if_changed(
                &tx_ext,
                &repaint,
                ApiExtEvent::ThemesCatalog(res),
                fp,
                &repaint.themes_fingerprint,
            );
        });
    }


    /// 将当前激活主题与稀疏覆写异步同步至 Core `POST /api/themes/active`（携带 `expectedRevision` 并识别 HTTP 409 乐观锁冲突）。
    pub fn set_active_theme_remote_with_options(
        &self,
        active_theme_id: String,
        overrides: ThemeOverridesRemoteDto,
        expected_revision: Option<u64>,
    ) {
        self.set_active_theme_remote_with_request_id(
            active_theme_id,
            overrides,
            expected_revision,
            None,
        );
    }


    pub fn set_active_theme_remote_with_request_id(
        &self,
        active_theme_id: String,
        overrides: ThemeOverridesRemoteDto,
        expected_revision: Option<u64>,
        request_id: Option<u64>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let req_payload = ThemeActiveSyncRequest {
            active_theme_id,
            overrides,
            expected_revision,
            reset_overrides: None,
            sync_stage_mode: None,
        };
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&req_payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = match http_request(
                &cfg,
                Method::POST,
                "/api/themes/active",
                Some(body),
                Duration::from_secs(5),
            )
            .await
            {
                Ok((status, resp_body)) => {
                    let code = status.as_u16();
                    let mut parsed = serde_json::from_slice::<ThemeActiveSyncResponse>(&resp_body)
                        .unwrap_or_else(|_| ThemeActiveSyncResponse {
                            ok: status.is_success(),
                            error: if status.is_success() {
                                None
                            } else {
                                Some(extract_error_text(status, &resp_body))
                            },
                            ..Default::default()
                        });
                    parsed.status_code = code;
                    if code == 409 {
                        parsed.ok = false;
                        parsed.conflict = true;
                        if parsed.error.is_none() {
                            parsed.error = Some(extract_error_text(status, &resp_body));
                        }
                    } else if !status.is_success() {
                        parsed.ok = false;
                        if parsed.error.is_none() {
                            parsed.error = Some(extract_error_text(status, &resp_body));
                        }
                    }
                    Ok(parsed)
                }
                Err(err) => Err(err),
            };
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::ThemeSynced {
                    request_id,
                    result: res,
                },
            );
        });
    }


    /// 将当前激活主题与 5 轴稀疏覆写异步同步至 Core `POST /api/themes/active`（离线时静默失败，本地 `desktop-prefs.json` 仍为权威）。
    #[allow(dead_code)]
    pub fn set_active_theme_remote(
        &self,
        theme_id: crate::theme::ThemeId,
        overrides: &crate::theme::ThemeOverrides,
    ) {
        self.set_active_theme_remote_with_options(
            theme_id.as_str().to_string(),
            ThemeOverridesRemoteDto::from_local_sparse(overrides),
            None,
        );
    }


    // ── 14. Wave 4 · 主题工坊打包 / 导入 / 社区 PR 投稿 / 活体 MicroRig 校验 ──

    /// 按任意主题 ID（含社区自制主题）激活远端主题（`POST /api/themes/active`，使用稀疏覆盖避免把默认值显式化）。
    #[allow(dead_code)]
    pub fn set_active_theme_remote_by_id(
        &self,
        theme_id: String,
        overrides: &crate::theme::ThemeOverrides,
    ) {
        self.set_active_theme_remote_with_options(
            theme_id,
            ThemeOverridesRemoteDto::from_local_sparse(overrides),
            None,
        );
    }


    /// 一键打包 `.soultheme` 单文件（`POST /api/themes/package`）。
    pub fn package_theme(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<ThemePackageResponse>(
                &cfg,
                Method::POST,
                "/api/themes/package",
                Some(body),
                Duration::from_secs(20),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ThemePackaged(res));
        });
    }


    /// 导入 `.soultheme` 或主题 manifest JSON（`POST /api/themes/import`）。
    pub fn import_theme(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<ThemeImportResponse>(
                &cfg,
                Method::POST,
                "/api/themes/import",
                Some(body),
                Duration::from_secs(20),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ThemeImported(res));
        });
    }


    /// 生成社区 PR 投稿目录与 GitHub PR 提交模板（`POST /api/themes/prepare-pr`）。
    pub fn prepare_theme_pr(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<ThemePreparePrResponse>(
                &cfg,
                Method::POST,
                "/api/themes/prepare-pr",
                Some(body),
                Duration::from_secs(20),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ThemePrPrepared(res));
        });
    }


    /// 删除用户自定义主题（`DELETE /api/themes/:id`）。
    pub fn delete_theme(&self, id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/themes/{}", encode_segment(&id));
            let res = request_json_lenient::<ThemeDeleteResponse>(
                &cfg,
                Method::DELETE,
                &ep,
                None,
                Duration::from_secs(10),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::ThemeDeleted { id, result: res },
            );
        });
    }

    /// `POST /api/themes/audit`
    pub fn audit_theme(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/themes/audit",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ThemeAuditResult(res));
        });
    }
}
