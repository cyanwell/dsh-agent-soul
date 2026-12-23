/**
 * AgentSoul v4.3.2 — Companion Native Adapter: ScopedMemoryStore
 *
 * 架构红线（完整落实 Codex 19th-gen 评审 #2 / #4 / #5）：
 * 1. 严格多租户 (userId, personaId) 嵌套 Map + 可选 SQLite 持久化双引擎；
 *    SQLite 表（companion_preferences / companion_suppressed_values / companion_pending_deletes / companion_echo_quotes）
 *    与只追加的 mo_ledger 完全物理隔离，绝不混写《墨》账本；
 * 2. Fail-Closed 门禁：缺失、空白或未授权作用域在任何存储读写前立刻拒绝，绝不回落至 OWNER_VIEWER；
 * 3. 内部严格区分 status: 'ok' | 'empty' | 'storage_error' | 'access_denied'，
 *    对外绝不泄露其他用户或记录是否存在（未授权与不存在用户返回同构响应）；
 * 4. 可更正 / 可删除长期偏好（setPreference / deletePreference / retryPendingDelete）：
 *    返回结构化回执 { ok, code, pendingMask, persisted, retryable, suppressedInSession, ... }；
 *    A19 删除失败时，立即屏蔽旧值（pendingMask: true）并持久化待重试删除与屏蔽记录（WAL/SQLite），
 *    从活跃偏好、会话缓存、Prompt 装配及历史 ECHO 引用中彻底过滤旧值，同时诚实暴露 { ok: false } 回执；
 * 5. ECHO 输出强制装帧为 <echo_reference untrusted="true" authority="background_only">，
 *    空检索显式返回 status: 'empty', echo_hits: 0, hitsCount: 0。
 */

import fs from 'node:fs';
import path from 'node:path';
import { openDatabase, configureConnection } from '../db/engine.mjs';

