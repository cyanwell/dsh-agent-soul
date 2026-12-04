/**
 * 既视感 3.0 存储层 —— 支持独立插件库（<pluginDataDir>/dejavu.db）或无缝复用既有 echo-graph.db。
 *
 * 六张表：
 *   1. belief_cards    活跃/归档认识卡（单卡单 scope 边界 + CLS 512 维向量）
 *   2. belief_history  旧认识只追加版本链（过时不删，支持一键回滚）
 *   3. belief_events   异步提炼与冲突状态机审计日志
 *   4. topic_seeds     新话题种子孵化池（跨 >=2 会话复现才转正，30 天过期）
 *   5. continuity_arm  既视感 3.0 新会话一次性记忆初始化装填态（单例行）
 *   6. continuity_log  新会话初始化消费审计账本
 */

export const VEC_DIM = 512;

export function vecToBlob(vec) {
  if (!vec || vec.length !== VEC_DIM) return null;
  const f32 = vec instanceof Float32Array ? vec : Float32Array.from(vec);
  return Buffer.from(f32.buffer, f32.byteOffset, f32.byteLength);
}

export function blobToVec(blob) {
  if (!blob) return null;
  const u8 = blob instanceof Uint8Array ? blob : new Uint8Array(blob);
  if (u8.byteLength !== VEC_DIM * 4) return null;
  const copy = new ArrayBuffer(VEC_DIM * 4);
  new Uint8Array(copy).set(u8);
  return new Float32Array(copy);
}

export function ensureDejaVuSchema(db) {
  db.exec(`
    CREATE TABLE IF NOT EXISTS dejavu_state (
      k TEXT PRIMARY KEY,
      v INTEGER NOT NULL
    ) WITHOUT ROWID;

    CREATE TABLE IF NOT EXISTS belief_cards (
      card_id           TEXT PRIMARY KEY,
      topic             TEXT NOT NULL,
      scope             TEXT NOT NULL,
      card_kind         TEXT NOT NULL DEFAULT 'status',
      status            TEXT NOT NULL DEFAULT 'active',
      current_text      TEXT NOT NULL,
      updated_at        TEXT NOT NULL,
      confirm_count     INTEGER NOT NULL DEFAULT 1,
      conflict_score    REAL NOT NULL DEFAULT 0.0,
      last_conflict_at  TEXT,
      pending_text      TEXT NOT NULL DEFAULT '',
      pending_ptr       TEXT NOT NULL DEFAULT '',
      evidence_ptrs     TEXT NOT NULL DEFAULT '[]',
      last_session_id   TEXT NOT NULL DEFAULT '',
      last_recalled_at  TEXT,
      cls_vec           BLOB
    );
    CREATE INDEX IF NOT EXISTS bc_status ON belief_cards (status);

    CREATE TABLE IF NOT EXISTS belief_history (
      id          INTEGER PRIMARY KEY AUTOINCREMENT,
      card_id     TEXT NOT NULL,
      text        TEXT NOT NULL,
      valid_from  TEXT NOT NULL,
      valid_until TEXT NOT NULL,
      reason      TEXT NOT NULL,
      trigger_ptr TEXT NOT NULL DEFAULT ''
    );
    CREATE INDEX IF NOT EXISTS bh_card ON belief_history (card_id, id DESC);

    CREATE TABLE IF NOT EXISTS belief_events (
      id           INTEGER PRIMARY KEY AUTOINCREMENT,
      at           TEXT NOT NULL,
      session_id   TEXT NOT NULL,
      card_id      TEXT NOT NULL,
      raw_relation TEXT NOT NULL,
      eff_relation TEXT NOT NULL,
      hardness     TEXT NOT NULL,
      delta_score  REAL NOT NULL,
      score_after  REAL NOT NULL,
      threshold    REAL NOT NULL,
      action       TEXT NOT NULL,
      candidate    TEXT NOT NULL DEFAULT '',
      trigger_ptr  TEXT NOT NULL DEFAULT ''
    );
    CREATE INDEX IF NOT EXISTS be_at ON belief_events (id DESC);

    CREATE TABLE IF NOT EXISTS topic_seeds (
      seed_id     TEXT PRIMARY KEY,
      seed_topic  TEXT NOT NULL,
      note        TEXT NOT NULL,
      session_id  TEXT NOT NULL,
      created_at  TEXT NOT NULL,
      trigger_ptr TEXT NOT NULL DEFAULT '',
      cls_vec     BLOB
    );
    CREATE INDEX IF NOT EXISTS ts_created ON topic_seeds (created_at);

    CREATE TABLE IF NOT EXISTS continuity_arm (
      id             INTEGER PRIMARY KEY CHECK (id = 1),
      armed          INTEGER NOT NULL DEFAULT 0,
      mode           TEXT NOT NULL DEFAULT 'latest_tail',
      target_host    TEXT NOT NULL DEFAULT 'any',
      source_spec    TEXT NOT NULL DEFAULT '{}',
      source_summary TEXT NOT NULL DEFAULT '',
      payload_text   TEXT NOT NULL DEFAULT '',
      est_tokens     INTEGER NOT NULL DEFAULT 0,
      armed_at       TEXT,
      expires_at     TEXT
    );

    CREATE TABLE IF NOT EXISTS continuity_log (
      id                 INTEGER PRIMARY KEY AUTOINCREMENT,
      at                 TEXT NOT NULL,
      host               TEXT NOT NULL,
      session_id         TEXT NOT NULL,
      mode               TEXT NOT NULL,
      source_summary     TEXT NOT NULL DEFAULT '',
      chars              INTEGER NOT NULL DEFAULT 0,
      est_tokens         INTEGER NOT NULL DEFAULT 0,
      first_user_preview TEXT NOT NULL DEFAULT ''
    );
    CREATE INDEX IF NOT EXISTS cl_sess ON continuity_log (session_id);
    CREATE INDEX IF NOT EXISTS cl_at ON continuity_log (id DESC);
  `);
}

