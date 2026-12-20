//! 主动想起（FFI 17，UI-CONTRACT §1.17 B / C，完整性审计 R-27）：电脑端 HMM 主动联想
//! （`src/organs/hmm-active-dispatcher.mjs`、`src/agent/loop.mjs` 的 `frozenProactiveMemoryBlock`）的 2-gram 降级版。
//!
//! 电脑端在图记忆上做激活扩散；手机端没有图，用词面检索代替：
//! - 只在**用户回合**的**第 1 步**观察，每个用户回合至多放 1 条：拿这一轮的用户消息查 2-gram 索引
//!   （[`ngram::search_opts`]，Any 模式，面取会话和账本，也扫还没进索引的新帧）；
//! - 话题驻留：本轮和上一轮用户消息的词集合（[`ngram::tokenize`]）Jaccard ≥ 0.2 算「还在这个话题上」，连续驻留轮数
//!   （第一轮算 1，所以 `dwell_turns = 1` 时第一轮就能放）够 `dwell_turns` 才放；换了话题从 1 重新数；
//! - 把自己排除掉：用户这句话刚写进帧，检索会把它自己查出来。当前会话里本回合的帧、还在模型上下文里的帧
//!   （活跃窗口），以及最近 40 帧，一律不算（由回合循环算好起点传进来）；
//! - 同一个门牌放过以后，`cooldown_turns` 个用户回合之内不再放；
//! - 只放分数最高的一条（同电脑端「Top-1 专注单推」），分数要够 `min_score`；
//! - 由回合循环放进包尾的 hmm-chain 段，带门牌，写明「自动想起的旧记忆，不一定相关」，不超过 400 字，整轮冻结；
//! - 状态按会话放在内存里，进程重启清零。
//!
//! 只读：只检索，不写任何东西。整体只读时不扫尾帧（扫尾帧要读各会话的索引，索引对不上时会重建、要写盘），只查已经建好的索引。

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use futures_util::future::BoxFuture;
use tokio_util::sync::CancellationToken;

use super::io::RecallNote;
use super::run::RecallConfig;
use crate::echo::ngram::{self, Hit, SearchMode, SearchOpts, Surface};
use crate::tools::ToolEnv;

/// 联网联邦召回配置（v4.3：联网且已配对时并行直查 PC 端 `/api/memory/recall`，严格 1.5s 短超时，只读引用不灌入本机磁盘）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRecallConfig {
    pub enabled: bool,
    pub timeout_ms: u64,
    pub max_items: usize,
}

impl Default for RemoteRecallConfig {
    fn default() -> Self {
        Self { enabled: true, timeout_ms: 1500, max_items: 6 }
    }
}

/// 电脑主库返回的只读联邦召回片段（绝不写进手机本地磁盘）。
#[derive(Debug, Clone, PartialEq)]
pub struct FederatedHit {
    pub ptr: String,
    pub snippet: String,
    pub needs_review: bool,
    /// 统一校准后的相关度分数（`[0, 1]`，与本地 2-gram 评分同量纲）。
    pub score: f64,
    /// PC 端原始检索分（如 RRF ~0.016），供审计与调试保留。
    pub raw_score: Option<f64>,
    /// PC 端显式下发的归一化校准相关度（`[0, 1]`）。
    pub normalized_score: Option<f64>,
    pub source: String,
    pub channels: Vec<String>,
    pub t: Option<String>,
    /// 来源标签：固定 `"pc"`（来自电脑主库）。
    pub origin: String,
}

impl FederatedHit {
    /// 返回与手机端本地 2-gram 分数统一 `[0, 1]` 量纲的相关度分数。
    pub fn effective_score(&self) -> f64 {
        if let Some(n) = self.normalized_score.filter(|v| v.is_finite()) {
            return n.clamp(0.0, 1.0);
        }
        if self.score.is_finite() {
            return self.score.clamp(0.0, 1.0);
        }
        0.0
    }
}

/// 联邦远端召回提供者（由 `soul-ffi` 注入 `soul-llm::remote_memory_recall` 实现；`soul-core` 保持零网络依赖）。
pub trait RemoteRecallProvider: Send + Sync {
    /// 是否当前允许发远端查询（已配对 + 联网联邦开关开）。
    fn is_enabled(&self) -> bool;
    /// 并行查询 PC 端主库：超时/断网/401 必须返回空 `Vec`，绝不阻塞本机对话。
    fn recall<'a>(&'a self, query: &'a str, limit: usize, cancel: &'a CancellationToken) -> BoxFuture<'a, Vec<FederatedHit>>;
}

