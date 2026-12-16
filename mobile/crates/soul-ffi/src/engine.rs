//! 引擎对象（DESIGN.md §5.3）。已实现：P0 的 `open`、`info`、调试接口；P1 的账本、骨架、快检；
//! P2 的供应商与密钥。
//!
//! 调试接口在所有构建里都存在，但由运行期开关 `EngineConfig.debug_tools` 控制：为 false 时一律拒绝。
//! 这样 debug 和 release 的 .so 导出同一套接口，生成的 Kotlin 绑定也一致（§5.7）。

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use soul_core::agent::{AgentLoop, ContextSample, SystemPrompt};
use soul_core::capability::TicketGate;
use soul_core::ledger::{AppendRequest, Ledger, LedgerEntry, SeedInfo};
use soul_core::session::SessionStore;
use soul_core::tools::{ToolEnv, ToolRegistry};
use soul_core::{clock, doctor, fsx, ops, paths::Paths};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::callbacks::{EngineEvents, SecretCipher, TurnObserver};
use crate::dispatch::Dispatcher;
use crate::error::{SendPhase, SoulError};
use crate::providers::Llm;
use crate::turn::{TurnCore, TurnHandle};
use crate::types::*;

/// Keystore 里的密钥别名（§6.5）。
pub const CIPHER_ALIAS: &str = "agentsoul.secret.v1";
/// tokio 运行时的工作线程数。
pub const RT_WORKERS: usize = 2;
/// P0 演示回合逐字推出的文本。
pub const DEMO_TEXT: &str = "你好，灵魂。这是一段来自 Rust 核心的流式输出：它在 tokio 任务里逐字产生，\
按「满 50 毫秒或满 64 个字」合并成批，经 UniFFI 回调在 soul-ui-dispatch 线程上按顺序推给 Kotlin，\
再归约进 Compose 的状态。";
/// 演示回合每个字之间的间隔。
pub const DEMO_CHAR_INTERVAL: Duration = Duration::from_millis(15);
/// 演示回合的会话 id（格式同仓库：`s_` 加 16 位十六进制）。
pub const DEMO_SESSION_ID: &str = "s_0000000000000000";
/// 调试压力写入用的写入者身份。
pub const DEBUG_ACTOR: &str = "00000000-0000-4000-8000-0000000000dd";
/// 一页账本最多多少条。
pub const LEDGER_PAGE_MAX: u32 = 500;

/// 当前进程里已经打开的数据根，防止同一个数据根被打开两次。
static OPEN_ROOTS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

pub(crate) struct Inner {
    pub(crate) config: EngineConfig,
    pub(crate) paths: Paths,
    /// 引擎自己的 tokio 运行时。`shutdown`（FFI 17）要在 `&self` 上关掉它，所以放在锁里；平时经 `handle` 用。
    runtime: Mutex<Option<tokio::runtime::Runtime>>,
    handle: tokio::runtime::Handle,
    cipher: Arc<dyn SecretCipher>,
    pub(crate) events: Arc<dyn EngineEvents>,
    pub(crate) dispatcher: Dispatcher,
    /// 单写锁。`shutdown` 返回前放掉（同一个数据根要能马上再打开），所以也放在锁里。
    writer_lock: Mutex<Option<fsx::SingleWriterLock>>,
    /// 已经 `shutdown`（FFI 17）：之后除 `shutdown` 以外、会报错的调用一律报 `Busy(ENGINE_CLOSED)`。
    closed: AtomicBool,
    /// 整体只读（拿不到单写锁）。
    pub(crate) whole_read_only: Option<ReadOnlyState>,
    pub(crate) ledger: Arc<Mutex<Ledger>>,
    bootstrap: BootstrapReport,
    pub(crate) turn_counter: AtomicU64,
    pub(crate) llm: Arc<Llm>,
    // —— P3 ——
    pub(crate) sessions: Arc<SessionStore>,
    /// 归档区（P5）。
    pub(crate) archive: Arc<SessionStore>,
    pub(crate) tickets: Arc<Mutex<TicketGate>>,
    pub(crate) agent: Arc<AgentLoop>,
    /// 正在跑的回合：回合 id → 核心。回合结束时先移出，再推 on_finished。
    pub(crate) turns: Arc<Mutex<HashMap<String, Arc<TurnCore>>>>,
    /// 每个会话最近一次请求的上下文统计（只在内存里）。
    pub(crate) samples: Arc<Mutex<HashMap<String, ContextSample>>>,
    /// 待处理的「续跑 / 放弃」缓存；回合结束、处理、新建会话时作废。
    pub(crate) pending_cache: Arc<Mutex<Option<Vec<InterruptedTurn>>>>,
    // —— P4 ——
    /// App 在前台（人在场）。
    pub(crate) visible: std::sync::atomic::AtomicBool,
    /// 每个会话最后一次用户活动（毫秒）。
    pub(crate) activity: Mutex<HashMap<String, u64>>,
    pub(crate) platform: Mutex<PlatformStatus>,
    /// S8 自主正在跑回合的会话（与用户回合互斥）。
    pub(crate) s8_busy: Mutex<HashMap<String, CancellationToken>>,
    /// 正在手动换气（`compact_session`）的会话：这期间不开新回合、不归档删除（FFI 10）。
    pub(crate) compacting: Mutex<std::collections::HashSet<String>>,
    /// 引擎打开的时刻（VITAL 的 uptime，FFI 11）。
    pub(crate) opened_at: std::time::Instant,
    /// 本进程里手动换气成功的次数（VITAL，FFI 11）。
    pub(crate) manual_compactions: AtomicU64,
    /// 最近一次体检的时间和计数（VITAL，FFI 11）。
    pub(crate) last_doctor: Mutex<Option<(String, CheckCounts)>>,
    /// 连接电脑的运行态（FFI 13，只在内存里）。
    pub(crate) link_rt: Mutex<crate::link::LinkRuntime>,
    /// 远程灵魂（FFI 18，只在内存里）。
    pub(crate) remote: Arc<crate::remote::RemoteRuntime>,
    /// 心跳串行：冷启动、回到前台、WorkManager 可能同时触发，state.json 只能有一个写者。
    pub(crate) heartbeat_lock: tokio::sync::Mutex<()>,
    /// 记忆同步（FFI 15）：同一时刻只跑一次预演或执行。
    pub(crate) memsync_run: Arc<tokio::sync::Mutex<()>>,
    /// 记忆同步：`config/memsync.json` 的读-改-写串行。
    pub(crate) memsync_file: Mutex<()>,
}