function hasTable(db, name) {
  try {
    const r = db.prepare("SELECT 1 AS ok FROM sqlite_master WHERE type='table' AND name=? LIMIT 1").get(String(name));
    return Boolean(r && r.ok);
  } catch {
    return false;
  }
}

export function getStateMark(db, key) {
  const k = String(key);
  try {
    const r1 = db.prepare('SELECT v FROM dejavu_state WHERE k = ?').get(k);
    if (r1 && Number.isFinite(Number(r1.v))) return Number(r1.v);
  } catch {}
  // 向后兼容复用 echo-graph.db 时的既有 gstate 水位
  if (hasTable(db, 'gstate')) {
    try {
      const r2 = db.prepare('SELECT v FROM gstate WHERE k = ?').get(k);
      if (r2 && Number.isFinite(Number(r2.v))) return Number(r2.v);
    } catch {}
  }
  return 0;
}

export function setStateMark(db, key, v) {
  const k = String(key);
  const val = Math.floor(Number(v) || 0);
  db.prepare('INSERT OR REPLACE INTO dejavu_state (k, v) VALUES (?, ?)').run(k, val);
  if (hasTable(db, 'gstate')) {
    try {
      db.prepare('INSERT OR REPLACE INTO gstate (k, v) VALUES (?, ?)').run(k, val);
    } catch {}
  }
}

function parsePtrs(raw) {
  if (Array.isArray(raw)) return raw.map(String).filter(Boolean).slice(0, 5);
  try {
    const arr = JSON.parse(String(raw || '[]'));
    return Array.isArray(arr) ? arr.map(String).filter(Boolean).slice(0, 5) : [];
  } catch {
    return [];
  }
}

function hydrateCard(row, includeVec = false) {
  if (!row) return null;
  const out = {
    cardId: row.card_id,
    topic: row.topic,
    scope: row.scope,
    cardKind: row.card_kind === 'belief' ? 'belief' : 'status',
    status: row.status === 'archived' ? 'archived' : 'active',
    currentText: row.current_text,
    updatedAt: row.updated_at,
    confirmCount: Number(row.confirm_count) || 1,
    conflictScore: Number(row.conflict_score) || 0,
    lastConflictAt: row.last_conflict_at || null,
    pendingText: row.pending_text || '',
    pendingPtr: row.pending_ptr || '',
    evidencePtrs: parsePtrs(row.evidence_ptrs),
    lastSessionId: row.last_session_id || '',
    lastRecalledAt: row.last_recalled_at || null,
    hasVec: Boolean(row.cls_vec && row.cls_vec.byteLength === VEC_DIM * 4),
  };
  if (includeVec) out.vec = blobToVec(row.cls_vec);
  return out;
}

