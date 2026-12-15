//! 基于 `rusqlite` 的轻量 SQLite 持久化层。
//!
//! 包含四张核心表：
//! - `chat_logs`：聊天流水记录；
//! - `contact_profiles`：群/好友小档案（备注、头衔、印象）；
//! - `token_usage`：模型 Token 用量账本与汇总统计；
//! - `outbox_queue`：断线补发队列持久化表。

use std::path::Path;

use parking_lot::Mutex;
use rusqlite::{params, Connection, Result as SqlResult};
use serde::{Deserialize, Serialize};

use crate::onebot::now_millis;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatLogEntry {
    pub id: i64,
    pub chat_id: String,
    pub sender_id: String,
    pub sender_name: String,
    pub role: String,
    pub content: String,
    pub message_id: Option<i64>,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactProfile {
    pub target_id: String,
    pub kind: String,
    pub display_name: String,
    pub title: String,
    pub notes: String,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsageRecord {
    pub id: i64,
    pub session_id: String,
    pub chat_id: String,
    pub model: String,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cached_tokens: u64,
    pub cost_usd: f64,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsageSummary {
    pub total_calls: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cached_tokens: u64,
    pub total_tokens: u64,
    pub total_cost_usd: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedOutboxRow {
    pub id: String,
    pub action: String,
    pub chat_id: String,
    pub params_json: String,
    pub note: String,
    pub kind: String,
    pub created_at_ms: u64,
    pub expires_at_ms: u64,
    pub attempts: u32,
    pub next_at_ms: u64,
}

pub struct AurabotStorage {
    conn: Mutex<Connection>,
}

impl AurabotStorage {
    pub fn open_in_memory() -> SqlResult<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn)
    }

    pub fn open_file(path: &Path) -> SqlResult<Self> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)?;
        let _ = conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;");
        Self::init(conn)
    }

    fn init(conn: Connection) -> SqlResult<Self> {
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS chat_logs (
                id            INTEGER PRIMARY KEY AUTOINCREMENT,
                chat_id       TEXT NOT NULL,
                sender_id     TEXT NOT NULL,
                sender_name   TEXT NOT NULL,
                role          TEXT NOT NULL,
                content       TEXT NOT NULL,
                message_id    INTEGER,
                created_at_ms INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_chat_logs_chat_time
                ON chat_logs (chat_id, created_at_ms DESC);

            CREATE TABLE IF NOT EXISTS contact_profiles (
                target_id     TEXT PRIMARY KEY,
                kind          TEXT NOT NULL,
                display_name  TEXT NOT NULL,
                title         TEXT NOT NULL DEFAULT '',
                notes         TEXT NOT NULL DEFAULT '',
                updated_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS token_usage (
                id                INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id        TEXT NOT NULL,
                chat_id           TEXT NOT NULL,
                model             TEXT NOT NULL,
                prompt_tokens     INTEGER NOT NULL,
                completion_tokens INTEGER NOT NULL,
                cached_tokens     INTEGER NOT NULL DEFAULT 0,
                cost_usd          REAL NOT NULL DEFAULT 0.0,
                created_at_ms     INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_token_usage_time
                ON token_usage (created_at_ms DESC);

            CREATE TABLE IF NOT EXISTS outbox_queue (
                id            TEXT PRIMARY KEY,
                action        TEXT NOT NULL,
                chat_id       TEXT NOT NULL,
                params_json   TEXT NOT NULL,
                note          TEXT NOT NULL DEFAULT '',
                kind          TEXT NOT NULL DEFAULT 'reply',
                created_at_ms INTEGER NOT NULL,
                expires_at_ms INTEGER NOT NULL,
                attempts      INTEGER NOT NULL DEFAULT 0,
                next_at_ms    INTEGER NOT NULL
            );
            ",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// 写入一条聊天流水。
    pub fn append_chat_log(
        &self,
        chat_id: &str,
        sender_id: &str,
        sender_name: &str,
        role: &str,
        content: &str,
        message_id: Option<i64>,
        created_at_ms: Option<u64>,
    ) -> SqlResult<i64> {
        let ts = created_at_ms.unwrap_or_else(now_millis) as i64;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO chat_logs (chat_id, sender_id, sender_name, role, content, message_id, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![chat_id, sender_id, sender_name, role, content, message_id, ts],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// 按时间倒序查询聊天流水（`chat_id` 为 `None` 时返回全局最近流水）。
    pub fn list_chat_logs(
        &self,
        chat_id: Option<&str>,
        limit: usize,
    ) -> SqlResult<Vec<ChatLogEntry>> {
        let lim = limit.clamp(1, 500) as i64;
        let conn = self.conn.lock();
        let mut out = Vec::new();
        if let Some(cid) = chat_id {
            let mut stmt = conn.prepare(
                "SELECT id, chat_id, sender_id, sender_name, role, content, message_id, created_at_ms
                 FROM chat_logs WHERE chat_id = ?1 ORDER BY created_at_ms DESC, id DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![cid, lim], |row| {
                Ok(ChatLogEntry {
                    id: row.get(0)?,
                    chat_id: row.get(1)?,
                    sender_id: row.get(2)?,
                    sender_name: row.get(3)?,
                    role: row.get(4)?,
                    content: row.get(5)?,
                    message_id: row.get(6)?,
                    created_at_ms: row.get::<_, i64>(7)?.max(0) as u64,
                })
            })?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, chat_id, sender_id, sender_name, role, content, message_id, created_at_ms
                 FROM chat_logs ORDER BY created_at_ms DESC, id DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![lim], |row| {
                Ok(ChatLogEntry {
                    id: row.get(0)?,
                    chat_id: row.get(1)?,
                    sender_id: row.get(2)?,
                    sender_name: row.get(3)?,
                    role: row.get(4)?,
                    content: row.get(5)?,
                    message_id: row.get(6)?,
                    created_at_ms: row.get::<_, i64>(7)?.max(0) as u64,
                })
            })?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    /// 写入或更新群/好友小档案。
    pub fn upsert_profile(&self, profile: &ContactProfile) -> SqlResult<()> {
        let ts = if profile.updated_at_ms == 0 {
            now_millis()
        } else {
            profile.updated_at_ms
        } as i64;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO contact_profiles (target_id, kind, display_name, title, notes, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(target_id) DO UPDATE SET
                 kind = excluded.kind,
                 display_name = excluded.display_name,
                 title = excluded.title,
                 notes = excluded.notes,
                 updated_at_ms = excluded.updated_at_ms",
            params![
                profile.target_id,
                profile.kind,
                profile.display_name,
                profile.title,
                profile.notes,
                ts
            ],
        )?;
        Ok(())
    }

    pub fn get_profile(&self, target_id: &str) -> SqlResult<Option<ContactProfile>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT target_id, kind, display_name, title, notes, updated_at_ms
             FROM contact_profiles WHERE target_id = ?1",
        )?;
        let mut rows = stmt.query(params![target_id])?;
        if let Some(row) = rows.next()? {
            Ok(Some(ContactProfile {
                target_id: row.get(0)?,
                kind: row.get(1)?,
                display_name: row.get(2)?,
                title: row.get(3)?,
                notes: row.get(4)?,
                updated_at_ms: row.get::<_, i64>(5)?.max(0) as u64,
            }))
        } else {
            Ok(None)
        }
    }

    pub fn list_profiles(&self, limit: usize) -> SqlResult<Vec<ContactProfile>> {
        let lim = limit.clamp(1, 500) as i64;
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT target_id, kind, display_name, title, notes, updated_at_ms
             FROM contact_profiles ORDER BY updated_at_ms DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![lim], |row| {
            Ok(ContactProfile {
                target_id: row.get(0)?,
                kind: row.get(1)?,
                display_name: row.get(2)?,
                title: row.get(3)?,
                notes: row.get(4)?,
                updated_at_ms: row.get::<_, i64>(5)?.max(0) as u64,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// 记一笔 Token 用量账本。
    #[allow(clippy::too_many_arguments)]
    pub fn record_token_usage(
        &self,
        session_id: &str,
        chat_id: &str,
        model: &str,
        prompt_tokens: u64,
        completion_tokens: u64,
        cached_tokens: u64,
        cost_usd: f64,
        created_at_ms: Option<u64>,
    ) -> SqlResult<i64> {
        let ts = created_at_ms.unwrap_or_else(now_millis) as i64;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO token_usage
                (session_id, chat_id, model, prompt_tokens, completion_tokens, cached_tokens, cost_usd, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                session_id,
                chat_id,
                model,
                prompt_tokens as i64,
                completion_tokens as i64,
                cached_tokens as i64,
                cost_usd,
                ts
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// 聚合统计 `since_ms` 之后的 Token 用量（`summarize_usage_since` 的兼容入口）。
    pub fn summarize_usage(&self, since_ms: u64) -> SqlResult<TokenUsageSummary> {
        self.summarize_usage_since(since_ms)
    }

    /// 按起始时间戳聚合统计 `[since_ms, +∞)` 窗口内的 Token 用量与成本。
    pub fn summarize_usage_since(&self, since_ms: u64) -> SqlResult<TokenUsageSummary> {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT
                COUNT(*),
                COALESCE(SUM(prompt_tokens), 0),
                COALESCE(SUM(completion_tokens), 0),
                COALESCE(SUM(cached_tokens), 0),
                COALESCE(SUM(cost_usd), 0.0)
             FROM token_usage
             WHERE created_at_ms >= ?1",
            params![since_ms as i64],
            |row| {
                let total_calls = row.get::<_, i64>(0)?.max(0) as u64;
                let prompt_tokens = row.get::<_, i64>(1)?.max(0) as u64;
                let completion_tokens = row.get::<_, i64>(2)?.max(0) as u64;
                let cached_tokens = row.get::<_, i64>(3)?.max(0) as u64;
                let total_cost_usd = row.get::<_, f64>(4)?;
                Ok(TokenUsageSummary {
                    total_calls,
                    prompt_tokens,
                    completion_tokens,
                    cached_tokens,
                    total_tokens: prompt_tokens.saturating_add(completion_tokens),
                    total_cost_usd,
                })
            },
        )
    }

    pub fn recent_usage(&self, limit: usize) -> SqlResult<Vec<TokenUsageRecord>> {
        let lim = limit.clamp(1, 200) as i64;
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, session_id, chat_id, model, prompt_tokens, completion_tokens, cached_tokens, cost_usd, created_at_ms
             FROM token_usage ORDER BY created_at_ms DESC, id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![lim], |row| {
            Ok(TokenUsageRecord {
                id: row.get(0)?,
                session_id: row.get(1)?,
                chat_id: row.get(2)?,
                model: row.get(3)?,
                prompt_tokens: row.get::<_, i64>(4)?.max(0) as u64,
                completion_tokens: row.get::<_, i64>(5)?.max(0) as u64,
                cached_tokens: row.get::<_, i64>(6)?.max(0) as u64,
                cost_usd: row.get(7)?,
                created_at_ms: row.get::<_, i64>(8)?.max(0) as u64,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// 写入一条 SQLite 补发队列记录。
    pub fn push_outbox(&self, row: &PersistedOutboxRow) -> SqlResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR REPLACE INTO outbox_queue
                (id, action, chat_id, params_json, note, kind, created_at_ms, expires_at_ms, attempts, next_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                row.id,
                row.action,
                row.chat_id,
                row.params_json,
                row.note,
                row.kind,
                row.created_at_ms as i64,
                row.expires_at_ms as i64,
                row.attempts as i64,
                row.next_at_ms as i64,
            ],
        )?;
        Ok(())
    }

    pub fn prune_expired_outbox(&self, now_ms: u64) -> SqlResult<usize> {
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM outbox_queue WHERE expires_at_ms <= ?1",
            params![now_ms as i64],
        )
    }

    pub fn list_outbox(&self) -> SqlResult<Vec<PersistedOutboxRow>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, action, chat_id, params_json, note, kind, created_at_ms, expires_at_ms, attempts, next_at_ms
             FROM outbox_queue ORDER BY created_at_ms ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(PersistedOutboxRow {
                id: row.get(0)?,
                action: row.get(1)?,
                chat_id: row.get(2)?,
                params_json: row.get(3)?,
                note: row.get(4)?,
                kind: row.get(5)?,
                created_at_ms: row.get::<_, i64>(6)?.max(0) as u64,
                expires_at_ms: row.get::<_, i64>(7)?.max(0) as u64,
                attempts: row.get::<_, i64>(8)?.max(0) as u32,
                next_at_ms: row.get::<_, i64>(9)?.max(0) as u64,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn delete_outbox(&self, id: &str) -> SqlResult<usize> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM outbox_queue WHERE id = ?1", params![id])
    }
}
