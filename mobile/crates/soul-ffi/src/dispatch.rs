//! 回调派发线程 `soul-ui-dispatch`（DESIGN.md §5.2）。
//!
//! 所有对 Kotlin 的回调都在这一个线程上按 FIFO 执行：
//! - 所有回调排成一个总顺序，同一回合的事件天然有序；
//! - 这个线程只需挂接一次 JVM；
//! - 调用方从不在持锁时调用回调——它们只往这里投递任务。
//!
//! 背压：队列本身不设上限，靠上游合并（文本按「满 50 毫秒或满 64 个字」合并成批），
//! 所以每个回合每秒最多几十个任务，不会无限堆积。

use std::sync::mpsc::{self, Sender};

type Job = Box<dyn FnOnce() + Send + 'static>;

#[derive(Clone)]
pub struct Dispatcher {
    tx: Sender<Job>,
}

impl Dispatcher {
    pub fn start() -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new().name("soul-ui-dispatch".into()).spawn(move || {
            // 所有发送端都被丢弃（引擎关闭）时 recv 返回 Err，线程自然退出。
            while let Ok(job) = rx.recv() {
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
                    log::error!("soul-ui-dispatch：一个回调任务 panic，已拦下，继续派发后续回调");
                }
            }
        })?;
        Ok(Self { tx })
    }

    /// 投递一个回调任务。线程已退出时丢弃并记日志。
    pub fn post(&self, job: impl FnOnce() + Send + 'static) {
        if self.tx.send(Box::new(job)).is_err() {
            log::warn!("soul-ui-dispatch 已退出，丢弃一条回调");
        }
    }
}