impl Inner {
    /// 引擎运行时的句柄。`shutdown` 之后还能用（往已关的运行时上派任务会立即得到取消），不会 panic。
    pub(crate) fn rt(&self) -> &tokio::runtime::Handle {
        &self.handle
    }

    /// 已经 `shutdown` 了吗（FFI 17）。
    pub(crate) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// 导出方法的入口检查（FFI 17）：`shutdown` 之后报 `Busy(ENGINE_CLOSED)`。
    pub(crate) fn alive(&self) -> Result<(), SoulError> {
        if self.is_closed() {
            return Err(SoulError::busy("ENGINE_CLOSED", "引擎已经关闭：请改用重新打开的引擎"));
        }
        Ok(())
    }

    /// 写配置前先看是不是整体只读（账本只读不影响配置）；引擎关了也不许写。
    pub(crate) fn writable(&self) -> Result<(), SoulError> {
        self.alive()?;
        match &self.whole_read_only {
            Some(w) => Err(SoulError::ReadOnly { code: w.code.clone(), detail: w.reason.clone() }),
            None => Ok(()),
        }
    }

    /// 在引擎自己的运行时上跑一个任务。调用方（Kotlin 协程）被取消时，Rust 这边的 future 被丢弃，
    /// 守卫随之触发取消令牌，任务里的网络请求也跟着停下来。
    pub(crate) async fn run_cancellable<T, F, Fut>(&self, f: F) -> Result<T, SoulError>
    where
        T: Send + 'static,
        F: FnOnce(CancellationToken) -> Fut,
        Fut: Future<Output = Result<T, SoulError>> + Send + 'static,
    {
        self.alive()?;
        let token = CancellationToken::new();
        let _guard = token.clone().drop_guard();
        let handle = self.rt().spawn(f(token));
        handle.await.map_err(|e| SoulError::internal(format!("后台任务异常结束：{e}")))?
    }

    pub(crate) fn ledger(&self) -> MutexGuard<'_, Ledger> {
        self.ledger.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// 重读 `hub/SELF.md` 和账本展示名，换掉回合循环的 persona（下一个回合生效）。
    /// 每个回合开头都会调一次：首启做完、心跳重装配 SELF、改了账本名，都不用重启 App。
    pub(crate) fn refresh_persona(&self) {
        self.agent.set_persona(crate::turns::persona(&self.paths, &crate::appcfg::ledger_name(self)));
    }

    fn read_only_state(&self) -> Option<ReadOnlyState> {
        if let Some(w) = &self.whole_read_only {
            return Some(w.clone());
        }
        ledger_read_only_state(&self.ledger())
    }

    /// 只读状态推给界面（在派发线程上按顺序执行）。
    fn push_read_only(&self, state: ReadOnlyState) {
        log::warn!("引擎转为只读（{:?}）：{}", state.level, state.reason);
        let ev = self.events.clone();
        self.dispatcher.post(move || {
            if let Err(e) = ev.on_read_only(Some(state)) {
                log::warn!("on_read_only 回调失败：{e}");
            }
        });
    }
}

/// 账本只读时的状态。错误码照仓库 `ledger-service.mjs` 用 `READONLY`；整体只读照 `write-manifest.mjs` 用 `SOUL_READONLY`。
fn ledger_read_only_state(ledger: &Ledger) -> Option<ReadOnlyState> {
    ledger.read_only().map(|reason| ReadOnlyState {
        level: ReadOnlyLevel::LedgerOnly,
        code: "READONLY".into(),
        reason: reason.to_string(),
    })
}

