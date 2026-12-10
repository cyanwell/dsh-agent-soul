//! 回合控制（FFI 17，UI-CONTRACT §1.17 B）：`continueTurn`、会话级模型、`systemPromptPreview`、`huanqiHistory`。
//!
//! - `continueTurn`：步数到顶后「继续执行」。占住会话后先把末尾待处理的中断记成「续跑」（悬空的工具调用补上失败结果），
//!   再落一条带 `continue: true` 的 user 帧，然后开一个用户回合（默认 80 步，同电脑端「继续执行（+80 步）」）。
//! - 会话级模型：存在会话目录里的 `model.json`，跟着会话归档、删除；这个会话的回合（含自主回合）每一步都用它，
//!   窗口、看图门禁、检查点填写也按它算（作用域见 `backend::in_session`）。
//! - `systemPromptPreview`：现在开回合的话系统提示长什么样（① persona ② manual ③ index + 包尾）。不发请求、不写盘。
//! - `huanqiHistory`：扫活动区和归档区会话的事件帧（只读索引，按偏移读事件帧），映射成换气 / 压缩 / 熔断记录。

use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use soul_core::agent::Resolution;
use soul_core::agent::budget::{SlotInputs, assemble};
use soul_core::capability::Origin;
use soul_core::session::{Frame, FrameType, SessionStore};

use crate::engine::{Inner, SoulEngine};
use crate::error::SoulError;
use crate::turn::{NoopObserver, TurnHandle};
use crate::turns::{Prelude, TurnSpec, check_max_steps};
use crate::types::ModelSelection;

/// 「继续执行」默认给的步数（电脑端「继续执行（+80 步）」）。
pub const CONTINUE_STEPS: u32 = 80;
/// 「继续执行」落的 user 帧原文。
pub const CONTINUE_TEXT: &str = "请继续完成上一轮没做完的工作。";
/// 会话目录里存会话级模型的文件。
pub const MODEL_FILE: &str = "model.json";
/// `huanqiHistory` 一次最多给多少条。
pub const HISTORY_MAX: u32 = 500;

/// 系统提示预览：正文开头那条 system（① persona ② manual ③ index）和这一次的包尾。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PromptPreview {
    pub persona: String,
    pub manual: String,
    pub index: String,
    /// 包尾 `<runtime_tail>…</runtime_tail>` 全文（第 1 步的样子：本轮时空与运行态）。
    pub tail: String,
    /// system 加包尾的估算 token 数（同回合里的估算口径）。
    pub approx_tokens: u64,
}

/// 一条换气 / 压缩 / 熔断记录。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HuanqiRecord {
    pub session_id: String,
    /// 事件帧的 seq。
    pub seq: u64,
    /// 本地 ISO 8601。
    pub t: String,
    /// `auto` / `manual` / `overflow` / `model-switch` / `guard-break` / `stall` / `stall-retry` / `decl`。
    pub kind: String,
    pub detail: String,
}

/// `model.json` 的落盘形状。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelFile {
    provider: String,
    model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reasoning_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    updated_at: Option<String>,
}

fn io_err(e: impl std::fmt::Display) -> SoulError {
    SoulError::Io { detail: e.to_string() }
}

fn not_found(sid: &str) -> SoulError {
    SoulError::NotFound { what: format!("会话 {sid}") }
}

/// 读一个会话目录里的会话级模型；没有、坏了都是 None（坏了只记日志，按跟随全局处理）。
pub(crate) fn read_model_file(dir: &Path) -> Option<ModelSelection> {
    let bytes = std::fs::read(dir.join(MODEL_FILE)).ok()?;
    match serde_json::from_slice::<ModelFile>(&bytes) {
        Ok(f) if !f.provider.trim().is_empty() && !f.model.trim().is_empty() => {
            Some(ModelSelection { provider: f.provider, model: f.model, reasoning_effort: f.reasoning_effort.filter(|e| !e.trim().is_empty()) })
        }
        Ok(_) => None,
        Err(e) => {
            log::warn!("会话级模型文件解析不了（{e}），按跟随全局");
            None
        }
    }
}

