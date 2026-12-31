//! 群专属头衔过滤（鱼头衔防 AI 互刷双冷却锁）。
//!
//! 100% 无损移植自 `src/aurabot/src/chat/title-filter.js`：
//! - `allAllowedGroups` 自动覆盖全部白名单群；
//! - 平时说话、引用、`@all`、合成戳一戳（`message_id == 0`）一律无视；
//! - `allowAt` 开启且为真实群消息且显式 `@本人` 时，按 **单人冷却 `atCooldownSec`(300s) + 整群冷却 `groupAtCooldownSec`(180s)** 双锁放行 1 次；
//! - 60s 成员头衔缓存 + 5s 错负缓存（查不到先不回，宁可漏回一条也不让两个机器人互刷）；
//! - 放行时写入 `event.from_filtered_title`，并暴露同步 `is_cached_title_hit(gid, uid)` 供出站抑制反 `@`/引用与清追聊窗口。

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::config::{strip_zero_width_trim, AurabotConfig};
use crate::onebot::{now_millis, OneBotClient, OneBotEvent, OneBotSegment};

pub const OK_TTL_MS: u64 = 60_000;
pub const ERR_TTL_MS: u64 = 5_000;

/// 归一化头衔：剥离零宽字符并 trim。
pub fn norm_title(v: &str) -> String {
    strip_zero_width_trim(v)
}

/// 事件消息段里是否显式 `@` 了机器人本人（严格排除 `@all`）。
pub fn has_direct_at_self(event: &OneBotEvent, self_id: &str) -> bool {
    let self_trimmed = self_id.trim();
    if self_trimmed.is_empty() {
        return false;
    }
    event.message.iter().any(|seg| match seg {
        OneBotSegment::At { qq } => qq.trim() == self_trimmed,
        _ => false,
    })
}

/// 异步群成员头衔查询接口（可接真 `OneBotClient`，也可在单测中注入 Mock）。
pub trait TitleLookup: Send + Sync {
    fn fetch_title<'a>(
        &'a self,
        group_id: u64,
        user_id: u64,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>>;
}

impl TitleLookup for OneBotClient {
    fn fetch_title<'a>(
        &'a self,
        group_id: u64,
        user_id: u64,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        Box::pin(async move {
            let info = self
                .get_group_member_info(group_id, user_id, true)
                .await
                .map_err(|e| e.to_string())?;
            Ok(info.title)
        })
    }
}

#[derive(Debug, Clone)]
struct CacheEntry {
    title: String,
    at_ms: u64,
    is_error: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleFilterStats {
    pub blocked: u64,
    pub allowed_at: u64,
    pub cached_entries: usize,
}

#[derive(Default)]
struct TitleFilterInner {
    cache: HashMap<String, CacheEntry>,
    at_last_by_member: HashMap<String, u64>,
    at_last_by_group: HashMap<String, u64>,
    blocked: u64,
    allowed_at: u64,
}

/// 群头衔过滤器（线程安全，支持可注入时钟与可注入 OneBot 查头衔实现）。
pub struct TitleFilter {
    lookup: Arc<dyn TitleLookup>,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    inner: Mutex<TitleFilterInner>,
}

impl TitleFilter {
    pub fn new(lookup: Arc<dyn TitleLookup>) -> Self {
        Self::with_clock(lookup, Arc::new(now_millis))
    }

    pub fn with_clock(
        lookup: Arc<dyn TitleLookup>,
        clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    ) -> Self {
        Self {
            lookup,
            clock,
            inner: Mutex::new(TitleFilterInner::default()),
        }
    }

    pub fn effective_groups(cfg: &AurabotConfig) -> HashSet<String> {
        let mut set: HashSet<String> = cfg
            .title_filter
            .groups
            .iter()
            .filter(|s| !s.trim().is_empty())
            .cloned()
            .collect();
        if cfg.title_filter.all_allowed_groups {
            for g in &cfg.allow.groups {
                if !g.trim().is_empty() {
                    set.insert(g.clone());
                }
            }
            for g in &cfg.allowed_groups {
                if !g.trim().is_empty() {
                    set.insert(g.clone());
                }
            }
        }
        set
    }

    pub fn applies(cfg: &AurabotConfig, gid: &str) -> bool {
        if !cfg.title_filter.enabled {
            return false;
        }
        if norm_title(&cfg.title_filter.title).is_empty() {
            return false;
        }
        Self::effective_groups(cfg).contains(gid)
    }

    /// 同步检查某群成员是否已缓存命中受控头衔（供出站剥 `@`/引用及清追聊窗口使用）。
    pub fn is_cached_title_hit(&self, cfg: &AurabotConfig, gid: &str, uid: &str) -> bool {
        if gid.is_empty() || uid.is_empty() || !Self::applies(cfg, gid) {
            return false;
        }
        let target = norm_title(&cfg.title_filter.title);
        if target.is_empty() {
            return false;
        }
        let key = format!("{gid}:{uid}");
        let guard = self.inner.lock();
        matches!(
            guard.cache.get(&key),
            Some(entry) if !entry.is_error && entry.title == target
        )
    }

    /// 只读查询某群成员的缓存头衔是否命中配置的机器人头衔（用于多 AI 群聊身份隔离标注；
    /// 不受 `title_filter.enabled` 拦截开关限制，因此即使不拦截互聊也能区分「其他 AI」与「自己」）。
    pub fn cached_peer_bot_title(&self, cfg: &AurabotConfig, gid: &str, uid: &str) -> Option<String> {
        if gid.is_empty() || uid.is_empty() {
            return None;
        }
        let target = norm_title(&cfg.title_filter.title);
        if target.is_empty() {
            return None;
        }
        let key = format!("{gid}:{uid}");
        let guard = self.inner.lock();
        match guard.cache.get(&key) {
            Some(entry) if !entry.is_error && entry.title == target => Some(target),
            _ => None,
        }
    }

