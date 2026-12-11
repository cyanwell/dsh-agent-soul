// src/memory/huanqi/compile-manifest.mjs —— CCP 上下文编译可审计清单（CompileManifest）
// ============================================================================
// 硬约束（RFC v3.3 §6.2）：
//   1. 落盘 <sessionDir>/compile-manifests.jsonl（绝不写 meta.sqlite）；
//   2. 2MB 滚动轮转，保留 1 份 .1（compile-manifests.jsonl.1）；
//   3. 进程内 LRU 32 个会话 × 每个会话最多 20 条；
//   4. 只读模式（readonly / readonlyEnabled()）严格零写盘；
//   5. 严格零正文脱敏（只存哈希、5 段 token 分解、cache 命中统计、injectedMemories<=16、foldedSteps<=24），
//      单条序列化 JSON 行严格 < 2 KB（2048 字节）。

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { readonlyEnabled } from '../../security/write-manifest.mjs';
import { isValidSessionId, resolveSessionDir } from './focus-state.mjs';

export const MANIFEST_VERSION = 'ccp-manifest/1.0';
export const MANIFEST_FILENAME = 'compile-manifests.jsonl';
export const MANIFEST_ROTATE_BYTES = 2 * 1024 * 1024; // 2 MB
export const MANIFEST_MAX_LINE_BYTES = 2048;          // 严格 < 2 KB
export const MANIFEST_MAX_INJECTED_MEMORIES = 16;
export const MANIFEST_MAX_FOLDED_STEPS = 24;
export const MANIFEST_LRU_MAX_SESSIONS = 32;
export const MANIFEST_LRU_MAX_PER_SESSION = 20;

