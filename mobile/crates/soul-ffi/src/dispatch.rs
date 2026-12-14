//! 回调派发线程 `soul-ui-dispatch`（DESIGN.md §5.2）。
//!
//! 所有对 Kotlin 的回调都在这一个线程上按 FIFO 执行：
//! - 所有回调排成一个总顺序，同一回合的事件天然有序；
//! - 这个线程只需挂接一次 JVM；
//! - 调用方从不在持锁时调用回调——它们只往这里投递任务。
//!
//! 背压：队列本身不设上限，靠上游合并（文本按「满 50 毫秒或满 64 个字」合并成批），
//! 所以每个回合每秒最多几十个任务，不会无限堆积。
//!
//! 引擎关闭（FFI 17 `shutdown`）：先 [`Dispatcher::flush`] 把排队的回调发完，再 [`Dispatcher::stop`]。
//! 停了以后新投递的直接丢弃，已经在队列里、还没执行的也跳过；线程等所有发送端都被丢弃后自然退出。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

/// 派发线程的名字（`shutdown` 据此判断自己是不是在派发线程上被调用的）。
pub const THREAD_NAME: &str = "soul-ui-dispatch";

type Job = Box<dyn FnOnce() + Send + 'static>;

#[derive(Clone)]
pub struct Dispatcher {
    tx: Sender<Job>,
    stopped: Arc<AtomicBool>,
}

impl Dispatcher {
    pub fn start() -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel::<Job>();
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = stopped.clone();
        std::thread::Builder::new().name(THREAD_NAME.into()).spawn(move || {
            // 所有发送端都被丢弃（引擎关闭）时 recv 返回 Err，线程自然退出。
            while let Ok(job) = rx.recv() {
                if flag.load(Ordering::SeqCst) {
                    continue;
                }
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
                    log::error!("soul-ui-dispatch：一个回调任务 panic，已拦下，继续派发后续回调");
                }
            }
        })?;
        Ok(Self { tx, stopped })
    }

    /// 投递一个回调任务。线程已退出或已经停了时丢弃。
    pub fn post(&self, job: impl FnOnce() + Send + 'static) {
        if self.stopped.load(Ordering::SeqCst) {
            log::debug!("soul-ui-dispatch 已停，丢弃一条回调");
            return;
        }
        if self.tx.send(Box::new(job)).is_err() {
            log::warn!("soul-ui-dispatch 已退出，丢弃一条回调");
        }
    }

    /// 等到此刻之前投递的回调都执行完（最多等 `timeout`）。按时发完返回 true。
    /// 不能在派发线程自己上调用（会等自己）。
    pub fn flush(&self, timeout: Duration) -> bool {
        if self.stopped.load(Ordering::SeqCst) {
            return true;
        }
        let (tx, rx) = mpsc::channel::<()>();
        if self.tx.send(Box::new(move || {
            let _ = tx.send(());
        }))
        .is_err()
        {
            return true; // 线程已经没了，没有可发的
        }
        rx.recv_timeout(timeout).is_ok()
    }

    /// 停止派发：之后投递的、以及还排在队列里没执行的回调都不再执行。
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// flush 等排队的都执行完；stop 之后再投递的不执行。
    #[test]
    fn flush_then_stop() {
        let d = Dispatcher::start().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        for i in 0..20 {
            let s = seen.clone();
            d.post(move || {
                std::thread::sleep(Duration::from_millis(2));
                s.lock().unwrap().push(i);
            });
        }
        assert!(d.flush(Duration::from_secs(5)));
        assert_eq!(*seen.lock().unwrap(), (0..20).collect::<Vec<_>>());
        d.stop();
        let s = seen.clone();
        d.post(move || s.lock().unwrap().push(99));
        assert!(d.flush(Duration::from_millis(100)), "停了以后 flush 直接返回");
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(seen.lock().unwrap().len(), 20, "停了以后的回调不执行");
    }
}