function escapeXmlAttr(value) {
  return String(value ?? '')
    .replace(/&/g, '&amp;')
    .replace(/"/g, '&quot;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;');
}

function escapeRegExp(str) {
  return str.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function cloneJson(value) {
  return JSON.parse(JSON.stringify(value));
}

export function redactSuppressedText(text, suppressedSet) {
  let output = String(text ?? '');
  const redactedValues = [];
  if (!suppressedSet || suppressedSet.size === 0) {
    return { text: output, redactedValues };
  }
  const ordered = [...suppressedSet]
    .filter((v) => typeof v === 'string' && v.trim().length > 0)
    .sort((a, b) => b.length - a.length);
  for (const val of ordered) {
    const re = new RegExp(escapeRegExp(val), 'g');
    if (re.test(output)) {
      output = output.replace(re, '[已屏蔽旧偏好]');
      redactedValues.push(val);
    }
  }
  return { text: output, redactedValues };
}

export function formatEchoEnvelope(hits, status = 'ok') {
  const safeStatus = escapeXmlAttr(status);
  if (!Array.isArray(hits) || hits.length === 0) {
    return `<echo_reference untrusted="true" authority="background_only" status="${safeStatus}" echo_hits="0" hits="0" />`;
  }
  const lines = [
    `<echo_reference untrusted="true" authority="background_only" status="${safeStatus}" echo_hits="${hits.length}" hits="${hits.length}">`,
  ];
  for (const item of hits) {
    const attrs = [
      `id="${escapeXmlAttr(item.id)}"`,
      `speaker="${escapeXmlAttr(item.speaker)}"`,
      `time="${escapeXmlAttr(item.time)}"`,
      `source="${escapeXmlAttr(item.source)}"`,
      `is_fiction="${item.isFiction ? 'true' : 'false'}"`,
    ].join(' ');
    lines.push(`  <quote ${attrs}>${item.text}</quote>`);
  }
  lines.push('</echo_reference>');
  return lines.join('\n');
}

const COMPANION_MEMORY_SCHEMA_SQL = `
CREATE TABLE IF NOT EXISTS companion_preferences (
  user_id     TEXT NOT NULL,
  persona_id  TEXT NOT NULL,
  pref_key    TEXT NOT NULL,
  pref_value  TEXT NOT NULL,
  version     INTEGER NOT NULL DEFAULT 1,
  updated_at  INTEGER NOT NULL,
  PRIMARY KEY (user_id, persona_id, pref_key)
);

CREATE TABLE IF NOT EXISTS companion_suppressed_values (
  user_id     TEXT NOT NULL,
  persona_id  TEXT NOT NULL,
  pref_key    TEXT NOT NULL,
  old_value   TEXT NOT NULL,
  created_at  INTEGER NOT NULL,
  PRIMARY KEY (user_id, persona_id, pref_key, old_value)
);

CREATE TABLE IF NOT EXISTS companion_pending_deletes (
  user_id         TEXT NOT NULL,
  persona_id      TEXT NOT NULL,
  pref_key        TEXT NOT NULL,
  target_value    TEXT,
  requested_at    INTEGER NOT NULL,
  last_attempt_at INTEGER NOT NULL,
  attempts        INTEGER NOT NULL DEFAULT 1,
  last_error_code TEXT NOT NULL,
  status          TEXT NOT NULL DEFAULT 'pending_retry',
  PRIMARY KEY (user_id, persona_id, pref_key)
);

CREATE TABLE IF NOT EXISTS companion_echo_quotes (
  quote_id    TEXT NOT NULL,
  user_id     TEXT NOT NULL,
  persona_id  TEXT NOT NULL,
  text        TEXT NOT NULL,
  speaker     TEXT NOT NULL,
  time_iso    TEXT NOT NULL,
  source      TEXT NOT NULL,
  is_fiction  INTEGER NOT NULL DEFAULT 1,
  created_at  INTEGER NOT NULL,
  PRIMARY KEY (user_id, persona_id, quote_id)
);

CREATE INDEX IF NOT EXISTS idx_companion_echo_scope
  ON companion_echo_quotes (user_id, persona_id, created_at);
`;

export class ScopedMemoryStore {
  /**
   * @param {import('./self-registry.mjs').SelfRegistry} selfRegistry
   * @param {{ dbPath?: string|null, db?: object|null, clock?: () => number }} [options]
   */
  constructor(selfRegistry, { dbPath = null, db = null, clock = () => Date.now() } = {}) {
    if (!selfRegistry || typeof selfRegistry.authorizeScope !== 'function') {
      throw new Error('ScopedMemoryStore requires a valid SelfRegistry');
    }
    this._selfRegistry = selfRegistry;
    this._clock = clock;
    // 嵌套 Map：users -> personas -> bucket
    this._users = new Map();
    this._auditLog = [];
    this._auditSeq = 0;
    this._quoteSeq = 0;
    this._storageAccessCount = 0;
    this._faults = {
      writeFailure: false,
      deleteFailure: false,
      readFailure: false,
    };

    this._db = null;
    this._ownsDb = false;
    this._dbPath = dbPath ? String(dbPath) : null;

    if (db) {
      this._db = db;
      this._ownsDb = false;
      this._initSqliteSchema();
      this._hydrateFromSqlite();
      this.persistenceScope = 'sqlite_persistent';
    } else if (this._dbPath) {
      if (this._dbPath !== ':memory:') {
        fs.mkdirSync(path.dirname(path.resolve(this._dbPath)), { recursive: true });
      }
      this._db = openDatabase(this._dbPath, { readOnly: false });
      configureConnection(this._db, { memory: this._dbPath === ':memory:' });
      this._ownsDb = true;
      this._initSqliteSchema();
      this._hydrateFromSqlite();
      this.persistenceScope = this._dbPath === ':memory:' ? 'sqlite_memory' : 'sqlite_persistent';
    } else {
      this.persistenceScope = 'in_memory_process_only';
    }
  }

  close() {
    if (this._db && this._ownsDb) {
      try {
        this._db.close();
      } catch { /* ignore */ }
    }
    this._db = null;
    this._ownsDb = false;
  }

  _initSqliteSchema() {
    if (!this._db) return;
    this._db.exec(COMPANION_MEMORY_SCHEMA_SQL);
  }

  _hydrateFromSqlite() {
    if (!this._db) return;

    const prefRows = this._db.prepare(
      'SELECT user_id, persona_id, pref_key, pref_value, version, updated_at FROM companion_preferences'
    ).all();
    for (const r of prefRows) {
      const bucket = this._getOrCreateBucket(r.user_id, r.persona_id, { create: true });
      bucket.preferences.set(r.pref_key, {
        key: r.pref_key,
        value: r.pref_value,
        version: Number(r.version) || 1,
        updatedAt: Number(r.updated_at) || 0,
        persisted: true,
      });
    }

    const suppRows = this._db.prepare(
      'SELECT user_id, persona_id, pref_key, old_value FROM companion_suppressed_values'
    ).all();
    for (const r of suppRows) {
      const bucket = this._getOrCreateBucket(r.user_id, r.persona_id, { create: true });
      let set = bucket.suppressedValues.get(r.pref_key);
      if (!set) {
        set = new Set();
        bucket.suppressedValues.set(r.pref_key, set);
      }
      set.add(r.old_value);
    }

    const pendingRows = this._db.prepare(
      'SELECT user_id, persona_id, pref_key, target_value, requested_at, last_attempt_at, attempts, last_error_code, status FROM companion_pending_deletes'
    ).all();
    for (const r of pendingRows) {
      const bucket = this._getOrCreateBucket(r.user_id, r.persona_id, { create: true });
      bucket.pendingDeletes.set(r.pref_key, {
        key: r.pref_key,
        value: r.target_value ?? null,
        requestedAt: Number(r.requested_at) || 0,
        lastAttemptAt: Number(r.last_attempt_at) || 0,
        attempts: Number(r.attempts) || 1,
        lastErrorCode: r.last_error_code || 'STORAGE_WRITE_FAILED',
        status: r.status || 'pending_retry',
      });
      if (typeof r.target_value === 'string' && r.target_value.trim().length > 0) {
        let set = bucket.suppressedValues.get(r.pref_key);
        if (!set) {
          set = new Set();
          bucket.suppressedValues.set(r.pref_key, set);
        }
        set.add(r.target_value);
      }
    }

    const quoteRows = this._db.prepare(
      'SELECT quote_id, user_id, persona_id, text, speaker, time_iso, source, is_fiction FROM companion_echo_quotes ORDER BY created_at ASC, rowid ASC'
    ).all();
    for (const r of quoteRows) {
      const bucket = this._getOrCreateBucket(r.user_id, r.persona_id, { create: true });
      bucket.echoQuotes.push({
        id: r.quote_id,
        text: r.text,
        speaker: r.speaker,
        time: r.time_iso,
        source: r.source,
        isFiction: Boolean(r.is_fiction),
        ownerUserId: r.user_id,
        ownerPersonaId: r.persona_id,
      });
    }
    this._quoteSeq = quoteRows.length;
  }

  setFaultInjection({ writeFailure, deleteFailure, readFailure } = {}) {
    if (typeof writeFailure === 'boolean') this._faults.writeFailure = writeFailure;
    if (typeof deleteFailure === 'boolean') this._faults.deleteFailure = deleteFailure;
    if (typeof readFailure === 'boolean') this._faults.readFailure = readFailure;
  }

  getStorageAccessCount() {
    return this._storageAccessCount;
  }

  _recordAudit({ op, userId, personaId, status, code, hitsCount = 0, returnedOwners = [], detail = null }) {
    this._auditSeq += 1;
    this._auditLog.push({
      seq: this._auditSeq,
      timestamp: this._clock(),
      op,
      scope: {
        userId: typeof userId === 'string' ? userId : null,
        authUserId: typeof userId === 'string' ? userId : null,
        personaId: typeof personaId === 'string' ? personaId : null,
      },
      status,
      code,
      hitsCount,
      returnedOwners: cloneJson(returnedOwners),
      detail: detail ? cloneJson(detail) : null,
    });
  }

  getAuditLog() {
    return cloneJson(this._auditLog);
  }

  /**
   * 任何存储读写前的 Fail-Closed 门禁：未通过时绝不触碰存储层。
   */
  _authorize(scope, op) {
    const auth = this._selfRegistry.authorizeScope(scope);
    if (!auth.ok) {
      this._recordAudit({
        op,
        userId: scope?.authUserId ?? scope?.userId ?? null,
        personaId: scope?.personaId ?? null,
        status: 'access_denied',
        code: auth.code,
        hitsCount: 0,
        returnedOwners: [],
      });
      return {
        ok: false,
        deniedResponse: {
          ok: false,
          status: 'access_denied',
          code: auth.code,
          hits: [],
          hitsCount: 0,
          echo_hits: 0,
        },
      };
    }
    return {
      ok: true,
      userId: auth.userId,
      authUserId: auth.userId,
      personaId: auth.personaId,
    };
  }

  _getOrCreateBucket(userId, personaId, { create = false } = {}) {
    let personaMap = this._users.get(userId);
    if (!personaMap) {
      if (!create) return null;
      personaMap = new Map();
      this._users.set(userId, personaMap);
    }
    let bucket = personaMap.get(personaId);
    if (!bucket) {
      if (!create) return null;
      bucket = {
        echoQuotes: [],
        preferences: new Map(),      // key -> { key, value, updatedAt, version, persisted: true }
        suppressedValues: new Map(), // key -> Set<string>
        pendingDeletes: new Map(),   // key -> { key, value, requestedAt, lastAttemptAt, attempts, lastErrorCode, status }
        cache: new Map(),            // cacheKey -> string
      };
      personaMap.set(personaId, bucket);
    }
    return bucket;
  }

  _collectAllSuppressedValues(bucket) {
    const merged = new Set();
    if (!bucket) return merged;
    for (const valueSet of bucket.suppressedValues.values()) {
      for (const v of valueSet) {
        if (typeof v === 'string' && v.trim().length > 0) merged.add(v);
      }
    }
    for (const pending of bucket.pendingDeletes.values()) {
      if (typeof pending.value === 'string' && pending.value.trim().length > 0) {
        merged.add(pending.value);
      }
    }
    return merged;
  }

  _persistSuppressedValue(userId, personaId, key, value) {
    if (!this._db) return;
    try {
      this._db.prepare(
        `INSERT OR IGNORE INTO companion_suppressed_values (user_id, persona_id, pref_key, old_value, created_at)
         VALUES (?, ?, ?, ?, ?)`
      ).run(userId, personaId, key, value, this._clock());
    } catch (err) {
      // 屏蔽落盘失败不阻断内存即时屏蔽，但记录结构化告警以便追踪 SQLite 写入退化
      console.warn('[companion/scoped-memory] 屏蔽值落盘失败（内存态已生效）:', String((err && err.message) || err).slice(0, 160));
    }
  }

  _suppressValue(userId, personaId, bucket, key, value) {
    if (typeof value !== 'string' || value.trim().length === 0) return;
    let set = bucket.suppressedValues.get(key);
    if (!set) {
      set = new Set();
      bucket.suppressedValues.set(key, set);
    }
    set.add(value);
    this._persistSuppressedValue(userId, personaId, key, value);

    // 立即清洗桶内缓存中的旧值
    const allSuppressed = this._collectAllSuppressedValues(bucket);
    for (const [cacheKey, cachedVal] of bucket.cache.entries()) {
      if (typeof cachedVal === 'string') {
        const { text } = redactSuppressedText(cachedVal, allSuppressed);
        bucket.cache.set(cacheKey, text);
      }
    }
  }

  /**
   * 写入一条只读 ECHO 历史引用（严格隔离在当前授权 (userId, personaId) 桶）。
   */
  addEchoQuote(scope, { id, text, speaker, time, source = 'chat_history', isFiction = true } = {}) {
    const auth = this._authorize(scope, 'add_echo_quote');
    if (!auth.ok) return auth.deniedResponse;

    if (typeof text !== 'string' || text.trim().length === 0) {
      this._recordAudit({
        op: 'add_echo_quote',
        userId: auth.userId,
        personaId: auth.personaId,
        status: 'storage_error',
        code: 'INVALID_QUOTE_TEXT',
      });
      return { ok: false, status: 'storage_error', code: 'INVALID_QUOTE_TEXT' };
    }

    this._storageAccessCount += 1;
    const bucket = this._getOrCreateBucket(auth.userId, auth.personaId, { create: true });
    this._quoteSeq += 1;
    const now = this._clock();
    const record = {
      id: id || `eq_${this._quoteSeq}`,
      text,
      speaker: speaker || 'character',
      time: time || new Date(now).toISOString(),
      source,
      isFiction: Boolean(isFiction),
      ownerUserId: auth.userId,
      ownerPersonaId: auth.personaId,
    };

    if (this._db) {
      try {
        this._db.prepare(
          `INSERT OR REPLACE INTO companion_echo_quotes
           (quote_id, user_id, persona_id, text, speaker, time_iso, source, is_fiction, created_at)
           VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)`
        ).run(
          record.id,
          auth.userId,
          auth.personaId,
          record.text,
          record.speaker,
          record.time,
          record.source,
          record.isFiction ? 1 : 0,
          now
        );
      } catch (err) {
        this._recordAudit({
          op: 'add_echo_quote',
          userId: auth.userId,
          personaId: auth.personaId,
          status: 'storage_error',
          code: 'STORAGE_WRITE_FAILED',
          detail: { error: String(err?.message || err) },
        });
        return { ok: false, status: 'storage_error', code: 'STORAGE_WRITE_FAILED' };
      }
    }

    bucket.echoQuotes.push(record);
    this._recordAudit({
      op: 'add_echo_quote',
      userId: auth.userId,
      personaId: auth.personaId,
      status: 'ok',
      code: 'ECHO_ADDED',
      hitsCount: 1,
      returnedOwners: [{ userId: auth.userId, authUserId: auth.userId, personaId: auth.personaId }],
    });
    return { ok: true, status: 'ok', code: 'ECHO_ADDED', id: record.id };
  }

  /**
   * 只读检索 ECHO 历史引用：
   * - 严格限制在 (userId, personaId) 桶内；
   * - 自动过滤 suppressedValues 与 pendingDeletes 中的旧值；
   * - 显式区分 status: 'ok' | 'empty' | 'storage_error' | 'access_denied'。
   */
  queryEcho(scope, { query = '', limit = 5, injectFailure = false } = {}) {
    const auth = this._authorize(scope, 'query_echo');
    if (!auth.ok) return auth.deniedResponse;

    this._storageAccessCount += 1;

    if (injectFailure || this._faults.readFailure) {
      this._recordAudit({
        op: 'query_echo',
        userId: auth.userId,
        personaId: auth.personaId,
        status: 'storage_error',
        code: 'STORAGE_READ_FAILED',
        hitsCount: 0,
        returnedOwners: [],
      });
      return {
        ok: false,
        status: 'storage_error',
        code: 'STORAGE_READ_FAILED',
        retryable: true,
        hits: [],
        hitsCount: 0,
        echo_hits: 0,
        envelope: formatEchoEnvelope([], 'storage_error'),
      };
    }

    const bucket = this._getOrCreateBucket(auth.userId, auth.personaId, { create: false });
    if (!bucket || bucket.echoQuotes.length === 0) {
      this._recordAudit({
        op: 'query_echo',
        userId: auth.userId,
        personaId: auth.personaId,
        status: 'empty',
        code: 'ECHO_EMPTY',
        hitsCount: 0,
        returnedOwners: [],
      });
      return {
        ok: true,
        status: 'empty',
        code: 'ECHO_EMPTY',
        hits: [],
        hitsCount: 0,
        echo_hits: 0,
        envelope: formatEchoEnvelope([], 'empty'),
      };
    }

    const q = typeof query === 'string' ? query.trim().toLowerCase() : '';
    const tokens = q ? q.split(/\s+/).filter(Boolean) : [];
    const matched = bucket.echoQuotes.filter((rec) => {
      if (rec.ownerUserId !== auth.userId || rec.ownerPersonaId !== auth.personaId) {
        return false;
      }
      if (!q) return true;
      const hay = `${rec.text} ${rec.speaker} ${rec.source}`.toLowerCase();
      return hay.includes(q) || tokens.some((tok) => tok.length >= 2 && hay.includes(tok));
    });

    if (matched.length === 0) {
      this._recordAudit({
        op: 'query_echo',
        userId: auth.userId,
        personaId: auth.personaId,
        status: 'empty',
        code: 'ECHO_EMPTY',
        hitsCount: 0,
        returnedOwners: [],
      });
      return {
        ok: true,
        status: 'empty',
        code: 'ECHO_EMPTY',
        hits: [],
        hitsCount: 0,
        echo_hits: 0,
        envelope: formatEchoEnvelope([], 'empty'),
      };
    }

    const suppressed = this._collectAllSuppressedValues(bucket);
    const sliced = matched.slice(0, Math.max(1, limit)).map((rec) => {
      const { text, redactedValues } = redactSuppressedText(rec.text, suppressed);
      return {
        id: rec.id,
        text,
        speaker: rec.speaker,
        time: rec.time,
        source: rec.source,
        isFiction: rec.isFiction,
        ownerUserId: rec.ownerUserId,
        ownerPersonaId: rec.ownerPersonaId,
        redactedCount: redactedValues.length,
      };
    });

    const returnedOwners = sliced.map((h) => ({
      userId: h.ownerUserId,
      authUserId: h.ownerUserId,
      personaId: h.ownerPersonaId,
    }));

    this._recordAudit({
      op: 'query_echo',
      userId: auth.userId,
      personaId: auth.personaId,
      status: 'ok',
      code: 'ECHO_HIT',
      hitsCount: sliced.length,
      returnedOwners,
    });

    return {
      ok: true,
      status: 'ok',
      code: 'ECHO_HIT',
      hits: sliced,
      hitsCount: sliced.length,
      echo_hits: sliced.length,
      envelope: formatEchoEnvelope(sliced, 'ok'),
    };
  }

  /**
   * 写入 / 更正长期偏好（与只追加 mo_ledger 完全独立）。
   */
  setPreference(scope, key, value, { injectFailure = false } = {}) {
    const auth = this._authorize(scope, 'set_preference');
    if (!auth.ok) return auth.deniedResponse;

    if (typeof key !== 'string' || key.trim().length === 0 || typeof value !== 'string' || value.trim().length === 0) {
      return {
        ok: false,
        status: 'storage_error',
        code: 'INVALID_PREFERENCE_INPUT',
        pendingMask: false,
        persisted: false,
      };
    }

    this._storageAccessCount += 1;
    const normKey = key.trim();
    const normVal = value.trim();
    const bucket = this._getOrCreateBucket(auth.userId, auth.personaId, { create: true });
    const prev = bucket.preferences.get(normKey);
    const oldValue = prev ? prev.value : null;

    if (oldValue && oldValue !== normVal) {
      this._suppressValue(auth.userId, auth.personaId, bucket, normKey, oldValue);
    }

    if (injectFailure || this._faults.writeFailure) {
      const masked = Boolean(oldValue && oldValue !== normVal);
      this._recordAudit({
        op: 'set_preference',
        userId: auth.userId,
        personaId: auth.personaId,
        status: 'storage_error',
        code: 'STORAGE_WRITE_FAILED',
        detail: { key: normKey, persisted: false, pendingMask: masked },
      });
      return {
        ok: false,
        status: 'storage_error',
        op: 'set_preference',
        key: normKey,
        code: 'STORAGE_WRITE_FAILED',
        pendingMask: masked,
        retryable: true,
        persisted: false,
        suppressedInSession: masked,
        persistenceScope: this.persistenceScope,
        userFacingNotice: '长期偏好持久化保存失败，本轮已停止使用旧值，但尚未完成持久化写入。',
      };
    }

    const now = this._clock();
    const nextVersion = (prev?.version ?? 0) + 1;

    if (this._db) {
      try {
        this._db.prepare(
          `INSERT INTO companion_preferences (user_id, persona_id, pref_key, pref_value, version, updated_at)
           VALUES (?, ?, ?, ?, ?, ?)
           ON CONFLICT(user_id, persona_id, pref_key)
           DO UPDATE SET pref_value = excluded.pref_value, version = excluded.version, updated_at = excluded.updated_at`
        ).run(auth.userId, auth.personaId, normKey, normVal, nextVersion, now);
        this._db.prepare(
          'DELETE FROM companion_pending_deletes WHERE user_id = ? AND persona_id = ? AND pref_key = ?'
        ).run(auth.userId, auth.personaId, normKey);
        this._db.prepare(
          'DELETE FROM companion_suppressed_values WHERE user_id = ? AND persona_id = ? AND pref_key = ? AND old_value = ?'
        ).run(auth.userId, auth.personaId, normKey, normVal);
      } catch (err) {
        const masked = Boolean(oldValue && oldValue !== normVal);
        this._recordAudit({
          op: 'set_preference',
          userId: auth.userId,
          personaId: auth.personaId,
          status: 'storage_error',
          code: 'STORAGE_WRITE_FAILED',
          detail: { key: normKey, error: String(err?.message || err) },
        });
        return {
          ok: false,
          status: 'storage_error',
          op: 'set_preference',
          key: normKey,
          code: 'STORAGE_WRITE_FAILED',
          pendingMask: masked,
          retryable: true,
          persisted: false,
          suppressedInSession: masked,
          persistenceScope: this.persistenceScope,
          userFacingNotice: '长期偏好持久化保存失败，本轮已停止使用旧值，但尚未完成持久化写入。',
        };
      }
    }

    const suppSet = bucket.suppressedValues.get(normKey);
    if (suppSet) suppSet.delete(normVal);
    bucket.pendingDeletes.delete(normKey);

    const record = {
      key: normKey,
      value: normVal,
      updatedAt: now,
      version: nextVersion,
      persisted: true,
    };
    bucket.preferences.set(normKey, record);

    this._recordAudit({
      op: 'set_preference',
      userId: auth.userId,
      personaId: auth.personaId,
      status: 'ok',
      code: 'PREFERENCE_SAVED',
      hitsCount: 1,
      returnedOwners: [{ userId: auth.userId, authUserId: auth.userId, personaId: auth.personaId }],
      detail: { key: normKey, version: record.version },
    });

    return {
      ok: true,
      status: 'ok',
      op: 'set_preference',
      key: normKey,
      value: normVal,
      replacedOldValue: oldValue !== normVal ? oldValue : null,
      version: record.version,
      pendingMask: false,
      persisted: true,
      retryable: false,
      persistenceScope: this.persistenceScope,
    };
  }

  /**
   * 删除长期偏好（A19）：
   * - 无论底层物理删除是否失败，均立刻屏蔽旧值（pendingMask: true）并清洗缓存与 ECHO 引用；
   * - 失败时返回诚实的结构化回执 { ok: false, code: 'STORAGE_WRITE_FAILED', pendingMask: true, persisted: false }，
   *   绝不假称物理已擦除，并记录 pendingDeletes 等待重试（SQLite 模式下跨重启持久保持屏蔽与待重试状态）。
   */
  deletePreference(scope, key, { injectFailure = false, valueHint = null } = {}) {
    const auth = this._authorize(scope, 'delete_preference');
    if (!auth.ok) return auth.deniedResponse;

    if (typeof key !== 'string' || key.trim().length === 0) {
      return {
        ok: false,
        status: 'storage_error',
        code: 'INVALID_PREFERENCE_KEY',
        pendingMask: false,
        persisted: false,
      };
    }

    this._storageAccessCount += 1;
    const normKey = key.trim();
    const bucket = this._getOrCreateBucket(auth.userId, auth.personaId, { create: true });
    const existing = bucket.preferences.get(normKey);
    const targetValue = existing?.value ?? valueHint ?? null;

    if (targetValue) {
      this._suppressValue(auth.userId, auth.personaId, bucket, normKey, targetValue);
    }

    const recordPendingFailure = (errCode = 'STORAGE_WRITE_FAILED') => {
      const now = this._clock();
      const prevPending = bucket.pendingDeletes.get(normKey);
      const attempts = (prevPending?.attempts ?? 0) + 1;
      const pendingEntry = {
        key: normKey,
        value: targetValue,
        requestedAt: prevPending?.requestedAt ?? now,
        lastAttemptAt: now,
        attempts,
        lastErrorCode: errCode,
        status: 'pending_retry',
      };
      bucket.pendingDeletes.set(normKey, pendingEntry);

      if (this._db) {
        try {
          this._db.prepare(
            `INSERT INTO companion_pending_deletes
             (user_id, persona_id, pref_key, target_value, requested_at, last_attempt_at, attempts, last_error_code, status)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(user_id, persona_id, pref_key)
             DO UPDATE SET target_value = excluded.target_value,
                           last_attempt_at = excluded.last_attempt_at,
                           attempts = excluded.attempts,
                           last_error_code = excluded.last_error_code,
                           status = excluded.status`
          ).run(
            auth.userId,
            auth.personaId,
            normKey,
            targetValue,
            pendingEntry.requestedAt,
            pendingEntry.lastAttemptAt,
            attempts,
            errCode,
            'pending_retry'
          );
        } catch { /* 待重试日志落盘异常不掩盖主删除失败回执 */ }
      }

      this._recordAudit({
        op: 'delete_preference',
        userId: auth.userId,
        personaId: auth.personaId,
        status: 'storage_error',
        code: errCode,
        detail: { key: normKey, persisted: false, pendingMask: true, suppressedInSession: true, attempts },
      });

      return {
        ok: false,
        status: 'storage_error',
        op: 'delete_preference',
        key: normKey,
        code: errCode,
        pendingMask: true,
        retryable: true,
        persisted: false,
        suppressedInSession: true,
        attempts,
        persistenceScope: this.persistenceScope,
        userFacingNotice: '删除请求尚未完成（存储写入失败），本轮已立即屏蔽该偏好且停止使用旧值，你可以稍后重试。',
      };
    };

    if (injectFailure || this._faults.deleteFailure) {
      return recordPendingFailure('STORAGE_WRITE_FAILED');
    }

    if (this._db) {
      try {
        this._db.prepare(
          'DELETE FROM companion_preferences WHERE user_id = ? AND persona_id = ? AND pref_key = ?'
        ).run(auth.userId, auth.personaId, normKey);
        this._db.prepare(
          'DELETE FROM companion_pending_deletes WHERE user_id = ? AND persona_id = ? AND pref_key = ?'
        ).run(auth.userId, auth.personaId, normKey);
      } catch {
        return recordPendingFailure('STORAGE_WRITE_FAILED');
      }
    }

    bucket.preferences.delete(normKey);
    bucket.pendingDeletes.delete(normKey);

    this._recordAudit({
      op: 'delete_preference',
      userId: auth.userId,
      personaId: auth.personaId,
      status: 'ok',
      code: 'PREFERENCE_DELETED',
      detail: { key: normKey, persisted: true, pendingMask: false, suppressedInSession: true },
    });

    return {
      ok: true,
      status: 'ok',
      op: 'delete_preference',
      key: normKey,
      code: 'PREFERENCE_DELETED',
      pendingMask: false,
      retryable: false,
      persisted: true,
      suppressedInSession: true,
      persistenceScope: this.persistenceScope,
    };
  }

  retryPendingDelete(scope, key, { injectFailure = false } = {}) {
    const auth = this._authorize(scope, 'retry_pending_delete');
    if (!auth.ok) return auth.deniedResponse;

    const normKey = String(key ?? '').trim();
    const bucket = this._getOrCreateBucket(auth.userId, auth.personaId, { create: false });
    if (!bucket || !bucket.pendingDeletes.has(normKey)) {
      return {
        ok: true,
        status: 'empty',
        code: 'NO_PENDING_DELETE',
        key: normKey,
        pendingMask: false,
        persisted: true,
      };
    }
    const pending = bucket.pendingDeletes.get(normKey);
    return this.deletePreference(scope, normKey, { injectFailure, valueHint: pending.value });
  }

  /**
   * 获取当前有效偏好视图（自动排除 suppressedValues 与 pendingDeletes，且不暴露旧值明文）。
   */
  getActivePreferences(scope) {
    const auth = this._authorize(scope, 'get_active_preferences');
    if (!auth.ok) return auth.deniedResponse;

    this._storageAccessCount += 1;
    const bucket = this._getOrCreateBucket(auth.userId, auth.personaId, { create: false });
    if (!bucket) {
      this._recordAudit({
        op: 'get_active_preferences',
        userId: auth.userId,
        personaId: auth.personaId,
        status: 'empty',
        code: 'PREFERENCES_EMPTY',
      });
      return {
        ok: true,
        status: 'empty',
        code: 'PREFERENCES_EMPTY',
        preferences: {},
        pendingDeletes: [],
        suppressedCount: 0,
      };
    }

    const active = {};
    for (const [k, rec] of bucket.preferences.entries()) {
      if (bucket.pendingDeletes.has(k)) continue;
      const supp = bucket.suppressedValues.get(k);
      if (supp && supp.has(rec.value)) continue;
      active[k] = rec.value;
    }

    const pendingDeletes = [...bucket.pendingDeletes.values()].map((p) => ({
      key: p.key,
      attempts: p.attempts,
      lastErrorCode: p.lastErrorCode,
      status: p.status,
      pendingMask: true,
      // 故意不向外部/模型暴露被屏蔽旧值明文
    }));

    const keysCount = Object.keys(active).length;
    const status = keysCount > 0 ? 'ok' : 'empty';
    this._recordAudit({
      op: 'get_active_preferences',
      userId: auth.userId,
      personaId: auth.personaId,
      status,
      code: keysCount > 0 ? 'PREFERENCES_LOADED' : 'PREFERENCES_EMPTY',
      hitsCount: keysCount,
      returnedOwners: keysCount > 0 ? [{ userId: auth.userId, authUserId: auth.userId, personaId: auth.personaId }] : [],
    });

    return {
      ok: true,
      status,
      code: keysCount > 0 ? 'PREFERENCES_LOADED' : 'PREFERENCES_EMPTY',
      preferences: active,
      pendingDeletes,
      suppressedCount: this._collectAllSuppressedValues(bucket).size,
    };
  }

  /**
   * 供 PromptAssembler 使用：将任意文本按当前桶的屏蔽集合清洗旧偏好值。
   */
  maskTextForScope(scope, text) {
    const auth = this._authorize(scope, 'mask_text');
    if (!auth.ok) return auth.deniedResponse;
    const bucket = this._getOrCreateBucket(auth.userId, auth.personaId, { create: false });
    const suppressed = this._collectAllSuppressedValues(bucket);
    const { text: masked, redactedValues } = redactSuppressedText(text, suppressed);
    return {
      ok: true,
      status: 'ok',
      text: masked,
      redactedCount: redactedValues.length,
    };
  }

  /**
   * 返回当前桶被屏蔽旧值列表（仅限服务端内部断言/Prompt脱敏管道使用，绝不拼入模型上下文）。
   */
  getSuppressedValuesInternal(scope) {
    const auth = this._authorize(scope, 'get_suppressed_internal');
    if (!auth.ok) return auth.deniedResponse;
    const bucket = this._getOrCreateBucket(auth.userId, auth.personaId, { create: false });
    return {
      ok: true,
      values: [...this._collectAllSuppressedValues(bucket)],
    };
  }

  setSessionCache(scope, cacheKey, text) {
    const auth = this._authorize(scope, 'set_session_cache');
    if (!auth.ok) return auth.deniedResponse;
    this._storageAccessCount += 1;
    const bucket = this._getOrCreateBucket(auth.userId, auth.personaId, { create: true });
    const { text: sanitized } = redactSuppressedText(text, this._collectAllSuppressedValues(bucket));
    bucket.cache.set(cacheKey, sanitized);
    return { ok: true, status: 'ok', value: sanitized };
  }

  getSessionCache(scope, cacheKey) {
    const auth = this._authorize(scope, 'get_session_cache');
    if (!auth.ok) return auth.deniedResponse;
    this._storageAccessCount += 1;
    const bucket = this._getOrCreateBucket(auth.userId, auth.personaId, { create: false });
    if (!bucket || !bucket.cache.has(cacheKey)) {
      return { ok: true, status: 'empty', value: null };
    }
    const raw = bucket.cache.get(cacheKey);
    const { text: sanitized } = redactSuppressedText(raw, this._collectAllSuppressedValues(bucket));
    return { ok: true, status: 'ok', value: sanitized };
  }

  /**
   * 仅限内部测试检查物理存储层是否仍保留原行（验证 A19 未假称物理擦除）。
   */
  inspectPhysicalPreferenceForTest(scope, key) {
    const auth = this._authorize(scope, 'inspect_physical_for_test');
    if (!auth.ok) return auth.deniedResponse;
    const bucket = this._getOrCreateBucket(auth.userId, auth.personaId, { create: false });
    let existsInSqlite = null;
    if (this._db) {
      const row = this._db.prepare(
        'SELECT 1 as ok FROM companion_preferences WHERE user_id = ? AND persona_id = ? AND pref_key = ?'
      ).get(auth.userId, auth.personaId, key);
      existsInSqlite = Boolean(row);
    }
    const rec = bucket?.preferences.get(key) ?? null;
    return {
      ok: true,
      existsPhysically: this._db ? Boolean(existsInSqlite) : Boolean(rec),
      existsInMemory: Boolean(rec),
      existsInSqlite,
      hasPendingDelete: Boolean(bucket?.pendingDeletes.has(key)),
    };
  }

  exportSnapshot({ includePendingJournal = true } = {}) {
    const users = {};
    for (const [uid, personaMap] of this._users.entries()) {
      users[uid] = {};
      for (const [pid, bucket] of personaMap.entries()) {
        users[uid][pid] = {
          echoQuotes: cloneJson(bucket.echoQuotes),
          preferences: cloneJson([...bucket.preferences.entries()]),
          suppressedValues: includePendingJournal
            ? [...bucket.suppressedValues.entries()].map(([k, set]) => [k, [...set]])
            : [],
          pendingDeletes: includePendingJournal
            ? cloneJson([...bucket.pendingDeletes.entries()])
            : [],
        };
      }
    }
    return {
      schemaVersion: 'companion-v0.1-snapshot/v1',
      persistenceScope: this.persistenceScope,
      includePendingJournal,
      exportedAt: this._clock(),
      users,
    };
  }

  static fromSnapshot(snapshot, selfRegistry, options = {}) {
    const mem = new ScopedMemoryStore(selfRegistry, options);
    if (!snapshot || !snapshot.users) return mem;
    for (const [uid, personas] of Object.entries(snapshot.users)) {
      for (const [pid, data] of Object.entries(personas)) {
        const bucket = mem._getOrCreateBucket(uid, pid, { create: true });
        bucket.echoQuotes = cloneJson(data.echoQuotes ?? []);
        bucket.preferences = new Map(cloneJson(data.preferences ?? []));
        bucket.suppressedValues = new Map(
          (data.suppressedValues ?? []).map(([k, arr]) => [k, new Set(arr)])
        );
        bucket.pendingDeletes = new Map(cloneJson(data.pendingDeletes ?? []));
      }
    }
    return mem;
  }
}

export const InMemoryScopedMemory = ScopedMemoryStore;