/// 当前会话最近多少帧里的命中不算（另外本回合的帧、活跃窗口里的帧也不算，见回合循环）。
pub const EXCLUDE_RECENT_FRAMES: u64 = 40;
/// 想起查哪几个面：会话和账本（书房是灵魂自己的设定文档，不当「旧记忆」推）。
pub const SURFACES: &[Surface] = &[Surface::Sessions, Surface::Ledger];
/// 一次检索最多取多少条（要能越过当前会话最近那些帧的命中）。
pub const SEARCH_LIMIT: usize = 64;
/// 两轮用户消息的词集合 Jaccard 够这个就算话题驻留。
pub const DWELL_JACCARD: f64 = 0.2;
/// 放进包尾的那一段最多多少字。
pub const BLOCK_MAX_CHARS: usize = 400;
/// 给界面的片段最多多少字。
pub const SNIPPET_MAX_CHARS: usize = 200;

const HEADER: &str = "===== 主动想起：自动想起的旧记忆，不一定相关 =====";
const FOOTER: &str = "这是按你这句话的词面自动想起的一条旧记忆，不一定相关：用得上就按门牌回取原文，用不上就当没看见。";

/// 检索面在 FFI 上的名字（契约里的 `EchoSurface`；合并前先用字符串）。
pub fn surface_name(s: Surface) -> &'static str {
    match s {
        Surface::Sessions => "sessions",
        Surface::Ledger => "ledger",
        Surface::Docs => "docs",
    }
}

fn surface_label(s: Surface) -> &'static str {
    match s {
        Surface::Sessions => "过往对话",
        Surface::Ledger => "账本",
        Surface::Docs => "书房",
    }
}

/// 想起来的一条。
#[derive(Debug, Clone, PartialEq)]
pub struct RecallPick {
    pub ptr: String,
    /// 命中处前后截出来，不超过 200 字。
    pub snippet: String,
    pub score: f64,
    pub surface: Surface,
    /// 记忆同步进来的账本行：「来自 <电脑名>」。
    pub origin: Option<String>,
    /// 命中会话帧时：那个会话的 id 和标题（界面在对话页显示线索用）。
    pub session_id: Option<String>,
    pub session_title: Option<String>,
    /// 那一条的时间（本地时区 RFC 3339，精确到秒）；书房条目没有时间。
    pub t: Option<String>,
    /// 话题连续驻留了几轮。
    pub dwell: u32,
    /// A clue remains available even if its relation to the question is uncertain.
    pub needs_review: bool,
}

impl RecallPick {
    /// 给界面的事件。
    pub fn note(&self) -> RecallNote {
        RecallNote {
            ptr: self.ptr.clone(),
            snippet: self.snippet.clone(),
            score: self.score,
            surface: surface_name(self.surface).to_string(),
            origin: self.origin.clone(),
            session_id: self.session_id.clone(),
            session_title: self.session_title.clone(),
            t: self.t.clone(),
        }
    }

    /// 放进包尾的文字：标题写明是自动想起、不一定相关，带门牌、出处和片段，合计不超过 400 字。
    pub fn tail_text(&self) -> String {
        let mut meta = format!("门牌：{}（{}", self.ptr, surface_label(self.surface));
        if let Some(title) = self.session_title.as_deref().filter(|s| !s.trim().is_empty()) {
            meta.push_str(&format!("「{}」", cap_chars(title.trim(), 20)));
        }
        if let Some(day) = self.t.as_deref().and_then(|t| t.get(..10)) {
            meta.push('，');
            meta.push_str(day);
        }
        meta.push_str(&format!("，相关度 {:.2}", self.score));
        if let Some(o) = &self.origin {
            meta.push('，');
            if o == "pc" {
                meta.push_str("来自电脑主库·只读引用");
            } else {
                meta.push_str(o);
            }
        }
        meta.push('）');
        let meta = cap_chars(&meta, 120);
        let header = if self.needs_review { "===== 主动想起 · 证据待核实 =====" } else { HEADER };
        let fixed = [header, meta.as_str(), FOOTER, "片段："].iter().map(|s| s.chars().count()).sum::<usize>() + 3;
        let room = BLOCK_MAX_CHARS.saturating_sub(fixed).min(SNIPPET_MAX_CHARS);
        let text = format!("{header}\n{meta}\n片段：{}\n{FOOTER}", cap_chars(&self.snippet, room));
        cap_chars(&text, BLOCK_MAX_CHARS)
    }
}

/// 截到最多 `max` 个字；截了的话最后一个字换成「…」。
fn cap_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let mut out: String = s.chars().take(max - 1).collect();
    out.push('…');
    out
}

