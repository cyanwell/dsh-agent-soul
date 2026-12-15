//! 包尾提供者 `TailProvider`（对应仓库 `plugin-host.mjs` 的 `registerTailProvider` / `collectRuntimeTailSections`）
//! 与每一步包尾分段的固定顺序。
//!
//! - 只接受编译进程序的提供者；**只在回合第 1 步收集**，入参是 `{session_id, latest_user_text}`；
//! - 按注册顺序并行执行，每个提供者超时 100–8000 毫秒（默认 1200），超时或出错都当作没有结果；
//! - 返回字符串（段 id 用提供者 id）或 `{id, title, text}`；
//! - 手机端加固：每段正文最多 16KB（按 UTF-8 字节，切在字符边界上）。

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;

use super::runtime_tail::{TailSection, js_trim};

pub const DEFAULT_TIMEOUT_MS: u64 = 1_200;
pub const MIN_TIMEOUT_MS: u64 = 100;
pub const MAX_TIMEOUT_MS: u64 = 8_000;
pub const SECTION_MAX_BYTES: usize = 16 * 1024;
/// 一次性附注最多 16 条（仓库 `pendingTailNotes`）。
pub const MAX_NOTES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TailQuery {
    pub session_id: String,
    pub latest_user_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TailOutput {
    Text(String),
    Section { id: Option<String>, title: Option<String>, text: String },
}

pub trait TailProvider: Send + Sync {
    fn id(&self) -> &str;
    /// 超时（毫秒），会被夹到 100–8000。
    fn timeout_ms(&self) -> u64 {
        DEFAULT_TIMEOUT_MS
    }
    fn collect<'a>(&'a self, query: &'a TailQuery) -> BoxFuture<'a, Result<Option<TailOutput>, String>>;
}

fn cap_bytes(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

fn to_section(provider_id: &str, out: TailOutput) -> Option<TailSection> {
    let (id, title, text) = match out {
        TailOutput::Text(t) => (provider_id.to_string(), String::new(), t),
        TailOutput::Section { id, title, text } => {
            (id.filter(|s| !s.is_empty()).unwrap_or_else(|| provider_id.to_string()), title.unwrap_or_default(), text)
        }
    };
    let text = js_trim(&text);
    if text.is_empty() {
        return None;
    }
    Some(TailSection { id, title, text: cap_bytes(text, SECTION_MAX_BYTES) })
}

/// 并行收集全部提供者的段，结果按注册顺序排列。
pub async fn collect_sections(providers: &[Arc<dyn TailProvider>], query: &TailQuery) -> Vec<TailSection> {
    let futs = providers.iter().map(|p| async move {
        let ms = p.timeout_ms().clamp(MIN_TIMEOUT_MS, MAX_TIMEOUT_MS);
        match tokio::time::timeout(Duration::from_millis(ms), p.collect(query)).await {
            Ok(Ok(Some(out))) => to_section(p.id(), out),
            Ok(Ok(None)) => None,
            Ok(Err(e)) => {
                tracing::warn!("包尾提供者 {} 出错：{e}", p.id());
                None
            }
            Err(_) => {
                tracing::warn!("包尾提供者 {} 超时（{ms} 毫秒）", p.id());
                None
            }
        }
    });
    futures_util::future::join_all(futs).await.into_iter().flatten().collect()
}

/// 一步的包尾固定段（不参与裁剪），顺序同仓库 `stepTailSections`：
/// focus-state（K-04，电脑端 CCP 的 S1 在记忆段之前）→ hmm-chain → questions → 提供者段 → runtime-context → 一次性附注 → steer。
/// runtime-state 在最前、material 和 alerts 在最后，由 [`super::budget::assemble`] 接上。
#[derive(Debug, Clone, Default)]
pub struct StepSections {
    /// FocusState 渲染出的正文（段头由这里加）。
    pub focus: Option<String>,
    /// 情绪姿态（K-21；普通用户回合和自主回合都有，开关关掉或续跑回合为 None）。
    pub emotion: Option<String>,
    pub hmm_chain: Option<String>,
    pub questions: Option<String>,
    pub providers: Vec<TailSection>,
    pub runtime_context: Option<String>,
    pub notes: Vec<TailSection>,
    pub steer_count: usize,
}

/// 插话纠偏的提示（仓库 `steerNoteFor`）。
pub fn steer_note(count: usize) -> Option<TailSection> {
    (count > 0).then(|| {
        TailSection::new(
            "steer",
            "插话纠偏",
            format!("用户插话纠偏 {count} 条（已作为最新的用户消息记入对话）。请先据此调整当前计划与下一步动作，再继续执行；不要忽略，也不要延后处理。"),
        )
    })
}

impl StepSections {
    pub fn into_sections(self) -> Vec<TailSection> {
        let mut v = Vec::new();
        if let Some(t) = self.focus.filter(|t| !js_trim(t).is_empty()) {
            v.push(TailSection::new("focus-state", super::focus::TITLE, t));
        }
        if let Some(t) = self.emotion.filter(|t| !js_trim(t).is_empty()) {
            v.push(TailSection::new("emotion-cue", "情绪姿态", t));
        }
        if let Some(t) = self.hmm_chain.filter(|t| !js_trim(t).is_empty()) {
            v.push(TailSection::new("hmm-chain", "", t));
        }
        if let Some(t) = self.questions.filter(|t| !js_trim(t).is_empty()) {
            v.push(TailSection::new("questions", "", t));
        }
        v.extend(self.providers);
        if let Some(t) = self.runtime_context.filter(|t| !js_trim(t).is_empty()) {
            v.push(TailSection::new("runtime-context", "本轮运行时上下文", t));
        }
        v.extend(self.notes);
        v.extend(steer_note(self.steer_count));
        v
    }
}

/// 回合内跨步传递的一次性附注：只进下一次请求的包尾，交出去就清空（最多 16 条，满了挤掉最老的）。
#[derive(Debug, Default)]
pub struct NoteSink {
    notes: std::sync::Mutex<Vec<TailSection>>,
}

impl NoteSink {
    pub fn push(&self, note: TailSection) {
        let text = js_trim(&note.text).to_string();
        if text.is_empty() {
            return;
        }
        let id = if js_trim(&note.id).is_empty() { "note".to_string() } else { note.id };
        let mut v = self.notes.lock().unwrap_or_else(|p| p.into_inner());
        if v.len() >= MAX_NOTES {
            v.remove(0);
        }
        v.push(TailSection { id, title: note.title, text });
    }

    pub fn take(&self) -> Vec<TailSection> {
        std::mem::take(&mut *self.notes.lock().unwrap_or_else(|p| p.into_inner()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::budget::{SlotInputs, assemble};

    struct P {
        id: &'static str,
        delay_ms: u64,
        timeout: u64,
        out: Result<Option<TailOutput>, String>,
    }

    impl TailProvider for P {
        fn id(&self) -> &str {
            self.id
        }
        fn timeout_ms(&self) -> u64 {
            self.timeout
        }
        fn collect<'a>(&'a self, _q: &'a TailQuery) -> BoxFuture<'a, Result<Option<TailOutput>, String>> {
            Box::pin(async move {
                tokio::time::sleep(Duration::from_millis(self.delay_ms)).await;
                self.out.clone()
            })
        }
    }

    /// 包尾分段顺序的快照：runtime-state、hmm-chain、questions、提供者段、runtime-context、附注、steer、material、alerts。
    #[test]
    fn section_order_snapshot() {
        let fixed = StepSections {
            focus: Some("- 目标：焦".into()),
            emotion: None,
            hmm_chain: Some("链".into()),
            questions: Some("问".into()),
            providers: vec![TailSection::new("p1", "", "甲"), TailSection::new("p2", "卡", "乙")],
            runtime_context: Some("境".into()),
            notes: vec![TailSection::note("注")],
            steer_count: 1,
        };
        let a = assemble(SlotInputs {
            persona: "人".into(),
            material: "料".into(),
            runtime_state: "时".into(),
            alerts: "警".into(),
            fixed_sections: fixed.into_sections(),
            max_tokens: 40_000,
            ..Default::default()
        });
        let t = a.tail.unwrap();
        let ids: Vec<&str> = t.sections.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["runtime-state", "focus-state", "hmm-chain", "questions", "p1", "p2", "runtime-context", "note", "steer", "material", "alerts"]);
        let expected = format!(
            "{}\n{}\n\n===== 本轮时空与运行态 =====\n时\n\n===== 当前任务聚焦态（FocusState） =====\n- 目标：焦\n\n链\n\n问\n\n甲\n\n===== 卡 =====\n乙\n\n===== 本轮运行时上下文 =====\n境\n\n注\n\n===== 插话纠偏 =====\n{}\n\n===== 本轮背景素材 =====\n料\n\n警\n{}",
            super::super::runtime_tail::OPEN,
            super::super::runtime_tail::PREAMBLE,
            steer_note(1).unwrap().text,
            super::super::runtime_tail::CLOSE
        );
        assert_eq!(t.text, expected);
    }

    /// 提供者并行、按注册顺序、超时和出错都当没有；超时夹在 100–8000 毫秒；每段 16KB 上限。
    /// 「只在第 1 步收集」由回合循环保证，见 `agent::run::tests::providers_collected_on_step_one_only`。
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn providers_step1_only_with_timeout() {
        let ps: Vec<Arc<dyn TailProvider>> = vec![
            Arc::new(P { id: "slow", delay_ms: 400, timeout: 150, out: Ok(Some(TailOutput::Text("太慢".into()))) }),
            Arc::new(P { id: "err", delay_ms: 0, timeout: 1_200, out: Err("坏了".into()) }),
            Arc::new(P { id: "a", delay_ms: 80, timeout: 1_200, out: Ok(Some(TailOutput::Text("  甲  ".into()))) }),
            Arc::new(P {
                id: "b",
                delay_ms: 0,
                timeout: 0,
                out: Ok(Some(TailOutput::Section { id: None, title: Some("卡".into()), text: "长".repeat(10_000) })),
            }),
            Arc::new(P { id: "empty", delay_ms: 0, timeout: 1_200, out: Ok(Some(TailOutput::Text("   ".into()))) }),
        ];
        let q = TailQuery { session_id: "s_0123456789abcdef".into(), latest_user_text: "你好".into() };
        let t0 = std::time::Instant::now();
        let got = collect_sections(&ps, &q).await;
        let el = t0.elapsed();
        assert!(el < Duration::from_millis(380), "并行执行，慢的那个按 150 毫秒超时：{el:?}");
        assert_eq!(got.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(got[0].text, "甲");
        assert_eq!((got[1].title.as_str(), got[1].text.len()), ("卡", SECTION_MAX_BYTES - SECTION_MAX_BYTES % 3));
    }

    #[test]
    fn note_sink_keeps_last_16() {
        let s = NoteSink::default();
        for i in 0..20 {
            s.push(TailSection::new("", "", format!("注{i}")));
        }
        s.push(TailSection::note("  "));
        let v = s.take();
        assert_eq!(v.len(), 16);
        assert_eq!((v[0].text.as_str(), v[0].id.as_str()), ("注4", "note"));
        assert!(s.take().is_empty(), "交出去就清空");
    }
}
