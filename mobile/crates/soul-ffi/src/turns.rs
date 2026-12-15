//! P3 的会话与回合接口（DESIGN.md §5.3「会话」「回合」）。薄桥：语义都在 soul-core 的 `agent` 里。
//!
//! - 一个会话同时只跑一个回合，再开返回 `Busy{TURN_ACTIVE}`；整体只读时不开回合（写帧也是写）；
//! - 回合在引擎自己的运行时上跑；回合结束时**先从活动表移出，再推 on_finished**，
//!   所以 Kotlin 收到 `on_turn_finished` 时 `active_turns()` 已经不含它（TurnService 据此决定停不停）；
//! - 中断与「发出后结果不明」永不自动重发：`pending_resolutions` 列出来，用户选了才动；
//! - FFI 17：回合在会话作用域里跑（会话级模型），可带本回合步数上限；`continueTurn` 经 [`TurnSpec::prelude`] 先落帧再开跑。

use std::panic::AssertUnwindSafe;
use std::sync::{Arc, MutexGuard};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use futures_util::FutureExt;
use soul_core::agent::{Outcome, PendingKind, Resolution, TurnInput};
use soul_core::capability::Origin;
use soul_core::clock;
use soul_core::paths::Paths;
use soul_core::session::{FrameLite, IndexLine, SessionMeta};

use crate::engine::{Inner, SoulEngine};
use crate::error::SoulError;
use crate::turn::{FLUSH_INTERVAL, FfiIo, NoopObserver, TurnCore, TurnHandle};
use crate::callbacks::TurnObserver;
use crate::types::*;

/// 一页最多多少帧。
pub const FRAMES_PAGE_MAX: u32 = 200;
/// 帧预览最多多少字。
pub const PREVIEW_MAX_CHARS: usize = 4000;
/// 判定中断时往回看多少帧。
pub const PENDING_LOOKBACK: usize = 64;
/// `FrameView.reasoning` 最多多少字（FFI 17）。
pub const REASONING_MAX_CHARS: usize = 16_000;
/// 单回合步数上限的合法上界（同 `HARD_SAFETY_CAP`）；0 表示不封顶（只受安全上限约束）。
pub const MAX_STEPS_CAP: u32 = soul_core::agent::run::HARD_SAFETY_CAP;

/// 校验本回合的步数上限：0 = 不封顶（安全上限 500），1..=500 照用，大于 500 报 `Invalid(field = maxSteps)`。
pub(crate) fn check_max_steps(n: u32) -> Result<u32, SoulError> {
    if n > MAX_STEPS_CAP {
        return Err(SoulError::invalid("INVALID_INPUT", "maxSteps", format!("步数上限要在 0 到 {MAX_STEPS_CAP} 之间（0 表示不封顶，收到 {n}）")));
    }
    Ok(n)
}

/// 占住会话之后、开跑之前要做的事（`continueTurn` 用它先处理中断、再落「请继续」的 user 帧）。
pub(crate) type Prelude = Box<dyn FnOnce(&Inner) -> Result<(), SoulError> + Send>;

/// 开一个回合要的全部参数。
pub(crate) struct TurnSpec {
    pub text: Option<String>,
    pub images: Vec<serde_json::Value>,
    pub origin: Origin,
    pub observer: Arc<dyn TurnObserver>,
    /// 本回合步数上限；None 用设置值。
    pub max_steps: Option<u32>,
    pub prelude: Option<Prelude>,
}

/// 默认人格。挪到 soul-core 了（`soul_persona` 工具要和引擎一字不差），这里留个别名。
pub use soul_core::persona::DEFAULT_PERSONA;

/// ① persona：实现在 `soul_core::persona::persona_text`，引擎和工具共用。
pub(crate) fn persona(paths: &Paths, ledger_name: &str) -> String {
    soul_core::persona::persona_text(paths, ledger_name)
}

