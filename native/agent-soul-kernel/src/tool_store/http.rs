//! Axum HTTP handlers for Domain 5 rolling tool-log store (`/kernel/tool-logs/*`).

use crate::tool_store::rolling::RollingPackToolStore;
use crate::tool_store::{
    QuotaPolicy, SearchQuery, ToolLogStore, ToolPtr, ToolRecordInput, ToolStoreError,
};
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Clone)]
pub struct ToolStoreHttpState {
    pub store: Arc<RollingPackToolStore>,
}

pub fn router(store: Arc<RollingPackToolStore>) -> Router {
    let st = ToolStoreHttpState { store };
    Router::new()
        .route("/kernel/tool-logs/put", post(put_handler))
        .route("/kernel/tool-logs/get", get(get_handler))
        .route("/kernel/tool-logs/slice", get(slice_handler))
        .route("/kernel/tool-logs/grep", get(grep_handler))
        .route("/kernel/tool-logs/children", get(children_handler))
        .route("/kernel/tool-logs/search", post(search_handler))
        .route("/kernel/tool-logs/quota", post(quota_handler))
        .route("/kernel/tool-logs/stats", get(stats_handler))
        .with_state(st)
}

fn error_response(err: ToolStoreError) -> (StatusCode, Json<Value>) {
    let code = err.code();
    match err {
        ToolStoreError::InvalidPtr(msg) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "code": code, "error": msg })),
        ),
        ToolStoreError::AmbiguousCallId {
            session_id,
            provider_call_id,
            candidates,
        } => (
            StatusCode::CONFLICT,
            Json(json!({
                "ok": false,
                "ambiguous": true,
                "code": code,
                "error": "AMBIGUOUS_CALL_ID",
                "sessionId": session_id,
                "providerCallId": provider_call_id,
                "candidates": candidates,
            })),
        ),
        ToolStoreError::ShardPruned { shard_id, note } => (
            StatusCode::GONE,
            Json(json!({
                "ok": false,
                "code": code,
                "shardId": shard_id,
                "note": note,
            })),
        ),
        ToolStoreError::ShardArchived {
            shard_id,
            archive_path,
            note,
        } => (
            StatusCode::GONE,
            Json(json!({
                "ok": false,
                "code": code,
                "shardId": shard_id,
                "archivePath": archive_path,
                "note": note,
            })),
        ),
        ToolStoreError::DecompressLimitExceeded { limit } => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "ok": false,
                "code": code,
                "limit": limit,
                "error": format!("decompressed payload exceeds safety limit ({} bytes)", limit),
            })),
        ),
        ToolStoreError::CorruptFrame(msg) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "code": code, "error": msg })),
        ),
        ToolStoreError::Io(msg) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "code": code, "error": msg })),
        ),
    }
}

async fn put_handler(
    State(st): State<ToolStoreHttpState>,
    Json(rec): Json<ToolRecordInput>,
) -> impl IntoResponse {
    let store = st.store.clone();
    match tokio::task::spawn_blocking(move || store.put(rec)).await {
        Ok(Ok(receipt)) => (StatusCode::OK, Json(json!(receipt))),
        Ok(Err(e)) => error_response(e),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "code": "JOIN_ERROR", "error": e.to_string() })),
        ),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GetQuery {
    ptr: Option<String>,
    session_id: Option<String>,
    call_id: Option<String>,
}