fn write_model_file(dir: &Path, sel: &ModelSelection) -> Result<(), SoulError> {
    let f = ModelFile {
        provider: sel.provider.clone(),
        model: sel.model.clone(),
        reasoning_effort: sel.reasoning_effort.clone(),
        updated_at: Some(soul_core::clock::now_local_iso()),
    };
    let mut bytes = serde_json::to_vec_pretty(&f).map_err(io_err)?;
    bytes.push(b'\n');
    soul_core::fsx::atomic_write(&dir.join(MODEL_FILE), &bytes).map_err(io_err)
}

/// 会话级模型（活动区或归档区）；会话不存在或没设都是 None。
pub(crate) fn session_model_of(inner: &Inner, sid: &str) -> Option<ModelSelection> {
    let (store, _) = crate::p5::store_for(inner, sid)?;
    read_model_file(&store.dir(sid).ok()?)
}

/// 毫秒时间戳 → 本地 ISO 8601。
fn local_iso(ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .map(|d| d.with_timezone(&chrono::Local).to_rfc3339_opts(chrono::SecondsFormat::Millis, false))
        .unwrap_or_default()
}

/// 事件帧 → (记录类型, 说明)。不是换气类的事件返回 None。
/// 熔断 / 停滞之后的隔离压缩（`reason` 以 `huanqi-` 开头）不单列，那条熔断或停滞事件本身就是记录。
fn classify(f: &Frame) -> Option<(&'static str, String)> {
    let sub = f.sub_kind()?;
    let text = || f.str_field("text").filter(|t| !t.is_empty()).map(str::to_string);
    let reason = f.str_field("reason").unwrap_or("");
    let step = f.fields.get("step").and_then(Value::as_u64);
    let at_step = step.map(|s| format!("（第 {s} 步）")).unwrap_or_default();
    let generic = |label: &str| text().or_else(|| f.str_field("message").map(str::to_string)).unwrap_or_else(|| format!("{label}{at_step}{}", if reason.is_empty() { String::new() } else { format!("：{reason}") }));
    match sub {
        "huanqi-native-compact" => {
            let kind = match reason {
                "watermark" => "auto",
                "model-switch" => "model-switch",
                "overflow-400" | "overflow" => "overflow",
                r if r.starts_with("manual") => "manual",
                r if r.starts_with("huanqi-") => return None,
                _ => "auto",
            };
            let saved = f.fields.get("savedTokens").and_then(Value::as_u64).unwrap_or(0);
            Some((kind, text().unwrap_or_else(|| format!("换气检查点压缩（{reason}），节省约 {saved} tokens"))))
        }
        "huanqi-break" => Some(("guard-break", generic("过程熔断：推理在原地复读"))),
        "huanqi-stall" => Some(("stall", generic("换气停滞：连续停滞，回合已中断"))),
        "huanqi-stall-retry" => Some(("stall-retry", generic("废轮：回合要结束时这一步仍停滞，自动再走一步"))),
        s if s.starts_with("huanqi-decl") => Some(("decl", generic("跨轮复述"))),
        _ => None,
    }
}

/// 一个存储区里的全部会话 id（直接列目录，不读会话头和索引）。
fn session_ids(store: &SessionStore) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(store.root()) else { return Vec::new() };
    rd.flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| soul_core::session::frame::is_session_id(n) && store.exists(n))
        .collect()
}

/// 跨会话的换气记录，时间倒序。每个会话只读索引，再按偏移读它最新的事件帧；每个会话最多取 `limit` 条。
fn collect_history(inner: &Inner, limit: usize) -> Vec<HuanqiRecord> {
    let mut out: Vec<(u64, HuanqiRecord)> = Vec::new();
    for store in [&*inner.sessions, &*inner.archive] {
        for sid in session_ids(store) {
            let Ok(idx) = store.index(&sid) else { continue };
            let mut taken = 0usize;
            for line in idx.iter().rev().filter(|l| l.kind == "event") {
                if taken >= limit {
                    break;
                }
                let Ok(f) = store.read_frame_at(&sid, line) else { continue };
                if let Some((kind, detail)) = classify(&f) {
                    taken += 1;
                    out.push((f.t, HuanqiRecord { session_id: sid.clone(), seq: f.seq, t: local_iso(f.t), kind: kind.into(), detail }));
                }
            }
        }
    }
    out.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.session_id.cmp(&a.1.session_id)).then_with(|| b.1.seq.cmp(&a.1.seq)));
    out.truncate(limit);
    out.into_iter().map(|(_, r)| r).collect()
}

