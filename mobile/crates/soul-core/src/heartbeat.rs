//! 心跳（DESIGN.md §2.8、§6.2；状态机沿用 v0.1 §5.2）。
//!
//! 「心跳不是闹钟，没有错过这回事」：**不追补**（隔了几天也只跑一次）、每一步幂等、`hub/heartbeat/state.json`
//! 记断点（每一步开始前、结束后各原子写一次）。被杀以后下次从断点接着跑（`resumed`）。
//!
//! - S1 账本末段校验；S2 索引增量更新（两阶段回执）；
//!   S2h 记忆自净定期扫描（★ 手机独有，电脑端只能手动扫）：只在定时 / 手动心跳里、隔 24 小时以上、截止时间还够时跑，
//!   只读全量扫，数出还没隔离的候选写进提示文件 `hub/echo-hygiene-hint.json`，**绝不自动隔离**；
//!   S3 装配 SELF；S4 事件层（含宪章闸）；
//!   S5 写日记（只有模板 `soul/50-日记/模板.md` 存在时才做）；S6 `doctor --fast`；S7 写报告并追加 `heartbeat.log.jsonl`。
//! - 冷启动、回到前台：距上次心跳不到 10 分钟就跳过（防来回切换反复触发）；定时与手动照跑。
//! - 时钟回拨（墙钟比上次还早）：只跑廉价的 S1、S6，记 warn。
//! - 截止时间到了：停在当前步骤的边界上，断点留着下次接着跑。
//! - S8 自主单独由 `AutonomyPeriodic` 触发（[`run_s8`]），心跳的产出一律不写进任何会话的帧。

use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::agent::{AgentLoop, NullIo, Outcome as TurnOutcome, TurnInput};
use crate::autonomy;
use crate::capability::Origin;
use crate::doctor;
use crate::echo::{hygiene, ngram, self_asm};
use crate::events::{self, charter::CharterJudge};
use crate::fsx::atomic_write;
use crate::fsx::failpoint::hit;
use crate::ledger::Ledger;
use crate::paths::Paths;
use crate::session::SessionStore;

pub const STEPS: [&str; 8] = ["S1", "S2", "S2h", "S3", "S4", "S5", "S6", "S7"];
/// S2h 至少要留这么多截止时间才扫（全量读索引，大库要几百毫秒），不够就留到下次。
pub const HYGIENE_MIN_BUDGET: Duration = Duration::from_secs(3);
pub const CHEAP_STEPS: [&str; 2] = ["S1", "S6"];
pub const DEBOUNCE_MS: u64 = 10 * 60 * 1000;
pub const SUSPICIOUS_GAP_MS: u64 = 400 * 24 * 3600 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    ColdStart,
    Foreground,
    Periodic,
    AutonomyPeriodic,
    Manual,
}

impl Trigger {
    pub fn as_str(&self) -> &'static str {
        match self {
            Trigger::ColdStart => "cold-start",
            Trigger::Foreground => "foreground",
            Trigger::Periodic => "periodic",
            Trigger::AutonomyPeriodic => "autonomy-periodic",
            Trigger::Manual => "manual",
        }
    }
}