impl Drop for Inner {
    fn drop(&mut self) {
        // 不阻塞：可能在任意线程上被回收
        let rt = match self.runtime.get_mut() {
            Ok(r) => r.take(),
            Err(p) => p.into_inner().take(),
        };
        if let Some(rt) = rt {
            rt.shutdown_background();
        }
        // 已经 shutdown 过：数据根那时就撤了，这个数据根可能已经被新引擎打开，不能再撤一次
        if !*self.closed.get_mut()
            && let Ok(mut open) = OPEN_ROOTS.lock()
        {
            let root = self.paths.root().to_path_buf();
            open.retain(|p| p != &root);
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Inner {
    /// 关掉引擎（FFI 17 `shutdown`，UI-CONTRACT §1.17 H）。幂等；返回前放掉单写锁、撤掉已打开表，
    /// 同一个数据根马上就能再打开。步骤：
    /// ① 标记关闭（之后的调用报 `ENGINE_CLOSED`）；② 取消在跑的回合、自主回合；
    /// ③ 在时限内等它们收尾（落中止帧、推 `on_finished`）；④ 冻结会话和账本的写入；
    /// ⑤ 关运行时（剩下的后台任务在剩余时间里收尾，超时放下）；⑥ 超时还没收尾的回合直接推 `on_finished`（取消）；
    /// ⑦ 派发线程把排队的回调发完再停；⑧ 放锁、撤表。
    pub(crate) fn shutdown(&self, timeout: Duration) -> ShutdownReport {
        if self.closed.swap(true, Ordering::SeqCst) {
            return ShutdownReport::default();
        }
        let deadline = Instant::now() + timeout;
        log::info!("引擎关闭：时限 {} 毫秒", timeout.as_millis());
        // 远程灵魂（FFI 18）：断开，之后不再回调；电脑上的回合照常跑完
        self.remote.shutdown();

        // ② 取消
        let cores: Vec<Arc<TurnCore>> = lock(&self.turns).values().cloned().collect();
        for c in &cores {
            c.cancel();
        }
        let s8: Vec<CancellationToken> = lock(&self.s8_busy).values().cloned().collect();
        for t in &s8 {
            t.cancel();
        }
        let cancelled = (cores.len() + s8.len()) as u32;

        // ③ 等收尾：回合会落中止帧、推 on_finished，再把自己从表里移走。
        // 手动换气不等：它卡在模型请求上可能要几十秒，第 ⑤ 步关运行时会在下一个等待点把它放下（写盘都是原子替换）
        let idle = || lock(&self.turns).is_empty() && lock(&self.s8_busy).is_empty();
        while !idle() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut forced = !idle();

        // ④ 冻结写入：之后漏网的后台写都会失败，不会和新打开的引擎抢着写
        self.sessions.set_read_only(true);
        self.archive.set_read_only(true);
        {
            let mut l = self.ledger();
            if l.read_only().is_none() {
                l.set_read_only("引擎已关闭");
            }
        }

        // ⑤ 关运行时。在运行时自己的线程上不能阻塞等待，只能放到后台关
        if let Some(rt) = lock(&self.runtime).take() {
            let left = deadline.saturating_duration_since(Instant::now());
            if tokio::runtime::Handle::try_current().is_ok() {
                rt.shutdown_background();
            } else {
                let t0 = Instant::now();
                rt.shutdown_timeout(left);
                // shutdown_timeout 不告诉我们有没有超时：用满了剩余时间就当作强行放下
                if !left.is_zero() && t0.elapsed() >= left {
                    forced = true;
                }
            }
        }

        // ⑥ 兜底：超时还没收尾的回合，直接推 on_finished（取消），界面不会一直转圈
        for c in &cores {
            if !c.is_finished() {
                c.finish(TurnOutcome::Cancelled, 0, Some(ErrorView { code: "ENGINE_CLOSED".into(), detail: "引擎关闭时回合还没收尾，已放下".into() }));
                forced = true;
            }
        }
        lock(&self.turns).clear();

        // ⑦ 派发线程：排队的回调（含上面的 on_finished）发完再停。在派发线程自己上调用时不能等自己
        let on_dispatch = std::thread::current().name() == Some(crate::dispatch::THREAD_NAME);
        let left = deadline.saturating_duration_since(Instant::now()).max(Duration::from_millis(200));
        if !on_dispatch && !self.dispatcher.flush(left) {
            forced = true;
        }
        self.dispatcher.stop();

        // ⑧ 放单写锁、撤已打开表
        lock(&self.writer_lock).take();
        if let Ok(mut open) = OPEN_ROOTS.lock() {
            let root = self.paths.root().to_path_buf();
            open.retain(|p| p != &root);
        }
        log::info!("引擎已关闭：取消回合 {cancelled} 个{}", if forced { "，有任务超时被放下" } else { "" });
        ShutdownReport { cancelled_turns: cancelled, forced }
    }
}

/// 打开失败时把数据根从 OPEN_ROOTS 里撤掉。
struct OpenGuard {
    root: PathBuf,
    armed: bool,
}

impl Drop for OpenGuard {
    fn drop(&mut self) {
        if self.armed
            && let Ok(mut open) = OPEN_ROOTS.lock()
        {
            open.retain(|p| p != &self.root);
        }
    }
}

/// 本机行（或不需要来源标签的地方）。
fn entry_view(e: &LedgerEntry) -> LedgerEntryView {
    entry_view_with(e, None)
}

/// `origin`：记忆同步进来的行是「来自 <电脑名>」（FFI 15），其余为 `None`。
fn entry_view_with(e: &LedgerEntry, origin: Option<String>) -> LedgerEntryView {
    LedgerEntryView {
        origin,
        row_id: e.row_id,
        t: e.t.clone(),
        entry_type: e.entry_type.clone(),
        text: e.text.clone(),
        by: e.by.clone(),
        actor_session: e.actor_session.clone(),
        ledger_ref: e.reference.clone(),
        feel: e.feel.clone(),
        by_user: e.by_user,
        audience: e.audience.clone(),
        scene: e.scene.clone(),
        imported: !e.is_local(),
        legacy_line: e.legacy_line,
    }
}

pub(crate) fn ledger_error(e: soul_core::ledger::LedgerError) -> SoulError {
    match e.code {
        "READONLY" => SoulError::ReadOnly { code: e.code.into(), detail: e.message },
        "STORE_WRITE_FAILED" => SoulError::Io { detail: e.message },
        _ => SoulError::Gate { code: e.code.into(), detail: e.message },
    }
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

/// 体检报告给界面。`mo` 项（账本）的标签换成用户起的展示名；id 照旧是 `mo`（协议）。
fn report_view(r: doctor::Report, ledger_name: &str) -> DoctorReport {
    DoctorReport {
        at: r.at,
        mode: match r.mode {
            doctor::Mode::Fast => DoctorMode::Fast,
            doctor::Mode::Deep => DoctorMode::Deep,
        },
        overall: status_view(r.overall),
        counts: CheckCounts { ok: r.counts.ok, warn: r.counts.warn, error: r.counts.error, pending: r.counts.pending, info: r.counts.info },
        ms: r.ms,
        checks: r
            .checks
            .into_iter()
            .map(|c| CheckItem {
                label: if c.id == "mo" { ledger_name.to_string() } else { c.label },
                id: c.id,
                status: status_view(c.status),
                detail: c.detail,
                evidence: c.evidence,
                deep: c.deep,
            })
            .collect(),
    }
}

#[derive(uniffi::Object)]
pub struct SoulEngine {
    pub(crate) inner: Arc<Inner>,
}

#[uniffi::export(async_runtime = "tokio")]
impl SoulEngine {
    /// 打开引擎：建数据根、清理孤儿临时文件、拿单写锁（拿不到就整体只读，一个字节都不写）、
    /// 打开并校验账本、初始化骨架与首装种子、刷新 install.json，起 tokio 运行时和回调派发线程。
    #[uniffi::constructor]
    pub fn open(
        config: EngineConfig,
        cipher: Arc<dyn SecretCipher>,
        events: Arc<dyn EngineEvents>,
    ) -> Result<Arc<Self>, SoulError> {
        crate::logging::init();
        let paths = Paths::new(&config.data_root, &config.cache_dir)?;
        let root = paths.root().to_path_buf();
        let mut guard = {
            let mut open = OPEN_ROOTS.lock().map_err(|_| SoulError::internal("OPEN_ROOTS 锁中毒"))?;
            if open.iter().any(|p| p == &root) {
                return Err(SoulError::busy("ENGINE_OPEN", "这个数据根已经有一个打开的引擎"));
            }
            open.push(root.clone());
            OpenGuard { root, armed: true }
        };

        // FFI 17：有暂存好的还原（arkRestore）就在这里换根——登记进 OPEN_ROOTS 之后、本引擎拿单写锁之前，
        // 时机的论证见 ark.rs。换到一半出错又退不回去时这次打开失败（数据都在，下次接着处理）
        let restore_note = crate::ark::apply_pending_restore(&paths)?;

        let now = clock::now_local_iso();
        let (lock, whole_read_only) = match fsx::SingleWriterLock::acquire(&paths.lock_file(), "soul-ffi", &now) {
            Ok(lock) => (Some(lock), None),
            Err(fsx::LockError::Busy) => (
                None,
                Some(ReadOnlyState {
                    level: ReadOnlyLevel::Whole,
                    code: "SOUL_READONLY".into(),
                    reason: "单写锁被别的打开者占用，引擎以整体只读方式打开".into(),
                }),
            ),
            Err(fsx::LockError::Io(e)) => return Err(e.into()),
        };

        let (ledger, bootstrap) = if whole_read_only.is_some() {
            let ledger = Ledger::open_read_only(&paths.ledger_dir(), &paths.import_batches(), "整体只读")?;
            (ledger, BootstrapReport { created: vec![], skipped: vec![], seeded_rows: vec![], seed_error: Some("整体只读，未初始化骨架".into()), restore_note })
        } else {
            let removed = fsx::cleanup_orphans(paths.root())?;
            let mut ledger = Ledger::open(&paths.ledger_dir(), &paths.import_batches())?;
            let seed = SeedInfo {
                device_model: config.device_model.clone(),
                platform: format!("{}/{}", std::env::consts::OS, std::env::consts::ARCH),
                android_api: config.android_api,
                app_version: config.app_version.clone(),
            };
            // 首装没做完（例如存储空间不足）不让整个引擎打不开：账本转为只读，照样能读；
            // 下次打开会接着补齐，因为 ensure 是幂等的（DESIGN.md §3.2、§6「只读分两级」）
            let report = match ops::ensure(&paths, &mut ledger, &seed, &config.app_version, &now) {
                Ok(r) => BootstrapReport {
                    created: r.created,
                    skipped: r.skipped,
                    seeded_rows: r.seed.map(|s| s.rows).unwrap_or_default(),
                    seed_error: r.seed_error,
                    restore_note,
                },
                Err(e) => {
                    log::error!("首装没做完：{e}");
                    if ledger.read_only().is_none() {
                        ledger.set_read_only(format!("首装没做完（{e}），账本先转为只读；腾出空间后重新打开会接着补齐"));
                    }
                    BootstrapReport {
                        created: vec![],
                        skipped: vec![],
                        seeded_rows: vec![],
                        seed_error: Some(format!("首装没做完：{e}")),
                        restore_note,
                    }
                }
            };
            log::info!(
                "引擎已打开：清理孤儿临时文件 {} 个，骨架新建 {} 项，账本 {} 行",
                removed.len(),
                report.created.len(),
                ledger.len()
            );
            (ledger, report)
        };

        // 供应商配置与密钥：核对每个密钥能不能解开（整体只读时一个字节都不写）
        let llm = Arc::new(Llm::open(&paths, cipher.clone(), whole_read_only.is_none())?);

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(RT_WORKERS)
            .thread_name("soul-rt")
            .enable_all()
            .build()?;
        let handle = runtime.handle().clone();
        let dispatcher = Dispatcher::start()?;

        // P3：会话、工具、票据、回合循环（代数在每次打开时随机生成，进程被杀后旧票自然作废）
        let ledger = Arc::new(Mutex::new(ledger));
        let sessions = Arc::new(SessionStore::new(paths.clone()));
        // 整体只读：会话的读路径也不许落盘（索引对不上时只在内存里重建）
        sessions.set_read_only(whole_read_only.is_some());
        let tickets = Arc::new(Mutex::new(TicketGate::new()));
        let env = Arc::new(ToolEnv {
            paths: paths.clone(),
            sessions: sessions.clone(),
            ledger: ledger.clone(),
            whole_read_only: whole_read_only.is_some(),
            // soul_guard 的模糊层：一律接上。没配好模型时判官自己报 LLM_UNCONFIGURED（不发请求），
            // 用户之后配好模型不用重开引擎
            charter_judge: Some(Arc::new(crate::p4::LlmJudge { llm: llm.clone() })),
            post_turn: Default::default(),
            remote_recall: Some(Arc::new(crate::link::LinkRemoteRecallProvider::new(
                paths.clone(),
                llm.clone(),
                config.debug_tools,
            ))),
        });
        let agent = Arc::new(AgentLoop::new(
            sessions.clone(),
            Arc::new(crate::backend::SoulLlm { llm: llm.clone() }),
            Arc::new(ToolRegistry::standard()),
            env,
            Vec::new(),
            tickets.clone(),
            // 先给一份；之后每个回合开头由 Inner::refresh_persona 重读
            SystemPrompt { persona: crate::turns::persona(&paths, crate::appcfg::DEFAULT_LEDGER_NAME), index: String::new() },
            // 换气设置（FFI 11）：读 config/harness.json，没有就用默认值
            crate::harness::loop_config_from_disk(&paths),
        ));

        let archive = Arc::new(SessionStore::archive(paths.clone()));
        archive.set_read_only(whole_read_only.is_some());
        let inner = Inner {
            config,
            paths,
            runtime: Mutex::new(Some(runtime)),
            handle,
            cipher,
            events,
            dispatcher,
            writer_lock: Mutex::new(lock),
            closed: AtomicBool::new(false),
            whole_read_only,
            ledger,
            bootstrap,
            turn_counter: AtomicU64::new(0),
            llm,
            archive,
            sessions,
            tickets,
            agent,
            turns: Arc::new(Mutex::new(HashMap::new())),
            samples: Arc::new(Mutex::new(HashMap::new())),
            pending_cache: Arc::new(Mutex::new(None)),
            visible: std::sync::atomic::AtomicBool::new(false),
            activity: Mutex::new(HashMap::new()),
            platform: Mutex::new(PlatformStatus::default()),
            s8_busy: Mutex::new(HashMap::new()),
            compacting: Mutex::new(std::collections::HashSet::new()),
            opened_at: std::time::Instant::now(),
            manual_compactions: AtomicU64::new(0),
            last_doctor: Mutex::new(None),
            link_rt: Mutex::new(crate::link::LinkRuntime::default()),
            remote: Arc::new(crate::remote::RemoteRuntime::default()),
            heartbeat_lock: tokio::sync::Mutex::new(()),
            memsync_run: Arc::new(tokio::sync::Mutex::new(())),
            memsync_file: Mutex::new(()),
        };
        *inner.activity.lock().unwrap_or_else(|p| p.into_inner()) = crate::p4::load_activity(&inner.paths);
        if inner.whole_read_only.is_none() {
            // 续接：写帧之后、清装填之前被杀的，按 armedAt 对账补清
            match soul_core::continuity::reconcile(&inner.paths, &inner.sessions) {
                Ok(true) => log::info!("续接对账：上次在写帧和清装填之间被杀，已补清装填"),
                Ok(false) => {}
                Err(e) => log::warn!("续接对账失败：{e}"),
            }
        }
        if let Some(state) = inner.read_only_state() {
            inner.push_read_only(state);
        }

        guard.armed = false;
        Ok(Arc::new(Self { inner: Arc::new(inner) }))
    }

    /// 可靠地关掉引擎（FFI 17，UI-CONTRACT §1.17 H）：方舟还原后 `restartRequired = true`，App 靠它关掉再重开。
    /// 幂等；同步，最多阻塞 `timeout_ms` 再加一点；返回时单写锁已放、数据根已撤，同一个数据根可以马上再打开。
    /// 不要在主线程、也不要在回调里调用。
    #[uniffi::method(default(timeout_ms = 3000))]
    pub fn shutdown(&self, timeout_ms: u32) -> ShutdownReport {
        self.inner.shutdown(Duration::from_millis(u64::from(timeout_ms)))
    }

    /// 版本与「实际在用的实现」（SANDBOX 判据：验身份）。
    pub fn info(&self) -> EngineInfo {
        let components: Vec<ComponentIdentity> = crate::components::all_components()
            .into_iter()
            .map(|c| ComponentIdentity { slot: c.slot.into(), implementation: c.implementation, version: c.version.into() })
            .collect();
        EngineInfo {
            core_version: soul_core::VERSION.into(),
            ffi_api_version: crate::FFI_API_VERSION,
            uniffi_version: crate::UNIFFI_VERSION.into(),
            git_rev: option_env!("SOUL_GIT_REV").unwrap_or("unknown").into(),
            build_profile: if cfg!(debug_assertions) { "debug" } else { "release" }.into(),
            components,
        }
    }

    /// 当前的只读状态（整体只读优先，其次账本只读）。
    pub fn read_only_state(&self) -> Option<ReadOnlyState> {
        self.inner.read_only_state()
    }

    pub fn status(&self) -> EngineStatus {
        let read_only = self.inner.read_only_state();
        let pending_resolutions = crate::turns::pending(&self.inner).len() as u32;
        let active_turns = self.inner.turns.lock().map(|t| t.len() as u32).unwrap_or(0);
        let ledger = self.inner.ledger();
        EngineStatus {
            read_only,
            ledger_rows: ledger.len(),
            current_lead: ledger.current_lead().map(entry_view),
            onboarding_done: crate::p5::onboarding_done(&self.inner),
            ledger_name: crate::appcfg::ledger_name(&self.inner),
            llm: self.inner.llm.readiness(),
            active_turns,
            pending_resolutions,
            unread_inbox: soul_core::events::unread(&self.inner.paths),
        }
    }

    // —— 供应商与密钥（P2）——

    /// 全部供应商：预设按预设表顺序，自定义供应商按创建时间排在后面。绝不含密钥原文。
    pub fn providers(&self) -> Vec<ProviderView> {
        self.inner.llm.providers()
    }

    /// 保存自定义供应商（预设不能用它改）。带了 key 就加密存进 Keystore，明文随即丢掉。
    pub fn save_provider(&self, input: ProviderInput) -> Result<ProviderView, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        self.inner.llm.save_provider(input)
    }

    /// 删除自定义供应商，连同它的密钥。
    pub fn remove_provider(&self, provider: String) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        self.inner.llm.remove_provider(&provider)
    }

    /// 给供应商存 key（预设或自定义）。明文只在这次调用里经过。
    pub fn set_api_key(&self, provider: String, api_key: String) -> Result<(), SoulError> {
        self.inner.alive()?;
        let api_key = Zeroizing::new(api_key);
        self.inner.writable()?;
        self.inner.llm.set_api_key(&provider, api_key)
    }

    pub fn clear_api_key(&self, provider: String) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        self.inner.llm.clear_api_key(&provider)
    }

    /// 选定默认供应商和模型（P2 新增）。没配好就返回 `PROVIDER_UNCONFIGURED`，不做空切换。
    pub fn select_model(&self, selection: ModelSelection) -> Result<LlmReadiness, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        self.inner.llm.select_model(selection)
    }

