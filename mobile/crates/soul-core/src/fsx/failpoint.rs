//! 崩溃注入（只在 `failpoints` 特性下生效，DESIGN.md §7.3）。
//!
//! 「进程被杀」的模拟办法：走到被布防的步骤时直接返回 [`SimulatedCrash`] 错误，**并且不做任何清理**——
//! 真被 SIGKILL 时也没有机会清理。之后由启动时的恢复流程（如 [`super::cleanup_orphans`]）收拾现场。
//!
//! 布防是线程局部的：测试可以并行跑，互不干扰。

use std::fmt;
use std::io;

/// 模拟的「进程在某一步被杀」。
#[derive(Debug)]
pub struct SimulatedCrash(pub &'static str);

impl fmt::Display for SimulatedCrash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "模拟进程被杀：{}", self.0)
    }
}

impl std::error::Error for SimulatedCrash {}

/// 这个错误是不是模拟崩溃。是的话，调用方不得做清理。
pub fn is_simulated_crash(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|inner| inner.is::<SimulatedCrash>())
}

#[cfg(feature = "failpoints")]
mod imp {
    use std::cell::Cell;

    thread_local! {
        static ARMED: Cell<Option<&'static str>> = const { Cell::new(None) };
    }

    /// 在当前线程上布防：下一次走到 `name` 这一步时模拟被杀（只触发一次）。
    pub fn arm(name: &'static str) {
        ARMED.with(|a| a.set(Some(name)));
    }

    /// 撤防。
    pub fn disarm() {
        ARMED.with(|a| a.set(None));
    }

    pub(super) fn take_if_armed(name: &'static str) -> bool {
        ARMED.with(|a| {
            if a.get() == Some(name) {
                a.set(None);
                true
            } else {
                false
            }
        })
    }
}

#[cfg(feature = "failpoints")]
pub use imp::{arm, disarm};

/// 走到名为 `name` 的步骤。该步骤被布防时返回模拟崩溃错误；没开 `failpoints` 特性时恒为 `Ok`。
#[inline]
pub(crate) fn hit(name: &'static str) -> io::Result<()> {
    #[cfg(feature = "failpoints")]
    if imp::take_if_armed(name) {
        return Err(io::Error::other(SimulatedCrash(name)));
    }
    let _ = name;
    Ok(())
}
