//! 上下文编译清单（K-05，移植电脑端 v3.3 `src/memory/huanqi/compile-manifest.mjs` 的落盘部分）。
//!
//! 每一步请求发出去、拿到用量以后，在会话目录的 `compile-manifests.jsonl` 追加一行，事后能查「这一步的上下文是怎么拼的」：
//! 各段 token、预算、前缀缓存稳不稳、为什么断、服务端缓存读写、步级遮蔽省了多少。
//!
//! 硬约束（同电脑端 RFC v3.3 §6.2）：
//! - **零正文**：只存数字、短标识和哈希，不存任何对话、工具输出原文；供应商 / 模型名过一遍密钥脱敏；
//! - 单行严格小于 2 KB；
//! - 满 2 MB 滚动，保留一份 `.1`；
//! - 整体只读时一个字节都不写；写失败只记日志，不影响回合。
//!
//! 段的对应（电脑端 CCP 五段 → 手机六槽位）：S0 静态核心 = ① persona + ② manual + ③ index + 工具表；S1 焦点 = 包尾里的 FocusState 段
//! （K-04）；S2 编译记忆 = 包尾其余部分（含主动想起）；S3 热对话 = 正文（含本轮输入）；S4 本轮输入 = 0（算在 S3 里）。
//! 这是诊断遥测，不是数据：登记为运行时文件（丢了不影响任何东西），不参与记忆同步；导出时跟着会话目录一起带上（零正文）。

use std::io::{self, Write};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use super::run::ContextSample;
use super::LlmUsage;

pub const FILE: &str = "compile-manifests.jsonl";
pub const ROTATED: &str = "compile-manifests.jsonl.1";
pub const VERSION: &str = "ccp-manifest/1.0";
pub const ROTATE_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_LINE_BYTES: usize = 2048;

static SECRET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:sk-[A-Za-z0-9_-]{10,}|ghp_[A-Za-z0-9]{12,}|Bearer\s+[A-Za-z0-9._~+/=-]{8,}|AIza[0-9A-Za-z_-]{20,})").expect("合法正则"));

/// 短标识：脱敏、去换行、截断。
fn short(s: &str, max: usize) -> String {
    let s = SECRET.replace_all(s, "<REDACTED>");
    let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    s.trim().chars().take(max).collect()
}

fn round4(x: f64) -> f64 {
    (x * 10000.0).round() / 10000.0
}

/// 一步的清单输入。
pub struct StepManifest<'a> {
    pub session_id: &'a str,
    pub step: u32,
    /// 这一回合锚点 user 帧的 seq（FFI 20：界面按它分回合、跳转）。
    pub anchor_seq: Option<u64>,
    /// 这一步请求发出时会话的最后一帧 seq。
    pub last_seq: Option<u64>,
    /// `供应商\n模型\n挡位`（`StepProfile.key`）。
    pub profile_key: &'a str,
    pub protocol: &'a str,
    pub sample: &'a ContextSample,
    pub usage: Option<&'a LlmUsage>,
    /// 系统前缀（persona / manual / index）的哈希。
    pub system_prefix_hash: &'a str,
    /// 本步的时间（ISO 8601）。
    pub at: String,
    pub manifest_id: String,
}

/// 拼一行清单（零正文）。
pub fn record(m: &StepManifest) -> Value {
    let mut parts = m.profile_key.split('\n');
    let provider = short(parts.next().unwrap_or(""), 32);
    let model = short(parts.next().unwrap_or(""), 48);
    let s = m.sample;
    let s0 = s.persona_tokens + s.manual_tokens + s.index_tokens + s.tools_tokens;
    let folded: Vec<Value> = if s.step_masked_results > 0 {
        vec![json!({"kind": "step-mask", "tool": "*", "count": s.step_masked_results, "savedTokens": s.step_mask_saved_tokens})]
    } else {
        Vec::new()
    };
    json!({
        "version": VERSION,
        "manifestId": short(&m.manifest_id, 36),
        "sessionId": short(m.session_id, 64),
        "step": m.step,
        "anchorSeq": m.anchor_seq,
        "lastSeq": m.last_seq,
        "status": "ok",
        "at": m.at,
        "provider": provider,
        "protocol": short(m.protocol, 16),
        "model": model,
        "prefixCacheMode": "cache-aware-turn-fold",
        "hashes": {"systemPrefixHash": short(m.system_prefix_hash, 16)},
        "segments": {
            "s0_staticCore": s0,
            "s1_focusState": s.focus_tokens,
            "s2_compiledMemory": s.tail_tokens.saturating_sub(s.focus_tokens),
            "s3_hotDialog": s.body_tokens,
            "s4_currentInput": 0,
            "total": s0 + s.tail_tokens + s.body_tokens,
            "budget": s.budget_tokens,
        },
        "cache": {
            "prefixStable": s.break_reason.is_none(),
            "prefixMatchRatio": s.prefix_ratio.map(round4).unwrap_or(0.0),
            "prefixCacheBoundary": s.prefix_cache_boundary,
            "breakReason": s.break_reason.as_deref().map(|r| short(r, 32)),
            "inputTokens": m.usage.map(|u| u.prompt_tokens),
            "outputTokens": m.usage.map(|u| u.completion_tokens),
            "cacheReadTokens": s.cache_read_tokens.unwrap_or(0),
            "cacheWriteTokens": s.cache_write_tokens.unwrap_or(0),
        },
        "trimmed": {"rounds": s.trimmed_rounds, "materials": s.trimmed_material},
        "injectedMemories": [],
        "foldedSteps": folded,
    })
}