    /// 探测端点上有哪些模型（最多 500 个）。参数不对是错误，连不上之类在结果里报。
    pub async fn probe_models(&self, input: ProbeInput) -> Result<ProbeResult, SoulError> {
        self.inner.alive()?;
        let llm = self.inner.llm.clone();
        self.inner.run_cancellable(move |cancel| async move { llm.probe(input, &cancel).await }).await
    }

    /// 测试连接：发一条很短的消息，不重试。失败按 `SoulError` 报，网络失败分发出前、发出后。
    pub async fn test_provider(&self, provider: String) -> Result<ProviderCheck, SoulError> {
        self.inner.alive()?;
        let llm = self.inner.llm.clone();
        self.inner.run_cancellable(move |cancel| async move { llm.test(&provider, &cancel).await }).await
    }

    pub fn bootstrap_report(&self) -> BootstrapReport {
        self.inner.bootstrap.clone()
    }

    /// 按 `afterRow` 往后翻。带了 `entryType` / `keyword`（FFI 17）就只给符合条件的行：`afterRow` 仍是账本行号，
    /// `limit` 按符合条件的行数算，`hasMore` 是最后一条之后还有没有符合条件的；`total` 照旧是整本账的行数，不受筛选影响。
    pub fn ledger_page(&self, query: LedgerQuery) -> Result<LedgerPage, SoulError> {
        self.inner.alive()?;
        let limit = query.limit.clamp(1, LEDGER_PAGE_MAX) as usize;
        let ledger = self.inner.ledger();
        let filter = soul_core::ledger::LedgerFilter::new(query.entry_type.as_deref(), query.keyword.as_deref());
        let page = ledger.query(&filter, query.after_row, limit);
        // 同步进来的行标出「来自 <电脑名>」：电脑名记在 config/memsync.json（这一页有导入行才去读）
        let sync = page.entries.iter().any(|e| !e.is_local()).then(|| soul_core::memsync::load_state(&self.inner.paths));
        let origin = |e: &LedgerEntry| {
            let s = sync.as_ref()?;
            ledger.sync_source(e).map(|id| soul_core::memsync::origin_text(&s.peer_name(id)))
        };
        Ok(LedgerPage { entries: page.entries.iter().map(|e| entry_view_with(e, origin(e))).collect(), total: ledger.len(), has_more: page.has_more })
    }