#[uniffi::export]
impl SoulEngine {
    /// 步数到顶后「继续执行」：落一条「请继续完成上一轮没做完的工作。」（带 `continue: true`），再开一个用户回合。
    /// `max_steps` 不填是 80；0 = 不封顶（安全上限 500）；大于 500 报 `Invalid(field = maxSteps)`。
    /// 回合在跑报 `Busy(TURN_ACTIVE)`；会话不存在 `NotFound`；整体只读 `ReadOnly`。
    /// 返回的句柄先挂着空 observer，界面随后 `attach_observer`。
    #[uniffi::method(default(max_steps = None))]
    pub fn continue_turn(&self, session_id: String, max_steps: Option<u32>) -> Result<Arc<TurnHandle>, SoulError> {
        self.inner.alive()?;
        let steps = check_max_steps(max_steps.unwrap_or(CONTINUE_STEPS))?;
        let sid = session_id.clone();
        let prelude: Prelude = Box::new(move |inner: &Inner| {
            // 末尾有待处理的中断（步数用尽、进程被杀都算）：记成「续跑」，悬空的工具调用补上失败结果，否则下一次请求协议不合法
            inner.agent.resolve(&sid, Resolution::Resume).map_err(io_err)?;
            let fields = json!({"text": CONTINUE_TEXT, "continue": true}).as_object().cloned().unwrap_or_default();
            inner.sessions.append(&sid, FrameType::User, fields).map_err(io_err)?;
            Ok(())
        });
        self.spawn_turn_spec(
            &session_id,
            TurnSpec { text: None, images: vec![], origin: Origin::User, observer: Arc::new(NoopObserver), max_steps: Some(steps), prelude: Some(prelude) },
        )
    }