/// 追加一行到会话目录的清单里；超过 2 MB 先滚动（旧的 `.1` 被替换）。超长的行不写。
pub fn append(dir: &Path, rec: &Value) -> io::Result<()> {
    let mut line = serde_json::to_string(rec).map_err(io::Error::other)?;
    if line.len() >= MAX_LINE_BYTES {
        return Err(io::Error::other(format!("清单行超长（{} 字节）", line.len())));
    }
    line.push('\n');
    let path = dir.join(FILE);
    if std::fs::metadata(&path).map(|m| m.len() + line.len() as u64 > ROTATE_BYTES).unwrap_or(false) {
        std::fs::rename(&path, dir.join(ROTATED))?;
    }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path)?;
    f.write_all(line.as_bytes())
}

/// 读最近的清单（FFI 20 D 节）：最新的在前，最多 `limit` 条；主文件不够就接着读滚动下来的 `.1`。坏行跳过；没有文件给空。
pub fn read_recent(dir: &Path, limit: usize) -> Vec<Value> {
    let mut out = Vec::new();
    for name in [FILE, ROTATED] {
        let Ok(text) = std::fs::read_to_string(dir.join(name)) else { continue };
        for line in text.lines().rev() {
            if out.len() >= limit {
                return out;
            }
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                out.push(v);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ContextSample {
        ContextSample {
            body_tokens: 1200,
            tail_tokens: 300,
            persona_tokens: 100,
            manual_tokens: 50,
            index_tokens: 20,
            tools_tokens: 400,
            budget_tokens: 64000,
            prefix_ratio: Some(0.987_654),
            break_reason: Some("turn-fold".into()),
            step_masked_results: 3,
            step_mask_saved_tokens: 900,
            ..Default::default()
        }
    }

    #[test]
    fn record_has_no_text_and_redacts_secrets() {
        let s = sample();
        let fake_key = format!("sk-{}", "EXAMPLE0fake0test0key");
        let key = format!("relay-{fake_key}\nmodel-x\nhigh");
        let usage = LlmUsage { prompt_tokens: 2000, completion_tokens: 50, ..Default::default() };
        let m = StepManifest {
            session_id: "s_0123456789abcdef",
            step: 2,
            anchor_seq: Some(1),
            last_seq: None,
            profile_key: &key,
            protocol: "openai",
            sample: &s,
            usage: Some(&usage),
            system_prefix_hash: "abcdef0123456789ffff",
            at: "2026-12-15T10:00:00+08:00".into(),
            manifest_id: "mf_test".into(),
        };
        let r = record(&m);
        let line = serde_json::to_string(&r).unwrap();
        assert!(line.len() < MAX_LINE_BYTES);
        assert!(!line.contains(&fake_key) && line.contains("<REDACTED>"), "{line}");
        assert_eq!(r["segments"]["s0_staticCore"], 570);
        assert_eq!(r["segments"]["total"], 2070);
        assert_eq!((r["cache"]["prefixStable"].as_bool(), r["cache"]["prefixMatchRatio"].as_f64()), (Some(false), Some(0.9877)));
        assert_eq!(r["foldedSteps"][0]["savedTokens"], 900);
        assert_eq!(r["hashes"]["systemPrefixHash"].as_str().unwrap().len(), 16);
    }

    #[test]
    fn append_rotates_at_two_megabytes() {
        let dir = tempfile::tempdir().unwrap();
        let s = sample();
        let m = StepManifest {
            session_id: "s_0123456789abcdef",
            step: 1,
            anchor_seq: Some(1),
            last_seq: None,
            profile_key: "p\nm\n",
            protocol: "openai",
            sample: &s,
            usage: None,
            system_prefix_hash: "",
            at: String::new(),
            manifest_id: "mf".into(),
        };
        let r = record(&m);
        append(dir.path(), &r).unwrap();
        append(dir.path(), &r).unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join(FILE)).unwrap().lines().count(), 2);
        // 撑到快满：下一行写之前滚动
        let f = std::fs::OpenOptions::new().write(true).open(dir.path().join(FILE)).unwrap();
        f.set_len(ROTATE_BYTES - 10).unwrap();
        append(dir.path(), &r).unwrap();
        assert!(dir.path().join(ROTATED).exists());
        assert_eq!(std::fs::read_to_string(dir.path().join(FILE)).unwrap().lines().count(), 1);
    }
}