    /// 界面上写一条账本：算用户本人的操作，promise 的人签由这里置位（§5.1）。
    pub fn ledger_append(&self, draft: LedgerDraft) -> Result<LedgerEntryView, SoulError> {
        self.inner.alive()?;
        if let Some(w) = &self.inner.whole_read_only {
            return Err(SoulError::ReadOnly { code: w.code.clone(), detail: w.reason.clone() });
        }
        // 写入者：直接给规范 UUID，或者给会话 id（`s_…`，用这个会话头里的 actorUuid）
        let actor = if soul_core::session::frame::is_session_id(draft.actor_uuid.trim()) {
            self.inner.sessions.actor_uuid(draft.actor_uuid.trim()).map_err(|_| SoulError::NotFound { what: format!("会话 {}", draft.actor_uuid) })?
        } else {
            draft.actor_uuid
        };
        let req = AppendRequest {
            entry_type: draft.entry_type,
            text: draft.text,
            session_id: Some(actor),
            reference: draft.ledger_ref,
            feel: draft.feel,
            by_user: true,
            allow_promise: true,
            delegated: false,
            // 不带 source：受众不由来源推断，没给就回落到最严的 self / direct
            audience: draft.audience,
            scene: draft.scene,
            ..Default::default()
        };
        let mut ledger = self.inner.ledger();
        let was_read_only = ledger.read_only().is_some();
        let result = ledger.append(req).map(|e| entry_view(&e)).map_err(ledger_error);
        // 写的过程中转成了只读（例如封存分段时中断）：马上告诉界面
        let became = if was_read_only { None } else { ledger_read_only_state(&ledger) };
        drop(ledger);
        if let Some(state) = became {
            self.inner.push_read_only(state);
        }
        result
    }