export function listCards(db, opts = {}) {
  const status = opts.status ? String(opts.status) : null;
  const includeVec = Boolean(opts.includeVec);
  const cols = 'card_id, topic, scope, card_kind, status, current_text, updated_at, confirm_count, conflict_score, last_conflict_at, pending_text, pending_ptr, evidence_ptrs, last_session_id, last_recalled_at, cls_vec';
  const rows = status
    ? db.prepare(`SELECT ${cols} FROM belief_cards WHERE status = ? ORDER BY updated_at DESC, card_id ASC`).all(status)
    : db.prepare(`SELECT ${cols} FROM belief_cards ORDER BY status ASC, updated_at DESC, card_id ASC`).all();
  return rows.map((r) => hydrateCard(r, includeVec));
}

export function getCard(db, cardId, opts = {}) {
  const row = db.prepare('SELECT * FROM belief_cards WHERE card_id = ?').get(String(cardId || ''));
  return hydrateCard(row, Boolean(opts.includeVec));
}

export function upsertCard(db, card) {
  const nowIso = new Date().toISOString();
  const cardId = String(card.cardId || card.card_id || '').trim();
  if (!cardId) throw new Error('cardId is required');
  const existing = db.prepare('SELECT cls_vec, last_recalled_at FROM belief_cards WHERE card_id = ?').get(cardId);
  const vecBlob = card.vec !== undefined ? vecToBlob(card.vec) : (existing ? existing.cls_vec : null);
  const ptrs = JSON.stringify(parsePtrs(card.evidencePtrs ?? card.evidence_ptrs ?? []));
  db.prepare(`
    INSERT INTO belief_cards (
      card_id, topic, scope, card_kind, status, current_text, updated_at,
      confirm_count, conflict_score, last_conflict_at, pending_text, pending_ptr,
      evidence_ptrs, last_session_id, last_recalled_at, cls_vec
    ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
    ON CONFLICT(card_id) DO UPDATE SET
      topic = excluded.topic,
      scope = excluded.scope,
      card_kind = excluded.card_kind,
      status = excluded.status,
      current_text = excluded.current_text,
      updated_at = excluded.updated_at,
      confirm_count = excluded.confirm_count,
      conflict_score = excluded.conflict_score,
      last_conflict_at = excluded.last_conflict_at,
      pending_text = excluded.pending_text,
      pending_ptr = excluded.pending_ptr,
      evidence_ptrs = excluded.evidence_ptrs,
      last_session_id = excluded.last_session_id,
      last_recalled_at = COALESCE(excluded.last_recalled_at, belief_cards.last_recalled_at),
      cls_vec = COALESCE(excluded.cls_vec, belief_cards.cls_vec)
  `).run(
    cardId,
    String(card.topic || '').trim().slice(0, 32),
    String(card.scope || '').trim().slice(0, 160),
    card.cardKind === 'belief' || card.card_kind === 'belief' ? 'belief' : 'status',
    card.status === 'archived' ? 'archived' : 'active',
    String(card.currentText ?? card.current_text ?? '').trim().slice(0, 100),
    String(card.updatedAt ?? card.updated_at ?? nowIso),
    Math.max(1, Math.floor(Number(card.confirmCount ?? card.confirm_count ?? 1) || 1)),
    Math.max(0, Number(card.conflictScore ?? card.conflict_score ?? 0) || 0),
    card.lastConflictAt ?? card.last_conflict_at ?? null,
    String(card.pendingText ?? card.pending_text ?? '').trim().slice(0, 100),
    String(card.pendingPtr ?? card.pending_ptr ?? '').trim().slice(0, 120),
    ptrs,
    String(card.lastSessionId ?? card.last_session_id ?? '').trim().slice(0, 120),
    card.lastRecalledAt ?? card.last_recalled_at ?? (existing ? existing.last_recalled_at : null),
    vecBlob
  );
  return getCard(db, cardId);
}