fn lock<T>(m: &std::sync::Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn io_err(e: impl std::fmt::Display) -> SoulError {
    SoulError::Io { detail: e.to_string() }
}

fn not_found(sid: &str) -> SoulError {
    SoulError::NotFound { what: format!("会话 {sid}") }
}

fn summary(inner: &Inner, m: SessionMeta) -> SessionSummary {
    let lead_actor = inner.ledger().current_lead().and_then(|e| e.actor_session.clone());
    let active_turn = lock(&inner.turns).values().find(|t| t.session_id == m.id).map(|t| t.turn_id.clone());
    SessionSummary {
        model: crate::control::session_model_of(inner, &m.id),
        is_lead: lead_actor.as_deref() == Some(m.actor_uuid.as_str()),
        session_id: m.id,
        actor_uuid: m.actor_uuid,
        title: m.title,
        created_at: m.created_ms,
        updated_at: m.updated_ms,
        frames: m.frames,
        archived: false,
        active_turn,
    }
}

fn content_text(v: &Option<serde_json::Value>) -> String {
    match v {
        None | Some(serde_json::Value::Null) => String::new(),
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

fn frame_view(line: &IndexLine, f: FrameLite) -> FrameView {
    let text = match f.kind.as_str() {
        "tool_call" => f.args.as_ref().map(soul_core::agent::context::canonical_json).unwrap_or_default(),
        "tool_result" => content_text(&f.content),
        "error" => f.message.clone().unwrap_or_default(),
        "event" => f.text.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| format!("[事件] {}", f.sub_kind.clone().unwrap_or_default())),
        _ => f.text.clone().unwrap_or_default(),
    };
    let mut text: String = text.chars().take(PREVIEW_MAX_CHARS).collect();
    if text.len() < f.text.as_deref().map(str::len).unwrap_or(0) {
        text.push('…');
    }
    FrameView {
        seq: f.seq,
        kind: f.kind,
        sub_kind: f.sub_kind,
        t: f.t,
        text,
        ptr: f.ptr,
        images: line.images,
        transient: f.transient.unwrap_or(false),
        tool_name: f.name,
        steer: f.steer.unwrap_or(false),
        reasoning: None,
        rewound_away: false,
        rewind: None,
    }
}

/// assistant 帧的思考内容（FFI 17）：轻量视图里没有这个字段，按索引偏移单独读这一帧（assistant 帧不带图片，很小）。
fn frame_reasoning(store: &soul_core::session::SessionStore, sid: &str, line: &IndexLine) -> Option<String> {
    if line.kind != "assistant" {
        return None;
    }
    let f = store.read_frame_at(sid, line).ok()?;
    let r = f.str_field("reasoning").filter(|r| !r.is_empty())?;
    let mut out: String = r.chars().take(REASONING_MAX_CHARS).collect();
    if out.len() < r.len() {
        out.push('…');
    }
    Some(out)
}

/// 待处理的「续跑 / 放弃」（有缓存）。正在跑回合的会话不算。
pub(crate) fn pending(inner: &Inner) -> Vec<InterruptedTurn> {
    if let Some(v) = lock(&inner.pending_cache).as_ref() {
        return v.clone();
    }
    let mut out = Vec::new();
    for m in inner.sessions.list().unwrap_or_default() {
        if lock(&inner.turns).values().any(|t| t.session_id == m.id) {
            continue;
        }
        let Ok(recent) = inner.sessions.recent(&m.id, PENDING_LOOKBACK) else { continue };
        if let Some(p) = soul_core::agent::turn::detect(&recent) {
            out.push(InterruptedTurn {
                turn_id: format!("{}#{}", m.id, p.last_seq),
                session_id: m.id,
                kind: match p.kind {
                    PendingKind::Interrupted => InterruptKind::Interrupted,
                    PendingKind::Unconfirmed => InterruptKind::Unconfirmed,
                },
                last_seq: p.last_seq,
                at: p.at_ms,
                detail: p.detail,
            });
        }
    }
    *lock(&inner.pending_cache) = Some(out.clone());
    out
}

fn invalidate_pending(inner: &Inner) {
    lock(&inner.pending_cache).take();
}

fn outcome_view(o: Outcome) -> (TurnOutcome, Option<ErrorView>) {
    match o {
        Outcome::Completed => (TurnOutcome::Completed, None),
        Outcome::Cancelled => (TurnOutcome::Cancelled, None),
        Outcome::Failed { code, detail } => (TurnOutcome::Failed, Some(ErrorView { code, detail })),
        Outcome::Unconfirmed { detail } => (TurnOutcome::Unconfirmed, Some(ErrorView { code: "UNCONFIRMED".into(), detail })),
        Outcome::StepLimit => (TurnOutcome::StepLimit, None),
        Outcome::LoopFused { reason } => (TurnOutcome::LoopFused, Some(ErrorView { code: "LOOP_FUSED".into(), detail: reason })),
    }
}

impl SoulEngine {
    fn spawn_turn(&self, sid: &str, text: Option<String>, origin: Origin, observer: Arc<dyn TurnObserver>) -> Result<Arc<TurnHandle>, SoulError> {
        self.spawn_turn_spec(sid, TurnSpec { text, images: vec![], origin, observer, max_steps: None, prelude: None })
    }

    /// 开一个回合（用户发消息、续跑、继续执行）。
    pub(crate) fn spawn_turn_spec(&self, sid: &str, spec: TurnSpec) -> Result<Arc<TurnHandle>, SoulError> {
        let TurnSpec { text, images, origin, observer, max_steps, prelude } = spec;
        let inner = &self.inner;
        inner.writable()?;
        if !inner.sessions.exists(sid) {
            return Err(not_found(sid));
        }
        // 会话设了自己的模型就看它配没配好（FFI 17）
        let ready = inner.llm.readiness_for(Some(sid));
        if !ready.ready {
            return Err(SoulError::NotConfigured {
                code: "PROVIDER_UNCONFIGURED".into(),
                detail: ready.reason.unwrap_or_else(|| "当前供应商还没配好".into()),
            });
        }
        let mut turns = lock(&inner.turns);
        // 先拿 turns 锁再查 S8 和换气：S8、compact_session 也都是在 turns 锁里登记的，几方不会同时放行
        if lock(&inner.s8_busy).contains_key(sid) {
            return Err(SoulError::busy("TURN_ACTIVE", "灵魂正在这个会话里自主做事，等它结束再发"));
        }
        if lock(&inner.compacting).contains(sid) {
            return Err(SoulError::busy("TURN_ACTIVE", "这个会话正在换气，等它结束再发"));
        }
        if turns.values().any(|t| t.session_id == sid) {
            return Err(SoulError::busy("TURN_ACTIVE", "这个会话已经有一个回合在跑"));
        }
        let n = inner.turn_counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let turn_id = format!("t_{}_{n}", &uuid_hex()[..8]);
        let origin_view = match origin {
            Origin::User => TurnOrigin::User,
            Origin::Resume => TurnOrigin::Resume,
            Origin::Autonomy => TurnOrigin::Autonomy,
        };
        let core = TurnCore::new(
            turn_id.clone(),
            sid.to_string(),
            origin_view,
            clock::now_local_iso(),
            observer,
            inner.events.clone(),
            inner.dispatcher.clone(),
            Some(inner.tickets.clone()),
        );
        turns.insert(turn_id.clone(), core.clone());
        drop(turns);
        // 会话已经占住了：先做开跑前的事（落帧之类）；失败就放开，不开回合
        if let Some(pre) = prelude
            && let Err(e) = pre(inner)
        {
            lock(&inner.turns).remove(&turn_id);
            invalidate_pending(inner);
            return Err(e);
        }
        invalidate_pending(inner);
        // 会话自己的权限档（FFI 19 E）：存在侧车里，开跑前设回内核；值没变不清同类许可
        crate::permission::restore_session_mode(inner, sid);
        if origin != Origin::Autonomy {
            // 用户发起的回合（含续跑）就是用户在场的真实依据
            crate::p4::touch_activity(inner, sid);
        }
        core.post_turn_started(core.brief());
        core.set_state(TurnState::Queued);
        // 每个回合开头重读自我层和账本名：首启做完、SELF 重装配、改了账本名都立刻生效
        inner.refresh_persona();

        let (agent, turns, samples, cache) = (inner.agent.clone(), inner.turns.clone(), inner.samples.clone(), inner.pending_cache.clone());
        // 用量记账（FFI 17）：这个回合里发出的模型请求都记在这个会话、回合、发起方名下
        let req_ctx = crate::usage::RequestCtx::new(inner, sid, &turn_id, origin_view);
        // 回合结束后的增量索引（R-18）：整体只读时不写
        let index_after = (inner.whole_read_only.is_none()).then(|| (inner.paths.clone(), inner.sessions.clone()));
        // T-36：soul_compact 登记的回合后动作。回合任务里只拿登记队列和 Inner 的弱引用：绝大多数回合没有登记，
        // 就不该让回合任务（它在 finish 之后还要做增量索引）拖住 Inner，否则关引擎后单写锁、数据根占用放不掉
        let post_queue = inner.agent.env.post_turn.clone();
        let post_inner = Arc::downgrade(inner);
        let task = core.clone();
        let sid = sid.to_string();
        inner.rt().spawn(async move {
            // 定时把攒着的文本推出去（满 50 毫秒）
            let fl = task.clone();
            let flusher = tokio::spawn(async move {
                while !fl.is_finished() {
                    tokio::time::sleep(FLUSH_INTERVAL).await;
                    fl.flush_due();
                }
            });
            let io = FfiIo { core: task.clone() };
            let input = TurnInput { session_id: sid.clone(), user_text: text, images, origin, runtime_context: None, cancel_is_abandon: true, max_steps };
            // 在这个会话的作用域里跑：每一步都按会话级模型发（FFI 17），发出的请求记在这个会话、回合、发起方名下（FFI 17 用量）
            let run = crate::usage::scope(req_ctx, crate::backend::in_session(sid.clone(), agent.run(input, &io, &task.cancel)));
            let result = AssertUnwindSafe(run).catch_unwind().await;
            let (outcome, error, steps) = match result {
                Ok(r) => {
                    if let Some(s) = r.sample {
                        lock(&samples).insert(sid.clone(), s);
                    }
                    let (o, e) = outcome_view(r.outcome);
                    (o, e, r.steps)
                }
                Err(_) => {
                    log::error!("回合 {turn_id} 内部 panic，已拦下");
                    (TurnOutcome::Failed, Some(ErrorView { code: "INTERNAL".into(), detail: "回合内部错误（已拦下）".into() }), 0)
                }
            };
            lock(&turns).remove(&turn_id);
            lock(&cache).take();
            // 用户回合结束时附上演化后的情绪（FFI 21 B），界面不用再拉一次；自主、续跑回合为 None
            if origin == Origin::User {
                task.set_emotion(crate::emotion_ffi::view(&agent.emotion_state()));
            }
            task.finish(outcome, steps, error);
            flusher.abort();
            // T-36：工具登记的回合后动作（soul_compact 的规则压缩）。放在增量索引之前，索引能收进新的检查点帧
            let post = post_queue.take(&sid);
            if !post.is_empty()
                && let Some(inner) = post_inner.upgrade()
            {
                run_post_turn_actions(&inner, &sid, post).await;
            }
            // R-18：刚说过的话（连同这一轮写的账本、书房）马上进 2-gram 索引，不等心跳 S2。
            // 放在 on_finished 之后，不拖慢界面；和心跳共用索引写锁，失败只记日志（下一次心跳会补上）。
            if let Some((paths, sessions)) = index_after {
                let sid_ix = sid.clone();
                let r = tokio::task::spawn_blocking(move || soul_core::echo::ngram::update_session(&paths, &sessions, &sid_ix)).await;
                match r {
                    Ok(Ok(rep)) if rep.shards_written > 0 => log::debug!("回合结束增量索引：写 {} 个分片，新增 {} 个单元", rep.shards_written, rep.units_added),
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => log::warn!("回合结束增量索引失败（下一次心跳会补上）：{e}"),
                    Err(e) => log::warn!("回合结束增量索引任务异常结束：{e}"),
                }
            }
        });
        Ok(TurnHandle::new(core))
    }
}

/// 回合结束后执行工具登记的事（`soul_core::tools::post_turn`）。普通回合在收尾时、自主回合（S8，`p4.rs`）结束后各调一次。
/// - 取完即清；整体只读时只清不做；
/// - 规则压缩照手动换气（`harness.rs` 的 `compact_session`）：在 turns 锁里查这个会话忙不忙（别的回合、S8、正在换气），
///   忙就跳过；不忙就登记换气占用（`CompactingGuard`），按换气设置用规则压，不调模型；
/// - 失败只记日志，不影响回合结果。
pub(crate) async fn run_post_turn(inner: &Arc<Inner>, sid: &str) {
    let actions = inner.agent.env.post_turn.take(sid);
    if !actions.is_empty() {
        run_post_turn_actions(inner, sid, actions).await;
    }
}

/// 执行已经取出来的回合后动作（见 [`run_post_turn`]）。整体只读时什么都不做。
pub(crate) async fn run_post_turn_actions(inner: &Arc<Inner>, sid: &str, actions: Vec<soul_core::tools::post_turn::PostTurn>) {
    use soul_core::tools::post_turn::{PostTurn, compact_options};
    // 整体只读、或者引擎已经 shutdown（同一个数据根可能已经被新引擎打开）：只清不做
    if inner.whole_read_only.is_some() || inner.is_closed() {
        return;
    }
    for action in actions {
        match action {
            PostTurn::CompactRules => {
                {
                    let turns = lock(&inner.turns);
                    let busy = turns.values().any(|t| t.session_id == sid) || lock(&inner.s8_busy).contains_key(sid) || lock(&inner.compacting).contains(sid);
                    if busy {
                        log::info!("soul_compact 登记的压缩跳过：会话 {sid} 正忙");
                        continue;
                    }
                    lock(&inner.compacting).insert(sid.to_string());
                }
                let guard = crate::harness::CompactingGuard { inner: inner.clone(), sid: sid.to_string() };
                let cfg = inner.agent.config();
                let opts = compact_options(cfg.compact_ratio, cfg.keep_tail_frames);
                let (sessions, sid_c) = (inner.sessions.clone(), sid.to_string());
                let r = tokio::task::spawn_blocking(move || {
                    let _guard = guard;
                    soul_core::compact::compact_session_rules(&sessions, &sid_c, &opts, soul_core::session::frame::now_ms())
                })
                .await;
                match r {
                    Ok(Ok(o)) if o.compacted => log::info!("soul_compact：会话 {sid} 已压 seq {:?}–{:?}，省 {} tokens", o.covered_from_seq, o.covered_to_seq, o.saved_tokens),
                    Ok(Ok(o)) => log::info!("soul_compact：会话 {sid} 没压（{}）", o.reason),
                    Ok(Err(e)) => log::warn!("soul_compact：会话 {sid} 压缩失败：{e}"),
                    Err(e) => log::warn!("soul_compact：压缩任务异常结束：{e}"),
                }
            }
        }
    }
}

fn uuid_hex() -> String {
    // 不额外引入随机数依赖：借 soul-core 的会话 id 生成器（v4 UUID）
    soul_core::session::frame::new_session_id()[2..].to_string()
}

#[uniffi::export]
impl SoulEngine {
    // —— 会话（P3）——

    /// 会话列表，最近更新的在前。`archived = true` 列归档区。
    pub fn list_sessions(&self, filter: SessionFilter) -> Vec<SessionSummary> {
        if filter.archived {
            return self
                .inner
                .archive
                .list()
                .unwrap_or_default()
                .into_iter()
                .map(|m| SessionSummary { archived: true, ..summary(&self.inner, m) })
                .collect();
        }
        self.inner.sessions.list().unwrap_or_default().into_iter().map(|m| summary(&self.inner, m)).collect()
    }

    /// 新建会话：会话头带这个会话自己的写入者身份 `actorUuid`。
    pub fn create_session(&self, title: Option<String>) -> Result<SessionSummary, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let m = self.inner.sessions.create(title.as_deref()).map_err(io_err)?;
        Ok(summary(&self.inner, m))
    }

    /// 翻页：`before_seq` 之前（不含）的最后 `limit` 帧，按 seq 升序。只读索引和需要的帧，不碰图片原文。
    pub fn frames(&self, session_id: String, before_seq: Option<u64>, limit: u32) -> Result<FramePage, SoulError> {
        self.inner.alive()?;
        let Some((store, _)) = crate::p5::store_for(&self.inner, &session_id) else {
            return Err(not_found(&session_id));
        };
        let page = store.page(&session_id, before_seq, limit.clamp(1, FRAMES_PAGE_MAX) as usize).map_err(io_err)?;
        // 时间旅行（FFI 19）：书签控制帧不进对话；回溯控制帧变成 kind = rewind 的分隔帧；被跳过的帧标 rewoundAway
        let rw = soul_core::session::timetravel::current(store, &session_id);
        let frames = page
            .items
            .into_iter()
            .filter(|(_, f)| !(f.kind == "event" && f.sub_kind.as_deref() == Some(soul_core::session::timetravel::CONTROL_KIND)))
            .map(|(l, f)| {
                if f.kind == "event" && f.sub_kind.as_deref() == Some(soul_core::session::timetravel::REWIND_KIND) {
                    let mark = store.read_frame_at(&session_id, &l).ok().map(|full| crate::timetravel::rewind_mark(&full.fields));
                    return FrameView { kind: "rewind".into(), rewind: mark, ..frame_view(&l, f) };
                }
                let away = f.kind != "event" && f.kind != "session" && !soul_core::session::timetravel::is_visible(rw.as_ref(), f.seq);
                FrameView { reasoning: frame_reasoning(store, &session_id, &l), rewound_away: away, ..frame_view(&l, f) }
            })
            .collect();
        Ok(FramePage { frames, has_more: page.has_more })
    }

    /// 上下文统计：没采样到的字段一律 `None`。
    pub fn context_stats(&self, session_id: String) -> ContextStats {
        // 行为监督：最近一个回合的数字（dshgo 的 AgentLoop::watchdog_stats，回合结束后还留着）
        let watchdog = self.inner.agent.watchdog_stats(&session_id).map(|w| WatchdogVitals {
            enabled: w.enabled,
            nudge_count: w.nudge_count,
            max_nudges: w.max_nudges,
            no_progress_steps: w.no_progress_steps,
            last_signal: w.last_signal,
            last_summary: w.last_summary,
        });
        match lock(&self.inner.samples).get(&session_id) {
            None => ContextStats { watchdog, ..ContextStats::default() },
            Some(s) => ContextStats {
                body_tokens: Some(s.body_tokens),
                tail_tokens: Some(s.tail_tokens),
                trimmed_material: Some(s.trimmed_material),
                trimmed_rounds: Some(s.trimmed_rounds),
                cache_hit_ratio: s.cache_hit_ratio,
                prefix_ratio: s.prefix_ratio,
                persona_tokens: Some(s.persona_tokens),
                manual_tokens: Some(s.manual_tokens),
                index_tokens: Some(s.index_tokens),
                tools_tokens: Some(s.tools_tokens),
                cache_read_tokens: s.cache_read_tokens,
                cache_write_tokens: s.cache_write_tokens,
                break_reason: s.break_reason.clone(),
                prefix_cache_boundary: s.prefix_cache_boundary,
                step_masked_results: s.step_masked_results,
                step_mask_saved_tokens: s.step_mask_saved_tokens,
                watchdog,
            },
        }
    }

    /// 按需取原图（聊天页缩略图和灯箱用）。
    pub fn frame_image(&self, session_id: String, seq: u64, index: u32) -> Result<FrameImage, SoulError> {
        self.inner.alive()?;
        let Some((store, _)) = crate::p5::store_for(&self.inner, &session_id) else {
            return Err(not_found(&session_id));
        };
        let Some((media_type, data)) = store.frame_image(&session_id, seq, index as usize).map_err(io_err)? else {
            return Err(SoulError::NotFound { what: format!("{session_id}#{seq} 的第 {index} 张图") });
        };
        let bytes = BASE64.decode(data.trim()).map_err(|e| SoulError::invalid("IMAGE_DECODE", "data", format!("图片数据不是合法的 base64：{e}")))?;
        Ok(FrameImage { media_type, bytes })
    }

    // —— 回合（P3）——

    /// 发一条消息、开一个回合。事件经 `observer` 推回（§5.2 的顺序保证）。
    pub fn start_turn(&self, session_id: String, input: UserInput, observer: Arc<dyn TurnObserver>) -> Result<Arc<TurnHandle>, SoulError> {
        self.inner.alive()?;
        let text = input.text.trim().to_string();
        if text.is_empty() && input.images.is_empty() {
            return Err(SoulError::invalid("EMPTY", "text", "消息不能为空"));
        }
        // 本回合步数上限（FFI 17）：0 不封顶，大于 500 报错
        let max_steps = input.max_steps.map(check_max_steps).transpose()?;
        // 图片：最多 6 张、单张 4MB、合计 12MB，只收 png / jpeg / gif / webp（看文件头），照仓库 base64 内联进帧
        // 图片门禁（FFI 8）：这个会话用的模型（会话级模型 > 全局，FFI 17）不收图片就不开回合，由 Rust 判定，不靠界面
        if !input.images.is_empty() && !self.session_supports_vision(&session_id) {
            let (p, m) = self.inner.llm.model_for(Some(&session_id));
            return Err(SoulError::invalid(
                "MODEL_NO_VISION",
                "images",
                format!("当前模型 {p}/{m} 不收图片；可以换一个能看图的模型，或者在模型设置里打开图片识别"),
            ));
        }
        let raw: Vec<(String, Vec<u8>)> = input.images.into_iter().map(|i| (i.media_type, i.bytes)).collect();
        let images = soul_core::session::images::to_frame_images(&raw, |b| BASE64.encode(b))
            .map_err(|e| SoulError::invalid("INVALID_IMAGE", "images", e.0))?;
        self.spawn_turn_spec(&session_id, TurnSpec { text: Some(text), images, origin: Origin::User, observer, max_steps, prelude: None })
    }

    /// 正在跑的回合。
    pub fn active_turns(&self) -> Vec<TurnBrief> {
        let mut v: Vec<TurnBrief> = lock(&self.inner.turns).values().map(|t| t.brief()).collect();
        v.sort_by(|a, b| a.started_at.cmp(&b.started_at).then_with(|| a.turn_id.cmp(&b.turn_id)));
        v
    }

    /// 拿正在跑的回合的句柄（界面重建后用：先 `attach_observer`，再用它回答、审批、插话、取消）。
    pub fn turn_handle(&self, turn_id: String) -> Option<Arc<TurnHandle>> {
        lock(&self.inner.turns).get(&turn_id).cloned().map(TurnHandle::new)
    }

    /// 按回合 id 取消（通知上的「停止」用：界面可能已经不在，手里没有句柄）。幂等；没有这个回合返回 NotFound。
    pub fn cancel_turn(&self, turn_id: String) -> Result<(), SoulError> {
        self.inner.alive()?;
        match lock(&self.inner.turns).get(&turn_id) {
            Some(c) => {
                c.cancel();
                Ok(())
            }
            None => Err(SoulError::NotFound { what: format!("回合 {turn_id}") }),
        }
    }

    /// 换上新的 observer（转屏、从通知点回来）：先补发当前状态，再把挂起的 ask_user / 审批原样补发。
    pub fn attach_observer(&self, turn_id: String, observer: Arc<dyn TurnObserver>) -> Result<(), SoulError> {
        self.inner.alive()?;
        let core = lock(&self.inner.turns).get(&turn_id).cloned();
        match core {
            Some(c) => c.attach(observer),
            None => Err(SoulError::NotFound { what: format!("回合 {turn_id}") }),
        }
    }

    /// 中断的回合、发出后结果不明的请求（永不自动重发，等用户选）。
    pub fn pending_resolutions(&self) -> Vec<InterruptedTurn> {
        pending(&self.inner)
    }

    /// 用户选「续跑」或「放弃」。选续跑返回新的回合句柄（先挂一个空 observer，界面随后 `attach_observer`）。
    pub fn resolve_interrupted(&self, session_id: String, action: InterruptAction) -> Result<Option<Arc<TurnHandle>>, SoulError> {
        self.inner.alive()?;
        let inner = &self.inner;
        inner.writable()?;
        if !inner.sessions.exists(&session_id) {
            return Err(not_found(&session_id));
        }
        // 回合、S8、手动换气都算忙（换气期间记了「续跑」也跑不起来）
        crate::p5::busy(inner, &session_id)?;
        let r = match action {
            InterruptAction::Resume => {
                // 先确认能发，再记处理，免得记了「续跑」却跑不起来（按这个会话用的模型看）
                let ready = inner.llm.readiness_for(Some(&session_id));
                if !ready.ready {
                    return Err(SoulError::NotConfigured {
                        code: "PROVIDER_UNCONFIGURED".into(),
                        detail: ready.reason.unwrap_or_else(|| "当前供应商还没配好".into()),
                    });
                }
                Resolution::Resume
            }
            InterruptAction::Abandon => Resolution::Abandon,
        };
        let resolved = inner.agent.resolve(&session_id, r).map_err(io_err)?;
        invalidate_pending(inner);
        match (r, resolved) {
            (Resolution::Resume, Some(_)) => self.spawn_turn(&session_id, None, Origin::Resume, Arc::new(NoopObserver)).map(Some),
            _ => Ok(None),
        }
    }
}