    /// 预写入成员头衔缓存（供外部事件或测试直接写入）。
    pub fn seed_cache(&self, gid: &str, uid: &str, title: &str) {
        let now = (self.clock)();
        let key = format!("{gid}:{uid}");
        let mut guard = self.inner.lock();
        guard.cache.insert(
            key,
            CacheEntry {
                title: norm_title(title),
                at_ms: now,
                is_error: false,
            },
        );
    }

    async fn title_of(
        &self,
        gid_num: u64,
        uid_num: u64,
        sender_title: Option<&str>,
    ) -> Result<String, String> {
        let key = format!("{gid_num}:{uid_num}");
        let now = (self.clock)();

        if let Some(raw) = sender_title {
            let own = norm_title(raw);
            if !own.is_empty() {
                let mut guard = self.inner.lock();
                if guard.cache.len() > 3000 {
                    guard.cache.clear();
                }
                guard.cache.insert(
                    key,
                    CacheEntry {
                        title: own.clone(),
                        at_ms: now,
                        is_error: false,
                    },
                );
                return Ok(own);
            }
        }

        {
            let guard = self.inner.lock();
            if let Some(hit) = guard.cache.get(&key) {
                let ttl = if hit.is_error { ERR_TTL_MS } else { OK_TTL_MS };
                if now.saturating_sub(hit.at_ms) < ttl {
                    if hit.is_error {
                        return Err("头衔暂时查不到".to_string());
                    }
                    return Ok(hit.title.clone());
                }
            }
        }

        match self.lookup.fetch_title(gid_num, uid_num).await {
            Ok(raw_title) => {
                let title = norm_title(&raw_title);
                let mut guard = self.inner.lock();
                if guard.cache.len() > 3000 {
                    guard.cache.clear();
                }
                guard.cache.insert(
                    key,
                    CacheEntry {
                        title: title.clone(),
                        at_ms: (self.clock)(),
                        is_error: false,
                    },
                );
                Ok(title)
            }
            Err(err) => {
                let mut guard = self.inner.lock();
                guard.cache.insert(
                    key,
                    CacheEntry {
                        title: String::new(),
                        at_ms: (self.clock)(),
                        is_error: true,
                    },
                );
                Err(err)
            }
        }
    }

    /// 判定一条群事件是否应当直接忽略。
    /// 返回 `true` = 拦截忽略；返回 `false` = 放行（若是受控头衔通过 `@` 冷却锁放行，会写入 `event.from_filtered_title`）。
    pub async fn should_ignore(
        &self,
        cfg: &AurabotConfig,
        event: &mut OneBotEvent,
        self_id_override: Option<&str>,
    ) -> bool {
        let Some(gid_num) = event.group_id else {
            return false;
        };
        let uid_num = match event
            .user_id
            .or_else(|| event.sender.as_ref().and_then(|s| s.user_id))
        {
            Some(u) if u > 0 => u,
            _ => return false,
        };

        let gid = gid_num.to_string();
        let uid = uid_num.to_string();
        if !Self::applies(cfg, &gid) {
            return false;
        }

        let target = norm_title(&cfg.title_filter.title);
        let sender_title = event.sender.as_ref().and_then(|s| s.title.as_deref());

        let title = match self.title_of(gid_num, uid_num, sender_title).await {
            Ok(t) => t,
            Err(_) => {
                let mut guard = self.inner.lock();
                guard.blocked += 1;
                return true;
            }
        };

        if title.is_empty() || title != target {
            return false;
        }

        let self_id = self_id_override
            .map(ToString::to_string)
            .or_else(|| event.self_id.map(|id| id.to_string()))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| cfg.bot_qq.clone());

        // 只有真实群消息（post_type == "message" 且 message_id != 0）才算真 @，排除戳一戳和 @all。
        let is_real_message = event.post_type == "message" && event.message_id.unwrap_or(0) != 0;

        if cfg.title_filter.allow_at && is_real_message && has_direct_at_self(event, &self_id) {
            let now = (self.clock)();
            let member_cd_ms = cfg.title_filter.at_cooldown_sec.max(10) * 1000;
            let group_cd_ms = cfg.title_filter.group_at_cooldown_sec.max(10) * 1000;
            let m_key = format!("{gid}:{uid}");

            let mut guard = self.inner.lock();
            let group_in_cd = guard
                .at_last_by_group
                .get(&gid)
                .map(|&last_g| now.saturating_sub(last_g) < group_cd_ms)
                .unwrap_or(false);
            let member_in_cd = guard
                .at_last_by_member
                .get(&m_key)
                .map(|&last_m| now.saturating_sub(last_m) < member_cd_ms)
                .unwrap_or(false);

            if group_in_cd || member_in_cd {
                guard.blocked += 1;
                return true;
            }

            guard.at_last_by_group.insert(gid, now);
            guard.at_last_by_member.insert(m_key, now);
            guard.allowed_at += 1;
            event.from_filtered_title = Some(title);
            return false;
        }

        let mut guard = self.inner.lock();
        guard.blocked += 1;
        true
    }

    pub fn clear(&self) {
        let mut guard = self.inner.lock();
        guard.cache.clear();
        guard.at_last_by_member.clear();
        guard.at_last_by_group.clear();
    }

    pub fn stats(&self) -> TitleFilterStats {
        let guard = self.inner.lock();
        TitleFilterStats {
            blocked: guard.blocked,
            allowed_at: guard.allowed_at,
            cached_entries: guard.cache.len(),
        }
    }
}