async fn get_handler(
    State(st): State<ToolStoreHttpState>,
    Query(q): Query<GetQuery>,
) -> impl IntoResponse {
    let store = st.store.clone();
    if let Some(ptr_raw) = q.ptr.as_deref().filter(|s| !s.trim().is_empty()) {
        let parsed = match ToolPtr::parse(ptr_raw.trim()) {
            Ok(p) => p,
            Err(e) => return error_response(e),
        };
        return match tokio::task::spawn_blocking(move || store.get_by_ptr(&parsed)).await {
            Ok(Ok(Some(rec))) => (StatusCode::OK, Json(json!({ "ok": true, "record": rec }))),
            Ok(Ok(None)) => (
                StatusCode::NOT_FOUND,
                Json(json!({ "ok": false, "code": "NOT_FOUND", "error": "tool record not found" })),
            ),
            Ok(Err(e)) => error_response(e),
            Err(e) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "code": "JOIN_ERROR", "error": e.to_string() })),
            ),
        };
    }

    let sid = q.session_id.unwrap_or_default();
    let cid = q.call_id.unwrap_or_default();
    if sid.trim().is_empty() || cid.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "ok": false,
                "code": "INVALID_TOOL_PTR",
                "error": "requires ptr or (sessionId + callId)",
            })),
        );
    }

    match tokio::task::spawn_blocking(move || store.get_by_session_call(sid.trim(), cid.trim()))
        .await
    {
        Ok(Ok(Some(rec))) => (StatusCode::OK, Json(json!({ "ok": true, "record": rec }))),
        Ok(Ok(None)) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "code": "NOT_FOUND", "error": "tool record not found" })),
        ),
        Ok(Err(e)) => error_response(e),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "code": "JOIN_ERROR", "error": e.to_string() })),
        ),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SliceQuery {
    ptr: String,
    start_line: Option<usize>,
    limit: Option<usize>,
    max_bytes: Option<usize>,
}

async fn slice_handler(
    State(st): State<ToolStoreHttpState>,
    Query(q): Query<SliceQuery>,
) -> impl IntoResponse {
    let parsed = match ToolPtr::parse(q.ptr.trim()) {
        Ok(p) => p,
        Err(e) => return error_response(e),
    };
    let start_line = q.start_line.unwrap_or(1);
    let limit = q.limit.unwrap_or(100);
    let max_bytes = q.max_bytes.unwrap_or(16 * 1024);
    let store = st.store.clone();

    match tokio::task::spawn_blocking(move || {
        store.read_slice(&parsed, start_line, limit, max_bytes)
    })
    .await
    {
        Ok(Ok(res)) => {
            let status = if res.ok {
                StatusCode::OK
            } else {
                StatusCode::NOT_FOUND
            };
            (status, Json(json!(res)))
        }
        Ok(Err(e)) => error_response(e),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "code": "JOIN_ERROR", "error": e.to_string() })),
        ),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GrepQuery {
    ptr: String,
    pattern: String,
    context_lines: Option<usize>,
    max_hits: Option<usize>,
}

async fn grep_handler(
    State(st): State<ToolStoreHttpState>,
    Query(q): Query<GrepQuery>,
) -> impl IntoResponse {
    let parsed = match ToolPtr::parse(q.ptr.trim()) {
        Ok(p) => p,
        Err(e) => return error_response(e),
    };
    let ctx = q.context_lines.unwrap_or(2);
    let max_hits = q.max_hits.unwrap_or(50);
    let pat = q.pattern;
    let store = st.store.clone();

    match tokio::task::spawn_blocking(move || store.grep_record(&parsed, &pat, ctx, max_hits)).await
    {
        Ok(Ok(res)) => {
            let status = if res.ok {
                StatusCode::OK
            } else {
                StatusCode::NOT_FOUND
            };
            (status, Json(json!(res)))
        }
        Ok(Err(e)) => error_response(e),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "code": "JOIN_ERROR", "error": e.to_string() })),
        ),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChildrenQuery {
    ptr: String,
    only_failed: Option<bool>,
}

async fn children_handler(
    State(st): State<ToolStoreHttpState>,
    Query(q): Query<ChildrenQuery>,
) -> impl IntoResponse {
    let parsed = match ToolPtr::parse(q.ptr.trim()) {
        Ok(p) => p,
        Err(e) => return error_response(e),
    };
    let only_failed = q.only_failed.unwrap_or(false);
    let store = st.store.clone();

    match tokio::task::spawn_blocking(move || store.list_children(&parsed, only_failed)).await {
        Ok(Ok(children)) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "count": children.len(), "children": children })),
        ),
        Ok(Err(e)) => error_response(e),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "code": "JOIN_ERROR", "error": e.to_string() })),
        ),
    }
}

