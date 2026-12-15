//! 编译清单的读取（FFI 20 D 节，内核 K-05 `soul_core::agent::manifest`）：体征页「这一步的上下文怎么拼的」时间线。

use serde_json::Value;

use crate::engine::SoulEngine;
use crate::error::SoulError;

pub const MANIFEST_DEFAULT_LIMIT: u32 = 20;
pub const MANIFEST_MAX_LIMIT: u32 = 200;

/// 一步的编译清单（扁平，零正文）。
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CompileManifestView {
    pub manifest_id: String,
    /// 回合内的第几步，从 1 数。
    pub step: u32,
    /// 这一回合锚点 user 帧的 seq：按它分回合、跳到对话里那一轮。FFI 20 之前写的行为 null。
    pub anchor_seq: Option<u64>,
    /// 这一步请求发出时会话的最后一帧 seq。
    pub last_seq: Option<u64>,
    /// 本地时区 ISO 8601。
    pub at: String,
    pub provider: String,
    pub model: String,
    pub protocol: String,
    /// 这一版恒为 `ok`。
    pub status: String,
    pub static_core: u64,
    pub focus_state: u64,
    pub compiled_memory: u64,
    pub hot_dialog: u64,
    pub current_input: u64,
    pub total: u64,
    pub budget: u64,
    pub prefix_stable: bool,
    pub prefix_match_ratio: f64,
    pub prefix_cache_boundary: Option<u32>,
    pub break_reason: Option<String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub trimmed_rounds: u32,
    pub trimmed_materials: u32,
    pub step_masked_results: u32,
    pub step_mask_saved_tokens: u64,
    pub system_prefix_hash: String,
}

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_string()
}

fn u(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}

fn view(v: &Value) -> CompileManifestView {
    let seg = &v["segments"];
    let cache = &v["cache"];
    let trimmed = &v["trimmed"];
    let (masked, saved) = v["foldedSteps"]
        .as_array()
        .map(|a| a.iter().fold((0u64, 0u64), |(m, sv), x| (m + u(&x["count"]), sv + u(&x["savedTokens"]))))
        .unwrap_or((0, 0));
    CompileManifestView {
        manifest_id: s(v, "manifestId"),
        step: u(&v["step"]) as u32,
        anchor_seq: v["anchorSeq"].as_u64(),
        last_seq: v["lastSeq"].as_u64(),
        at: s(v, "at"),
        provider: s(v, "provider"),
        model: s(v, "model"),
        protocol: s(v, "protocol"),
        status: v["status"].as_str().unwrap_or("ok").to_string(),
        static_core: u(&seg["s0_staticCore"]),
        focus_state: u(&seg["s1_focusState"]),
        compiled_memory: u(&seg["s2_compiledMemory"]),
        hot_dialog: u(&seg["s3_hotDialog"]),
        current_input: u(&seg["s4_currentInput"]),
        total: u(&seg["total"]),
        budget: u(&seg["budget"]),
        prefix_stable: cache["prefixStable"].as_bool().unwrap_or(true),
        prefix_match_ratio: cache["prefixMatchRatio"].as_f64().unwrap_or(0.0),
        prefix_cache_boundary: cache["prefixCacheBoundary"].as_u64().map(|x| x as u32),
        break_reason: cache["breakReason"].as_str().map(str::to_string),
        input_tokens: cache["inputTokens"].as_u64(),
        output_tokens: cache["outputTokens"].as_u64(),
        cache_read_tokens: u(&cache["cacheReadTokens"]),
        cache_write_tokens: u(&cache["cacheWriteTokens"]),
        trimmed_rounds: u(&trimmed["rounds"]) as u32,
        trimmed_materials: u(&trimmed["materials"]) as u32,
        step_masked_results: masked as u32,
        step_mask_saved_tokens: saved,
        system_prefix_hash: s(&v["hashes"], "systemPrefixHash"),
    }
}

#[uniffi::export]
impl SoulEngine {
    /// 这个会话最近的编译清单，最新的在前（`limit` 夹到 1..=200，默认 20）。没有清单给空列表；会话不存在报 `NotFound`。
    #[uniffi::method(default(limit = 20))]
    pub fn compile_manifests(&self, session_id: String, limit: u32) -> Result<Vec<CompileManifestView>, SoulError> {
        self.inner.alive()?;
        let Some((store, _)) = crate::p5::store_for(&self.inner, &session_id) else {
            return Err(SoulError::NotFound { what: format!("会话 {session_id}") });
        };
        let dir = store.dir(&session_id).map_err(|e| SoulError::Io { detail: e.to_string() })?;
        let n = limit.clamp(1, MANIFEST_MAX_LIMIT) as usize;
        Ok(soul_core::agent::manifest::read_recent(&dir, n).iter().map(view).collect())
    }
}