const SECRET_RE = /\b(?:sk-[A-Za-z0-9_-]{10,}|ghp_[A-Za-z0-9]{12,}|Bearer\s+[A-Za-z0-9._~+/=-]{8,}|AIza[0-9A-Za-z_-]{20,})\b/gi;
const USER_HOME_RE = /(?:[A-Za-z]:[\\/]+Users[\\/]+[^\\/\s:'"]+|\/(?:Users|home)\/[^/\s:'"]+)/gi;

function sanitizeShortToken(val, maxLen = 64) {
  if (val == null) return null;
  const s = String(val)
    .replace(SECRET_RE, '<REDACTED>')
    .replace(USER_HOME_RE, '<HOME>')
    .replace(/[\r\n\t]+/g, ' ')
    .trim();
  if (!s) return null;
  return s.length > maxLen ? s.slice(0, maxLen) : s;
}

function numOrNull(v) {
  if (v === null || v === undefined || v === '') return null;
  const n = Number(v);
  return Number.isFinite(n) ? n : null;
}

function nonNegInt(v) {
  const n = Number(v);
  return Number.isFinite(n) && n > 0 ? Math.floor(n) : 0;
}

function round4(v) {
  const n = Number(v);
  return Number.isFinite(n) ? Math.round(n * 10000) / 10000 : null;
}

export function compileManifestPath(store, sessionId) {
  if (!isValidSessionId(typeof sessionId === 'string' ? sessionId.trim() : '')) return '';
  const dir = resolveSessionDir(store, sessionId);
  return dir ? path.join(dir, MANIFEST_FILENAME) : '';
}

/**
 * 脱敏归一化单条记忆注入审计项（严禁携带 text / snippet / content 等任何原文）。
 */
function sanitizeInjectedMemoryItem(item) {
  if (!item || typeof item !== 'object') return null;
  const out = {
    id: sanitizeShortToken(item.id || item.slotId || item.nodeId || 'mem', 32) || 'mem',
    source: sanitizeShortToken(item.source || item.kind || 'memory', 24) || 'memory',
    tokens: nonNegInt(item.tokens),
  };
  const ptr = sanitizeShortToken(item.ptr || item.ref, 48);
  if (ptr) out.ptr = ptr;
  const score = round4(item.score ?? item.weight);
  if (score !== null) out.score = score;
  return out;
}

/**
 * 脱敏归一化单条折叠/遮蔽步审计项（严禁携带任何输出正文）。
 */
function sanitizeFoldedStepItem(item) {
  if (!item || typeof item !== 'object') return null;
  const out = {
    kind: sanitizeShortToken(item.kind || 'fold', 16) || 'fold',
    tool: sanitizeShortToken(item.tool || item.toolName || item.name, 28) || 'tool',
    savedTokens: nonNegInt(item.savedTokens),
  };
  const ptr = sanitizeShortToken(item.ptr, 48);
  if (ptr) out.ptr = ptr;
  if (item.seq != null && Number.isFinite(Number(item.seq))) out.seq = Math.floor(Number(item.seq));
  return out;
}

/**
 * 构建严格零正文、单条 < 2 KB 的标准 CompileManifest 记录。
 */
export function buildCompileManifestRecord(raw = {}) {
  const manifestId = sanitizeShortToken(
    raw.manifestId || (`mf_${Date.now().toString(36)}_${crypto.randomBytes(3).toString('hex')}`),
    36,
  );
  const seg = (raw.segments && typeof raw.segments === 'object') ? raw.segments : {};
  const hashes = (raw.hashes && typeof raw.hashes === 'object') ? raw.hashes : {};
  const cache = (raw.cache && typeof raw.cache === 'object') ? raw.cache : {};
  const flags = (raw.flags && typeof raw.flags === 'object') ? raw.flags : {};

  const injectedMemories = (Array.isArray(raw.injectedMemories) ? raw.injectedMemories : [])
    .map(sanitizeInjectedMemoryItem)
    .filter(Boolean)
    .slice(0, MANIFEST_MAX_INJECTED_MEMORIES);

  const foldedSteps = (Array.isArray(raw.foldedSteps) ? raw.foldedSteps : [])
    .map(sanitizeFoldedStepItem)
    .filter(Boolean)
    .slice(0, MANIFEST_MAX_FOLDED_STEPS);

  const validStatus = ['ok', 'error', 'aborted', 'huanqi_break'].includes(String(raw.status))
    ? String(raw.status)
    : 'ok';

  const record = {
    version: MANIFEST_VERSION,
    manifestId,
    sessionId: sanitizeShortToken(raw.sessionId, 64) || '',
    turnId: sanitizeShortToken(raw.turnId, 48) || null,
    step: nonNegInt(raw.step),
    status: validStatus,
    ...(raw.errorCode ? { errorCode: sanitizeShortToken(raw.errorCode, 64) } : {}),
    at: typeof raw.at === 'string' && raw.at ? raw.at : new Date().toISOString(),
    provider: sanitizeShortToken(raw.provider, 32) || '',
    protocol: sanitizeShortToken(raw.protocol, 16) || 'openai',
    model: sanitizeShortToken(raw.model, 48) || '',
    prefixCacheMode: sanitizeShortToken(raw.prefixCacheMode, 32) || 'cache-aware-turn-fold',
    hashes: {
      prefixHash: sanitizeShortToken(hashes.prefixHash, 16),
      systemPrefixHash: sanitizeShortToken(hashes.systemPrefixHash, 16),
      toolsHash: sanitizeShortToken(hashes.toolsHash, 16),
      runtimeTailHash: sanitizeShortToken(hashes.runtimeTailHash, 16),
      focusHash: sanitizeShortToken(hashes.focusHash, 16),
    },
    segments: {
      s0_staticCore: nonNegInt(seg.s0_staticCore),
      s1_focusState: nonNegInt(seg.s1_focusState),
      s2_compiledMemory: nonNegInt(seg.s2_compiledMemory),
      s3_hotDialog: nonNegInt(seg.s3_hotDialog),
      s4_currentInput: nonNegInt(seg.s4_currentInput),
      total: nonNegInt(seg.total),
      budget: nonNegInt(seg.budget),
    },
    cache: {
      prefixStable: cache.prefixStable !== undefined ? Boolean(cache.prefixStable) : true,
      prefixMatchTokens: nonNegInt(cache.prefixMatchTokens),
      prefixMatchRatio: round4(cache.prefixMatchRatio) ?? 0,
      currPrefixRatio: round4(cache.currPrefixRatio) ?? 0,
      breakReason: sanitizeShortToken(cache.breakReason, 32),
      inputTokens: numOrNull(cache.inputTokens),
      outputTokens: numOrNull(cache.outputTokens),
      cacheReadTokens: nonNegInt(cache.cacheReadTokens),
      cacheWriteTokens: nonNegInt(cache.cacheWriteTokens),
      cacheHitRatio: round4(cache.cacheHitRatio),
    },
    injectedMemories,
    foldedSteps,
    flags: {
      turnFoldDeferred: Boolean(flags.turnFoldDeferred),
      stepMaskedCount: nonNegInt(flags.stepMaskedCount),
      compacted: Boolean(flags.compacted),
      overflowRetried: Boolean(flags.overflowRetried),
      middleSystemCount: nonNegInt(flags.middleSystemCount),
      consecutiveUserCount: nonNegInt(flags.consecutiveUserCount),
    },
  };

  // 硬大小守卫：确保单条序列化 JSON 行严格 < 2048 字节
  let json = JSON.stringify(record);
  while (Buffer.byteLength(json, 'utf8') >= MANIFEST_MAX_LINE_BYTES && record.foldedSteps.length > 0) {
    record.foldedSteps.pop();
    json = JSON.stringify(record);
  }
  while (Buffer.byteLength(json, 'utf8') >= MANIFEST_MAX_LINE_BYTES && record.injectedMemories.length > 0) {
    record.injectedMemories.pop();
    json = JSON.stringify(record);
  }
  if (Buffer.byteLength(json, 'utf8') >= MANIFEST_MAX_LINE_BYTES && record.errorCode) {
    record.errorCode = record.errorCode.slice(0, 24);
  }
  return record;
}

/** 进程内 LRU（最多 32 个会话 × 每个会话最多 20 条）。 */
const sessionManifestLru = new Map();

function lruKey(store, sessionId) {
  const fp = compileManifestPath(store, sessionId);
  return fp || `mem:${String(sessionId || '')}`;
}

function pushToLru(key, record) {
  const prev = sessionManifestLru.get(key) || [];
  sessionManifestLru.delete(key);
  const next = [...prev, record];
  while (next.length > MANIFEST_LRU_MAX_PER_SESSION) next.shift();
  sessionManifestLru.set(key, next);
  while (sessionManifestLru.size > MANIFEST_LRU_MAX_SESSIONS) {
    sessionManifestLru.delete(sessionManifestLru.keys().next().value);
  }
}

/**
 * 写入一条 CompileManifest：更新内存 LRU，并在非只读模式下追加落盘（超 2MB 自动轮转保留 1 份 .1）。
 */
export function recordCompileManifest(store, sessionId, rawRecord, {
  readonly = false,
  maxFileBytes = MANIFEST_ROTATE_BYTES,
} = {}) {
  const rawSid = sessionId !== undefined && sessionId !== null ? String(sessionId).trim() : String((rawRecord && rawRecord.sessionId) || '').trim();
  if (!isValidSessionId(rawSid)) {
    return { ok: false, code: 'INVALID_SESSION_ID', persisted: false, error: '非法的 sessionId', record: null };
  }
  const sid = rawSid;
  const record = buildCompileManifestRecord({ ...rawRecord, sessionId: sid });
  const key = lruKey(store, sid);
  pushToLru(key, record);

  if (readonly === true || readonlyEnabled()) {
    return { ok: true, persisted: false, skipped: 'readonly', record };
  }

  const fp = compileManifestPath(store, sid);
  if (!fp) {
    return { ok: true, persisted: false, skipped: 'no_path', record };
  }

  try {
    fs.mkdirSync(path.dirname(fp), { recursive: true });
    const line = JSON.stringify(record) + '\n';
    const lineBytes = Buffer.byteLength(line, 'utf8');
    const limit = Math.max(4096, Math.floor(Number(maxFileBytes) || MANIFEST_ROTATE_BYTES));

    let rotated = false;
    if (fs.existsSync(fp)) {
      const st = fs.statSync(fp);
      if (st.size + lineBytes > limit) {
        const bak = fp + '.1';
        try { if (fs.existsSync(bak)) fs.unlinkSync(bak); } catch { /* ignore */ }
        try {
          fs.renameSync(fp, bak);
        } catch {
          fs.copyFileSync(fp, bak);
          fs.unlinkSync(fp);
        }
        rotated = true;
      }
    }
    fs.appendFileSync(fp, line, 'utf8');
    return { ok: true, persisted: true, rotated, path: fp, bytes: lineBytes, record };
  } catch (err) {
    return { ok: false, persisted: false, error: String((err && err.message) || err), record };
  }
}

function readTailManifestLines(fp, limit) {
  if (!fp || !fs.existsSync(fp)) return [];
  try {
    const st = fs.statSync(fp);
    if (st.size <= 0) return [];
    // 最多读尾部 128KB，足以覆盖 60+ 条 <2KB 清单
    const readBytes = Math.min(st.size, Math.max(32768, limit * 2400));
    const fd = fs.openSync(fp, 'r');
    try {
      const buf = Buffer.alloc(readBytes);
      const offset = Math.max(0, st.size - readBytes);
      const n = fs.readSync(fd, buf, 0, readBytes, offset);
      const raw = buf.subarray(0, n).toString('utf8');
      const lines = raw.split(/\r?\n/).filter(Boolean);
      // 若从文件中间开始读，丢弃首条可能被截断的残行
      const usable = offset > 0 && lines.length > 0 ? lines.slice(1) : lines;
      const out = [];
      for (const l of usable) {
        try {
          const obj = JSON.parse(l);
          if (obj && typeof obj === 'object' && obj.version) out.push(obj);
        } catch { /* skip malformed line */ }
      }
      return out.slice(-limit);
    } finally {
      try { fs.closeSync(fd); } catch { /* ignore */ }
    }
  } catch {
    return [];
  }
}

/**
 * 读取指定会话最近 N 条 CompileManifest（按时间倒序返回，优先命中内存 LRU，缺数据时回读磁盘）。
 */
export function listCompileManifests(store, sessionId, { limit = 20 } = {}) {
  const sid = typeof sessionId === 'string' ? sessionId.trim() : '';
  if (!isValidSessionId(sid)) return [];
  const cap = Math.max(1, Math.min(100, Math.floor(Number(limit) || 20)));
  const key = lruKey(store, sid);
  const mem = sessionManifestLru.get(key);
  if (Array.isArray(mem) && mem.length >= cap) {
    return mem.slice(-cap).reverse();
  }
  const fp = compileManifestPath(store, sid);
  const disk = readTailManifestLines(fp, cap);
  if (disk.length > 0) {
    // 若内存里已有较新记录（如只读模式），按 manifestId 去重合并
    const merged = new Map();
    for (const r of disk) merged.set(r.manifestId, r);
    for (const r of (mem || [])) merged.set(r.manifestId, r);
    return [...merged.values()].slice(-cap).reverse();
  }
  return Array.isArray(mem) ? mem.slice(-cap).reverse() : [];
}

export function getLatestCompileManifest(store, sessionId) {
  const items = listCompileManifests(store, sessionId, { limit: 1 });
  return items.length ? items[0] : null;
}

export function clearCompileManifestCache(sessionId = null) {
  if (!sessionId) {
    sessionManifestLru.clear();
    return;
  }
  const sid = String(sessionId);
  for (const k of [...sessionManifestLru.keys()]) {
    if (k.endsWith(sid) || k.includes(path.sep + sid + path.sep)) {
      sessionManifestLru.delete(k);
    }
  }
}

export default {
  MANIFEST_VERSION,
  MANIFEST_FILENAME,
  MANIFEST_ROTATE_BYTES,
  MANIFEST_MAX_LINE_BYTES,
  MANIFEST_MAX_INJECTED_MEMORIES,
  MANIFEST_MAX_FOLDED_STEPS,
  MANIFEST_LRU_MAX_SESSIONS,
  MANIFEST_LRU_MAX_PER_SESSION,
  compileManifestPath,
  buildCompileManifestRecord,
  recordCompileManifest,
  listCompileManifests,
  getLatestCompileManifest,
  clearCompileManifestCache,
};