export function touchCardRecalled(db, cardId, isoNow = new Date().toISOString()) {
  try {
    db.prepare('UPDATE belief_cards SET last_recalled_at = ? WHERE card_id = ?').run(isoNow, String(cardId));
  } catch { /* ignore */ }
}

export function setCardStatus(db, cardId, status) {
  const st = status === 'archived' ? 'archived' : 'active';
  const info = db.prepare('UPDATE belief_cards SET status = ? WHERE card_id = ?').run(st, String(cardId));
  return info.changes > 0 ? getCard(db, cardId) : null;
}

export function appendHistory(db, rec) {
  db.prepare(`
    INSERT INTO belief_history (card_id, text, valid_from, valid_until, reason, trigger_ptr)
    VALUES (?, ?, ?, ?, ?, ?)
  `).run(
    String(rec.cardId || rec.card_id),
    String(rec.text || '').slice(0, 120),
    String(rec.validFrom || rec.valid_from || ''),
    String(rec.validUntil || rec.valid_until || new Date().toISOString()),
    String(rec.reason || 'flip'),
    String(rec.triggerPtr || rec.trigger_ptr || '').slice(0, 120)
  );
}

export function listHistory(db, cardId, limit = 20) {
  const lim = Math.max(1, Math.min(100, Number(limit) || 20));
  return db.prepare(`
    SELECT id, card_id, text, valid_from, valid_until, reason, trigger_ptr
    FROM belief_history WHERE card_id = ? ORDER BY id DESC LIMIT ?
  `).all(String(cardId), lim).map((r) => ({
    id: Number(r.id),
    cardId: r.card_id,
    text: r.text,
    validFrom: r.valid_from,
    validUntil: r.valid_until,
    reason: r.reason,
    triggerPtr: r.trigger_ptr,
  }));
}

export function rollbackCard(db, cardId, historyId = null, newVec = null) {
  const card = getCard(db, cardId);
  if (!card) return { ok: false, error: 'card not found' };
  const target = historyId
    ? db.prepare('SELECT * FROM belief_history WHERE card_id = ? AND id = ?').get(String(cardId), Number(historyId))
    : db.prepare('SELECT * FROM belief_history WHERE card_id = ? ORDER BY id DESC LIMIT 1').get(String(cardId));
  if (!target) return { ok: false, error: 'no history record to rollback' };

  const nowIso = new Date().toISOString();
  db.exec('BEGIN');
  try {
    appendHistory(db, {
      cardId,
      text: card.currentText,
      validFrom: card.updatedAt,
      validUntil: nowIso,
      reason: 'rollback_backup',
      triggerPtr: card.evidencePtrs[0] || '',
    });
    upsertCard(db, {
      ...card,
      currentText: target.text,
      updatedAt: nowIso,
      conflictScore: 0,
      lastConflictAt: null,
      pendingText: '',
      pendingPtr: '',
      vec: newVec || undefined,
    });
    db.exec('COMMIT');
  } catch (e) {
    try { db.exec('ROLLBACK'); } catch {}
    throw e;
  }
  return { ok: true, card: getCard(db, cardId), restoredFromId: Number(target.id) };
}

export function appendEvent(db, ev) {
  db.prepare(`
    INSERT INTO belief_events (
      at, session_id, card_id, raw_relation, eff_relation, hardness,
      delta_score, score_after, threshold, action, candidate, trigger_ptr
    ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
  `).run(
    String(ev.at || new Date().toISOString()),
    String(ev.sessionId || ev.session_id || '').slice(0, 120),
    String(ev.cardId || ev.card_id || '').slice(0, 80),
    String(ev.rawRelation || ev.raw_relation || 'none'),
    String(ev.effRelation || ev.eff_relation || 'none'),
    String(ev.hardness || 'casual'),
    Number(ev.deltaScore ?? ev.delta_score ?? 0) || 0,
    Number(ev.scoreAfter ?? ev.score_after ?? 0) || 0,
    Number(ev.threshold ?? 0) || 0,
    String(ev.action || 'skip'),
    String(ev.candidate || '').slice(0, 100),
    String(ev.triggerPtr || ev.trigger_ptr || '').slice(0, 120)
  );
}