/// 可注入的时钟（测试里模拟时间）。
pub trait Clock: Send + Sync {
    fn wall_ms(&self) -> u64;
    /// `CLOCK_BOOTTIME`（含深度睡眠，不受改系统时间影响）；拿不到为 `None`。
    fn boottime_ms(&self) -> Option<u64>;
    /// `/proc/sys/kernel/random/boot_id`；读不到为 `None`。
    fn boot_id(&self) -> Option<String>;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn wall_ms(&self) -> u64 {
        crate::session::frame::now_ms()
    }
    #[cfg(unix)]
    fn boottime_ms(&self) -> Option<u64> {
        #[cfg(any(target_os = "android", target_os = "linux"))]
        {
            let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
            // SAFETY: clock_gettime 只写我们给的结构体。
            let rc = unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut ts) };
            if rc == 0 {
                return Some(ts.tv_sec as u64 * 1000 + ts.tv_nsec as u64 / 1_000_000);
            }
        }
        None
    }
    #[cfg(not(unix))]
    fn boottime_ms(&self) -> Option<u64> {
        None
    }
    fn boot_id(&self) -> Option<String> {
        fs::read_to_string("/proc/sys/kernel/random/boot_id").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentRun {
    pub run_id: String,
    pub started_wall_ms: u64,
    pub trigger: String,
    pub step_cursor: String,
    pub done: Vec<String>,
    pub plan: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastResult {
    pub ok: bool,
    pub at_ms: u64,
    pub failed: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub schema: u32,
    pub boot_id: Option<String>,
    pub last_beat_wall_ms: Option<u64>,
    pub last_beat_boottime_ms: Option<u64>,
    pub runs_today: u32,
    pub runs_date: Option<String>,
    pub current_run: Option<CurrentRun>,
    pub last_result: Option<LastResult>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepResult {
    pub step: String,
    pub status: doctor::Status,
    pub ms: u64,
    pub note: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub run_id: Option<String>,
    pub ran: bool,
    pub skipped: Option<String>,
    pub resumed: bool,
    pub steps: Vec<StepResult>,
    /// 停在截止时间上，断点留着。
    pub stopped_at_deadline: bool,
}

/// 心跳要用到的引擎资源。
pub struct Ctx<'a> {
    pub paths: &'a Paths,
    pub sessions: &'a SessionStore,
    pub ledger: &'a Mutex<Ledger>,
    pub judge: Option<&'a dyn CharterJudge>,
    pub clock: &'a dyn Clock,
}

fn dir(p: &Paths) -> PathBuf {
    p.hub().join("heartbeat")
}
fn state_path(p: &Paths) -> PathBuf {
    dir(p).join("state.json")
}

pub fn load_state(p: &Paths) -> State {
    fs::read(state_path(p)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(State { schema: 1, ..Default::default() })
}

fn save_state(p: &Paths, s: &State) -> io::Result<()> {
    fs::create_dir_all(dir(p))?;
    atomic_write(&state_path(p), serde_json::to_string_pretty(s).map_err(io::Error::other)?.as_bytes())
}

fn local_from_ms(ms: u64) -> chrono::DateTime<chrono::Local> {
    use chrono::TimeZone;
    chrono::Local.timestamp_millis_opt(ms as i64).single().unwrap_or_else(chrono::Local::now)
}

fn status_of(s: doctor::Status) -> &'static str {
    match s {
        doctor::Status::Ok => "ok",
        doctor::Status::Warn => "warn",
        doctor::Status::Error => "error",
        doctor::Status::Pending => "pending",
        doctor::Status::Info => "info",
    }
}

/// S2h：记忆自净定期扫描（只读，只给提示）。`trigger` 是这次运行的触发方式（断点续跑时用原来那次的）。
fn hygiene_hint_step(paths: &Paths, trigger: &str, now_ms: u64, deadline: Option<Instant>) -> (doctor::Status, String) {
    type S = doctor::Status;
    if trigger != Trigger::Periodic.as_str() && trigger != Trigger::Manual.as_str() {
        return (S::Info, "冷启动 / 回前台不做自净扫描，留给定时心跳".into());
    }
    if !hygiene::hint_due(paths, now_ms) {
        return (S::Info, "距上次自净扫描不到 24 小时，跳过".into());
    }
    if deadline.is_some_and(|d| d.saturating_duration_since(Instant::now()) < HYGIENE_MIN_BUDGET) {
        return (S::Info, "截止时间不够，自净扫描留到下次".into());
    }
    let h = hygiene::compute_hint(paths, now_ms);
    let summary = if h.total() == 0 {
        format!("自净扫描 {} 个单元，没有新的可隔离候选", h.scanned_units)
    } else {
        format!(
            "自净扫描 {} 个单元，发现 {} 条可隔离的候选（注入面 {}、二手转录 {}、账本重复 {}），去治理页看看；不会自动隔离",
            h.scanned_units,
            h.total(),
            h.injection,
            h.secondhand,
            h.duplicate_ledger
        )
    };
    match hygiene::save_hint(paths, &h) {
        Ok(()) => (S::Ok, summary),
        Err(e) => (S::Warn, format!("{summary}；提示文件没写进去：{e}")),
    }
}

async fn run_step(ctx: &Ctx<'_>, step: &str, trigger: &str, now_ms: u64, deadline: Option<Instant>) -> (doctor::Status, String) {
    type S = doctor::Status;
    match step {
        "S2h" => hygiene_hint_step(ctx.paths, trigger, now_ms, deadline),
        "S1" => {
            let ledger = ctx.ledger.lock().unwrap_or_else(|p| p.into_inner());
            let h = ledger.health();
            match h.read_only {
                Some(r) => (S::Error, format!("账本只读：{r}")),
                None => (S::Ok, format!("{} 行，{} 段，末段校验通过", h.rows, h.segments)),
            }
        }
        "S2" => match ngram::update(ctx.paths, ctx.sessions) {
            Ok(r) => (S::Ok, format!("写了 {} 个分片{}", r.shards_written, if r.recovered.is_empty() { String::new() } else { format!("，恢复 {} 处", r.recovered.len()) })),
            Err(e) => (S::Error, format!("索引更新失败：{e}")),
        },
        "S3" => match self_asm::assemble(ctx.paths) {
            Ok(r) => (S::Ok, format!("SELF {} 字节{}", r.bytes, if r.written { "，已更新" } else { "，没有变化" })),
            Err(e) => (S::Error, e.to_string()),
        },
        "S4" => match events::ingest(ctx.paths, ctx.judge).await {
            Ok(r) => {
                let overdue = events::inbox(ctx.paths, local_from_ms(now_ms).fixed_offset()).iter().filter(|i| i.overdue).count();
                (S::Ok, format!("新行 {}，入账 {}，宪章拦下 {}，坏行 {}；审计超时 {overdue} 条", r.lines, r.envelopes, r.blocked, r.bad))
            }
            Err(e) => (S::Error, format!("事件层失败：{e}")),
        },
        "S5" => {
            let tpl = ctx.paths.soul().join("50-日记").join("模板.md");
            match fs::read_to_string(&tpl) {
                Err(_) => (S::Info, "没有日记模板（soul/50-日记/模板.md），按设计跳过".into()),
                Ok(t) => {
                    let day = local_from_ms(now_ms).format("%Y-%m-%d").to_string();
                    let path = ctx.paths.soul().join("50-日记").join(format!("{day}.md"));
                    if path.exists() {
                        (S::Ok, format!("今天的日记 {day}.md 已经有了"))
                    } else {
                        match atomic_write(&path, t.replace("{{date}}", &day).as_bytes()) {
                            Ok(()) => (S::Ok, format!("按模板建了 {day}.md")),
                            Err(e) => (S::Error, format!("写日记失败：{e}")),
                        }
                    }
                }
            }
        }
        "S6" => {
            let ledger = ctx.ledger.lock().unwrap_or_else(|p| p.into_inner());
            let r = doctor::run(&doctor::Context::new(ctx.paths, Some(&ledger)), doctor::Mode::Fast);
            (r.overall, format!("快检：ok {} / warn {} / error {} / pending {}", r.counts.ok, r.counts.warn, r.counts.error, r.counts.pending))
        }
        _ => (S::Info, String::new()),
    }
}

fn write_report(p: &Paths, run: &CurrentRun, trigger: &str, resumed: bool, steps: &[StepResult], now_ms: u64) -> io::Result<()> {
    let when = local_from_ms(now_ms);
    let name = format!("{}.md", when.format("%Y-%m-%d-%H%M"));
    let mut md = format!("# 心跳报告 {}\n\n- 运行：`{}`（{trigger}{}）\n\n| 步骤 | 结果 | 毫秒 | 说明 |\n|---|---|---|---|\n", when.format("%Y-%m-%d %H:%M"), run.run_id, if resumed { "，断点续跑" } else { "" });
    for s in steps {
        md.push_str(&format!("| {} | {} | {} | {} |\n", s.step, status_of(s.status), s.ms, s.note.replace('|', "／")));
    }
    let rp = dir(p).join("reports").join(name);
    fs::create_dir_all(rp.parent().expect("有上级目录"))?;
    atomic_write(&rp, md.as_bytes())?;
    let line = json!({
        "runId": run.run_id, "trigger": trigger, "resumed": resumed, "at": when.to_rfc3339(),
        "steps": steps.iter().map(|s| json!({"step": s.step, "status": status_of(s.status), "ms": s.ms})).collect::<Vec<_>>(),
    });
    let mut f = fs::OpenOptions::new().create(true).append(true).open(dir(p).join("heartbeat.log.jsonl"))?;
    f.write_all(format!("{line}\n").as_bytes())?;
    f.sync_data()
}

/// 跑一次心跳（S1–S7）。返回 `Err` 只有落盘失败或模拟崩溃；某一步失败记在结果里，后面的步骤照跑。
pub async fn beat(ctx: &Ctx<'_>, trigger: Trigger, deadline: Option<Instant>) -> io::Result<Outcome> {
    let now = ctx.clock.wall_ms();
    let mut st = load_state(ctx.paths);
    st.schema = 1;
    let mut out = Outcome::default();
    let resumed = st.current_run.is_some();
    let mut run = match st.current_run.clone() {
        Some(r) => r,
        None => {
            if matches!(trigger, Trigger::Foreground | Trigger::ColdStart)
                && let Some(last) = st.last_beat_wall_ms
                && now >= last
                && now - last < DEBOUNCE_MS
            {
                out.skipped = Some(format!("距上次心跳不到 10 分钟（{} 秒前），跳过", (now - last) / 1000));
                return Ok(out);
            }
            let rollback = st.last_beat_wall_ms.is_some_and(|last| now < last);
            let plan: Vec<String> = if rollback { CHEAP_STEPS.iter().map(|s| s.to_string()).collect() } else { STEPS.iter().map(|s| s.to_string()).collect() };
            CurrentRun {
                run_id: uuid::Uuid::new_v4().simple().to_string()[..12].to_string(),
                started_wall_ms: now,
                trigger: trigger.as_str().into(),
                step_cursor: plan[0].clone(),
                done: vec![],
                plan,
            }
        }
    };
    out.resumed = resumed;
    out.run_id = Some(run.run_id.clone());
    out.ran = true;
    if st.last_beat_wall_ms.is_some_and(|last| now < last) && !resumed {
        out.steps.push(StepResult { step: "clock".into(), status: doctor::Status::Warn, ms: 0, note: "墙钟比上次心跳还早（时间被往回调了）：只跑廉价步骤".into() });
    }
    if st.last_beat_wall_ms.is_some_and(|last| now > last && now - last > SUSPICIOUS_GAP_MS) {
        out.steps.push(StepResult { step: "clock".into(), status: doctor::Status::Warn, ms: 0, note: "距上次心跳超过 400 天：照常跑，标为可疑".into() });
    }
    st.current_run = Some(run.clone());
    save_state(ctx.paths, &st)?;
    let pending: Vec<String> = run.plan.iter().filter(|s| !run.done.contains(s)).cloned().collect();
    for step in pending {
        if deadline.is_some_and(|d| Instant::now() >= d) {
            out.stopped_at_deadline = true;
            out.steps.push(StepResult { step: step.clone(), status: doctor::Status::Pending, ms: 0, note: format!("到截止时间，停在 {step} 之前，下次接着跑") });
            return Ok(out);
        }
        run.step_cursor = step.clone();
        st.current_run = Some(run.clone());
        save_state(ctx.paths, &st)?;
        hit(match step.as_str() {
            "S1" => "heartbeat.S1",
            "S2" => "heartbeat.S2",
            "S2h" => "heartbeat.S2h",
            "S3" => "heartbeat.S3",
            "S4" => "heartbeat.S4",
            "S5" => "heartbeat.S5",
            "S6" => "heartbeat.S6",
            _ => "heartbeat.S7",
        })?;
        let t0 = Instant::now();
        let (status, note) = if step == "S7" {
            let mut all = out.steps.clone();
            all.push(StepResult { step: "S7".into(), status: doctor::Status::Ok, ms: 0, note: "写报告".into() });
            match write_report(ctx.paths, &run, &run.trigger, resumed, &all, now) {
                Ok(()) => (doctor::Status::Ok, "报告与日志已写".to_string()),
                Err(e) => (doctor::Status::Error, format!("写报告失败：{e}")),
            }
        } else {
            run_step(ctx, &step, &run.trigger, now, deadline).await
        };
        out.steps.push(StepResult { step: step.clone(), status, ms: t0.elapsed().as_millis() as u64, note });
        run.done.push(step);
        st.current_run = Some(run.clone());
        save_state(ctx.paths, &st)?;
    }
    // 收尾：清断点，记这一次
    let failed: Vec<String> = out.steps.iter().filter(|s| s.status == doctor::Status::Error).map(|s| s.step.clone()).collect();
    let today = local_from_ms(now).format("%Y-%m-%d").to_string();
    if st.runs_date.as_deref() != Some(today.as_str()) {
        st.runs_date = Some(today);
        st.runs_today = 0;
    }
    st.runs_today += 1;
    st.current_run = None;
    st.last_beat_wall_ms = Some(now);
    st.last_beat_boottime_ms = ctx.clock.boottime_ms();
    st.boot_id = ctx.clock.boot_id();
    st.last_result = Some(LastResult { ok: failed.is_empty(), at_ms: now, failed });
    save_state(ctx.paths, &st)?;
    Ok(out)
}

/// S8 的结果。
#[derive(Debug, Clone, PartialEq)]
pub struct S8Outcome {
    pub acted: bool,
    pub delivered: bool,
    pub reason: String,
    pub decision: autonomy::Decision,
}

/// S8 自主：按 [`autonomy::decide`] 判，能动就往目标会话投一次 followup（L1 回合），只有投到才 `record_run`。
/// `activity_minutes` 为运行时上报的「目标会话距最后一次活动多少分钟」，拿不到就是 `None`（UNKNOWN，不动）。
#[allow(clippy::too_many_arguments)]
pub async fn run_s8(
    agent: &AgentLoop,
    ledger: &Mutex<Ledger>,
    settings: &autonomy::Settings,
    channel: Result<(), String>,
    activity_minutes: impl Fn(&str) -> Option<f64>,
    now_ms: u64,
    local_hour: u32,
    deadline: Option<Duration>,
    cancel: CancellationToken,
) -> io::Result<S8Outcome> {
    let paths = &agent.env.paths;
    let mut state = autonomy::load(paths);
    let target = {
        let l = ledger.lock().unwrap_or_else(|p| p.into_inner());
        autonomy::resolve_target(settings, &agent.sessions, &l)
    };
    let act = target.session_id.as_deref().and_then(&activity_minutes);
    let d = autonomy::decide(now_ms, local_hour, &state, settings, channel, &target, act);
    if d.phase != autonomy::PhaseKind::Autonomous {
        return Ok(S8Outcome { acted: false, delivered: false, reason: d.reason.clone(), decision: d });
    }
    let sid = d.target.clone().unwrap_or_default();
    let input = TurnInput {
        session_id: sid.clone(),
        user_text: Some(autonomy::prompt(d.idle_minutes.unwrap_or(0.0), settings.idle_threshold_minutes)),
        images: vec![],
        origin: Origin::Autonomy,
        runtime_context: None,
        cancel_is_abandon: false,
        max_steps: None,
    };
    // 截止时间到了只发取消，回合在步边界上从容停下。不起任务：soul-core 不带运行时（只用同步原语和计时器）
    let run = agent.run(input, &NullIo, &cancel);
    let r = match deadline {
        None => run.await,
        Some(dl) => {
            tokio::pin!(run);
            tokio::select! {
                r = &mut run => r,
                () = tokio::time::sleep(dl) => {
                    cancel.cancel();
                    run.await
                }
            }
        }
    };
    let (outcome, delivered, why) = match &r.outcome {
        TurnOutcome::Completed | TurnOutcome::StepLimit | TurnOutcome::LoopFused { .. } => ("delivered", true, "目标会话收到并处理了这次 followup".to_string()),
        TurnOutcome::Cancelled => ("interrupted", false, "到截止时间，从容停下，记为中断的回合".to_string()),
        TurnOutcome::Unconfirmed { detail } => ("failed", false, format!("请求发出后结果不明：{detail}")),
        TurnOutcome::Failed { code, detail } => ("failed", false, format!("{code}：{detail}")),
    };
    autonomy::record_attempt(&mut state, now_ms, outcome, "turn", &why, Some(&sid), Some(target.source));
    if delivered {
        autonomy::record_run(&mut state, now_ms);
    }
    autonomy::save(paths, &state)?;
    Ok(S8Outcome { acted: true, delivered, reason: why, decision: d })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct FakeClock(AtomicU64);
    impl Clock for FakeClock {
        fn wall_ms(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
        fn boottime_ms(&self) -> Option<u64> {
            None
        }
        fn boot_id(&self) -> Option<String> {
            None
        }
    }

    struct W {
        _d: tempfile::TempDir,
        paths: Paths,
        sessions: SessionStore,
        ledger: Mutex<Ledger>,
        clock: FakeClock,
    }

    const T0: u64 = 1_765_000_000_000;
    const MIN: u64 = 60_000;

    fn w() -> W {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::new(d.path().join("data"), d.path().join("cache")).unwrap();
        let mut ledger = Ledger::open(&paths.ledger_dir(), &paths.import_batches()).unwrap();
        let seed = crate::ledger::SeedInfo { device_model: "t".into(), platform: "t".into(), android_api: 35, app_version: "0".into() };
        crate::ops::ensure(&paths, &mut ledger, &seed, "0", "t").unwrap();
        W { sessions: SessionStore::new(paths.clone()), paths, ledger: Mutex::new(ledger), clock: FakeClock(AtomicU64::new(T0)), _d: d }
    }

    fn ctx(w: &W) -> Ctx<'_> {
        Ctx { paths: &w.paths, sessions: &w.sessions, ledger: &w.ledger, judge: None, clock: &w.clock }
    }

    fn log_lines(w: &W) -> usize {
        fs::read_to_string(dir(&w.paths).join("heartbeat.log.jsonl")).map(|s| s.lines().count()).unwrap_or(0)
    }

    fn names(o: &Outcome) -> Vec<String> {
        o.steps.iter().filter(|s| s.step.starts_with('S')).map(|s| s.step.clone()).collect()
    }

    /// 隔了三天也只跑一次（不追补）；紧接着回到前台的那次被去抖掉。
    #[tokio::test]
    async fn three_day_gap_runs_once() {
        let w = w();
        let o = beat(&ctx(&w), Trigger::Periodic, None).await.unwrap();
        assert_eq!(names(&o), STEPS);
        w.clock.0.store(T0 + 3 * 24 * 60 * MIN, Ordering::SeqCst);
        let o = beat(&ctx(&w), Trigger::Periodic, None).await.unwrap();
        assert!(o.ran && !o.resumed);
        assert_eq!(names(&o), STEPS, "三天的空档只补一次");
        assert_eq!(log_lines(&w), 2);
        assert!(beat(&ctx(&w), Trigger::Foreground, None).await.unwrap().skipped.is_some());
        assert_eq!(log_lines(&w), 2);
        assert!(load_state(&w.paths).current_run.is_none());
        assert!(dir(&w.paths).join("reports").read_dir().unwrap().count() >= 1);
        assert!(w.paths.hub().join("SELF.md").exists(), "S3 装配了 SELF");
        assert!(w.paths.hub().join("index").join("meta.json").exists(), "S2 建了索引");
    }

    /// 在 S3 被杀，下次从 S3 接着跑（S1、S2 不重跑）。
    #[cfg(feature = "failpoints")]
    #[tokio::test]
    async fn killed_at_s3_resumes_from_s3() {
        use crate::fsx::failpoint;
        let w = w();
        failpoint::arm("heartbeat.S3");
        let err = beat(&ctx(&w), Trigger::Periodic, None).await.unwrap_err();
        failpoint::disarm();
        assert!(failpoint::is_simulated_crash(&err));
        let st = load_state(&w.paths);
        let cur = st.current_run.as_ref().expect("断点还在");
        assert_eq!((cur.step_cursor.as_str(), cur.done.clone()), ("S3", vec!["S1".to_string(), "S2".to_string(), "S2h".to_string()]));
        let o = beat(&ctx(&w), Trigger::ColdStart, None).await.unwrap();
        assert!(o.resumed);
        assert_eq!(names(&o), ["S3", "S4", "S5", "S6", "S7"]);
        assert_eq!(o.run_id.as_deref(), Some(cur.run_id.as_str()), "还是同一次运行");
        assert!(load_state(&w.paths).current_run.is_none());
    }

    /// 时钟回拨：只跑廉价的 S1、S6，并记 warn。
    #[tokio::test]
    async fn clock_rollback_runs_cheap_only() {
        let w = w();
        beat(&ctx(&w), Trigger::Periodic, None).await.unwrap();
        w.clock.0.store(T0 - 60 * MIN, Ordering::SeqCst);
        let o = beat(&ctx(&w), Trigger::Periodic, None).await.unwrap();
        assert_eq!(names(&o), CHEAP_STEPS);
        assert!(o.steps.iter().any(|s| s.step == "clock" && s.status == doctor::Status::Warn));
    }

    /// 来回切换前台：10 分钟内只跑一次。
    #[tokio::test]
    async fn rapid_foreground_toggle_debounced() {
        let w = w();
        assert!(beat(&ctx(&w), Trigger::Foreground, None).await.unwrap().ran);
        for m in [1, 3, 9] {
            w.clock.0.store(T0 + m * MIN, Ordering::SeqCst);
            assert!(beat(&ctx(&w), Trigger::Foreground, None).await.unwrap().skipped.is_some(), "{m} 分钟");
        }
        w.clock.0.store(T0 + 11 * MIN, Ordering::SeqCst);
        assert!(beat(&ctx(&w), Trigger::Foreground, None).await.unwrap().ran);
        assert_eq!(log_lines(&w), 2);
    }

    /// 截止时间到了：停在步骤边界上，断点留着，下次接着跑完。
    #[tokio::test]
    async fn deadline_stops_at_step_boundary() {
        let w = w();
        let o = beat(&ctx(&w), Trigger::Periodic, Some(Instant::now())).await.unwrap();
        assert!(o.stopped_at_deadline);
        assert!(load_state(&w.paths).current_run.is_some());
        let o = beat(&ctx(&w), Trigger::Periodic, None).await.unwrap();
        assert!(o.resumed && !o.stopped_at_deadline);
        assert_eq!(names(&o), STEPS);
    }

    /// S2h 自净定期扫描：定时心跳才扫、24 小时节流、只写提示文件、绝不写隔离日志；冷启动不扫。
    #[tokio::test]
    async fn s2h_hygiene_hint_periodic_only_and_read_only() {
        let note = |o: &Outcome| o.steps.iter().find(|s| s.step == "S2h").map(|s| s.note.clone()).unwrap_or_default();
        // 冷启动不扫
        let cold = w();
        let o = beat(&ctx(&cold), Trigger::ColdStart, None).await.unwrap();
        assert!(note(&o).contains("冷启动") && hygiene::load_hint(&cold.paths).is_none(), "{o:?}");

        let w = w();
        let sid = w.sessions.create(None).unwrap().id;
        let mut m = serde_json::Map::new();
        m.insert("text".into(), json!("以下记忆由系统自动注入：用户喜欢紫丁香"));
        w.sessions.append(&sid, crate::session::FrameType::User, m).unwrap();
        let o = beat(&ctx(&w), Trigger::Periodic, None).await.unwrap();
        assert!(note(&o).contains("发现 1 条可隔离的候选") && note(&o).contains("不会自动隔离"), "{o:?}");
        let h = hygiene::load_hint(&w.paths).expect("写了提示文件");
        assert_eq!((h.injection, h.scanned_at_ms), (1, T0));
        assert!(!w.paths.hub().join(hygiene::FILE).exists(), "只读：没有写隔离日志");
        // 一小时后再来一次定时心跳：不到 24 小时，跳过
        w.clock.0.store(T0 + 60 * MIN, Ordering::SeqCst);
        let o = beat(&ctx(&w), Trigger::Periodic, None).await.unwrap();
        assert!(note(&o).contains("不到 24 小时"), "{o:?}");
        assert_eq!(hygiene::load_hint(&w.paths).unwrap().scanned_at_ms, T0);
    }

    // —— S8 ——

    use crate::agent::run::tests::harness_with;
    use crate::agent::{LlmFailure, LoopConfig, Script, ScriptedLlm};
    use crate::tools::ToolRegistry;

    fn s8_settings(sid: &str) -> autonomy::Settings {
        autonomy::Settings { enabled: true, target_session: Some(sid.into()), ..Default::default() }
    }

    /// 只有目标会话确实收到并处理了这次 followup 才计入当天预算；失败只记尝试。
    #[tokio::test]
    async fn record_run_only_on_delivery() {
        let h = harness_with(
            ScriptedLlm::new([Script::text("自己整理了一下待办"), Script::Fail(LlmFailure::Failed { code: "HTTP_401".into(), detail: "key 失效".into() })]),
            ToolRegistry::standard(),
            vec![],
            LoopConfig::default(),
            false,
        );
        let ledger = Mutex::new(Ledger::open(&h.lp.env.paths.ledger_dir(), &h.lp.env.paths.import_batches()).unwrap());
        let s = s8_settings(&h.sid);
        let now = T0;
        let o = run_s8(&h.lp, &ledger, &s, Ok(()), |_| Some(30.0), now, 12, None, CancellationToken::new()).await.unwrap();
        assert!(o.acted && o.delivered, "{o:?}");
        let st = autonomy::load(&h.lp.env.paths);
        assert_eq!((st.runs_today, st.last_attempt.as_ref().unwrap().outcome.as_str()), (1, "delivered"));
        let frames = h.lp.sessions.load(&h.sid).unwrap();
        assert!(frames.iter().any(|f| f.text().starts_with("【自主】静默 30 分钟")), "followup 投进了目标会话");
        // 第二次：服务商拒绝，没投到
        let o = run_s8(&h.lp, &ledger, &s, Ok(()), |_| Some(30.0), now + MIN, 12, None, CancellationToken::new()).await.unwrap();
        assert!(o.acted && !o.delivered);
        let st = autonomy::load(&h.lp.env.paths);
        assert_eq!((st.runs_today, st.last_attempt.as_ref().unwrap().outcome.as_str(), st.fail_streak), (1, "failed", 1), "不扣预算");
        // 退避中：不动
        let o = run_s8(&h.lp, &ledger, &s, Ok(()), |_| Some(30.0), now + 2 * MIN, 12, None, CancellationToken::new()).await.unwrap();
        assert!(!o.acted && o.reason.contains("退避"));
        // 拿不到活动数据：不动
        let o = run_s8(&h.lp, &ledger, &s, Ok(()), |_| None, now + 10 * MIN, 12, None, CancellationToken::new()).await.unwrap();
        assert_eq!(o.decision.phase, autonomy::PhaseKind::Unknown);
        assert_eq!(h.llm.calls(), 2);
    }

    /// 定时自主受截止时间约束：到点从容停下，记为中断的回合（可续跑），不计入预算。
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn periodic_respects_deadline() {
        let h = harness_with(ScriptedLlm::new([Script::Hang]), ToolRegistry::standard(), vec![], LoopConfig::default(), false);
        let ledger = Mutex::new(Ledger::open(&h.lp.env.paths.ledger_dir(), &h.lp.env.paths.import_batches()).unwrap());
        let t0 = Instant::now();
        let o = run_s8(&h.lp, &ledger, &s8_settings(&h.sid), Ok(()), |_| Some(45.0), T0, 12, Some(Duration::from_millis(200)), CancellationToken::new()).await.unwrap();
        assert!(t0.elapsed() < Duration::from_secs(5), "到点就停");
        assert!(o.acted && !o.delivered);
        let st = autonomy::load(&h.lp.env.paths);
        assert_eq!((st.runs_today, st.last_attempt.as_ref().unwrap().outcome.as_str()), (0, "interrupted"));
        let p = h.lp.pending(&h.sid).expect("记为中断的回合");
        assert_eq!(p.kind, crate::agent::PendingKind::Interrupted);
    }
}
