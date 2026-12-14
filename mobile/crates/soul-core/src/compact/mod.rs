//! 两段式检查点压缩（换气）：移植电脑端 AgentSoul 2.5.0 的 `compactNativeSession` / `compactNativeSessionAsync`。
//! 规格：`_audit/mobile-core/spec-checkpoint.md`；源码：`src/agent/context-manager.mjs`、`checkpoint-timeline.mjs`、
//! `session-threads.mjs`、`src/llm/token-estimate.mjs`。
//!
//! 流程（规格 §1）：读帧 → 活跃窗口与安全切点（[`commit::plan`]）→ 线索归类（[`threads`]，读写 `threads.json`）
//! → 第一段确定性骨架（[`timeline::build_skeleton`]）→ 第二段模型填写与严格校验（可选，失败退回规则版）
//! → 分级预算与固化（[`timeline::finalize`]）→ 渲染（[`timeline::render`]）→ 只追加落盘（[`commit::commit`]）。
//!
//! 和电脑端的差别（都在规格 §15.3 允许的范围内）：
//! - 不做 dryRun；时区固定 UTC+8（480 分钟）。
//! - 模型填写一律只发 system + user 两条消息，不复用前一步的缓存消息；输出上限固定 3200，没做强制思考模型的 6144 分档。
//! - 帧字段的键序按字母序落盘（本工作区的 serde_json 没开 `preserve_order`），字段与取值一致。
//! - 截断落在代理对中间时整字丢弃（JS 会留半个代理）。

pub mod commit;
pub mod text;
pub mod threads;
pub mod timeline;
pub mod tokens;

#[cfg(test)]
mod tests;

use std::io;

use futures_util::future::BoxFuture;

use crate::session::{Frame, SessionStore};

pub use text::{format_checkpoint_tail_age, is_context_overflow};
pub use tokens::{TokenCalibrator, estimate_segmented_tokens, frame_tokens};

/// 一次压缩的参数（默认值同电脑端 `POST /api/harness/compact` 不传参时）。
#[derive(Debug, Clone, PartialEq)]
pub struct CompactOptions {
    /// 触发原因，写进帧里（空串按 `manual`）。
    pub reason: String,
    /// 热尾至少保留几帧（0 按 12；最少 2）。
    pub keep_tail_frames: usize,
    /// 压掉活跃窗口的比例（夹在 0.2..0.85；0 按 0.5）。
    pub ratio: f64,
    /// 最多读最后几帧（实际读 min(2000, max(60, max_frames))；0 按 400）。
    pub max_frames: usize,
    /// 帧数不够时也压（把热尾减半）。
    pub force: bool,
    /// 时间轴的 token 预算，超了就按 L0→L1→L2 合并。
    pub timeline_token_budget: u64,
    /// 是否保留「互动 / 情绪」类内容。
    pub keep_relational: bool,
    /// 有填写器时是否调模型（[`compact_session`] 才看）。
    pub model_fill: bool,
    /// 模型填写的硬超时（0 按 25000，最少 1000）。
    pub timeout_ms: u64,
    /// 防空压①（电脑端 v2.6.1 `planNativeCompaction`）：要压掉的那一段不到这么多 token 就不压（`low-savings`），
    /// 也不调模型填写。0 表示不限。只有回合里的水位压缩才给（手动换气、换模型、超长自愈都是 0）。
    pub min_compact_tokens: u64,
    /// 防空压②（电脑端 v2.6.1 `commitNativeCompaction`）：算出检查点以后净省不到这么多 token 就不提交（`low-net-saving`），
    /// sidecar、summary、event 一个都不写。0 表示不限。
    pub min_net_saving: u64,
}

impl Default for CompactOptions {
    fn default() -> Self {
        Self {
            reason: "manual".into(),
            keep_tail_frames: 12,
            ratio: 0.5,
            max_frames: 400,
            force: false,
            timeline_token_budget: 2000,
            keep_relational: true,
            model_fill: true,
            timeout_ms: 25_000,
            min_compact_tokens: 0,
            min_net_saving: 0,
        }
    }
}

/// 模型填写：给 messages（OpenAI 形状的 JSON 消息，system+user 两条）和输出上限，返回模型原文；失败返回 Err(原因短串)。
pub trait CheckpointFiller: Send + Sync {
    fn fill<'a>(&'a self, messages: Vec<serde_json::Value>, max_tokens: u32) -> BoxFuture<'a, Result<String, String>>;
}

/// 压缩结果。没压时 `compacted = false`，`reason` 是跳过原因（`below-min-frames` / `no-safe-cut-point`，
/// 以及防空压的 `low-savings` / `low-net-saving`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CompactOutcome {
    pub compacted: bool,
    pub reason: String,
    pub summary_seq: Option<u64>,
    pub event_seq: Option<u64>,
    pub covered_from_seq: Option<u64>,
    pub covered_to_seq: Option<u64>,
    pub tail_start_seq: Option<u64>,
    pub compacted_frames: u32,
    pub kept_tail_frames: u32,
    pub before_tokens: u64,
    pub after_tokens: u64,
    pub saved_tokens: u64,
    pub used_model: bool,
    pub degraded: bool,
    pub degrade_reason: Option<String>,
}