    /// 体检。结果同时通过 `on_doctor_report` 推给界面。
    pub async fn run_doctor(&self, mode: DoctorMode) -> DoctorReport {
        let inner = self.inner.clone();
        let handle = self.inner.rt().spawn_blocking(move || {
            let core_mode = match mode {
                DoctorMode::Fast => doctor::Mode::Fast,
                DoctorMode::Deep => doctor::Mode::Deep,
            };
            // 先在锁外逐个核对密钥（会调 Keystore），再拿账本锁跑体检
            let (secrets, llm) = inner.llm.doctor_inputs();
            let ledger = inner.ledger();
            let mut ctx = doctor::Context::new(&inner.paths, Some(&ledger));
            ctx.secrets = Some(secrets);
            ctx.llm = Some(llm);
            if inner.whole_read_only.is_some() {
                ctx = ctx.read_only();
            }
            let report = report_view(doctor::run(&ctx, core_mode), &crate::appcfg::ledger_name(&inner));
            drop(ledger);
            *inner.last_doctor.lock().unwrap_or_else(|p| p.into_inner()) = Some((report.at.clone(), report.counts.clone()));
            // 六层健康（FFI 17 layersStatus）要逐项状态，另记一份
            crate::insight::note_doctor(&inner, &report);
            let ev = inner.events.clone();
            let pushed = report.clone();
            inner.dispatcher.post(move || {
                if let Err(e) = ev.on_doctor_report(pushed) {
                    log::warn!("on_doctor_report 回调失败：{e}");
                }
            });
            report
        });
        match handle.await {
            Ok(r) => r,
            Err(e) => DoctorReport {
                at: clock::now_local_iso(),
                mode,
                overall: CheckStatus::Error,
                counts: CheckCounts { error: 1, ..Default::default() },
                ms: 0,
                checks: vec![CheckItem {
                    id: "doctor".into(),
                    label: "体检本身".into(),
                    status: CheckStatus::Error,
                    detail: "体检任务异常结束".into(),
                    evidence: vec![e.to_string()],
                    deep: false,
                }],
            },
        }
    }

