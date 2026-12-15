//! 盲区总览与人工解盲（FFI 20 B 节，内核 K-14 `soul_core::echo::blindspot`）。界面：记忆页「我不确定的事」。

use soul_core::echo::blindspot::{Entry, Store};

use crate::engine::SoulEngine;
use crate::error::SoulError;

pub const BLINDSPOT_DEFAULT_LIMIT: u32 = 50;
pub const BLINDSPOT_MAX_LIMIT: u32 = 200;

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BlindspotView {
    pub topic: String,
    /// `open` / `resolved`。
    pub status: String,
    pub abstain_count: u32,
    /// 内核给的中文说明（一句话，原样显示）。
    pub last_reason: String,
    /// 本地时区 ISO 8601。
    pub first_seen_at: String,
    pub last_abstain_at: String,
    pub resolved_at: Option<String>,
    pub resolved_by_ptr: Option<String>,
    /// 已脱敏，最多 3 条，每条 ≤ 96 字。
    pub samples: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BlindspotOverview {
    pub open_count: u32,
    pub resolved_count: u32,
    pub total_count: u32,
    pub items: Vec<BlindspotView>,
}

fn view(e: Entry) -> BlindspotView {
    BlindspotView {
        topic: e.topic,
        status: e.status,
        abstain_count: e.abstain_count,
        last_reason: e.last_reason,
        first_seen_at: e.first_seen_at,
        last_abstain_at: e.last_abstain_at,
        resolved_at: e.resolved_at,
        resolved_by_ptr: e.resolved_by_ptr,
        samples: e.samples,
    }
}

#[uniffi::export]
impl SoulEngine {
    /// 盲区总览：没解盲的在前，次数多的在前，再按最近；`limit` 夹到 1..=200（默认 50）。
    #[uniffi::method(default(limit = 50))]
    pub fn blindspots(&self, limit: u32) -> BlindspotOverview {
        let store = Store::open(&self.inner.paths, false);
        let (open, resolved, items) = store.overview(limit.clamp(1, BLINDSPOT_MAX_LIMIT) as usize);
        BlindspotOverview { open_count: open as u32, resolved_count: resolved as u32, total_count: (open + resolved) as u32, items: items.into_iter().map(view).collect() }
    }

    /// 人工解盲。`topic` 可以是原样主题，也可以是一句话；`source_ptr` 是补上这条记忆的门牌（参数不能叫 `ptr`：UniFFI 保留名）（比如刚写的账本行）。
    /// 找不到返回 None；整体只读报 `ReadOnly`。
    #[uniffi::method(default(source_ptr = None))]
    pub fn resolve_blindspot(&self, topic: String, source_ptr: Option<String>) -> Result<Option<BlindspotView>, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let mut store = Store::open(&self.inner.paths, true);
        Ok(store.resolve(&topic, source_ptr.as_deref(), &soul_core::clock::now_local_iso()).map(view))
    }
}