/// 读帧：最后 min(2000, max(60, max_frames)) 帧（等价电脑端 `tailFrames`）。
/// S-03：按索引偏移只读这几帧，不整读帧文件；图片只留占位（张数不变——压缩只用到「[附带 N 张图片]」），原文不读进内存。
fn load_tail(store: &SessionStore, sid: &str, max_frames: usize) -> io::Result<Vec<Frame>> {
    if sid.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "compactNativeSession 需要有效的 store 与 sessionId"));
    }
    if !store.exists(sid) {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("会话不存在：{sid}")));
    }
    let n = (if max_frames == 0 { 400 } else { max_frames }).clamp(60, 2000);
    // 回溯过（FFI 19）就只压活跃视图里的帧，被跳过的那段不进检查点
    if crate::session::timetravel::current(store, sid).is_some() {
        let lines = crate::session::timetravel::visible_tail_lines(store, sid, n)?;
        return store.read_frames(sid, &lines, crate::session::store::ImagePolicy::Stub);
    }
    store.load_tail(sid, n, crate::session::store::ImagePolicy::Stub)
}

fn skeleton_for(store: &SessionStore, plan: &commit::Plan<'_>, raw: &[&Frame], opts: &CompactOptions, now_ms: i64) -> io::Result<timeline::Skeleton> {
    let gap = threads::DEFAULT_GAP_MS;
    let sidecar = store.dir(&plan.sid)?.join(threads::SIDECAR_FILE);
    let state = threads::sync_threads(&sidecar, &plan.sid, raw, gap, now_ms);
    Ok(timeline::build_skeleton(timeline::SkeletonInput {
        session_id: &plan.sid,
        to_compact: plan.to_compact(),
        covered_from_seq: plan.covered_from_seq,
        covered_to_seq: plan.covered_to_seq,
        tail_start_seq: plan.tail_start_seq,
        reason: &plan.reason,
        thread_state: Some(&state),
        generated_at_ms: now_ms,
        keep_relational: opts.keep_relational,
        tz_offset_minutes: text::TZ_OFFSET_MINUTES,
        gap_ms: gap,
    }))
}

fn finish(store: &SessionStore, plan: &commit::Plan<'_>, sk: &timeline::Skeleton, opts: &CompactOptions, now_ms: i64) -> io::Result<CompactOutcome> {
    let ts = timeline::finalize(sk, opts.timeline_token_budget);
    let text = timeline::render(&ts);
    // 防空压②：净省太少就不提交，一个字节都不写
    if opts.min_net_saving > 0 {
        let after_tokens = estimate_segmented_tokens(&text) + plan.tail_tokens;
        let saved = plan.before_tokens.saturating_sub(after_tokens);
        if saved < opts.min_net_saving {
            return Ok(CompactOutcome {
                reason: "low-net-saving".into(),
                kept_tail_frames: plan.tail_kept().len() as u32,
                before_tokens: plan.before_tokens,
                after_tokens,
                ..CompactOutcome::default()
            });
        }
    }
    commit::commit(store, plan, &text, &ts, &sk.working_thread_state, now_ms)
}

/// 防空压①：要压掉的那一段太小就不压（在骨架和模型填写之前判，省一次模型调用）。
fn low_savings(plan: &commit::Plan<'_>, opts: &CompactOptions) -> Option<CompactOutcome> {
    let compact_tokens = plan.before_tokens.saturating_sub(plan.tail_tokens);
    (opts.min_compact_tokens > 0 && compact_tokens < opts.min_compact_tokens).then(|| CompactOutcome {
        reason: "low-savings".into(),
        kept_tail_frames: plan.tail_kept().len() as u32,
        before_tokens: plan.before_tokens,
        after_tokens: plan.before_tokens,
        ..CompactOutcome::default()
    })
}

/// 同步纯规则版（不调模型）。`now_ms` 是「现在」（测试注入，保证确定性）。
pub fn compact_session_rules(store: &SessionStore, sid: &str, opts: &CompactOptions, now_ms: u64) -> io::Result<CompactOutcome> {
    let sid = sid.trim();
    let frames = load_tail(store, sid, opts.max_frames)?;
    let raw: Vec<&Frame> = frames.iter().collect();
    let plan = match commit::plan(sid, &raw, &opts.reason, opts.keep_tail_frames, opts.ratio, opts.force) {
        commit::Planned::Skip(o) => return Ok(o),
        commit::Planned::Ready(p) => p,
    };
    if let Some(o) = low_savings(&plan, opts) {
        return Ok(o);
    }
    let now = now_ms as i64;
    let sk = skeleton_for(store, &plan, &raw, opts, now)?;
    finish(store, &plan, &sk, opts, now)
}

/// 两段式：`opts.model_fill` 且 filler 有值时调模型（硬超时 `opts.timeout_ms`，用 `tokio::time::timeout`），失败退回规则版。
pub async fn compact_session(store: &SessionStore, sid: &str, opts: &CompactOptions, filler: Option<&dyn CheckpointFiller>, now_ms: u64) -> io::Result<CompactOutcome> {
    let sid = sid.trim();
    let frames = load_tail(store, sid, opts.max_frames)?;
    let raw: Vec<&Frame> = frames.iter().collect();
    let plan = match commit::plan(sid, &raw, &opts.reason, opts.keep_tail_frames, opts.ratio, opts.force) {
        commit::Planned::Skip(o) => return Ok(o),
        commit::Planned::Ready(p) => p,
    };
    if let Some(o) = low_savings(&plan, opts) {
        return Ok(o);
    }
    let now = now_ms as i64;
    let mut sk = skeleton_for(store, &plan, &raw, opts, now)?;
    if opts.model_fill
        && let Some(f) = filler
    {
        timeline::fill_with_model(&mut sk, f, opts.timeout_ms).await;
    }
    finish(store, &plan, &sk, opts, now)
}