    // —— 以下为调试接口：只有 debug_tools=true 才能用 ——

    pub fn debug_ping(&self) -> Result<String, SoulError> {
        self.inner.alive()?;
        self.require_debug("debug_ping")?;
        Ok(format!("pong：soul-ffi {}，数据根已就绪", soul_core::VERSION))
    }

    /// 在引擎自己的 tokio 运行时上睡一会儿再返回，验证 Kotlin 的 suspend 调用。
    pub async fn debug_ping_async(&self, delay_ms: u64) -> Result<String, SoulError> {
        self.inner.alive()?;
        self.require_debug("debug_ping_async")?;
        let handle = self.inner.rt().spawn(async move {
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            let thread = std::thread::current().name().unwrap_or("?").to_string();
            format!("async pong：等了 {delay_ms} 毫秒，在线程 {thread} 上完成")
        });
        handle.await.map_err(|e| SoulError::internal(format!("异步任务失败：{e}")))
    }

    /// 演示回合：逐字推出 DEMO_TEXT，可取消。
    pub fn debug_demo_turn(&self, observer: Arc<dyn TurnObserver>) -> Result<Arc<TurnHandle>, SoulError> {
        self.inner.alive()?;
        self.require_debug("debug_demo_turn")?;
        let n = self.inner.turn_counter.fetch_add(1, Ordering::Relaxed);
        let turn_id = format!("t_demo_{n}");
        let core = TurnCore::new(
            turn_id,
            DEMO_SESSION_ID.to_string(),
            TurnOrigin::User,
            clock::now_local_iso(),
            observer,
            self.inner.events.clone(),
            self.inner.dispatcher.clone(),
            None,
        );
        core.post_turn_started(core.brief());
        core.set_state(TurnState::Queued);

        let task = core.clone();
        self.inner.rt().spawn(async move {
            task.set_state(TurnState::Streaming { step: 1 });
            for ch in DEMO_TEXT.chars() {
                tokio::select! {
                    _ = task.cancelled() => {
                        task.finish(TurnOutcome::Cancelled, 1, None);
                        return;
                    }
                    _ = tokio::time::sleep(DEMO_CHAR_INTERVAL) => {}
                }
                let mut buf = [0u8; 4];
                task.push_text(ch.encode_utf8(&mut buf));
            }
            task.set_state(TurnState::Finishing);
            task.finish(TurnOutcome::Completed, 1, None);
        });
        Ok(TurnHandle::new(core))
    }

