//! P4 的接口（DESIGN.md §5.3「续接」「收件箱」「自检、心跳、自主」）。薄桥：语义都在 soul-core 的
//! `heartbeat`、`autonomy`、`continuity`、`events`、`capabilities`、`doctor` 里。
//!
//! - 心跳 S1–S7 在引擎运行时上跑；S8 自主由 `AutonomyPeriodic` 触发，回合 origin = Autonomy（上限 L1，不挂前台服务），
//!   和用户回合按会话互斥；App 在前台时人在场，不动。
//! - 用户在不在只看运行时上报的活动时间（`note_user_activity`、用户发起的回合），持久化在 `hub/heartbeat/activity.json`。
//! - 宪章闸的模糊层用当前供应商（关掉思考、最多 16 个输出）；没配好就不传判官（需要判断的一律 ask）。
//!   模型工具 `soul_guard` 那一路一律接上判官，没配好时判官自己报 `LLM_UNCONFIGURED`（见 [`LlmJudge`]）。

use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use soul_core::events::charter::CharterJudge;
use soul_core::{autonomy, capabilities, continuity, doctor, events, heartbeat};
use soul_llm::body::ChatRequest;
use soul_llm::CallOpts;
use tokio_util::sync::CancellationToken;

use crate::engine::{Inner, SoulEngine};
use crate::error::SoulError;
use crate::providers::Llm;
use crate::types::*;

pub const PERIODIC_MINUTES: u32 = 360;
pub const FLEX_MINUTES: u32 = 60;
pub const AUTONOMY_PERIODIC_MINUTES: u32 = 30;
/// 活动时间落盘的最小间隔。
pub const ACTIVITY_PERSIST_MS: u64 = 60_000;

fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn io_err(e: impl std::fmt::Display) -> SoulError {
    SoulError::Io { detail: e.to_string() }
}

/// 宪章闸的模糊层：用当前供应商问一句。心跳的收件箱闸门和模型工具 `soul_guard`（经 `ToolEnv.charter_judge`）共用。
pub(crate) struct LlmJudge {
    pub llm: Arc<Llm>,
}

impl CharterJudge for LlmJudge {
    fn judge<'a>(&'a self, system: &'a str, text: &'a str) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        Box::pin(async move {
            // 没配好模型：不发请求，错误以 LLM_UNCONFIGURED 开头，soul_guard 据此按「没配判官」记（不算调用出错）。
            // 每次调用时现查，用户之后配好模型不用重开引擎
            let r = self.llm.readiness();
            if !r.ready {
                let why = r.reason.unwrap_or_else(|| "还没配好模型".into());
                return Err(format!("{}：{why}", soul_core::tools::charter::LLM_UNCONFIGURED_PREFIX));
            }
            let req = ChatRequest {
                messages: vec![json!({"role": "system", "content": system}), json!({"role": "user", "content": text})],
                ..Default::default()
            };
            let opts = CallOpts { reasoning_effort: Some("off".into()), max_tokens: Some(16), ..Default::default() };
            let cancel = CancellationToken::new();
            // 在回合里（soul_guard）发出的判官请求也记进用量；回合外（心跳）没有用量上下文，不记
            crate::usage::chat_logged(&self.llm, &req, &opts, &mut |_| {}, &cancel)
                .await
                .map(|r| r.text)
                .map_err(|e| soul_llm::error::safe_error_text(&e.to_string()))
        })
    }
}

/// 自主设置：读 `config/app.json` 的 `autonomy`（没有或坏了按默认），和模型工具 `soul_autonomy` 用同一个读法。
pub(crate) fn autonomy_settings_of(inner: &Inner) -> autonomy::Settings {
    autonomy::load_settings(&inner.paths)
}

fn activity_path(inner: &Inner) -> std::path::PathBuf {
    inner.paths.hub().join("heartbeat").join("activity.json")
}