export function listEvents(db, limit = 80, cardId = null) {
  const lim = Math.max(1, Math.min(300, Number(limit) || 80));
  const rows = cardId
    ? db.prepare('SELECT * FROM belief_events WHERE card_id = ? ORDER BY id DESC LIMIT ?').all(String(cardId), lim)
    : db.prepare('SELECT * FROM belief_events ORDER BY id DESC LIMIT ?').all(lim);
  return rows.map((r) => ({
    id: Number(r.id),
    at: r.at,
    sessionId: r.session_id,
    cardId: r.card_id,
    rawRelation: r.raw_relation,
    effRelation: r.eff_relation,
    hardness: r.hardness,
    deltaScore: Number(r.delta_score),
    scoreAfter: Number(r.score_after),
    threshold: Number(r.threshold),
    action: r.action,
    candidate: r.candidate,
    triggerPtr: r.trigger_ptr,
  }));
}

export function listSeeds(db, includeVec = false) {
  const rows = db.prepare('SELECT * FROM topic_seeds ORDER BY created_at DESC').all();
  return rows.map((r) => ({
    seedId: r.seed_id,
    seedTopic: r.seed_topic,
    note: r.note,
    sessionId: r.session_id,
    createdAt: r.created_at,
    triggerPtr: r.trigger_ptr,
    ...(includeVec ? { vec: blobToVec(r.cls_vec) } : {}),
  }));
}

export function insertSeed(db, seed) {
  db.prepare(`
    INSERT OR REPLACE INTO topic_seeds (seed_id, seed_topic, note, session_id, created_at, trigger_ptr, cls_vec)
    VALUES (?, ?, ?, ?, ?, ?, ?)
  `).run(
    String(seed.seedId),
    String(seed.seedTopic || '').slice(0, 32),
    String(seed.note || '').slice(0, 80),
    String(seed.sessionId || '').slice(0, 120),
    String(seed.createdAt || new Date().toISOString()),
    String(seed.triggerPtr || '').slice(0, 120),
    vecToBlob(seed.vec)
  );
}

export function deleteSeed(db, seedId) {
  db.prepare('DELETE FROM topic_seeds WHERE seed_id = ?').run(String(seedId));
}

export function pruneExpiredSeeds(db, nowMs = Date.now(), maxAgeDays = 30) {
  const cutoff = new Date(nowMs - maxAgeDays * 86400_000).toISOString();
  const info = db.prepare('DELETE FROM topic_seeds WHERE created_at < ?').run(cutoff);
  return Number(info.changes) || 0;
}

export function autoArchiveStaleStatusCards(db, nowMs = Date.now(), maxInactiveDays = 45) {
  const cutoff = new Date(nowMs - maxInactiveDays * 86400_000).toISOString();
  const info = db.prepare(`
    UPDATE belief_cards
    SET status = 'archived'
    WHERE status = 'active'
      AND card_kind = 'status'
      AND updated_at < ?
      AND (last_recalled_at IS NULL OR last_recalled_at < ?)
  `).run(cutoff, cutoff);
  return Number(info.changes) || 0;
}

// ── 既视感 3.0：新会话初始化（一次性装填态与消费审计账本） ──

function hydrateArmRow(r) {
  if (!r) {
    return {
      armed: false,
      mode: 'latest_tail',
      targetHost: 'any',
      sourceSpec: {},
      sourceSummary: '',
      payloadText: '',
      estTokens: 0,
      armedAt: null,
      expiresAt: null,
    };
  }
  let sourceSpec = {};
  try { sourceSpec = JSON.parse(String(r.source_spec || '{}')) || {}; } catch {}
  return {
    armed: Number(r.armed) === 1,
    mode: String(r.mode || 'latest_tail'),
    targetHost: String(r.target_host || 'any'),
    sourceSpec,
    sourceSummary: String(r.source_summary || ''),
    payloadText: String(r.payload_text || ''),
    estTokens: Number(r.est_tokens) || 0,
    armedAt: r.armed_at || null,
    expiresAt: r.expires_at || null,
  };
}

export function getContinuityArm(db) {
  const r = db.prepare('SELECT * FROM continuity_arm WHERE id = 1').get();
  return hydrateArmRow(r);
}

