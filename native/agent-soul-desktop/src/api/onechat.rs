// Auto-split domain module from api.rs — onechat
#![allow(unused_imports, dead_code)]
use super::*;
use super::client::*;

impl ApiHub {

    /// 读取手机配对通道与已配对设备状态（真实后端路由 `GET /api/chat/status`）。
    #[allow(dead_code)]
    pub fn fetch_pairing_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<PairingStatusResponse>(
                &cfg,
                Method::GET,
                "/api/chat/status",
                None,
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::PairingStatus(res));
        });
    }


    /// 生成一次性 6 位手机配对码（真实后端路由 `POST /api/chat/pair-code`）。
    #[allow(dead_code)]
    pub fn create_pairing_code(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<PairingCodeResponse>(
                &cfg,
                Method::POST,
                "/api/chat/pair-code",
                Some(b"{}".to_vec()),
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::PairingCode(res));
        });
    }


    /// 撤销指定手机设备（传 `Some(id)`）或撤销全部已配对设备（传 `None`）。
    /// 真实后端路由：`POST /api/chat/revoke` / `POST /api/chat/revoke?id=...`
    #[allow(dead_code)]
    pub fn revoke_pairing_device(&self, device_id: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = match device_id.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(id) => {
                    let qs = url::form_urlencoded::Serializer::new(String::new())
                        .append_pair("id", id.trim())
                        .finish();
                    format!("/api/chat/revoke?{qs}")
                }
                None => "/api/chat/revoke".to_string(),
            };
            let res = request_json_lenient::<PairingRevokeResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(b"{}".to_vec()),
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::PairingRevoked(res));
        });
    }


    /// Fixed local endpoints, no caller-supplied URL. One response belongs
    /// to a single pending panel operation rather than the global event queue.
    pub(crate) fn onechat_request(
        &self, topic: Option<&str>, payload: Option<Value>, local_advice: bool,
    ) -> Receiver<Result<Value, String>> {
        let (tx, rx) = mpsc::channel();
        let cfg = Arc::clone(&self.cfg);
        let repaint = Arc::clone(&self.repaint_ctx);
        let route = match (&payload, topic) {
            (Some(body), _) if local_advice && body["text"].as_str().is_some_and(|s| s.trim().is_empty()) =>
                "/api/composer/predict".to_owned(),
            (Some(_), _) if local_advice => "/api/composer/enhance".to_owned(),
            (Some(_), _) => "/api/onechat".to_owned(),
            (None, Some(id)) => format!("/api/onechat?topic={}",encode_segment(id)),
            (None, None) => "/api/onechat?timeline=1".to_owned(),
        };
        self.rt.spawn(async move {
            let body = payload.map(|mut value| {
                if local_advice { value["localOnly"] = Value::Bool(true); }
                value.to_string().into_bytes()
            });
            let method=if body.is_some(){Method::POST}else{Method::GET};
            let reply=request_json_lenient::<Value>(&cfg, method, &route, body, Duration::from_secs(16)).await;
            let _ = tx.send(reply);
            notify_repaint(&repaint);
        });
        rx
    }
}
