// Auto-split domain module from api.rs — aurabot
#![allow(unused_imports, dead_code)]
use super::*;
use super::client::*;

impl ApiHub {

    /// 读取内置 Aurabot 运行态（`GET /api/aurabot/status`）。
    #[allow(dead_code)]
    pub fn fetch_aurabot_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = get_json::<AurabotStatusResponse>(
                &cfg,
                "/api/aurabot/status",
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotStatus(res));
        });
    }


    /// 热重载全部或指定 AuraBot 模块（纯 Rust 控制面：`POST /api/aurabot/rust/api/modules/reload`）。
    pub fn reload_aurabot_module(&self, module_id: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body_bytes =
                serde_json::to_vec(&serde_json::json!({ "id": module_id.unwrap_or_default() }))
                    .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<AurabotActionResponse>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/modules/reload",
                Some(body_bytes),
                Duration::from_secs(12),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::AurabotAction {
                    action: "modules_reload".to_string(),
                    result: res,
                },
            );
        });
    }


    /// 启动、停止或附着注入 SnowLuma 网关（纯 Rust 控制面：`POST /api/aurabot/rust/api/snowluma/{start|stop|attach}`）。
    pub fn aurabot_snowluma_action(&self, action: &str) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let normalized = match action.trim().to_ascii_lowercase().as_str() {
            "stop" => "stop",
            "attach" => "attach",
            _ => "start",
        };
        let path = format!("/api/aurabot/rust/api/snowluma/{normalized}");
        let action_tag = format!("snowluma_{normalized}");
        self.rt.spawn(async move {
            let res = request_json_lenient::<AurabotActionResponse>(
                &cfg,
                Method::POST,
                &path,
                Some(b"{}".to_vec()),
                Duration::from_secs(12),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::AurabotAction {
                    action: action_tag,
                    result: res,
                },
            );
        });
    }


    /// 触发 AuraBot 自测发送（纯 Rust 控制面：`POST /api/aurabot/rust/api/test-send`）。
    pub fn aurabot_test_send(&self, target_qq: Option<String>, text: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let mut obj = serde_json::Map::new();
        if let Some(qq) = target_qq
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            obj.insert("targetQq".to_string(), Value::String(qq.clone()));
            obj.insert("userId".to_string(), Value::String(qq));
        }
        if let Some(msg) = text.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
            obj.insert("text".to_string(), Value::String(msg.clone()));
            obj.insert("message".to_string(), Value::String(msg));
        }
        let body_bytes = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<AurabotActionResponse>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/test-send",
                Some(body_bytes),
                Duration::from_secs(10),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::AurabotAction {
                    action: "test_send".to_string(),
                    result: res,
                },
            );
        });
    }


    // ── 2b. v2.5 Wave 5 AuraBot Rust 原生控制面 (/api/aurabot/rust/*) ────────

    /// 拉取 Rust AuraBot 引擎健康与状态摘要（`GET /api/aurabot/rust/status`）。
    pub fn fetch_aurabot_rust_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/aurabot/rust/status",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustStatus(res));
        });
    }


    /// 拉取脱敏 AuraBot 配置（`GET /api/aurabot/rust/api/config`）。
    pub fn fetch_aurabot_rust_config(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/aurabot/rust/api/config",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustConfig(res));
        });
    }


    /// 保存脱敏 AuraBot 配置补丁（唯一纯 Rust 权威写盘通道：`POST /api/aurabot/rust/api/config`）。
    /// 任何 4xx/5xx 校验或写盘失败原样透传，绝不静默吞错或回退遗留节点。
    /// 安全铁律：绝不在日志或错误消息中打印 patch 原文。
    pub fn save_aurabot_rust_config(&self, patch: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = serde_json::to_vec(&patch).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/config",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustConfigSaved(res));
        });
    }


    /// 拉取人格卡列表（`GET /api/aurabot/rust/api/personas`）。
    pub fn fetch_aurabot_rust_personas(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/aurabot/rust/api/personas",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustPersonas(res));
        });
    }


    /// 保存/新建人格卡（`POST /api/aurabot/rust/api/personas`）。
    pub fn save_aurabot_rust_persona(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/personas",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustPersonaSaved(res));
        });
    }


    /// 单独更新群聊策略（`POST /api/aurabot/rust/api/groups/policy`）。
    pub fn save_aurabot_rust_group_policy(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/groups/policy",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustConfigSaved(res));
        });
    }


    /// 单独更新鱼头衔过滤规则（`POST /api/aurabot/rust/api/title-filter`）。
    pub fn save_aurabot_rust_title_filter(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/title-filter",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustConfigSaved(res));
        });
    }


    /// 运行离线模拟推演（`POST /api/aurabot/rust/api/simulate`，零真 QQ 发送）。
    pub fn run_aurabot_rust_simulate(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/simulate",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustSimulate(res));
        });
    }


    /// 拉取脱敏运行日志与 SQLite 聊天流水（`GET /api/aurabot/rust/api/logs`）。
    pub fn fetch_aurabot_rust_logs(&self, limit: usize) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let path = format!("/api/aurabot/rust/api/logs?limit={}", limit.clamp(10, 300));
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                &path,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustLogs(res));
        });
    }


    /// 清空 Rust AuraBot 持久化运行日志并立刻拉回最新列表（`POST /api/aurabot/rust/api/logs/clear`）。
    pub fn clear_aurabot_rust_logs(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let _ = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/logs/clear",
                Some(b"{}".to_vec()),
                Duration::from_secs(6),
            )
            .await;
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/aurabot/rust/api/logs?limit=160",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustLogs(res));
        });
    }


    /// 拉取 Token 用量账本汇总（`GET /api/aurabot/rust/api/usage`）。
    pub fn fetch_aurabot_rust_usage(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/aurabot/rust/api/usage",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustUsage(res));
        });
    }


    /// 一键导出脱敏配置、人格与用量账本快照（`POST /api/aurabot/rust/api/backup`）。
    pub fn export_aurabot_rust_backup(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/backup",
                Some(b"{}".to_vec()),
                Duration::from_secs(10),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustBackup(res));
        });
    }


    /// 拉取纯 Rust 表情包索引列表（`GET /api/aurabot/rust/api/stickers`）。
    pub fn fetch_aurabot_stickers(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/aurabot/rust/api/stickers",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustStickers(res));
        });
    }


    /// 拉取纯 Rust 模块清单与启停状态（`GET /api/aurabot/rust/api/modules`）。
    pub fn fetch_aurabot_modules(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/aurabot/rust/api/modules",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustModules(res));
        });
    }


    /// 触发纯 Rust TTS 语音合成试听测试（`POST /api/aurabot/rust/api/tts/test`）。
    pub fn test_aurabot_tts(&self, text: String) {
        self.test_aurabot_tts_with_preview(serde_json::json!({ "text": text }));
    }

    /// 带完整 12 字段预览参数的纯 Rust TTS 试听（`POST /api/aurabot/rust/api/tts/test`）。
    pub fn test_aurabot_tts_with_preview(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/tts/test",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustTtsTest(res));
        });
    }

    /// 拉取统一情绪 SSOT 状态（`GET /api/aurabot/rust/api/mood`）。
    pub fn fetch_aurabot_mood(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/aurabot/rust/api/mood",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustMood(res));
        });
    }

    /// 轻推统一情绪 SSOT（`POST /api/aurabot/rust/api/mood/nudge`）。
    pub fn nudge_aurabot_mood(&self, delta: i32, reason: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = serde_json::to_vec(&serde_json::json!({ "delta": delta, "reason": reason }))
            .unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/mood/nudge",
                Some(body),
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustMood(res));
        });
    }

    /// 拉取日记状态与配置（`GET /api/aurabot/rust/api/diary`）。
    pub fn fetch_aurabot_diary(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/aurabot/rust/api/diary",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustDiary(res));
        });
    }

    /// 强制从磁盘重载 AuraBot 配置（`POST /api/aurabot/rust/api/reload`）。
    pub fn reload_aurabot_config(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/reload",
                Some(b"{}".to_vec()),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustReload(res));
        });
    }

    /// 拉取 Tier 2 桥接与本地 5 槽位真实就绪状态（`GET /api/aurabot/rust/api/capabilities`）。
    pub fn fetch_aurabot_capabilities(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/aurabot/rust/api/capabilities",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustCapabilities(res));
        });
    }

    /// 拉取 Core QQ 通道概览（`GET /api/qq`）。
    pub fn fetch_aurabot_qq(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/qq",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotQqOverview(res));
        });
    }


    // ── 6. v1.6.0 Aurabot QQ 一键打通 / Harness 换气整理 / 联邦工作区与直投 ──

    /// 只读探诊 QQ / OneBot 网关与登录态（`GET /api/aurabot/qq-probe`，0 写盘，绝不回显 token）。
    #[allow(dead_code)]
    pub fn probe_qq_gateway(&self) {
        self.probe_qq_gateway_with_options(None, None, None, None);
    }


    /// 带可选覆盖参数只读探诊 QQ / OneBot 网关（`GET /api/aurabot/qq-probe?...`）。
    #[allow(dead_code)]
    pub fn probe_qq_gateway_with_options(
        &self,
        http_url: Option<String>,
        ws_url: Option<String>,
        onebot_config_path: Option<String>,
        token_env: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let ep = {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            let mut has_q = false;
            if let Some(u) = http_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                ser.append_pair("httpUrl", u);
                has_q = true;
            }
            if let Some(u) = ws_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                ser.append_pair("wsUrl", u);
                has_q = true;
            }
            if let Some(p) = onebot_config_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                ser.append_pair("onebotConfigPath", p);
                has_q = true;
            }
            if let Some(te) = token_env
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                ser.append_pair("tokenEnv", te);
                has_q = true;
            }
            if has_q {
                format!("/api/aurabot/qq-probe?{}", ser.finish())
            } else {
                "/api/aurabot/qq-probe".to_string()
            }
        };
        self.rt.spawn(async move {
            let res = request_json_lenient::<QqProbeResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(12),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::QqProbe(res));
        });
    }


    /// 一键打通 Aurabot QQ / OneBot 连接（`POST /api/aurabot/qq-connect`）。
    /// 安全红线：绝不在任何日志、错误文案或调试输出中回显 payload 或 token 原文。
    #[allow(dead_code)]
    pub fn connect_qq_one_click(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<QqConnectResponse>(
                &cfg,
                Method::POST,
                "/api/aurabot/qq-connect",
                Some(body),
                Duration::from_secs(18),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::QqConnect(res));
        });
    }
}