async fn search_handler(
    State(st): State<ToolStoreHttpState>,
    Json(query): Json<SearchQuery>,
) -> impl IntoResponse {
    let store = st.store.clone();
    match tokio::task::spawn_blocking(move || store.search_digests(&query)).await {
        Ok(Ok(res)) => (StatusCode::OK, Json(json!(res))),
        Ok(Err(e)) => error_response(e),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "code": "JOIN_ERROR", "error": e.to_string() })),
        ),
    }
}

async fn quota_handler(
    State(st): State<ToolStoreHttpState>,
    Json(policy): Json<QuotaPolicy>,
) -> impl IntoResponse {
    let store = st.store.clone();
    match tokio::task::spawn_blocking(move || store.enforce_quota(&policy)).await {
        Ok(Ok(report)) => (StatusCode::OK, Json(json!(report))),
        Ok(Err(e)) => error_response(e),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "code": "JOIN_ERROR", "error": e.to_string() })),
        ),
    }
}

async fn stats_handler(State(st): State<ToolStoreHttpState>) -> impl IntoResponse {
    let store = st.store.clone();
    match tokio::task::spawn_blocking(move || store.stats()).await {
        Ok(Ok(stats)) => (StatusCode::OK, Json(json!(stats))),
        Ok(Err(e)) => error_response(e),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "code": "JOIN_ERROR", "error": e.to_string() })),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use http_body_util::{BodyExt, Full};
    use hyper::Request;
    use hyper_util::rt::TokioIo;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    fn temp_dir(label: &str) -> PathBuf {
        let n = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!(
            "as_tool_http_{}_{}_{}",
            label,
            std::process::id(),
            n
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("create temp dir");
        p
    }

    async fn send_json(
        addr: std::net::SocketAddr,
        method: &str,
        uri: &str,
        body: Option<Value>,
    ) -> (u16, Value) {
        let stream = tokio::net::TcpStream::connect(addr).await.expect("connect");
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .expect("handshake");
        tokio::spawn(async move {
            let _ = conn.await;
        });

        let payload = body
            .map(|v| serde_json::to_vec(&v).expect("encode json"))
            .unwrap_or_default();
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", "127.0.0.1")
            .header("content-type", "application/json")
            .body(Full::new(Bytes::from(payload)))
            .expect("build req");
        let resp = sender.send_request(req).await.expect("send req");
        let status = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.expect("body").to_bytes();
        let json_val: Value = serde_json::from_slice(&bytes).expect("parse json");
        (status, json_val)
    }

    #[tokio::test]
    async fn http_roundtrip_and_pruned_gone_contract() {
        let dir = temp_dir("roundtrip");
        let store = Arc::new(
            RollingPackToolStore::open_with_config(dir.clone(), 900, 4).expect("open store"),
        );
        let app = router(store);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let (st, put1) = send_json(
            addr,
            "POST",
            "/kernel/tool-logs/put",
            Some(json!({
                "sessionId": "s_http",
                "turnId": "t_1",
                "callId": "call_parent",
                "toolName": "run_shell",
                "ok": true,
                "durationMs": 42.5,
                "targetArgs": "command=\"cargo test\"",
                "digestText": "HTTP smoke parent summary 中文测试",
                "rawArgsJson": "{\"command\":\"cargo test\"}",
                "rawOutput": "line1 alpha\nline2 needle target\nline3 omega\n"
            })),
        )
        .await;
        assert_eq!(st, 200);
        assert_eq!(put1["ok"], true);
        let ptr = put1["ptr"].as_str().expect("ptr").to_string();
        let shard1 = put1["shardId"].as_str().expect("shard1").to_string();

        // Child record co-located with parent.
        let (st_c, put_child) = send_json(
            addr,
            "POST",
            "/kernel/tool-logs/put",
            Some(json!({
                "sessionId": "s_http",
                "turnId": "t_1",
                "callId": "call_child_1",
                "parentCallId": "call_parent",
                "childSeq": 1,
                "pinShardId": shard1,
                "toolName": "read_file",
                "ok": false,
                "errorHead": "ENOENT",
                "digestText": "missing file",
                "rawArgsJson": "{\"path\":\"/mock/ws/a.mjs\"}",
                "rawOutput": "Error: ENOENT"
            })),
        )
        .await;
        assert_eq!(st_c, 200);
        assert_eq!(put_child["shardId"], put1["shardId"]);

        // GET by ptr + slice + grep + children + search + stats.
        let enc_ptr = ptr.replace('#', "%23").replace(':', "%3A");
        let (st_g, got) = send_json(
            addr,
            "GET",
            &format!("/kernel/tool-logs/get?ptr={}", enc_ptr),
            None,
        )
        .await;
        assert_eq!(st_g, 200);
        assert_eq!(got["record"]["toolName"], "run_shell");

        let (st_sl, sl) = send_json(
            addr,
            "GET",
            &format!(
                "/kernel/tool-logs/slice?ptr={}&startLine=2&limit=1",
                enc_ptr
            ),
            None,
        )
        .await;
        assert_eq!(st_sl, 200);
        assert_eq!(sl["text"], "2: line2 needle target");

        let (st_gr, gr) = send_json(
            addr,
            "GET",
            &format!(
                "/kernel/tool-logs/grep?ptr={}&pattern=needle&contextLines=1",
                enc_ptr
            ),
            None,
        )
        .await;
        assert_eq!(st_gr, 200);
        assert_eq!(gr["totalHits"], 1);

        let (st_ch, ch) = send_json(
            addr,
            "GET",
            &format!("/kernel/tool-logs/children?ptr={}&onlyFailed=true", enc_ptr),
            None,
        )
        .await;
        assert_eq!(st_ch, 200);
        assert_eq!(ch["count"], 1);

        let (st_sr, sr) = send_json(
            addr,
            "POST",
            "/kernel/tool-logs/search",
            Some(json!({ "query": "中文测试", "limit": 5 })),
        )
        .await;
        assert_eq!(st_sr, 200);
        assert_eq!(sr["hits"].as_array().map(|a| a.len()), Some(1));

        // Force shard rollover & prune shard1.
        let filler = "payload_rollover_".repeat(80);
        let (st_r, _) = send_json(
            addr,
            "POST",
            "/kernel/tool-logs/put",
            Some(json!({
                "sessionId": "s_http",
                "callId": "call_roll_1",
                "toolName": "write_file",
                "ok": true,
                "digestText": "rollover 1",
                "rawArgsJson": "{}",
                "rawOutput": filler
            })),
        )
        .await;
        assert_eq!(st_r, 200);
        let (st_r2, _) = send_json(
            addr,
            "POST",
            "/kernel/tool-logs/put",
            Some(json!({
                "sessionId": "s_http",
                "callId": "call_roll_2",
                "toolName": "write_file",
                "ok": true,
                "digestText": "rollover 2",
                "rawArgsJson": "{}",
                "rawOutput": filler
            })),
        )
        .await;
        assert_eq!(st_r2, 200);

        let (st_q, q_rep) = send_json(
            addr,
            "POST",
            "/kernel/tool-logs/quota",
            Some(json!({ "maxTotalBytes": 1, "evictMode": "prune" })),
        )
        .await;
        assert_eq!(st_q, 200);
        assert!(q_rep["evictedShards"]
            .as_array()
            .map(|a| !a.is_empty())
            .unwrap_or(false));

        // Reading pruned shard ptr must return HTTP 410 + TOOL_SHARD_PRUNED.
        let (st_gone, gone_body) = send_json(
            addr,
            "GET",
            &format!("/kernel/tool-logs/get?ptr={}", enc_ptr),
            None,
        )
        .await;
        assert_eq!(st_gone, 410);
        assert_eq!(gone_body["code"], "TOOL_SHARD_PRUNED");

        let (st_stats, stats_body) = send_json(addr, "GET", "/kernel/tool-logs/stats", None).await;
        assert_eq!(st_stats, 200);
        assert!(stats_body["activeShardId"].is_string());

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn http_provider_call_id_unique_fallback_and_ambiguous_409() {
        let dir = temp_dir("provider_alias_409");
        let store = Arc::new(
            RollingPackToolStore::open_with_config(dir.clone(), 1024 * 1024, 4).expect("open store"),
        );
        let app = router(store);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        // 1. Unique fallback via auto-derived `~` prefix
        let (st1, put1) = send_json(
            addr,
            "POST",
            "/kernel/tool-logs/put",
            Some(json!({
                "sessionId": "s_alias",
                "callId": "call_only~hash1",
                "toolName": "read_file",
                "ok": true,
                "digestText": "unique alias target",
                "rawArgsJson": "{}",
                "rawOutput": "unique payload"
            })),
        )
        .await;
        assert_eq!(st1, 200);
        let shard = put1["shardId"].as_str().expect("shardId").to_string();

        let alias_ptr = format!("tool:{}:s_alias#call=call_only", shard)
            .replace('#', "%23")
            .replace(':', "%3A");
        let (st_u1, body_u1) = send_json(
            addr,
            "GET",
            &format!("/kernel/tool-logs/get?ptr={}", alias_ptr),
            None,
        )
        .await;
        assert_eq!(st_u1, 200);
        assert_eq!(body_u1["record"]["callId"], "call_only~hash1");
        assert_eq!(body_u1["record"]["rawOutput"], "unique payload");

        let (st_u2, body_u2) = send_json(
            addr,
            "GET",
            "/kernel/tool-logs/get?sessionId=s_alias&callId=call_only",
            None,
        )
        .await;
        assert_eq!(st_u2, 200);
        assert_eq!(body_u2["record"]["callId"], "call_only~hash1");

        // 2. Two calls sharing provider_call_id (testing camelCase + snake_case compatibility)
        let (st_d1, _) = send_json(
            addr,
            "POST",
            "/kernel/tool-logs/put",
            Some(json!({
                "sessionId": "s_alias",
                "callId": "call_dup~hash1",
                "providerCallId": "call_dup",
                "toolName": "read_file",
                "ok": true,
                "rawArgsJson": "{}",
                "rawOutput": "dup 1"
            })),
        )
        .await;
        assert_eq!(st_d1, 200);
        let (st_d2, _) = send_json(
            addr,
            "POST",
            "/kernel/tool-logs/put",
            Some(json!({
                "sessionId": "s_alias",
                "callId": "call_dup~hash2",
                "provider_call_id": "call_dup",
                "toolName": "read_file",
                "ok": true,
                "rawArgsJson": "{}",
                "rawOutput": "dup 2"
            })),
        )
        .await;
        assert_eq!(st_d2, 200);

        let dup_ptr = format!("tool:{}:s_alias#call=call_dup", shard)
            .replace('#', "%23")
            .replace(':', "%3A");
        let (st_c1, body_c1) = send_json(
            addr,
            "GET",
            &format!("/kernel/tool-logs/get?ptr={}", dup_ptr),
            None,
        )
        .await;
        assert_eq!(st_c1, 409);
        assert_eq!(body_c1["ok"], false);
        assert_eq!(body_c1["ambiguous"], true);
        assert_eq!(body_c1["error"], "AMBIGUOUS_CALL_ID");
        assert_eq!(body_c1["code"], "AMBIGUOUS_CALL_ID");
        assert_eq!(body_c1["sessionId"], "s_alias");
        assert_eq!(body_c1["providerCallId"], "call_dup");
        let cands = body_c1["candidates"].as_array().expect("candidates array");
        assert_eq!(cands.len(), 2);
        assert!(cands.iter().any(|v| v == "call_dup~hash1"));
        assert!(cands.iter().any(|v| v == "call_dup~hash2"));

        let (st_c2, body_c2) = send_json(
            addr,
            "GET",
            "/kernel/tool-logs/get?sessionId=s_alias&callId=call_dup",
            None,
        )
        .await;
        assert_eq!(st_c2, 409);
        assert_eq!(body_c2["ok"], false);
        assert_eq!(body_c2["ambiguous"], true);
        assert_eq!(body_c2["error"], "AMBIGUOUS_CALL_ID");
        assert_eq!(body_c2["code"], "AMBIGUOUS_CALL_ID");
        assert_eq!(body_c2["candidates"].as_array().map(|a| a.len()), Some(2));

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
