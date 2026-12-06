//! 引擎对象（DESIGN.md §5.3）。P0 只实现 `open`、`info` 和调试接口。
//!
//! 调试接口在所有构建里都存在，但由运行期开关 `EngineConfig.debug_tools` 控制：为 false 时一律拒绝。
//! 这样 debug 和 release 的 .so 导出同一套接口，生成的 Kotlin 绑定也一致（§5.7）。

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use soul_core::{clock, components, fsx, install_marker, paths::Paths};

use crate::callbacks::{EngineEvents, SecretCipher, TurnObserver};
use crate::dispatch::Dispatcher;
use crate::error::{SendPhase, SoulError};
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

/// 当前进程里已经打开的数据根，防止同一个数据根被打开两次。
static OPEN_ROOTS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

struct Inner {
    config: EngineConfig,
    paths: Paths,
    runtime: Option<tokio::runtime::Runtime>,
    cipher: Arc<dyn SecretCipher>,
    events: Arc<dyn EngineEvents>,
    dispatcher: Dispatcher,
    _lock: Option<fsx::SingleWriterLock>,
    read_only: Option<ReadOnlyState>,
    turn_counter: AtomicU64,
}

impl Inner {
    fn rt(&self) -> &tokio::runtime::Runtime {
        self.runtime.as_ref().expect("引擎运行时已关闭")
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        // 不阻塞：可能在任意线程上被回收
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_background();
        }
        if let Ok(mut open) = OPEN_ROOTS.lock() {
            let root = self.paths.root().to_path_buf();
            open.retain(|p| p != &root);
        }
    }
}

/// 打开失败时把数据根从 OPEN_ROOTS 里撤掉。
struct OpenGuard {
    root: PathBuf,
    armed: bool,
}

impl Drop for OpenGuard {
    fn drop(&mut self) {
        if self.armed {
            if let Ok(mut open) = OPEN_ROOTS.lock() {
                open.retain(|p| p != &self.root);
            }
        }
    }
}

#[derive(uniffi::Object)]
pub struct SoulEngine {
    inner: Arc<Inner>,
}

#[uniffi::export(async_runtime = "tokio")]
impl SoulEngine {
    /// 打开引擎：建数据根、清理孤儿临时文件、拿单写锁（拿不到就整体只读）、刷新 install.json、
    /// 起 tokio 运行时和回调派发线程。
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

        let removed = fsx::cleanup_orphans(paths.root())?;
        let now = clock::now_local_iso();
        let (lock, read_only) = match fsx::SingleWriterLock::acquire(&paths.lock_file(), "soul-ffi", &now) {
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
        if read_only.is_none() {
            install_marker::touch(&paths, &config.app_version, &now)?;
        }

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(RT_WORKERS)
            .thread_name("soul-rt")
            .enable_all()
            .build()?;
        let dispatcher = Dispatcher::start()?;
        if let Some(state) = read_only.clone() {
            let ev = events.clone();
            dispatcher.post(move || {
                if let Err(e) = ev.on_read_only(Some(state)) {
                    log::warn!("on_read_only 回调失败：{e}");
                }
            });
        }
        log::info!(
            "引擎已打开：清理孤儿临时文件 {} 个，整体只读={}",
            removed.len(),
            read_only.is_some()
        );

        guard.armed = false;
        Ok(Arc::new(Self {
            inner: Arc::new(Inner {
                config,
                paths,
                runtime: Some(runtime),
                cipher,
                events,
                dispatcher,
                _lock: lock,
                read_only,
                turn_counter: AtomicU64::new(0),
            }),
        }))
    }

    /// 版本与「实际在用的实现」（SANDBOX 判据：验身份）。
    pub fn info(&self) -> EngineInfo {
        let mut components: Vec<ComponentIdentity> = components::components()
            .into_iter()
            .map(|c| ComponentIdentity {
                slot: c.slot.into(),
                implementation: c.implementation,
                version: c.version.into(),
            })
            .collect();
        components.push(ComponentIdentity {
            slot: "tls".into(),
            implementation: std::any::type_name_of_val(&soul_llm::tls_selftest).into(),
            version: "rustls-0.23+ring+webpki-roots".into(),
        });
        components.push(ComponentIdentity {
            slot: "ui-dispatch".into(),
            implementation: std::any::type_name_of_val(&Dispatcher::start).into(),
            version: "1".into(),
        });
        components.push(ComponentIdentity {
            slot: "async-runtime".into(),
            implementation: format!("tokio multi_thread workers={RT_WORKERS}"),
            version: "1".into(),
        });
        EngineInfo {
            core_version: soul_core::VERSION.into(),
            ffi_api_version: crate::FFI_API_VERSION,
            uniffi_version: crate::UNIFFI_VERSION.into(),
            git_rev: option_env!("SOUL_GIT_REV").unwrap_or("unknown").into(),
            build_profile: if cfg!(debug_assertions) { "debug" } else { "release" }.into(),
            components,
        }
    }

    /// 当前的只读状态（P1 起并入 `status()`）。
    pub fn read_only_state(&self) -> Option<ReadOnlyState> {
        self.inner.read_only.clone()
    }

    // —— 以下为调试接口：只有 debug_tools=true 才能用 ——

    pub fn debug_ping(&self) -> Result<String, SoulError> {
        self.require_debug("debug_ping")?;
        Ok(format!("pong：soul-ffi {}，数据根已就绪", soul_core::VERSION))
    }

    /// 在引擎自己的 tokio 运行时上睡一会儿再返回，验证 Kotlin 的 suspend 调用。
    pub async fn debug_ping_async(&self, delay_ms: u64) -> Result<String, SoulError> {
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
        self.require_debug("debug_demo_turn")?;
        let n = self.inner.turn_counter.fetch_add(1, Ordering::Relaxed);
        let turn_id = format!("t_demo_{n}");
        let core = TurnCore::new(
            turn_id.clone(),
            DEMO_SESSION_ID.to_string(),
            observer,
            self.inner.events.clone(),
            self.inner.dispatcher.clone(),
        );
        core.post_turn_started(TurnBrief {
            turn_id,
            session_id: DEMO_SESSION_ID.to_string(),
            origin: TurnOrigin::User,
            started_at: clock::now_local_iso(),
        });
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
        self.require_debug("debug_tls_selftest")?;
        soul_llm::tls_selftest()
            .map(|r| r.summary())
            .map_err(|e| SoulError::Tls { detail: e.to_string() })
    }

    /// 按调试码返回对应的错误，验证 SoulError → Kotlin 异常的映射。
    pub fn debug_fail(&self, code: String) -> Result<(), SoulError> {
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
        self.require_debug("debug_panic")?;
        panic!("debug_panic：故意触发，用来验证 panic 会变成 Kotlin 的 InternalException，进程不崩");
    }
}

impl SoulEngine {
    fn require_debug(&self, what: &str) -> Result<(), SoulError> {
        if self.inner.config.debug_tools {
            Ok(())
        } else {
            Err(SoulError::invalid(
                "DEBUG_TOOLS_DISABLED",
                "debug_tools",
                format!("{what} 只在 debug 构建里可用"),
            ))
        }
    }
}
