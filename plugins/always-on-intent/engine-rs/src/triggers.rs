//! SM-A: Dual-source trigger lifecycle state machine (`system_preset`, `model_timer`, `model_watch`),
//! `TRIAL_EXPIRED` non-deadlock semantics, normalized tombstones (`sha256(kind|normalizedTarget)`),
//! `ephemeral` guardrails (`chainDepth <= 1`, daily/active caps, closed-set purpose, no model anchors),
//! and persistent global rolling L2 invitation budget (`<= 3/h`, `<= 12/day`, single active slot).

use crate::dsl::{is_valid_trigger_kind, normalize_domain, sanitize_human_text};
use crate::safe_fs::{safe_clamp_i64, safe_truncate_chars};
use crate::sha256::sha256_hex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const EPHEMERAL_MAX_CHAIN_DEPTH: u8 = 1;
pub const EPHEMERAL_MAX_DAILY_CREATES: u32 = 24;
pub const EPHEMERAL_MAX_ACTIVE: usize = 12;
pub const EPHEMERAL_MIN_DELAY_SEC: i64 = 60;
pub const EPHEMERAL_TIMER_MAX_TTL_SEC: i64 = 72 * 3600;
pub const EPHEMERAL_WATCH_MAX_TTL_SEC: i64 = 24 * 3600;

pub const PERSISTENT_COOLDOWN_MIN_SEC: i64 = 300;
pub const PERSISTENT_COOLDOWN_MAX_SEC: i64 = 6 * 3600;
pub const TRIAL_DURATION_MS: i64 = 72 * 3600 * 1000;