    /// Rust 调 Kotlin 的 SecretCipher 加密再解密，验证外部 trait 往返；同时确认密文里没有明文。
    pub fn debug_cipher_roundtrip(&self, text: String) -> Result<bool, SoulError> {
        self.inner.alive()?;
        self.require_debug("debug_cipher_roundtrip")?;
        let plain = text.as_bytes().to_vec();
        let sealed = self.inner.cipher.encrypt(CIPHER_ALIAS.into(), plain.clone())?;
        if !plain.is_empty() && sealed.windows(plain.len()).any(|w| w == plain.as_slice()) {
            return Err(SoulError::Cipher { detail: "密文里原样出现了明文".into() });
        }
        let opened = self.inner.cipher.decrypt(CIPHER_ALIAS.into(), sealed)?;
        Ok(opened == plain)
    }

    /// 不联网的 TLS 自检：ring 能用、webpki-roots 载得进、HTTPS 客户端建得起来。
    pub fn debug_tls_selftest(&self) -> Result<String, SoulError> {
        self.inner.alive()?;
        self.require_debug("debug_tls_selftest")?;
        soul_llm::tls_selftest().map(|r| r.summary()).map_err(|e| SoulError::Tls { detail: e.to_string() })
    }

    /// 按调试码返回对应的错误，验证 SoulError → Kotlin 异常的映射。
    pub fn debug_fail(&self, code: String) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.require_debug("debug_fail")?;
        Err(match code.as_str() {
            "READONLY" => SoulError::ReadOnly { code: "SOUL_READONLY".into(), detail: "调试：整体只读".into() },
            "BUSY" => SoulError::busy("META_LOCK_BUSY", "调试：单写锁忙"),
            "GATE" => SoulError::Gate {
                code: "MO_NOT_CURRENT_LEAD".into(),
                detail: "调试：写 promise 的会话不是当前主导".into(),
            },
            "NOT_CONFIGURED" => SoulError::NotConfigured {
                code: "PROVIDER_UNCONFIGURED".into(),
                detail: "调试：供应商未配置".into(),
            },
            "NETWORK_AFTER_SEND" => SoulError::Network {
                phase: SendPhase::AfterSend,
                detail: "调试：请求发出后连接被重置".into(),
            },
            "HTTP_429" => SoulError::Http { status: 429, detail: "调试：限流".into() },
            "CANCELLED" => SoulError::Cancelled,
            other => SoulError::invalid("UNKNOWN_DEBUG_CODE", "code", format!("不认识的调试错误码：{other}")),
        })
    }

    /// 故意 panic：验证 UniFFI 会把它变成 Kotlin 的 InternalException，进程不崩。
    pub fn debug_panic(&self) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.require_debug("debug_panic")?;
        panic!("debug_panic：故意触发，用来验证 panic 会变成 Kotlin 的 InternalException，进程不崩");
    }

    /// 压力写入：连续写 `count` 条 fact（kill-test 用）。返回实际写成的条数。
    pub fn debug_stress_ledger(&self, count: u32) -> Result<u32, SoulError> {
        self.inner.alive()?;
        self.require_debug("debug_stress_ledger")?;
        let mut written = 0;
        for i in 0..count {
            let draft = LedgerDraft {
                entry_type: "fact".into(),
                text: format!("压力写入第 {i} 条（{}）", clock::now_local_iso()),
                ledger_ref: None,
                feel: None,
                actor_uuid: DEBUG_ACTOR.into(),
                audience: None,
                scene: None,
            };
            self.ledger_append(draft)?;
            written += 1;
        }
        Ok(written)
    }
}

impl SoulEngine {
    fn require_debug(&self, what: &str) -> Result<(), SoulError> {
        if self.inner.config.debug_tools {
            Ok(())
        } else {
            Err(SoulError::invalid("DEBUG_TOOLS_DISABLED", "debug_tools", format!("{what} 只在 debug 构建里可用")))
        }
    }
}