/// 命中处前后截出一段（不超过 `max` 字）：空白压成一个空格；从第一个命中的词往前留四分之一，截了的两头加「…」。
pub fn snippet(text: &str, terms: &[String], max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = flat.chars().collect();
    if chars.len() <= max {
        return flat;
    }
    if max < 3 {
        return chars[..max].iter().collect();
    }
    let low = flat.to_lowercase();
    let hit = terms.iter().filter_map(|t| low.find(t.as_str()).map(|b| low[..b].chars().count())).min().unwrap_or(0);
    let body = max - 2;
    let start = hit.saturating_sub(max / 4).min(chars.len() - body);
    let end = (start + body).min(chars.len());
    let mut out = String::with_capacity(max * 3);
    if start > 0 {
        out.push('…');
    }
    out.extend(&chars[start..end]);
    if end < chars.len() {
        out.push('…');
    }
    out
}

/// 两个词集合的 Jaccard；都为空时为 0。
pub fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    let inter = a.intersection(b).count();
    let union = a.len() + b.len() - inter;
    if union == 0 { 0.0 } else { inter as f64 / union as f64 }
}

/// 一个会话的话题状态（只在内存里）。
#[derive(Debug, Default)]
struct SessionState {
    /// 上一轮用户消息的词集合。
    prev_terms: Option<BTreeSet<String>>,
    /// 话题连续驻留的轮数（第一轮算 1）。
    dwell: u32,
    /// 观察过的用户回合数（冷却按它算）。
    turn: u64,
    /// 放过的门牌 → 在第几个用户回合放的。
    pushed: HashMap<String, u64>,
}

/// 主动想起：每个 `AgentLoop` 一份，按会话记话题驻留和冷却。
#[derive(Debug, Default)]
pub struct Recaller {
    states: Mutex<HashMap<String, SessionState>>,
}

/// 会话帧门牌 `v4log:<会话>#seq=<n>` 拆成（会话，seq）。
fn session_ptr(ptr: &str) -> Option<(&str, u64)> {
    let (sid, seq) = ptr.strip_prefix("v4log:")?.split_once("#seq=")?;
    Some((sid, seq.parse().ok()?))
}

/// 门牌是不是当前会话里 seq ≥ `from` 的帧。
fn is_recent_here(ptr: &str, sid: &str, from: u64) -> bool {
    session_ptr(ptr).is_some_and(|(s, seq)| s == sid && seq >= from)
}

/// 毫秒时间戳 → 本地时区 RFC 3339（精确到秒）；0（书房条目）没有时间。
fn local_time(ms: u64) -> Option<String> {
    if ms == 0 {
        return None;
    }
    chrono::DateTime::from_timestamp_millis(ms as i64).map(|d| d.with_timezone(&chrono::Local).to_rfc3339_opts(chrono::SecondsFormat::Secs, false))
}

/// 会话标题：活动区找不到再看归档区（检索也搜归档的会话）。整体只读时归档区也只读（索引对不上只在内存里重建）。
fn session_title(env: &ToolEnv, sid: &str) -> Option<String> {
    env.sessions
        .meta(sid)
        .or_else(|_| {
            let archive = crate::session::SessionStore::archive(env.paths.clone());
            archive.set_read_only(env.whole_read_only);
            archive.meta(sid)
        })
        .ok()
        .and_then(|m| m.title)
}

/// 账本命中是记忆同步进来的行：「来自 <电脑名>」（同 `soul_echo_search`）；别的一律没有。
fn origin_of(env: &ToolEnv, ptr: &str) -> Option<String> {
    let n: u64 = ptr.strip_prefix("墨:")?.parse().ok()?;
    let ledger = env.ledger();
    let e = ledger.get(n).filter(|e| !e.is_local())?;
    let src = ledger.sync_source(e)?;
    Some(crate::memsync::origin_text(&crate::memsync::load_state(&env.paths).peer_name(src)))
}

impl Recaller {
    pub fn new() -> Self {
        Self::default()
    }

    fn states(&self) -> MutexGuard<'_, HashMap<String, SessionState>> {
        self.states.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// 一个用户回合的第 1 步调一次。够格就返回要放进包尾的那一条（同时记下冷却）；检索出错只记日志、当没有。
    /// `exclude_from_seq`：当前会话里 seq 不小于它的帧不算（本回合的帧、还在模型上下文里的帧、最近 40 帧）。
    pub fn observe(&self, cfg: &RecallConfig, env: &ToolEnv, sid: &str, user_text: &str, exclude_from_seq: u64) -> Option<RecallPick> {
        let terms = ngram::tokenize(user_text);
        let (turn, dwell) = self.advance(cfg, sid, &terms)?;
        let opts = SearchOpts { mode: SearchMode::Any, surfaces: SURFACES, fresh: !env.whole_read_only, limit: SEARCH_LIMIT, ..Default::default() };
        let mut hits = match ngram::search_opts(&env.paths, user_text, &opts) {
            Ok(h) => h,
            Err(e) => {
                tracing::warn!("主动想起检索失败（不影响回合）：{e}");
                return None;
            }
        };
        hits.retain_mut(|h| focus_typed_evidence(user_text, &mut h.text));
        let pick = self.pick(cfg, sid, turn, dwell, &hits, exclude_from_seq, &terms)?;
        let origin = origin_of(env, &pick.ptr);
        let session_title = pick.session_id.as_deref().and_then(|s| session_title(env, s));
        Some(RecallPick { origin, session_title, needs_review: !offline_direction(user_text, &pick.snippet), ..pick })
    }