pub const GLOBAL_L2_MAX_PER_HOUR: usize = 3;
pub const GLOBAL_L2_MAX_PER_DAY: usize = 12;
pub const GLOBAL_L2_REJECT_BACKOFF_MS: i64 = 30 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerSource {
    SystemPreset,
    ModelTimer,
    ModelWatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerScope {
    Persistent,
    Ephemeral,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TriggerStatus {
    Proposed,
    Trial,
    Active,
    Cooldown,
    Paused,
    TrialExpired,
    Removed,
    Fired,
}

/// Closed-set ephemeral mount purpose (no model-supplied freeform prose or anchors).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EphemeralIntentCode {
    FollowupTask,
    RemindProgress,
    CheckErrorRecovery,
    WrapUpCheck,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EphemeralMountRequest {
    pub source: TriggerSource,
    pub target: String,
    pub delay_sec: i64,
    pub ttl_sec: i64,
    pub intent_code: EphemeralIntentCode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerEntry {
    pub id: String,
    pub source: TriggerSource,
    pub scope: TriggerScope,
    pub kind: String,
    pub normalized_target: String,
    pub status: TriggerStatus,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub cooldown_sec: i64,
    pub min_cooldown_sec: i64,
    pub max_cooldown_sec: i64,
    #[serde(default)]
    pub cooldown_until_ms: i64,
    #[serde(default)]
    pub trial_expires_at_ms: Option<i64>,
    #[serde(default)]
    pub fire_at_ms: Option<i64>,
    #[serde(default)]
    pub expires_at_ms: Option<i64>,
    #[serde(default)]
    pub chain_depth: u8,
    #[serde(default)]
    pub intent_code: Option<EphemeralIntentCode>,
    #[serde(default)]
    pub fire_count: u32,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub sensor_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TombstoneEntry {
    pub key: String,
    pub kind: String,
    pub normalized_target: String,
    pub created_at_ms: i64,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalBudgetState {
    #[serde(default)]
    pub l2_invite_timestamps_ms: Vec<i64>,
    #[serde(default)]
    pub active_invite_id: Option<String>,
    #[serde(default)]
    pub consecutive_rejects: u32,
    #[serde(default)]
    pub backoff_until_ms: i64,
    #[serde(default)]
    pub ephemeral_day_bucket: i64,
    #[serde(default)]
    pub ephemeral_created_today: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerRegistry {
    pub schema: String,
    pub updated_at_ms: i64,
    pub triggers: Vec<TriggerEntry>,
    #[serde(default)]
    pub tombstones: HashMap<String, TombstoneEntry>,
    #[serde(default)]
    pub budget: GlobalBudgetState,
}

pub fn normalize_target_key(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    let stripped = lower.strip_suffix(".exe").unwrap_or(&lower);
    let cleaned: String = stripped
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.'))
        .collect();
    let clipped = safe_truncate_chars(&cleaned, 64);
    if clipped.is_empty() {
        "generic".to_string()
    } else {
        clipped
    }
}

pub fn tombstone_hash(kind: &str, normalized_target: &str) -> String {
    let k = kind.trim().to_ascii_lowercase();
    let t = normalize_target_key(normalized_target);
    sha256_hex(format!("{k}|{t}").as_bytes())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BudgetBlockReason {
    ActiveInviteSlotBusy(String),
    HourlyL2CapReached,
    DailyL2CapReached,
    RejectBackoffActive(i64),
    TriggerNotReady(String),
}

impl BudgetBlockReason {
    pub fn code(&self) -> &'static str {
        match self {
            BudgetBlockReason::ActiveInviteSlotBusy(_) => "active_invite_slot_busy",
            BudgetBlockReason::HourlyL2CapReached => "hourly_l2_cap_reached",
            BudgetBlockReason::DailyL2CapReached => "daily_l2_cap_reached",
            BudgetBlockReason::RejectBackoffActive(_) => "reject_backoff_active",
            BudgetBlockReason::TriggerNotReady(_) => "trigger_not_ready",
        }
    }
}

impl TriggerRegistry {
    pub fn seed_default(now_ms: i64) -> Self {
        let presets = vec![
            (
                "trg_sys_stuck_bounce",
                "stuck_bounce",
                "ide_docs",
                600,
                300,
                7200,
                "开发/查文档卡壳切窗",
                "task",
                "在 IDE、终端、文档之间低输入高频来回切窗时触发",
                "windows_foreground",
            ),
            (
                "trg_sys_error_dialog",
                "error_dialog",
                "desktop_error",
                600,
                300,
                7200,
                "错误弹窗或报错信号",
                "task",
                "检测到编译/运行报错窗口或显著异常提示时触发",
                "windows_foreground",
            ),
            (
                "trg_sys_download_burst",
                "download_burst",
                "downloads_dir",
                900,
                300,
                14400,
                "下载目录突增文件",
                "task",
                "短时间下载多个文件后提示整理归档",
                "fs_downloads",
            ),
            (
                "trg_sys_leisure_steady",
                "leisure_steady",
                "leisure_media",
                1200,
                600,
                14400,
                "休闲娱乐平稳停留",
                "life",
                "看视频、听歌或日常轻浏览稳定停留一段时间时触发",
                "windows_foreground",
            ),
            (
                "trg_sys_session_wrap",
                "session_wrap",
                "session_end",
                1200,
                600,
                14400,
                "长任务告一段落",
                "mixed",
                "连续专注较长时间后切离或进入空闲停顿时触发",
                "windows_foreground",
            ),
        ];

        let triggers = presets
            .into_iter()
            .map(|(id, kind, target, cd, min_cd, max_cd, label, domain, desc, sensor_key)| TriggerEntry {
                id: id.to_string(),
                source: TriggerSource::SystemPreset,
                scope: TriggerScope::Persistent,
                kind: kind.to_string(),
                normalized_target: normalize_target_key(target),
                status: TriggerStatus::Active,
                created_at_ms: now_ms,
                updated_at_ms: now_ms,
                cooldown_sec: cd,
                min_cooldown_sec: min_cd,
                max_cooldown_sec: max_cd,
                cooldown_until_ms: 0,
                trial_expires_at_ms: None,
                fire_at_ms: None,
                expires_at_ms: None,
                chain_depth: 0,
                intent_code: None,
                fire_count: 0,
                label: label.to_string(),
                domain: domain.to_string(),
                description: desc.to_string(),
                sensor_key: sensor_key.to_string(),
            })
            .collect();

        Self {
            schema: "agent-soul/always-on-triggers/v2.1".to_string(),
            updated_at_ms: now_ms,
            triggers,
            tombstones: HashMap::new(),
            budget: GlobalBudgetState::default(),
        }
    }

    pub fn is_tombstoned(&self, kind: &str, target: &str) -> bool {
        let key = tombstone_hash(kind, target);
        self.tombstones.contains_key(&key)
    }

    /// Model proposes a new persistent trigger (`PROPOSED`); never auto-activates.
    pub fn propose_persistent_trigger(
        &mut self,
        id: String,
        source: TriggerSource,
        kind: String,
        target: String,
        cooldown_sec: i64,
        now_ms: i64,
    ) -> Result<&TriggerEntry, String> {
        self.propose_persistent_trigger_with_meta(
            id,
            source,
            kind,
            target,
            cooldown_sec,
            String::new(),
            "mixed".to_string(),
            String::new(),
            String::new(),
            now_ms,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn propose_persistent_trigger_with_meta(
        &mut self,
        id: String,
        source: TriggerSource,
        kind: String,
        target: String,
        cooldown_sec: i64,
        label: String,
        domain: String,
        description: String,
        sensor_key: String,
        now_ms: i64,
    ) -> Result<&TriggerEntry, String> {
        if source == TriggerSource::SystemPreset {
            return Err("model cannot propose system_preset source".to_string());
        }
        if !is_valid_trigger_kind(&kind) {
            return Err(format!("INVALID_TRIGGER_KIND: '{kind}' (use built-in or sensor:/life:/task:/custom:<slug>)"));
        }
        let norm = normalize_target_key(&target);
        if self.is_tombstoned(&kind, &norm) {
            return Err(format!(
                "TOMBSTONE_BLOCKED: target '{kind}|{norm}' was previously rejected/removed"
            ));
        }
        if self.triggers.iter().any(|t| t.id == id) {
            return Err(format!("duplicate trigger id: {id}"));
        }
        // Prevent duplicate proposals for the same trigger `kind` when an existing trigger of that kind
        // is already pending approval (`Proposed`) or active/trial/cooldown/paused (except generic timer/watch).
        let is_generic_kind = matches!(kind.as_str(), "model_timer" | "model_watch");
        if !is_generic_kind
            && self.triggers.iter().any(|t| {
                t.kind == kind
                    && matches!(
                        t.status,
                        TriggerStatus::Proposed
                            | TriggerStatus::Trial
                            | TriggerStatus::Active
                            | TriggerStatus::Cooldown
                            | TriggerStatus::Paused
                    )
            })
        {
            return Err(format!(
                "DUPLICATE_TRIGGER_KIND: kind '{kind}' already exists in registry"
            ));
        }
        if is_generic_kind
            && self.triggers.iter().any(|t| {
                t.kind == kind
                    && t.normalized_target == norm
                    && t.status != TriggerStatus::Removed
            })
        {
            return Err(format!(
                "DUPLICATE_TRIGGER_TARGET: '{kind}|{norm}' already exists in registry"
            ));
        }
        let clamped_cd = safe_clamp_i64(
            cooldown_sec,
            PERSISTENT_COOLDOWN_MIN_SEC,
            PERSISTENT_COOLDOWN_MAX_SEC,
        );
        self.triggers.push(TriggerEntry {
            id,
            source,
            scope: TriggerScope::Persistent,
            kind,
            normalized_target: norm,
            status: TriggerStatus::Proposed,
            created_at_ms: now_ms,
            updated_at_ms: now_ms,
            cooldown_sec: clamped_cd,
            min_cooldown_sec: PERSISTENT_COOLDOWN_MIN_SEC,
            max_cooldown_sec: PERSISTENT_COOLDOWN_MAX_SEC,
            cooldown_until_ms: 0,
            trial_expires_at_ms: None,
            fire_at_ms: None,
            expires_at_ms: None,
            chain_depth: 0,
            intent_code: None,
            fire_count: 0,
            label: sanitize_human_text(&label, 48),
            domain: normalize_domain(&domain),
            description: sanitize_human_text(&description, 160),
            sensor_key: normalize_target_key(&sensor_key),
        });
        self.updated_at_ms = now_ms;
        Ok(self.triggers.last().expect("pushed entry exists"))
    }

    /// User directly creates or updates a custom persistent trigger from the workbench.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_user_trigger(
        &mut self,
        id: String,
        source: TriggerSource,
        kind: String,
        target: String,
        cooldown_sec: i64,
        status: TriggerStatus,
        label: String,
        domain: String,
        description: String,
        sensor_key: String,
        now_ms: i64,
    ) -> Result<TriggerEntry, String> {
        if id.is_empty() || id.len() > 64 {
            return Err(format!("invalid trigger id length: {id}"));
        }
        if !is_valid_trigger_kind(&kind) {
            return Err(format!("INVALID_TRIGGER_KIND: '{kind}'"));
        }
        let norm = normalize_target_key(&target);
        let clamped_cd = safe_clamp_i64(
            cooldown_sec,
            PERSISTENT_COOLDOWN_MIN_SEC,
            PERSISTENT_COOLDOWN_MAX_SEC,
        );
        let clean_label = sanitize_human_text(&label, 48);
        let clean_domain = normalize_domain(&domain);
        let clean_desc = sanitize_human_text(&description, 160);
        let clean_sensor = if sensor_key.trim().is_empty() {
            "custom".to_string()
        } else {
            normalize_target_key(&sensor_key)
        };
        let eff_status = match status {
            TriggerStatus::Active | TriggerStatus::Trial | TriggerStatus::Paused => status,
            _ => TriggerStatus::Active,
        };
        if let Some(existing) = self.triggers.iter_mut().find(|t| t.id == id) {
            existing.kind = kind;
            existing.normalized_target = norm;
            existing.cooldown_sec = clamped_cd;
            existing.status = eff_status;
            existing.label = clean_label;
            existing.domain = clean_domain;
            existing.description = clean_desc;
            existing.sensor_key = clean_sensor;
            existing.updated_at_ms = now_ms;
            if eff_status == TriggerStatus::Trial && existing.trial_expires_at_ms.is_none() {
                existing.trial_expires_at_ms = Some(now_ms + TRIAL_DURATION_MS);
            }
            let cloned = existing.clone();
            self.updated_at_ms = now_ms;
            return Ok(cloned);
        }
        let entry = TriggerEntry {
            id,
            source,
            scope: TriggerScope::Persistent,
            kind,
            normalized_target: norm,
            status: eff_status,
            created_at_ms: now_ms,
            updated_at_ms: now_ms,
            cooldown_sec: clamped_cd,
            min_cooldown_sec: PERSISTENT_COOLDOWN_MIN_SEC,
            max_cooldown_sec: PERSISTENT_COOLDOWN_MAX_SEC,
            cooldown_until_ms: 0,
            trial_expires_at_ms: if eff_status == TriggerStatus::Trial {
                Some(now_ms + TRIAL_DURATION_MS)
            } else {
                None
            },
            fire_at_ms: None,
            expires_at_ms: None,
            chain_depth: 0,
            intent_code: None,
            fire_count: 0,
            label: clean_label,
            domain: clean_domain,
            description: clean_desc,
            sensor_key: clean_sensor,
        };
        self.triggers.push(entry.clone());
        self.updated_at_ms = now_ms;
        Ok(entry)
    }

    pub fn remove_tombstone(&mut self, key: &str, now_ms: i64) -> Result<(), String> {
        if self.tombstones.remove(key).is_none() {
            return Err(format!("tombstone not found: {key}"));
        }
        self.updated_at_ms = now_ms;
        Ok(())
    }

    /// User approves a `PROPOSED` trigger into `TRIAL` (72h) or promotes `TRIAL`/`TRIAL_EXPIRED` to `ACTIVE`.
    pub fn approve_trigger(&mut self, id: &str, to_active: bool, now_ms: i64) -> Result<(), String> {
        let entry = self
            .triggers
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or_else(|| format!("trigger not found: {id}"))?;
        if entry.scope != TriggerScope::Persistent {
            return Err("only persistent triggers support user approval".to_string());
        }
        match entry.status {
            TriggerStatus::Proposed => {
                if to_active {
                    entry.status = TriggerStatus::Active;
                    entry.trial_expires_at_ms = None;
                } else {
                    entry.status = TriggerStatus::Trial;
                    entry.trial_expires_at_ms = Some(now_ms + TRIAL_DURATION_MS);
                }
            }
            TriggerStatus::Trial | TriggerStatus::TrialExpired => {
                entry.status = TriggerStatus::Active;
                entry.trial_expires_at_ms = None;
            }
            TriggerStatus::Paused => {
                entry.status = TriggerStatus::Active;
            }
            other => {
                return Err(format!("cannot approve trigger in status {other:?}"));
            }
        }
        entry.updated_at_ms = now_ms;
        self.updated_at_ms = now_ms;
        Ok(())
    }

    /// User explicitly pauses a trigger (`PAUSED` is strictly user-owned; never overwritten by restart).
    pub fn pause_trigger_by_user(&mut self, id: &str, now_ms: i64) -> Result<(), String> {
        let entry = self
            .triggers
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or_else(|| format!("trigger not found: {id}"))?;
        entry.status = TriggerStatus::Paused;
        entry.updated_at_ms = now_ms;
        self.updated_at_ms = now_ms;
        Ok(())
    }

    /// User rejects or deletes a trigger, permanently recording a normalized tombstone.
    pub fn reject_or_remove_trigger(
        &mut self,
        id: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<String, String> {
        let entry = self
            .triggers
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or_else(|| format!("trigger not found: {id}"))?;
        let key = tombstone_hash(&entry.kind, &entry.normalized_target);
        entry.status = TriggerStatus::Removed;
        entry.updated_at_ms = now_ms;
        self.tombstones.insert(
            key.clone(),
            TombstoneEntry {
                key: key.clone(),
                kind: entry.kind.clone(),
                normalized_target: entry.normalized_target.clone(),
                created_at_ms: now_ms,
                reason: safe_truncate_chars(reason, 64),
            },
        );
        self.updated_at_ms = now_ms;
        Ok(key)
    }

    /// Mount an ephemeral one-shot trigger during `EXPANDING` with full v2.1 guardrails.
    pub fn mount_ephemeral(
        &mut self,
        req: &EphemeralMountRequest,
        parent_chain_depth: u8,
        now_ms: i64,
    ) -> Result<TriggerEntry, String> {
        if !matches!(
            req.source,
            TriggerSource::ModelTimer | TriggerSource::ModelWatch
        ) {
            return Err("ephemeral source must be model_timer or model_watch".to_string());
        }
        let next_depth = parent_chain_depth.saturating_add(1);
        if next_depth > EPHEMERAL_MAX_CHAIN_DEPTH {
            return Err(format!(
                "EPHEMERAL_CHAIN_DEPTH_EXCEEDED: depth {next_depth} > {EPHEMERAL_MAX_CHAIN_DEPTH}"
            ));
        }

        let kind = match req.source {
            TriggerSource::ModelTimer => "model_timer",
            TriggerSource::ModelWatch => "model_watch",
            TriggerSource::SystemPreset => unreachable!(),
        };
        let norm_target = normalize_target_key(&req.target);
        if self.is_tombstoned(kind, &norm_target) {
            return Err(format!(
                "TOMBSTONE_BLOCKED: ephemeral target '{kind}|{norm_target}' is tombstoned"
            ));
        }

        if req.delay_sec < EPHEMERAL_MIN_DELAY_SEC {
            return Err(format!(
                "EPHEMERAL_DELAY_TOO_SHORT: {}s < {}s",
                req.delay_sec, EPHEMERAL_MIN_DELAY_SEC
            ));
        }
        let max_ttl = match req.source {
            TriggerSource::ModelTimer => EPHEMERAL_TIMER_MAX_TTL_SEC,
            TriggerSource::ModelWatch => EPHEMERAL_WATCH_MAX_TTL_SEC,
            TriggerSource::SystemPreset => unreachable!(),
        };
        if req.ttl_sec < req.delay_sec || req.ttl_sec > max_ttl {
            return Err(format!(
                "EPHEMERAL_TTL_OUT_OF_BOUNDS: ttl={}s (delay={}s, max={}s)",
                req.ttl_sec, req.delay_sec, max_ttl
            ));
        }

        // Daily creation quota check
        let day_bucket = now_ms / 86_400_000;
        if self.budget.ephemeral_day_bucket != day_bucket {
            self.budget.ephemeral_day_bucket = day_bucket;
            self.budget.ephemeral_created_today = 0;
        }
        if self.budget.ephemeral_created_today >= EPHEMERAL_MAX_DAILY_CREATES {
            return Err(format!(
                "EPHEMERAL_DAILY_CAP_REACHED: {}/{EPHEMERAL_MAX_DAILY_CREATES}",
                self.budget.ephemeral_created_today
            ));
        }

        // Prune expired ephemeral triggers before checking active cap
        self.tick_lifecycle(now_ms);
        let active_eph = self
            .triggers
            .iter()
            .filter(|t| t.scope == TriggerScope::Ephemeral && t.status == TriggerStatus::Active)
            .count();
        if active_eph >= EPHEMERAL_MAX_ACTIVE {
            return Err(format!(
                "EPHEMERAL_ACTIVE_CAP_REACHED: {active_eph}/{EPHEMERAL_MAX_ACTIVE}"
            ));
        }

        let seq = self.budget.ephemeral_created_today + 1;
        let id = format!(
            "eph_{}_{}_{}",
            day_bucket,
            seq,
            &sha256_hex(format!("{now_ms}|{kind}|{norm_target}").as_bytes())[..8]
        );
        let entry = TriggerEntry {
            id,
            source: req.source,
            scope: TriggerScope::Ephemeral,
            kind: kind.to_string(),
            normalized_target: norm_target,
            status: TriggerStatus::Active,
            created_at_ms: now_ms,
            updated_at_ms: now_ms,
            cooldown_sec: 0,
            min_cooldown_sec: 0,
            max_cooldown_sec: 0,
            cooldown_until_ms: 0,
            trial_expires_at_ms: None,
            fire_at_ms: Some(now_ms + req.delay_sec * 1000),
            expires_at_ms: Some(now_ms + req.ttl_sec * 1000),
            chain_depth: next_depth,
            intent_code: Some(req.intent_code),
            fire_count: 0,
            label: format!("临时挂载: {}", req.target),
            domain: "task".to_string(),
            description: String::new(),
            sensor_key: kind.to_string(),
        };
        self.budget.ephemeral_created_today += 1;
        self.triggers.push(entry.clone());
        self.updated_at_ms = now_ms;
        Ok(entry)
    }

    /// Periodic lifecycle tick:
    /// - `COOLDOWN` -> `ACTIVE` when expired.
    /// - `TRIAL` -> `TRIAL_EXPIRED` when trial window expires (NEVER `PAUSED`, preventing deadlock/restart bug).
    /// - `Ephemeral` past `expires_at_ms` -> `Removed`.
    /// - `PAUSED` is NEVER touched automatically.
    pub fn tick_lifecycle(&mut self, now_ms: i64) -> Vec<String> {
        let mut transitions = Vec::new();
        for t in &mut self.triggers {
            match t.status {
                TriggerStatus::Cooldown => {
                    if now_ms >= t.cooldown_until_ms {
                        t.status = TriggerStatus::Active;
                        t.updated_at_ms = now_ms;
                        transitions.push(format!("{}:COOLDOWN->ACTIVE", t.id));
                    }
                }
                TriggerStatus::Trial => {
                    if let Some(exp) = t.trial_expires_at_ms {
                        if now_ms >= exp {
                            t.status = TriggerStatus::TrialExpired;
                            t.updated_at_ms = now_ms;
                            transitions.push(format!("{}:TRIAL->TRIAL_EXPIRED", t.id));
                        }
                    }
                }
                TriggerStatus::Active if t.scope == TriggerScope::Ephemeral => {
                    if let Some(exp) = t.expires_at_ms {
                        if now_ms >= exp {
                            t.status = TriggerStatus::Removed;
                            t.updated_at_ms = now_ms;
                            transitions.push(format!("{}:EPHEMERAL->REMOVED(TTL)", t.id));
                        }
                    }
                }
                _ => {}
            }
        }
        // Retain only recent 24h of L2 timestamps
        let cutoff_24h = now_ms - 86_400_000;
        self.budget
            .l2_invite_timestamps_ms
            .retain(|&ts| ts >= cutoff_24h);
        if !transitions.is_empty() {
            self.updated_at_ms = now_ms;
        }
        transitions
    }

    /// Audit-time cooldown tuning with bidirectional clamping `[min_cooldown_sec, max_cooldown_sec]`.
    pub fn tune_cooldown(
        &mut self,
        trigger_id: &str,
        new_cooldown_sec: i64,
        now_ms: i64,
    ) -> Result<i64, String> {
        let t = self
            .triggers
            .iter_mut()
            .find(|x| x.id == trigger_id)
            .ok_or_else(|| format!("trigger not found: {trigger_id}"))?;
        if t.scope != TriggerScope::Persistent {
            return Err("cannot tune cooldown of ephemeral trigger".to_string());
        }
        let clamped = safe_clamp_i64(new_cooldown_sec, t.min_cooldown_sec, t.max_cooldown_sec);
        t.cooldown_sec = clamped;
        t.updated_at_ms = now_ms;
        self.updated_at_ms = now_ms;
        Ok(clamped)
    }

    /// Find matching runnable trigger (or check explicit trigger_id) and validate readiness.
    pub fn resolve_trigger(&self, trigger_id: Option<&str>, kind: &str) -> Option<&TriggerEntry> {
        if let Some(tid) = trigger_id {
            return self.triggers.iter().find(|t| t.id == tid);
        }
        self.triggers
            .iter()
            .find(|t| t.kind == kind && matches!(t.status, TriggerStatus::Active | TriggerStatus::Trial))
    }

    /// Upfront check for global L2 budget + single active slot + trigger readiness (0-Token gate in `TRIGGERED`).
    pub fn check_l2_budget(&mut self, now_ms: i64) -> Result<(), BudgetBlockReason> {
        let cutoff_24h = now_ms - 86_400_000;
        self.budget
            .l2_invite_timestamps_ms
            .retain(|&ts| ts >= cutoff_24h);

        if let Some(ref active_id) = self.budget.active_invite_id {
            return Err(BudgetBlockReason::ActiveInviteSlotBusy(active_id.clone()));
        }
        if now_ms < self.budget.backoff_until_ms {
            return Err(BudgetBlockReason::RejectBackoffActive(
                self.budget.backoff_until_ms,
            ));
        }
        let cutoff_1h = now_ms - 3_600_000;
        let last_1h = self
            .budget
            .l2_invite_timestamps_ms
            .iter()
            .filter(|&&ts| ts >= cutoff_1h)
            .count();
        if last_1h >= GLOBAL_L2_MAX_PER_HOUR {
            return Err(BudgetBlockReason::HourlyL2CapReached);
        }
        if self.budget.l2_invite_timestamps_ms.len() >= GLOBAL_L2_MAX_PER_DAY {
            return Err(BudgetBlockReason::DailyL2CapReached);
        }
        Ok(())
    }

    /// Mark trigger fired (moving persistent to `COOLDOWN`, ephemeral to `FIRED`).
    pub fn mark_trigger_fired(
        &mut self,
        trigger_id: &str,
        cooldown_multiplier: f64,
        now_ms: i64,
    ) -> Result<(), String> {
        let t = self
            .triggers
            .iter_mut()
            .find(|x| x.id == trigger_id)
            .ok_or_else(|| format!("trigger not found: {trigger_id}"))?;
        t.fire_count += 1;
        t.updated_at_ms = now_ms;
        if t.scope == TriggerScope::Ephemeral {
            t.status = TriggerStatus::Fired;
        } else {
            let mult = if cooldown_multiplier.is_finite() {
                cooldown_multiplier.clamp(0.5, 3.0)
            } else {
                1.0
            };
            let eff_cd = safe_clamp_i64(
                ((t.cooldown_sec as f64) * mult).round() as i64,
                t.min_cooldown_sec,
                t.max_cooldown_sec,
            );
            t.cooldown_until_ms = now_ms + eff_cd * 1000;
            if t.status == TriggerStatus::Active {
                t.status = TriggerStatus::Cooldown;
            }
        }
        self.updated_at_ms = now_ms;
        Ok(())
    }

    /// Reserve the single active L2 invitation slot and deduct persistent rolling quota.
    pub fn reserve_l2_slot(
        &mut self,
        invitation_id: &str,
        now_ms: i64,
    ) -> Result<(), BudgetBlockReason> {
        self.check_l2_budget(now_ms)?;
        self.budget.active_invite_id = Some(invitation_id.to_string());
        self.budget.l2_invite_timestamps_ms.push(now_ms);
        self.updated_at_ms = now_ms;
        Ok(())
    }

    /// Release the single active L2 invitation slot and update consecutive rejection backoff.
    pub fn release_l2_slot(&mut self, invitation_id: &str, was_rejected: bool, now_ms: i64) {
        if self.budget.active_invite_id.as_deref() == Some(invitation_id) {
            self.budget.active_invite_id = None;
        }
        if was_rejected {
            self.budget.consecutive_rejects += 1;
            if self.budget.consecutive_rejects >= 2 {
                self.budget.backoff_until_ms = now_ms + GLOBAL_L2_REJECT_BACKOFF_MS;
            }
        } else {
            self.budget.consecutive_rejects = 0;
            self.budget.backoff_until_ms = 0;
        }
        self.updated_at_ms = now_ms;
    }
}