export function setContinuityArm(db, arm) {
  const nowIso = new Date().toISOString();
  db.prepare(`
    INSERT OR REPLACE INTO continuity_arm (
      id, armed, mode, target_host, source_spec, source_summary,
      payload_text, est_tokens, armed_at, expires_at
    ) VALUES (1, 1, ?, ?, ?, ?, ?, ?, ?, ?)
  `).run(
    String(arm.mode || 'latest_tail'),
    String(arm.targetHost || 'any'),
    JSON.stringify(arm.sourceSpec || {}),
    String(arm.sourceSummary || '').slice(0, 240),
    String(arm.payloadText || ''),
    Number(arm.estTokens) || 0,
    String(arm.armedAt || nowIso),
    arm.expiresAt ? String(arm.expiresAt) : null,
  );
  return getContinuityArm(db);
}

export function clearContinuityArm(db) {
  db.prepare(`
    INSERT OR REPLACE INTO continuity_arm (
      id, armed, mode, target_host, source_spec, source_summary,
      payload_text, est_tokens, armed_at, expires_at
    ) VALUES (1, 0, 'latest_tail', 'any', '{}', '', '', 0, NULL, NULL)
  `).run();
  return getContinuityArm(db);
}

export function hasSessionConsumedContinuity(db, sessionId) {
  const sid = String(sessionId || '').trim();
  if (!sid) return false;
  const r = db.prepare('SELECT 1 AS ok FROM continuity_log WHERE session_id = ? LIMIT 1').get(sid);
  return Boolean(r);
}

/**
 * 原子一次性消费：在 BEGIN IMMEDIATE 写事务内完成「检查装填 → 检查过期 → 检查宿主 → 检查去重 → 置空 → 写审计」。
 */
export function consumeContinuityArmAtomic(db, { host = 'unknown', sessionId = '', firstUserPreview = '', nowMs = Date.now() } = {}) {
  const sid = String(sessionId || '').trim();
  const h = String(host || 'unknown').trim().toLowerCase();
  const preview = String(firstUserPreview || '').replace(/\s+/g, ' ').trim().slice(0, 120);
  const nowIso = new Date(nowMs).toISOString();

  db.exec('BEGIN IMMEDIATE');
  try {
    const cur = getContinuityArm(db);
    if (!cur.armed || !cur.payloadText) {
      db.exec('COMMIT');
      return { injected: false, reason: 'not_armed' };
    }
    if (cur.expiresAt && Date.parse(cur.expiresAt) <= nowMs) {
      clearContinuityArm(db);
      db.exec('COMMIT');
      return { injected: false, reason: 'expired' };
    }
    if (cur.targetHost && cur.targetHost !== 'any' && cur.targetHost !== h) {
      db.exec('COMMIT');
      return { injected: false, reason: 'host_mismatch', targetHost: cur.targetHost };
    }
    if (sid && hasSessionConsumedContinuity(db, sid)) {
      db.exec('COMMIT');
      return { injected: false, reason: 'already_consumed' };
    }

    clearContinuityArm(db);
    db.prepare(`
      INSERT INTO continuity_log (at, host, session_id, mode, source_summary, chars, est_tokens, first_user_preview)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?)
    `).run(
      nowIso,
      h,
      sid || '(anonymous)',
      cur.mode,
      cur.sourceSummary,
      cur.payloadText.length,
      cur.estTokens,
      preview,
    );
    db.exec('COMMIT');
    return {
      injected: true,
      text: cur.payloadText,
      mode: cur.mode,
      sourceSummary: cur.sourceSummary,
      chars: cur.payloadText.length,
      estTokens: cur.estTokens,
      armedAt: cur.armedAt,
      consumedAt: nowIso,
    };
  } catch (e) {
    try { db.exec('ROLLBACK'); } catch {}
    throw e;
  }
}

export function listContinuityLog(db, limit = 30) {
  const lim = Math.max(1, Math.min(200, Number(limit) || 30));
  return db.prepare('SELECT * FROM continuity_log ORDER BY id DESC LIMIT ?').all(lim).map((r) => ({
    id: Number(r.id),
    at: r.at,
    host: r.host,
    sessionId: r.session_id,
    mode: r.mode,
    sourceSummary: r.source_summary,
    chars: Number(r.chars) || 0,
    estTokens: Number(r.est_tokens) || 0,
    firstUserPreview: r.first_user_preview || '',
  }));
}