    /// 一个用户回合的第 1 步调一次（v4.3 联邦增强版）：
    /// - 联网且已配对并开启联邦召回时，并行查询本机 2-gram 索引与 PC 主库 `/api/memory/recall`（1.5s 硬超时）；
    /// - PC 命中打上 `origin: Some("pc")` 与本地命中去重排序融合，只读引用绝不写入手机本地磁盘；
    /// - 离线或超时时无缝退回纯本机记忆库，行为 100% 独立。
    pub async fn observe_federated(
        &self,
        cfg: &RecallConfig,
        env: &ToolEnv,
        sid: &str,
        user_text: &str,
        exclude_from_seq: u64,
        cancel: &CancellationToken,
    ) -> Option<RecallPick> {
        let terms = ngram::tokenize(user_text);
        let (turn, dwell) = self.advance(cfg, sid, &terms)?;
        let opts = SearchOpts { mode: SearchMode::Any, surfaces: SURFACES, fresh: !env.whole_read_only, limit: SEARCH_LIMIT, ..Default::default() };

        let remote_enabled = cfg.remote.enabled && env.remote_recall.as_ref().is_some_and(|r| r.is_enabled());
        // P1-20：使用单次绝对截止时间覆盖整个联邦召回，绝不叠加超时
        let total_budget = Duration::from_millis(cfg.remote.timeout_ms.clamp(200, 1500));
        let deadline = Instant::now() + total_budget;

        let mut local_hits = match ngram::search_opts(&env.paths, user_text, &opts) {
            Ok(h) => h,
            Err(e) => {
                tracing::warn!("主动想起检索失败（不影响回合）：{e}");
                Vec::new()
            }
        };

        // 若本地已有合格候选，检查剩余预算并严格在剩余截止时间内等待远端（不阻塞本轮）
        local_hits.retain_mut(|h| focus_typed_evidence(user_text, &mut h.text));
        let has_local_qualified = {
            let states = self.states();
            let st = states.get(sid);
            local_hits.iter().any(|h| {
                h.score >= cfg.min_score
                    && !is_recent_here(&h.ptr, sid, exclude_from_seq)
                    && st.is_none_or(|s| !s.pushed.contains_key(&h.ptr))
            })
        };

        let remote_hits = if remote_enabled {
            if let Some(provider) = env.remote_recall.as_ref() {
                let remaining = deadline.saturating_duration_since(Instant::now());
                let wait_budget = if has_local_qualified {
                    remaining.min(Duration::from_millis(450))
                } else {
                    remaining
                };
                if wait_budget >= Duration::from_millis(20) {
                    let lim = cfg.remote.max_items.clamp(1, 20);
                    let remote_cancel = cancel.child_token();
                    match tokio::time::timeout(wait_budget, provider.recall(user_text, lim, &remote_cancel)).await {
                        Ok(items) => items,
                        Err(_) => {
                            remote_cancel.cancel();
                            Vec::new()
                        }
                    }
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        // 融合去重排序（按 ptr 去重，保留高分；远程只读引用按统一 [0,1] 量纲比较并带 origin = "pc"）
        enum Candidate {
            Local(Hit),
            Remote(FederatedHit),
        }
        impl Candidate {
            fn ptr(&self) -> &str {
                match self {
                    Self::Local(h) => &h.ptr,
                    Self::Remote(r) => &r.ptr,
                }
            }
            fn score(&self) -> f64 {
                match self {
                    Self::Local(h) => h.score,
                    Self::Remote(r) => r.effective_score(),
                }
            }
        }

        let mut merged: Vec<Candidate> = Vec::with_capacity(local_hits.len() + remote_hits.len());
        for h in local_hits {
            merged.push(Candidate::Local(h));
        }
        for mut r in remote_hits {
            if !r.ptr.is_empty() && !r.snippet.is_empty() && focus_typed_evidence(user_text, &mut r.snippet) {
                merged.push(Candidate::Remote(r));
            }
        }
        merged.sort_by(|a, b| b.score().total_cmp(&a.score()));
        let mut seen = HashSet::new();
        // A phone pointer cannot retire a same-named pointer on the paired PC.
        merged.retain(|c| seen.insert((matches!(c, Candidate::Remote(_)), c.ptr().to_string())));

        let chosen = {
            let mut states = self.states();
            let st = states.entry(sid.to_string()).or_default();
            let idx = merged.iter().position(|c| match c {
                Candidate::Local(h) => !is_recent_here(&h.ptr, sid, exclude_from_seq) && !st.pushed.contains_key(&h.ptr),
                Candidate::Remote(r) => !st.pushed.contains_key(&format!("pc:{}", r.ptr)),
            })?;
            if merged[idx].score() < cfg.min_score {
                return None;
            }
            let key = match &merged[idx] {
                Candidate::Local(h) => h.ptr.clone(),
                Candidate::Remote(r) => format!("pc:{}", r.ptr),
            };
            st.pushed.insert(key, turn);
            merged.swap_remove(idx)
        };

        match chosen {
            Candidate::Local(h) => {
                let origin = origin_of(env, &h.ptr);
                let session_id = session_ptr(&h.ptr).map(|(s, _)| s.to_string());
                let session_title = session_id.as_deref().and_then(|s| session_title(env, s));
                Some(RecallPick {
                    ptr: h.ptr,
                    snippet: snippet(&h.text, &terms, SNIPPET_MAX_CHARS),
                    needs_review: !offline_direction(user_text, &h.text),
                    score: h.score,
                    surface: Surface::of_source(&h.source).unwrap_or(Surface::Sessions),
                    origin,
                    session_id,
                    session_title,
                    t: local_time(h.t),
                    dwell,
                })
            }
            Candidate::Remote(r) => {
                let surface = if r.ptr.starts_with("墨:") || r.source == "ledger" {
                    Surface::Ledger
                } else if r.ptr.starts_with("file:") || r.source == "docs" {
                    Surface::Docs
                } else {
                    Surface::Sessions
                };
                Some(RecallPick {
                    ptr: r.ptr.clone(),
                    snippet: cap_chars(&r.snippet, SNIPPET_MAX_CHARS),
                    needs_review: r.needs_review || !offline_direction(user_text, &r.snippet),
                    score: r.effective_score(),
                    surface,
                    origin: Some(if r.origin.is_empty() { "pc".into() } else { r.origin }),
                    session_id: None,
                    session_title: Some("电脑主库".into()),
                    t: r.t,
                    dwell,
                })
            }
        }
    }

    /// 记一个用户回合、更新话题驻留、清掉过了冷却的门牌；驻留够了返回（第几个用户回合，驻留轮数）。
    fn advance(&self, cfg: &RecallConfig, sid: &str, terms: &[String]) -> Option<(u64, u32)> {
        let mut states = self.states();
        let st = states.entry(sid.to_string()).or_default();
        st.turn += 1;
        let cur: BTreeSet<String> = terms.iter().cloned().collect();
        st.dwell = match &st.prev_terms {
            Some(prev) if jaccard(prev, &cur) >= DWELL_JACCARD => st.dwell.saturating_add(1),
            _ => 1,
        };
        st.prev_terms = Some(cur);
        let turn = st.turn;
        let cooldown = u64::from(cfg.cooldown_turns);
        st.pushed.retain(|_, at| turn - *at <= cooldown);
        (!terms.is_empty() && st.dwell >= cfg.dwell_turns.max(1)).then_some((turn, st.dwell))
    }

    /// 从检索结果（分数降序）里挑一条：跳过当前会话最近的帧和冷却中的门牌，取剩下分数最高的；不够 `min_score` 就不放。
    #[allow(clippy::too_many_arguments)]
    fn pick(&self, cfg: &RecallConfig, sid: &str, turn: u64, dwell: u32, hits: &[Hit], exclude_from_seq: u64, terms: &[String]) -> Option<RecallPick> {
        let mut states = self.states();
        let st = states.entry(sid.to_string()).or_default();
        let h = hits.iter().find(|h| !is_recent_here(&h.ptr, sid, exclude_from_seq) && !st.pushed.contains_key(&h.ptr))?;
        if h.score < cfg.min_score {
            return None;
        }
        st.pushed.insert(h.ptr.clone(), turn);
        Some(RecallPick {
            ptr: h.ptr.clone(),
            snippet: snippet(&h.text, terms, SNIPPET_MAX_CHARS),
            needs_review: false,
            score: h.score,
            surface: Surface::of_source(&h.source).unwrap_or(Surface::Sessions),
            origin: None,
            session_id: session_ptr(&h.ptr).map(|(s, _)| s.to_string()),
            session_title: None,
            t: local_time(h.t),
            dwell,
        })
    }
}

// Offline diagnostics change the header only. They cannot erase an excerpt,
// affect cooldown, or shorten the original body to make the flag fit.
fn offline_direction(question: &str, body: &str) -> bool {
    use std::sync::LazyLock;
    static DATE: LazyLock<regex::Regex> = LazyLock::new(||
        regex::Regex::new(r"[0-9]{3,4}|[0-9]+[年月日号点]|[0-9]{1,2}:[0-9]{2}").unwrap());
    let q = question.to_lowercase();
    let any = |text: &str, group: &[&str]| group.iter().any(|word| text.contains(word));
    if !any(&q,&["何时","哪","什么时候","谁","几月","几点","when ","which ","what year ","who "])
        || any(&q,&["原话","原文","是否","当时","没有","之前","之后","比较","为什么","未能","不再","核实",
                     "verify ","quote ","compare ","before ","after ","not ","never ","both "]) {
        return true;
    }
    let normalized = body.chars().take(SNIPPET_MAX_CHARS + 1).collect::<String>().to_lowercase();
    if normalized.chars().count()>SNIPPET_MAX_CHARS ||
       any(&normalized,&["未定","不确定","不知道","并非","尚未","没有","原计划","取消","unknown","not ","never "]) {
        return true;
    }
    let conflict = |a: &[&str], b: &[&str]| {
        let (qa,qb) = (any(&q,a),any(&q,b));
        let (xa,xb) = (any(&normalized,a),any(&normalized,b));
        qa != qb && xa != xb && qa == xb
    };
    if conflict(&["东侧","东门","东岸"],&["西侧","西门","西岸"]) ||
       conflict(&["北侧","北门","北岸"],&["南侧","南门","南岸"]) {
        return false;
    }
    if any(&q,&["何时","哪年","哪一年","哪天","什么时候","几月","几点","when ","what year "]) && DATE.is_match(&normalized) {
        if conflict(&["成立","开业","创立","创办","设立","启用","创建","开通","opened","open?","founded","established"],
                    &["关闭","终止","停业","撤销","解散","闭幕","停用","closed","close?","dissolved"]) ||
           conflict(&["出生","诞生","born"],&["去世","逝世","离世","死亡","died","die?"]) ||
           conflict(&["出发","离开","启程","departed","depart?"],&["到达","抵达","到站","arrived","arrive?"]) {
            return false;
        }
    }
    true
}

// Narrow deterministic checks also run offline. These are vetoes on automatic
// excerpts, not filters on manual search, and never confer an authorization.
fn focus_typed_evidence(question: &str, body: &mut String) -> bool {
    use std::sync::LazyLock;

    static MONEY: LazyLock<regex::Regex> = LazyLock::new(||
        regex::Regex::new(r"(?:[￥¥$]\s*[0-9]+(?:\.[0-9]+)?|[0-9]+(?:\.[0-9]+)?\s*(?:元|块钱|美元|人民币|USD|yuan|dollars?))").unwrap());
    static GIVE: LazyLock<regex::Regex> = LazyLock::new(||
        regex::Regex::new(r"(?:由|^|[，,\s])([\p{L}·]{1,24})(?:把|将)([^。！？?，,\n]{1,40}?)(?:递交给|交给|递给|转交给|发给)([\p{L}·]{1,24})").unwrap());
    if question.contains('谁') && ["递出","交给","接收者","递给","转交给","发给"].iter().any(|w|question.contains(w)) {
        if ["作废","撤销","撤回","取消","不再适用"].iter().any(|w|body.contains(w)){return false;}
        let mut found=None;
        for line in body.split_inclusive(['。','！','?','？','\n','；']) {
            if line.contains(['?','？']) || ["是否","能否","也许","不是","禁止","不要","未确认","安排是待定","没有"].iter().any(|k|line.contains(k)) { continue; }
            let Some(row)=GIVE.captures(line.trim()) else {continue;};
            if !question.contains(&row[2]) || line.chars().count()>SNIPPET_MAX_CHARS {continue;}
            if found.is_some_and(|v|v!=line.trim()){return false;}
            found=Some(line.trim());
        }
        let Some(line)=found else {return false;};
        *body=line.to_owned();
        return true;
    }
    let stages = ["试点", "中期", "后期", "首月", "次月"];
    let Some(stage) = stages.iter().find(|s| question.contains(**s)) else { return true };
    if !["多少", "几元", "月价", "价格", "收费"].iter().any(|s| question.contains(s)) {
        return true;
    }
    if ["撤销", "已撤回", "失效", "取消", "作废"].iter().any(|s| body.contains(s)) {
        return false;
    }
    let mut choice = None;
    for clause in body.split_inclusive(['。','？','?','！','\n','；',';']) {
        if clause.contains(['？','?']) { continue; }
        for raw in clause.split(['，',',','、']) {
            let piece = raw.trim();
            if !piece.contains(*stage) || piece.chars().count()>SNIPPET_MAX_CHARS ||
               ["也许","假设","待定","可能","尚未","并非","不是","未定","未经确认","非正式","还未","已改","不收","已停用","不再"].iter().any(|s| piece.contains(s)) ||
               MONEY.find_iter(piece).count() != 1 ||
               stages.iter().any(|s| s != stage && piece.contains(s)) {
                continue;
            }
            if choice.is_some_and(|old| old != piece) { return false; }
            choice = Some(piece);
        }
    }
    let Some(chosen) = choice else { return false; };
    *body = chosen.to_owned();
    true
}

#[cfg(test)]
mod pulse_44_tests {
    use super::*;
    #[test]
    fn directional_alternatives_do_not_change_manual_lookup() {
        for (q, ok, wrong) in [
            ("海湾文化馆何时创办？","文化馆于2001年成立。","文化馆于2001年关闭。"),
            ("列车几点到达？","列车于15:31到站。","列车于15:31出发。"),
            ("哪组在东门集合？","甲组在东门集合。","乙组在西门集合。"),
            ("When was the studio founded?","It opened in 2012.","It closed in 2012."),
        ] {
            let mut text = wrong.to_owned();
            assert!(!offline_direction(q,&text),"{q}");
            assert!(focus_typed_evidence(q,&mut text));
            assert!(offline_direction(q,ok));
            assert_eq!(text,wrong);
            assert!(focus_typed_evidence(q,&mut ok.to_owned()));
        }
        assert!(offline_direction("文化馆何时开业？","2012年开业，2019年关闭。"));
        assert!(offline_direction("核实原文，文化馆何时开业？","2019年关闭。"));
        assert!(offline_direction("When was it opened?","Unknown. It was closed in 2004."));
    }
    #[test]
    fn bind_phase_before_clipping() {
        let q = "试点月价多少？";
        let mut body = "中期15元，试点10元，后期19.9元".to_string();
        assert!(focus_typed_evidence(q, &mut body));
        assert_eq!(body,"试点10元");
        let mut transfer = "是否由乙把收据交给甲？由甲把收据交给乙。".to_string();
        assert!(focus_typed_evidence("收据由谁递出？",&mut transfer));
        assert_eq!(transfer,"由甲把收据交给乙。");
        assert!(!focus_typed_evidence("材料交给谁？",&mut transfer));
        for other in ["中期15元", "试点10元？", "试点价格10元。试点价格15元。", "试点10元，已取消", "试点不是10元。", "试点原价10元改成15元。"] {
            assert!(!focus_typed_evidence(q,&mut other.to_owned()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(dwell: u32, cooldown: u32) -> RecallConfig {
        RecallConfig { enabled: true, min_score: 0.6, dwell_turns: dwell, cooldown_turns: cooldown, remote: RemoteRecallConfig::default() }
    }

    fn hit(ptr: &str, score: f64, source: &str) -> Hit {
        let t = if source == ngram::DOCS_SOURCE { 0 } else { 1_796_705_110_000 };
        Hit { ptr: ptr.into(), t, kind: "user".into(), text: format!("{ptr} 的正文：番茄炒蛋要先炒蛋"), score, source: source.into() }
    }

    fn set(words: &[&str]) -> BTreeSet<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn jaccard_basics() {
        assert_eq!(jaccard(&set(&[]), &set(&[])), 0.0);
        assert_eq!(jaccard(&set(&["番茄", "炒蛋"]), &set(&["番茄", "炒蛋"])), 1.0);
        assert_eq!(jaccard(&set(&["番茄", "炒蛋"]), &set(&["番茄", "米饭", "汤"])), 0.25);
    }

    /// 片段不超过上限、围着命中的词截、空白压平；包尾那段不超过 400 字、带门牌和「不一定相关」。
    #[test]
    fn snippet_and_tail_text_limits() {
        let text = format!("{}\n\n番茄炒蛋要先炒蛋{}", "前面很长的铺垫。".repeat(60), "后面也很长。".repeat(60));
        let terms = ngram::tokenize("番茄炒蛋");
        let s = snippet(&text, &terms, SNIPPET_MAX_CHARS);
        assert!(s.chars().count() <= SNIPPET_MAX_CHARS, "{}", s.chars().count());
        assert!(s.contains("番茄炒蛋要先炒蛋") && s.starts_with('…') && s.ends_with('…') && !s.contains('\n'), "{s}");
        assert_eq!(snippet("  短的\n一段  ", &terms, 200), "短的 一段");
        let pick = RecallPick {
            ptr: "墨:12".into(),
            snippet: "长".repeat(500),
            needs_review: false,
            score: 0.875,
            surface: Surface::Ledger,
            origin: Some("来自 书房电脑".into()),
            session_id: None,
            session_title: None,
            t: Some("2026-12-01T09:30:00+08:00".into()),
            dwell: 2,
        };
        let t = pick.tail_text();
        let checked = RecallPick { needs_review:true, ..pick.clone() };
        let flagged = checked.tail_text();
        assert!(flagged.contains("证据待核实"));
        assert!(flagged.matches('长').count() >= t.matches('长').count());
        assert_eq!(checked.note().snippet, pick.note().snippet);
        assert!(t.chars().count() <= BLOCK_MAX_CHARS, "{}", t.chars().count());
        assert!(t.starts_with(HEADER) && t.contains("不一定相关") && t.contains("门牌：墨:12（账本，2026-12-01，相关度 0.88，来自 书房电脑）"), "{t}");
        assert!(t.ends_with(FOOTER), "片段截短，结尾的提示保留：{t}");
        let n = pick.note();
        assert_eq!((n.surface.as_str(), n.origin.as_deref(), n.score, n.t.as_deref()), ("ledger", Some("来自 书房电脑"), 0.875, Some("2026-12-01T09:30:00+08:00")));
        // 会话帧：带会话标题
        let s = RecallPick { ptr: "v4log:s_0123456789abcdef#seq=3".into(), surface: Surface::Sessions, session_title: Some("周末做饭".into()), origin: None, ..pick };
        assert!(s.tail_text().contains("门牌：v4log:s_0123456789abcdef#seq=3（过往对话「周末做饭」，2026-12-01，相关度 0.88）"), "{}", s.tail_text());
        assert_eq!(local_time(0), None, "书房条目没有时间");
        let lt = local_time(1_796_705_110_000).unwrap();
        assert!(chrono::DateTime::parse_from_rfc3339(&lt).is_ok() && !lt.ends_with('Z'), "本地时区 RFC 3339：{lt}");
    }

    /// 话题驻留：第一轮算 1；本轮和上一轮的词集合 Jaccard ≥ 0.2 才累加，换话题从 1 重新数。
    #[test]
    fn dwell_counts_consecutive_topic_turns() {
        let r = Recaller::new();
        let c = cfg(2, 4);
        let t = |s: &str| ngram::tokenize(s);
        assert_eq!(r.advance(&c, "s1", &t("番茄炒蛋怎么做")), None, "第一轮只驻留 1 轮");
        assert_eq!(r.advance(&c, "s1", &t("番茄炒蛋要放糖吗")), Some((2, 2)));
        assert_eq!(r.advance(&c, "s1", &t("番茄炒蛋放多少盐")), Some((3, 3)));
        assert_eq!(r.advance(&c, "s1", &t("明天天气怎么样")), None, "换话题");
        assert_eq!(r.advance(&c, "s2", &t("番茄炒蛋")), None, "按会话分开记");
        assert_eq!(r.advance(&cfg(1, 4), "s3", &t("番茄炒蛋")), Some((1, 1)), "dwell_turns = 1：第一轮就可以放");
        assert_eq!(r.advance(&cfg(1, 4), "s3", &t("   ")), None, "没有可检索的词");
    }

    /// 挑选：跳过当前会话最近的帧和冷却中的门牌；只看剩下最高的那条够不够 min_score；冷却过了可以再放。
    #[test]
    fn pick_skips_recent_and_cooling() {
        let r = Recaller::new();
        let c = cfg(1, 2);
        let sid = "s_0123456789abcdef";
        let hits = vec![
            hit(&format!("v4log:{sid}#seq=95"), 1.0, &format!("session-{sid}")),
            hit("墨:7", 0.8, "ledger"),
            hit(&format!("v4log:{sid}#seq=3"), 0.7, &format!("session-{sid}")),
            hit("file:soul/10-宪章/01-我是谁.md:2", 0.5, "soul-docs"),
        ];
        let terms = ngram::tokenize("番茄炒蛋");
        let first = r.pick(&c, "s_other00000000000", 0, 1, &hits[2..3], 60, &terms).unwrap();
        assert_eq!((first.session_id.as_deref(), first.t.is_some()), (Some(sid), true), "会话帧带会话 id 和时间");
        let turn = |n: u64| r.pick(&c, sid, n, 1, &hits, 60, &terms).map(|p| (p.ptr, p.surface));
        assert_eq!(turn(1), Some(("墨:7".to_string(), Surface::Ledger)), "当前会话 seq ≥ 60 的命中不算");
        assert_eq!(turn(2), Some((format!("v4log:{sid}#seq=3"), Surface::Sessions)), "墨:7 在冷却：取下一条");
        assert_eq!(turn(3), None, "剩下最高的只有 0.5，不够 0.6");
        // 过了冷却（advance 负责清）：第 4 轮墨:7 又能放
        let mut states = r.states();
        let st = states.get_mut(sid).unwrap();
        st.pushed.retain(|_, at| 4 - *at <= 2);
        drop(states);
        assert_eq!(turn(4).map(|p| p.0), Some("墨:7".to_string()));
        assert!(is_recent_here(&format!("v4log:{sid}#seq=60"), sid, 60) && !is_recent_here("v4log:s_ffffffffffffffff#seq=99", sid, 60));
    }
}