pub(crate) fn load_activity(paths: &soul_core::paths::Paths) -> HashMap<String, u64> {
    fs::read(paths.hub().join("heartbeat").join("activity.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// 记一次用户活动（内存里立即生效；落盘每个会话最多一分钟一次）。
pub(crate) fn touch_activity(inner: &Inner, sid: &str) {
    let now = soul_core::session::frame::now_ms();
    let mut act = lock(&inner.activity);
    let prev = act.insert(sid.to_string(), now);
    if inner.writable().is_ok() && prev.is_none_or(|p| now.saturating_sub(p) >= ACTIVITY_PERSIST_MS) {
        let snapshot = act.clone();
        drop(act);
        if let Some(d) = activity_path(inner).parent() {
            let _ = fs::create_dir_all(d);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&snapshot) {
            let _ = soul_core::fsx::atomic_write(&activity_path(inner), &bytes);
        }
    }
}

/// 自主回合的通道：目标会话设了自己的模型就看它配没配好（FFI 17）。
fn readiness_channel(inner: &Inner, sid: Option<&str>) -> Result<(), String> {
    let r = inner.llm.readiness_for(sid);
    if r.ready { Ok(()) } else { Err(r.reason.unwrap_or_else(|| "当前供应商还没配好".into())) }
}

fn status_view(s: doctor::Status) -> CheckStatus {
    match s {
        doctor::Status::Ok => CheckStatus::Ok,
        doctor::Status::Warn => CheckStatus::Warn,
        doctor::Status::Error => CheckStatus::Error,
        doctor::Status::Pending => CheckStatus::Pending,
        doctor::Status::Info => CheckStatus::Info,
    }
}

fn inbox_view(e: events::InboxEntry) -> InboxItem {
    InboxItem {
        id: e.id,
        at: e.at,
        tier: e.tier,
        title: e.title,
        facts: e.facts,
        why: e.why,
        status: match e.status {
            events::InboxStatus::Pending => InboxStatus::Pending,
            events::InboxStatus::Seen => InboxStatus::Seen,
            events::InboxStatus::Replied => InboxStatus::Replied,
            events::InboxStatus::Blocked => InboxStatus::Blocked,
        },
        audit_deadline: e.audit_deadline,
        overdue: e.overdue,
        charter: (!e.charter.is_empty()).then_some(e.charter),
    }
}

fn continuity_view(a: Option<continuity::Arm>) -> ContinuityStatus {
    match a {
        None => ContinuityStatus { armed: false, mode: None, source_summary: None, chars: 0, armed_at: None, expires_at: None, remaining_sec: None, preview: None },
        Some(a) => {
            let remaining = a
                .expires_at
                .as_deref()
                .and_then(|e| chrono::DateTime::parse_from_rfc3339(e).ok())
                .map(|e| (e.timestamp_millis() - chrono::Local::now().timestamp_millis()).max(0) as u64 / 1000);
            ContinuityStatus {
                armed: true,
                chars: a.payload_text.chars().count() as u32,
                preview: Some(a.payload_text.chars().take(200).collect()),
                mode: Some(a.mode),
                source_summary: Some(a.source_summary),
                armed_at: Some(a.armed_at),
                expires_at: a.expires_at,
                remaining_sec: remaining,
            }
        }
    }
}

fn push_heartbeat(inner: &Inner, outcome: HeartbeatOutcome) {
    let ev = inner.events.clone();
    let unread = events::unread(&inner.paths);
    let ev2 = inner.events.clone();
    inner.dispatcher.post(move || {
        if let Err(e) = ev.on_heartbeat(outcome) {
            log::warn!("on_heartbeat 回调失败：{e}");
        }
        if let Err(e) = ev2.on_inbox_changed(unread) {
            log::warn!("on_inbox_changed 回调失败：{e}");
        }
    });
}

fn push_inbox(inner: &Inner) {
    let ev = inner.events.clone();
    let unread = events::unread(&inner.paths);
    inner.dispatcher.post(move || {
        if let Err(e) = ev.on_inbox_changed(unread) {
            log::warn!("on_inbox_changed 回调失败：{e}");
        }
    });
}

/// S8 占住目标会话；离开作用域（含 panic 展开）时放开，免得会话一直报 TURN_ACTIVE。
struct S8BusyGuard {
    inner: Arc<Inner>,
    sid: String,
}

impl Drop for S8BusyGuard {
    fn drop(&mut self) {
        lock(&self.inner.s8_busy).remove(&self.sid);
    }
}

async fn run_heartbeat(inner: Arc<Inner>, trigger: HeartbeatTrigger, deadline_ms: Option<u64>) -> HeartbeatOutcome {
    let skipped = |why: String| HeartbeatOutcome { run_id: None, ran: false, skipped: Some(why), resumed: false, steps: vec![], autonomy: None };
    if let Some(w) = &inner.whole_read_only {
        return skipped(format!("整体只读（{}），不跑心跳", w.reason));
    }
    let _serial = inner.heartbeat_lock.lock().await;
    let deadline = deadline_ms.map(Duration::from_millis);
    if trigger == HeartbeatTrigger::AutonomyPeriodic {
        let settings = autonomy_settings_of(&inner);
        if inner.visible.load(std::sync::atomic::Ordering::SeqCst) {
            return HeartbeatOutcome {
                autonomy: Some(AutonomyOutcome { acted: false, reason: "App 在前台，人在场，不动".into(), phase: "idle".into(), delivered: false }),
                ..skipped("App 在前台".into())
            };
        }
        let target = {
            let l = lock(&inner.ledger);
            autonomy::resolve_target(&settings, &inner.sessions, &l)
        };
        // 同一会话里回合不能重叠：用户回合正在跑、或者正在手动换气，就不动。
        // 查忙和登记都在 turns 锁里做（spawn_turn、compact_session 也是），三方不会同时放行。
        let cancel = CancellationToken::new();
        let _busy = match &target.session_id {
            Some(sid) => {
                let turns = lock(&inner.turns);
                let busy = turns.values().any(|t| &t.session_id == sid) || lock(&inner.compacting).contains(sid);
                if busy {
                    return HeartbeatOutcome {
                        autonomy: Some(AutonomyOutcome { acted: false, reason: "目标会话正有回合在跑或正在换气".into(), phase: "idle".into(), delivered: false }),
                        ..skipped("目标会话正忙".into())
                    };
                }
                lock(&inner.s8_busy).insert(sid.clone(), cancel.clone());
                drop(turns);
                Some(S8BusyGuard { inner: inner.clone(), sid: sid.clone() })
            }
            None => None,
        };
        let activity = lock(&inner.activity).clone();
        let now = soul_core::session::frame::now_ms();
        let local_hour = {
            use chrono::Timelike;
            chrono::Local::now().hour()
        };
        // S3 可能刚重装配过 SELF：自主回合也用最新的自我层和账本名
        inner.refresh_persona();
        let s8 = heartbeat::run_s8(
            &inner.agent,
            &inner.ledger,
            &settings,
            readiness_channel(&inner, target.session_id.as_deref()),
            |sid: &str| activity.get(sid).map(|t| now.saturating_sub(*t) as f64 / 60_000.0),
            now,
            local_hour,
            deadline,
            cancel,
        );
        // 用量记账（FFI 17）：自主回合发出的模型请求记在目标会话名下，发起方 Autonomy
        let ctx = crate::usage::RequestCtx::autonomy(&inner, target.session_id.as_deref().unwrap_or_default());
        // 自主回合也按目标会话的会话级模型发（FFI 17）
        let r = match target.session_id.clone() {
            Some(sid) => crate::usage::scope(ctx, crate::backend::in_session(sid, s8)).await,
            None => crate::usage::scope(ctx, s8).await,
        };
        // 占用由 _busy 在离开作用域时放开（含 panic 展开），这里不再手动移除
        drop(_busy);
        // T-36：自主回合里 soul_compact 登记的压缩，S8 放开占用以后照普通回合的规矩执行（否则要等下一个用户回合才被取走）
        if let Some(sid) = target.session_id.as_deref() {
            crate::turns::run_post_turn(&inner, sid).await;
        }
        lock(&inner.pending_cache).take();
        let out = match r {
            Ok(o) => HeartbeatOutcome {
                run_id: None,
                ran: o.acted,
                skipped: (!o.acted).then(|| o.reason.clone()),
                resumed: false,
                steps: vec![],
                autonomy: Some(AutonomyOutcome {
                    acted: o.acted,
                    reason: o.reason,
                    phase: match o.decision.phase {
                        autonomy::PhaseKind::Disabled => "disabled",
                        autonomy::PhaseKind::Unknown => "unknown",
                        autonomy::PhaseKind::Idle => "idle",
                        autonomy::PhaseKind::Autonomous => "autonomous",
                    }
                    .into(),
                    delivered: o.delivered,
                }),
            },
            Err(e) => skipped(format!("S8 落盘失败：{e}")),
        };
        push_heartbeat(&inner, out.clone());
        return out;
    }
    let judge = inner.llm.readiness().ready.then(|| LlmJudge { llm: inner.llm.clone() });
    let clock = heartbeat::SystemClock;
    let ctx = heartbeat::Ctx {
        paths: &inner.paths,
        sessions: &inner.sessions,
        ledger: &inner.ledger,
        judge: judge.as_ref().map(|j| j as &dyn CharterJudge),
        clock: &clock,
    };
    let core_trigger = match trigger {
        HeartbeatTrigger::ColdStart => heartbeat::Trigger::ColdStart,
        HeartbeatTrigger::Foreground => heartbeat::Trigger::Foreground,
        HeartbeatTrigger::Periodic => heartbeat::Trigger::Periodic,
        HeartbeatTrigger::Manual | HeartbeatTrigger::AutonomyPeriodic => heartbeat::Trigger::Manual,
    };
    let out = match heartbeat::beat(&ctx, core_trigger, deadline.map(|d| Instant::now() + d)).await {
        Ok(o) => HeartbeatOutcome {
            run_id: o.run_id,
            ran: o.ran,
            skipped: o.skipped,
            resumed: o.resumed,
            steps: o.steps.into_iter().map(|s| StepResult { step: s.step, status: status_view(s.status), ms: s.ms, note: s.note }).collect(),
            autonomy: None,
        },
        Err(e) => skipped(format!("心跳落盘失败：{e}")),
    };
    push_heartbeat(&inner, out.clone());
    out
}

#[uniffi::export(async_runtime = "tokio")]
impl SoulEngine {
    /// 跑一次心跳。周期任务只跑 S1–S7；`AutonomyPeriodic` 只跑 S8。到 `deadline_ms` 就停在步骤边界上。
    pub async fn heartbeat(&self, trigger: HeartbeatTrigger, deadline_ms: Option<u64>) -> HeartbeatOutcome {
        if self.inner.is_closed() {
            return HeartbeatOutcome { run_id: None, ran: false, skipped: Some("引擎已经关闭，不跑心跳".into()), resumed: false, steps: vec![], autonomy: None };
        }
        // 情绪的后台余韵（Echo Tick，MORPH Affect V4）：挂在心跳上，长时间没交互时把余热自然平复
        self.inner.agent.emotion_echo_tick();
        let inner = self.inner.clone();
        match self.inner.rt().spawn(run_heartbeat(inner, trigger, deadline_ms)).await {
            Ok(o) => o,
            Err(e) => HeartbeatOutcome { run_id: None, ran: false, skipped: Some(format!("心跳任务异常结束：{e}")), resumed: false, steps: vec![], autonomy: None },
        }
    }
}

#[uniffi::export]
impl SoulEngine {
    /// 运行时能力清单（照仓库 12 个 id，手机端追加 6 个；可用与否全部由探测结果推出）。
    pub fn capabilities(&self) -> CapabilityReport {
        let inner = &self.inner;
        let r = inner.llm.readiness();
        let platform = *lock(&inner.platform);
        // 连接电脑、记忆同步只读本地记录，不联网、不写盘
        let link = self.link_status();
        let probe = capabilities::Probe {
            desktop_paired: link.paired,
            desktop_needs_repair: link.needs_repair,
            memsync_mode: soul_core::memsync::load_state(&inner.paths).mode().to_string(),
            index_built: inner.paths.hub().join("index").join("meta.json").exists(),
            llm_ready: r.ready,
            llm_reason: r.reason.clone(),
            keyless: r.keyless,
            key_source: r.key_source.clone(),
            provider: r.provider.clone(),
            model: r.model.clone(),
            autonomy_enabled: autonomy_settings_of(inner).enabled,
            keystore_ok: inner.llm.doctor_inputs().0.unreadable.is_empty(),
            notifications_granted: platform.notifications_granted,
            foreground_service_ok: platform.foreground_service_ok,
            periodic_scheduled: platform.periodic_scheduled,
        };
        let rep = capabilities::report(&probe);
        CapabilityReport {
            items: rep
                .items
                .into_iter()
                .map(|c| Capability { id: c.id.into(), name: c.name.into(), needs: c.needs.into(), available: c.available, why: c.why })
                .collect(),
            llm: r,
        }
    }

    /// App 层探测到的平台事实（通知权限、前台服务、周期任务排期）。
    pub fn report_platform(&self, status: PlatformStatus) {
        *lock(&self.inner.platform) = status;
    }

    /// App 回到前台 / 退到后台（自主判定：前台时人在场）。
    pub fn set_app_visible(&self, visible: bool) {
        self.inner.visible.store(visible, std::sync::atomic::Ordering::SeqCst);
        // 远程灵魂（FFI 18）：切后台一阵子就断开，回前台重连（K1）
        if !self.inner.is_closed() {
            self.inner.remote.set_visible(visible, self.inner.rt());
        }
    }

    /// 用户在这个会话里有动作（自主判定「用户在不在」的唯一依据）。
    pub fn note_user_activity(&self, session_id: String) {
        // 引擎关了不再落活动时间（同一个数据根可能已经被新引擎打开）
        if !self.inner.is_closed() && self.inner.sessions.exists(&session_id) {
            touch_activity(&self.inner, &session_id);
        }
    }

    // —— 续接 ——

    pub fn continuity_arm(&self, arm: ContinuityArm) -> Result<ContinuityStatus, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let mode = match arm.mode {
            ContinuityMode::RecentTail => continuity::Mode::RecentTail,
            ContinuityMode::Session { session_id } => continuity::Mode::Session(session_id),
            ContinuityMode::Card => return Err(SoulError::invalid("CARD_NOT_YET", "mode", "认识卡续接在 P7（依赖语义召回）")),
        };
        let spec = continuity::ArmSpec { mode, rounds: arm.rounds, max_chars: arm.max_chars, ttl_minutes: arm.ttl_minutes, custom_text: arm.custom_text };
        match continuity::arm(&self.inner.paths, &self.inner.sessions, &spec, chrono::Local::now()) {
            Ok(a) => Ok(continuity_view(Some(a))),
            Err(continuity::ContinuityError::Invalid(m)) => Err(SoulError::invalid("CONTINUITY_INVALID", "arm", m)),
            Err(continuity::ContinuityError::Io(e)) => Err(io_err(e)),
        }
    }

    pub fn continuity_status(&self) -> ContinuityStatus {
        let now = chrono::Local::now();
        let a = if self.inner.writable().is_ok() {
            continuity::status(&self.inner.paths, now).ok().flatten()
        } else {
            fs::read(self.inner.paths.hub().join("continuity").join("arm.json")).ok().and_then(|b| serde_json::from_slice(&b).ok())
        };
        continuity_view(a)
    }

    pub fn continuity_disarm(&self) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        continuity::disarm(&self.inner.paths).map(|_| ()).map_err(io_err)
    }

    // —— 收件箱 ——

    pub fn inbox(&self, filter: InboxFilter) -> Vec<InboxItem> {
        events::inbox(&self.inner.paths, chrono::Local::now().fixed_offset())
            .into_iter()
            .filter(|e| filter.include_done || matches!(e.status, events::InboxStatus::Pending | events::InboxStatus::Blocked))
            .map(inbox_view)
            .collect()
    }

    pub fn inbox_ack(&self, item_id: String) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        if !events::ack(&self.inner.paths, &item_id).map_err(io_err)? {
            return Err(SoulError::NotFound { what: format!("收件箱 {item_id}") });
        }
        push_inbox(&self.inner);
        Ok(())
    }

    pub fn inbox_reply(&self, item_id: Option<String>, text: String) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        if text.trim().is_empty() {
            return Err(SoulError::invalid("EMPTY", "text", "回复不能为空"));
        }
        events::reply(&self.inner.paths, item_id.as_deref(), &text).map_err(io_err)?;
        push_inbox(&self.inner);
        Ok(())
    }

    // —— 诊断、心跳策略、自主设置 ——

    /// 诊断：先跑一遍快检，再把指定的检查项（不填就是全部不正常的）翻译成「说了什么 / 意味着什么 / 在哪 / 怎么修」。
    pub fn diagnose(&self, check_ids: Vec<String>) -> Vec<Diagnosis> {
        let (secrets, llm) = self.inner.llm.doctor_inputs();
        let ledger = lock(&self.inner.ledger);
        let mut ctx = doctor::Context::new(&self.inner.paths, Some(&ledger));
        ctx.secrets = Some(secrets);
        ctx.llm = Some(llm);
        if self.inner.whole_read_only.is_some() {
            ctx = ctx.read_only();
        }
        let report = doctor::run(&ctx, doctor::Mode::Fast);
        drop(ledger);
        let ledger_name = crate::appcfg::ledger_name(&self.inner);
        report
            .checks
            .iter()
            .filter(|c| if check_ids.is_empty() { matches!(c.status, doctor::Status::Warn | doctor::Status::Error) } else { check_ids.contains(&c.id) })
            .filter_map(doctor::diagnose)
            .map(|d| Diagnosis {
                // 账本那一项说人话时用用户起的名字（id 照旧是 mo）
                says: if d.check_id == "mo" { d.says.replacen("账本", &ledger_name, 1) } else { d.says },
                check_id: d.check_id,
                means: d.means,
                locations: d.locations,
                fix: d.fix,
                look_at: d.look_at,
            })
            .collect()
    }

    /// 给 WorkManager 排期用。
    pub fn heartbeat_policy(&self) -> HeartbeatPolicy {
        HeartbeatPolicy {
            periodic_minutes: PERIODIC_MINUTES,
            flex_minutes: FLEX_MINUTES,
            autonomy_enabled: autonomy_settings_of(&self.inner).enabled,
            autonomy_periodic_minutes: AUTONOMY_PERIODIC_MINUTES,
        }
    }

    pub fn autonomy_settings(&self) -> AutonomySettings {
        let s = autonomy_settings_of(&self.inner);
        AutonomySettings {
            enabled: s.enabled,
            idle_threshold_minutes: s.idle_threshold_minutes,
            warmup_minutes: s.warmup_minutes,
            max_runs_per_day: s.max_runs_per_day,
            quiet_hours: s.quiet_hours.map(|(start, end)| QuietHours { start, end }),
            target_session: s.target_session,
        }
    }

    pub fn set_autonomy(&self, settings: AutonomySettings) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        if let Some(q) = settings.quiet_hours
            && (q.start > 23 || q.end > 23)
        {
            return Err(SoulError::invalid("INVALID_QUIET_HOURS", "quietHours", "安静时段的小时要在 0–23"));
        }
        if let Some(t) = settings.target_session.as_deref().filter(|t| !t.trim().is_empty())
            && !self.inner.sessions.exists(t.trim())
        {
            return Err(SoulError::NotFound { what: format!("会话 {t}") });
        }
        let s = autonomy::Settings {
            enabled: settings.enabled,
            idle_threshold_minutes: settings.idle_threshold_minutes.clamp(1, 24 * 60),
            warmup_minutes: settings.warmup_minutes.min(24 * 60),
            max_runs_per_day: settings.max_runs_per_day.clamp(1, 96),
            quiet_hours: settings.quiet_hours.map(|q| (q.start, q.end)),
            target_session: settings.target_session.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()),
            ..Default::default()
        };
        let value = serde_json::to_value(&s).map_err(io_err)?;
        crate::appcfg::update(&self.inner, |app| app["autonomy"] = value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 没配好模型时判官不发请求，直接报 LLM_UNCONFIGURED（soul_guard 据此按「没配判官」记，不算调用出错）。
    #[test]
    fn judge_reports_unconfigured_without_request() {
        let d = tempfile::tempdir().unwrap();
        let paths = soul_core::paths::Paths::new(d.path().join("data"), d.path().join("cache")).unwrap();
        let cipher = crate::pull::memory_key_cipher(vec![7; 32]).unwrap();
        let llm = Arc::new(Llm::open(&paths, cipher, true).unwrap());
        assert!(!llm.readiness().ready, "默认供应商没填 key，不该就绪");
        let judge = LlmJudge { llm };
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let e = rt.block_on(judge.judge("系统", "正文")).unwrap_err();
        assert!(e.starts_with(soul_core::tools::charter::LLM_UNCONFIGURED_PREFIX), "{e}");
    }
}