    /// 这个会话单独用的供应商、模型、思考强度；传 None 恢复跟随全局。下一步生效（回合中途换也行）。
    /// 供应商没 key（而且不是免 key 的）报 `NotConfigured(PROVIDER_UNCONFIGURED)`；思考强度不合法报 `Invalid`。
    pub fn set_session_model(&self, session_id: String, selection: Option<ModelSelection>) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let Some((store, _)) = crate::p5::store_for(&self.inner, &session_id) else {
            return Err(not_found(&session_id));
        };
        let dir = store.dir(&session_id).map_err(io_err)?;
        match selection {
            None => match std::fs::remove_file(dir.join(MODEL_FILE)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io_err(e)),
                _ => Ok(()),
            },
            Some(sel) => {
                let clean = self.inner.llm.validate_selection(&sel)?;
                write_model_file(&dir, &clean)
            }
        }
    }

    /// 这个会话单独设的模型；None 表示跟随全局。
    pub fn session_model(&self, session_id: String) -> Result<Option<ModelSelection>, SoulError> {
        self.inner.alive()?;
        let Some((store, _)) = crate::p5::store_for(&self.inner, &session_id) else {
            return Err(not_found(&session_id));
        };
        Ok(read_model_file(&store.dir(&session_id).map_err(io_err)?))
    }

    /// 现在开回合的话，系统提示会是什么样：拼法和回合里一样（`assemble`），只是没有历史。不发请求、不写盘。
    pub fn system_prompt_preview(&self, session_id: String) -> Result<PromptPreview, SoulError> {
        self.inner.alive()?;
        let inner = &self.inner;
        if crate::p5::store_for(inner, &session_id).is_none() {
            return Err(not_found(&session_id));
        }
        // persona 照回合开头的做法现读（SELF.md + 账本展示名），但不换掉回合循环里那份
        let persona = crate::turns::persona(&inner.paths, &crate::appcfg::ledger_name(inner));
        let manual = inner.agent.manual();
        let index = inner.agent.prompt().index;
        let runtime_state = inner.agent.runtime_state(&session_id, Origin::User);
        let a = assemble(SlotInputs {
            persona: persona.clone(),
            manual: manual.clone(),
            index: index.clone(),
            runtime_state,
            max_tokens: u64::MAX,
            ..Default::default()
        });
        Ok(PromptPreview { persona, manual, index, tail: a.tail.map(|t| t.text).unwrap_or_default(), approx_tokens: a.body_tokens + a.tail_tokens })
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SoulEngine {
    /// 最近的换气 / 压缩 / 熔断记录，跨会话（含归档区）按时间倒序。`limit` 夹在 1..=500。
    pub async fn huanqi_history(&self, limit: u32) -> Vec<HuanqiRecord> {
        let inner = self.inner.clone();
        let limit = limit.clamp(1, HISTORY_MAX) as usize;
        self.inner.rt().spawn_blocking(move || collect_history(&inner, limit)).await.unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(seq: u64, fields: Value) -> Frame {
        Frame { seq, t: seq * 1000, kind: "event".into(), fields: fields.as_object().cloned().unwrap_or_default() }
    }

    /// 事件帧到记录类型的映射。
    #[test]
    fn classify_maps_contract_kinds() {
        let k = |f: Value| classify(&ev(1, f)).map(|(k, _)| k);
        assert_eq!(k(json!({"kind": "huanqi-native-compact", "reason": "watermark", "text": "[换气检查点压缩] reason=watermark"})), Some("auto"));
        assert_eq!(k(json!({"kind": "huanqi-native-compact", "reason": "model-switch"})), Some("model-switch"));
        assert_eq!(k(json!({"kind": "huanqi-native-compact", "reason": "overflow-400"})), Some("overflow"));
        assert_eq!(k(json!({"kind": "huanqi-native-compact", "reason": "manual-compact"})), Some("manual"));
        assert_eq!(k(json!({"kind": "huanqi-native-compact", "reason": "manual-lung-huanqi"})), Some("manual"));
        assert_eq!(k(json!({"kind": "huanqi-native-compact", "reason": "huanqi-break"})), None, "熔断后的隔离压缩不单列");
        assert_eq!(k(json!({"kind": "huanqi-break", "step": 3, "reason": "窗口复读"})), Some("guard-break"));
        assert_eq!(k(json!({"kind": "huanqi-stall", "step": 4})), Some("stall"));
        assert_eq!(k(json!({"kind": "huanqi-stall-retry"})), Some("stall-retry"));
        assert_eq!(k(json!({"kind": "huanqi-decl-warn"})), Some("decl"));
        assert_eq!(k(json!({"kind": "turn-aborted"})), None);
        assert_eq!(k(json!({"text": "没有 kind"})), None);
        let (_, d) = classify(&ev(1, json!({"kind": "huanqi-break", "step": 3, "reason": "窗口复读"}))).unwrap();
        assert!(d.contains("第 3 步") && d.contains("窗口复读"), "{d}");
    }

    #[test]
    fn model_file_roundtrip_and_tolerance() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_model_file(dir.path()), None, "没有文件");
        let sel = ModelSelection { provider: "deepseek-official".into(), model: "deepseek-chat".into(), reasoning_effort: Some("high".into()) };
        write_model_file(dir.path(), &sel).unwrap();
        assert_eq!(read_model_file(dir.path()), Some(sel));
        std::fs::write(dir.path().join(MODEL_FILE), b"{ broken").unwrap();
        assert_eq!(read_model_file(dir.path()), None, "坏文件按跟随全局");
        std::fs::write(dir.path().join(MODEL_FILE), br#"{"provider":"","model":"x"}"#).unwrap();
        assert_eq!(read_model_file(dir.path()), None, "缺供应商当没设");
    }
}
