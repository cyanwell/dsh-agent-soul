// src/memory/huanqi/focus-state.mjs —— 换气 v3.1 动态聚焦态（FocusState，全程 $0 零云端 LLM）
// ============================================================================
// 核心职责：
//   1. 原子读写 <sessionDir>/focus.json（只读模式严格零写盘）；
//   2. 四条确定性零 LLM 来源：
//        · goal        ：首轮 / 会话线索提炼（未 pinned 时刷新，pinned 时锁定）；
//        · constraints ：人工确认和《墨》规则；文本匹配只供审阅；
//        · activeFiles ：工具轨迹提取脱敏相对路径 LRU（上限 8，写优先于读）；
//        · currentStep ：同步 turnSteps 进度；
//   3. 渲染硬封顶 400 tokens，永不裁剪任何 pinned: true 项；
//   4. 供 CCP S1_focusState 与 /api/harness/focus* 接口复用。

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { FRAME } from '../../session/frame.mjs';
import { estimateTokens } from '../../agent/context-budget.mjs';
import { readonlyEnabled } from '../../security/write-manifest.mjs';

export const FOCUS_STATE_VERSION = 2;
export const FOCUS_FILENAME = 'focus.json';
export const DEFAULT_MAX_CONSTRAINTS = 6;
export const DEFAULT_MAX_ACTIVE_FILES = 8;
export const DEFAULT_FOCUS_RENDER_MAX_TOKENS = 400;
const FOCUS_LRU_MAX_SESSIONS = 64;

const SAFE_SESSION_ID_RE = /^[a-zA-Z0-9._-]+$/;

/**
 * 统一 sessionId 安全白名单校验（P0-3 防路径穿越）：
 *   - 拒绝空串、首尾空白、超长（> 128）；
 *   - 拒绝 `.` / `..` / 含 `..` / `/` / `\` / `\0` / `:` / 控制字符；
 *   - 仅放行 `[a-zA-Z0-9._-]+`。
 */
export function isValidSessionId(sid) {
  if (typeof sid !== 'string') return false;
  const trimmed = sid.trim();
  if (!trimmed || trimmed !== sid || trimmed.length > 128) return false;
  if (trimmed === '.' || trimmed === '..' || trimmed.includes('..')) return false;
  if (/[\\/\0:\x00-\x1f\x7f]/.test(trimmed)) return false;
  return SAFE_SESSION_ID_RE.test(trimmed);
}

const HARD_CONSTRAINT_RE = /(?:禁止|严禁|绝不|红线|硬约束|必须|切勿|不要修改|严禁触碰|绝对禁止|HARD_CONSTRAINT|HIGH_SURPRISE|DO NOT|MUST NOT|NEVER\s+(?:TOUCH|EDIT|MODIFY|DELETE))/i;
const WRITE_TOOL_RE = /(?:write|edit|patch|delete|remove|create|mkdir|rename|move|apply_patch|save|update_file|put_file)/i;
const FILE_ARG_KEYS = ['path', 'file', 'filePath', 'filepath', 'target', 'targetPath', 'dest', 'destination', 'filename', 'dir'];
const NOISE_TEXT_RE = /^(?:好的|好|嗯|收到|明白|ok|yes|no|继续|开始|跑一下|谢谢|哈哈)$/i;
const INJECT_WRAPPER_RE = /<ADDITIONAL_METADATA>[\s\S]*?<\/ADDITIONAL_METADATA>|<\/?(?:USER_REQUEST|CONTEXT_SUMMARY|SYSTEM_MESSAGE|runtime_tail)>/gi;

function nowIso() {
  return new Date().toISOString();
}

function makeShortId(prefix, seed) {
  const h = crypto.createHash('sha1').update(String(seed || Math.random()), 'utf8').digest('hex').slice(0, 10);
  return `${prefix}_${h}`;
}

function cleanSingleLine(text, maxChars = 140) {
  const s = String(text == null ? '' : text)
    .replace(INJECT_WRAPPER_RE, ' ')
    .replace(/\r?\n+/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
  if (!s) return '';
  return s.length > maxChars ? s.slice(0, maxChars - 1) + '…' : s;
}

/**
 * 脱敏路径标准化：去除盘符与本机用户目录前缀，输出简洁相对路径。
 */
export function sanitizeFocusPath(rawPath, workspaceRoot = '') {
  let s = String(rawPath == null ? '' : rawPath).trim();
  if (!s) return '';
  // 排除纯命令、URL、glob 通配符或含换行的非路径文本
  if (/[\r\n\0]/.test(s) || /^https?:\/\//i.test(s) || s.length > 260) return '';
  if (!/[\\/.\w-]/.test(s)) return '';

  const normSlash = (p) => p.replace(/\\/g, '/').replace(/\/+/g, '/');
  let norm = normSlash(s);

  if (workspaceRoot) {
    const wsNorm = normSlash(String(workspaceRoot)).replace(/\/+$/, '');
    if (wsNorm) {
      const wsLow = wsNorm.toLowerCase();
      const normLow = norm.toLowerCase();
      if (normLow === wsLow) return '.';
      if (normLow.startsWith(wsLow + '/')) {
        norm = norm.slice(wsNorm.length + 1);
      }
    }
  }

  // 脱敏 Windows / macOS / Linux 本机用户目录绝对路径
  const hadAbsPrefix = /^[A-Za-z]:\//i.test(norm) || norm.startsWith('/');
  norm = norm
    .replace(/^[A-Za-z]:\/Users\/[^/]+\//i, '')
    .replace(/^\/(?:Users|home)\/[^/]+\//, '');

  // 若原路径为绝对路径（含盘符、用户目录或根路径），收敛为工程锚点相对路径，避免泄露外层工作目录名
  if (hadAbsPrefix) {
    const stripped = norm.replace(/^[A-Za-z]:\//i, '').replace(/^\/+/, '');
    const parts = stripped.split('/').filter(Boolean);
    const anchorIdx = parts.findIndex((seg) => /^(?:src|test|tests|lib|tools|docs|plugins|native|packages|app|apps|config|scripts)$/i.test(seg));
    if (anchorIdx >= 0) {
      norm = parts.slice(anchorIdx).join('/');
    } else if (parts.length > 3) {
      norm = parts.slice(-3).join('/');
    } else {
      norm = parts.join('/');
    }
  }

  norm = norm.replace(/^\.\//, '').replace(/\/+$/, '').trim();
  if (!norm || norm === '.' || norm === '..') return '';
  // 屏蔽潜在路径穿越段
  const safeParts = norm.split('/').filter((seg) => seg && seg !== '.' && seg !== '..');
  return safeParts.join('/').slice(0, 160);
}

function isStrictSubpath(rootDir, targetDir) {
  if (!rootDir || !targetDir) return false;
  const rootResolved = path.resolve(rootDir);
  const targetResolved = path.resolve(targetDir);
  const rel = path.relative(rootResolved, targetResolved);
  if (!rel || rel === '.' || rel === '..' || rel.startsWith('..' + path.sep) || rel.startsWith('../') || path.isAbsolute(rel)) {
    return false;
  }
  return true;
}

/**
 * 解析会话侧车目录（兼容 SessionStore 实例与直接传 sessionDir 字符串）。
 * P0-3 双重防穿越闸门：
 *   1. sessionId 必须通过 isValidSessionId 白名单；
 *   2. 当提供 SessionStore（root / dataDir）时，强制用 path.resolve + path.relative
 *      断言目标目录严格位于 sessionsRoot 子树内，绝不允许逃逸读写外部目录。
 */
export function resolveSessionDir(store, sessionId) {
  const sid = typeof sessionId === 'string' ? sessionId.trim() : '';
  if (!isValidSessionId(sid)) return '';
  if (typeof store === 'string' && store.trim()) return path.resolve(store.trim());
  if (!store || typeof store !== 'object') return '';

  const sessionsRoot = (typeof store.root === 'string' && store.root.trim())
    ? path.resolve(store.root.trim())
    : ((typeof store.dataDir === 'string' && store.dataDir.trim())
      ? path.resolve(path.join(store.dataDir.trim(), 'sessions'))
      : '');

  let candidate = '';
  if (typeof store.dir === 'function') {
    try {
      const raw = String(store.dir(sid) || '').trim();
      if (raw) candidate = path.resolve(raw);
    } catch {
      return '';
    }
  } else if (sessionsRoot) {
    candidate = path.resolve(sessionsRoot, sid);
  }

  if (!candidate) return '';
  if (sessionsRoot && !isStrictSubpath(sessionsRoot, candidate)) {
    return '';
  }
  return candidate;
}

export function focusStatePath(store, sessionId) {
  const dir = resolveSessionDir(store, sessionId);
  return dir ? path.join(dir, FOCUS_FILENAME) : '';
}

export function createEmptyFocusState(sessionId = '') {
  return {
    version: FOCUS_STATE_VERSION,
    sessionId: String(sessionId || ''),
    goal: {
      text: '',
      pinned: false,
      source: 'auto',
      updatedAt: null,
    },
    constraints: [],
    constraintCandidates: [],
    constraintHistory: [],
    activeFiles: [],
    currentStep: null,
    pinnedNotes: [],
    updatedAt: null,
  };
}

// Matching a sentence is evidence for review, never authority. Historical
// USER frames can also be generated by a plugin, a delegate or a relay.
const MAX_CANDIDATES = 6;
const LEGACY_AUTO = new Set(['hard_constraint', 'high_surprise']);
const ONE_SHOT_RE = /本次|仅此|仅限|只限|这次|本轮|一次性|调用一次|只做一次|本回合|仅允许|授权|only once|this turn/i;

function constraintKey(text) {
  // Preserve case inside paths, identifiers and quoted values.
  return text.replace(/\s+/g, ' ').trim().replace(/[。；;]+$/u, '');
}

function activeConstraint(item, now = Date.now()) {
  if (item.status !== 'active' || item.appliedAt != null) return false;
  if (item.expiresAt != null && !(Date.parse(item.expiresAt) > now)) return false;
  if (item.scope === 'session') return true;
  return ['project', 'task', 'turn'].includes(item.scope) && !!item.scopeId;
}

// Retire invalidated entries without copying a second transcript into focus.json.
// This log is diagnostic only. It is never a source of active instructions.
function recordRetirement(history, c, status) {
  if (!history || !c?.id) return;
  history.push({
    id: String(c.id), status, source: c.source || 'manual',
    appliedAt: c.appliedAt ?? null, expiresAt: c.expiresAt ?? null,
  });
  if (history.length > 24) history.shift();
}

function readConstraint(raw, updatedAt, history) {
  if (!raw) return null;
  const c = typeof raw === 'string' ? { text: raw } : raw;
  const text = cleanSingleLine(c.text, 140);
  if (c.revoked === true || c.active === false || ['deleted', 'revoked'].includes(c.status)) {
    recordRetirement(history, c, 'revoked');
    return null;
  }
  if (!text) return null;
  let source = String(c.source || 'manual');
  if (LEGACY_AUTO.has(source)) {
    if (c.pinned !== true) {
      recordRetirement(history, c, 'unverified');
      return null;
    }
    source = 'manual'; // a previous explicit pin survives migration
  }
  if (source !== 'manual' && source !== 'mo_ledger') return null;
  const item = {
    id: String(c.id || '').trim() || makeShortId('cst', text),
    text, source, ref: c.ref ? String(c.ref) : null,
    moRowId: c.moRowId == null ? null : Number(c.moRowId),
    pinned: c.pinned === true, updatedAt: updatedAt || c.updatedAt || null,
    scope: c.scope ?? 'session', scopeId: String(c.scopeId ?? '').trim() || null,
    status: c.status ?? 'active', expiresAt: c.expiresAt ?? null, appliedAt: c.appliedAt ?? null,
  };
  if (activeConstraint(item)) return item;
  const retired = item.appliedAt != null || ['applied', 'done', 'completed'].includes(item.status)
    ? 'applied' : 'expired';
  recordRetirement(history, item, retired);
  return null;
}

// Neither the real prompt nor the six active slots ever contain candidates.
// Candidates are derived from the recent window. The existing pin API can
// approve one by id without trusting a caller-supplied origin or a role tag.
function reviewCandidates(frames, sid, active) {
  const entries = new Map();
  const used = new Set(active.map(c => constraintKey(c.text)));
  for (const f of frames) {
    if (f?.type !== FRAME.USER || f.inputOrigin !== 'chat' || !sid ||
        !Number.isSafeInteger(f.seq) || f.steer || f.continueTurn ||
        f.meta?.federation || f.ok === false) continue;
    const text = String(f.text || '').trim();
    if (!text || ONE_SHOT_RE.test(text) || /^(?:【|>|\x60\x60\x60|<)/u.test(text)) continue;
    for (const clause of extractConstraintClauses(text)) {
      if (/[“”「」"\x60<>]|…$|报错|示例|举例|原话|错误信息|描述|引用/.test(clause)) continue;
      const key = constraintKey(clause);
      if (used.has(key)) continue;
      const ref = 'v4log:' + sid + '#seq=' + f.seq;
      entries.set(key, { id: makeShortId('candidate', ref + '\n' + key), text: clause, ref, status: 'candidate' });
    }
  }
  return [...entries.values()].slice(-MAX_CANDIDATES).reverse();
}

function readCandidates(raw, active) {
  if (!Array.isArray(raw)) return [];
  const used = new Set(active.map(c => constraintKey(c.text)));
  const out = [];
  for (const c of raw) {
    if (c?.status !== 'candidate' || !/^candidate_[a-f0-9]{10}$/.test(c.id)) continue;
    const text = cleanSingleLine(c.text, 120);
    if (!text || used.has(constraintKey(text))) continue;
    used.add(constraintKey(text));
    out.push({ id: c.id, text, ref: String(c.ref || ''), status: 'candidate' });
    if (out.length >= MAX_CANDIDATES) break;
  }
  return out;
}

function normalizeFocusState(raw, sessionId = '') {
  const base = createEmptyFocusState(sessionId || (raw && raw.sessionId) || '');
  if (!raw || typeof raw !== 'object') return base;

  if (raw.goal && typeof raw.goal === 'object') {
    base.goal = {
      text: cleanSingleLine(raw.goal.text || '', 160),
      pinned: Boolean(raw.goal.pinned),
      source: ['auto', 'thread', 'manual'].includes(String(raw.goal.source)) ? String(raw.goal.source) : 'auto',
      updatedAt: raw.goal.updatedAt || null,
    };
  } else if (typeof raw.goal === 'string') {
    base.goal.text = cleanSingleLine(raw.goal, 160);
  }

  if (Array.isArray(raw.constraintHistory)) {
    for (const c of raw.constraintHistory.slice(-24)) {
      if (['expired', 'applied', 'revoked', 'unverified'].includes(c?.status)) {
        recordRetirement(base.constraintHistory, c, c.status);
      }
    }
  }
  if (Array.isArray(raw.constraints)) {
    const seen = new Set();
    for (const rawItem of raw.constraints) {
      const item = readConstraint(rawItem, null, base.constraintHistory);
      if (!item || seen.has(item.id)) continue;
      seen.add(item.id);
      base.constraints.push(item);
    }
  }
  base.constraintCandidates = readCandidates(raw.constraintCandidates, base.constraints);

  if (Array.isArray(raw.activeFiles)) {
    const seen = new Set();
    for (const f of raw.activeFiles) {
      if (!f) continue;
      const p = sanitizeFocusPath(typeof f === 'string' ? f : f.path);
      if (!p) continue;
      const key = p.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      base.activeFiles.push({
        id: (typeof f === 'object' && f.id) ? String(f.id) : `file:${p}`,
        path: p,
        op: (typeof f === 'object' && f.op === 'write') ? 'write' : 'read',
        touchedAt: (typeof f === 'object' && Number.isFinite(Number(f.touchedAt))) ? Number(f.touchedAt) : Date.now(),
        pinned: Boolean(typeof f === 'object' && f.pinned),
        ...(typeof f === 'object' && f.missing === true ? { missing: true } : {}),
      });
    }
  }

  if (raw.currentStep && typeof raw.currentStep === 'object' && String(raw.currentStep.title || '').trim()) {
    base.currentStep = {
      title: cleanSingleLine(raw.currentStep.title, 120),
      status: ['pending', 'running', 'done', 'failed'].includes(String(raw.currentStep.status))
        ? String(raw.currentStep.status)
        : 'running',
      completed: Math.max(0, Math.floor(Number(raw.currentStep.completed) || 0)),
      total: Math.max(0, Math.floor(Number(raw.currentStep.total) || 0)),
      updatedAt: raw.currentStep.updatedAt || null,
    };
  }

  if (Array.isArray(raw.pinnedNotes)) {
    const seen = new Set();
    for (const n of raw.pinnedNotes) {
      if (!n) continue;
      const text = cleanSingleLine(typeof n === 'string' ? n : n.text, 160);
      if (!text) continue;
      const id = (typeof n === 'object' && n.id) ? String(n.id).trim() : makeShortId('pin', text);
      if (seen.has(id)) continue;
      seen.add(id);
      base.pinnedNotes.push({
        id,
        kind: (typeof n === 'object' && n.kind) ? String(n.kind) : 'note',
        text,
        pinned: true,
        createdAt: (typeof n === 'object' && n.createdAt) ? String(n.createdAt) : nowIso(),
      });
    }
  }

  base.updatedAt = raw.updatedAt || null;
  return base;
}

/** 进程内 FocusState 缓存，避免同会话多步循环重复读盘。 */
const memoryCache = new Map();

function cacheKey(store, sessionId) {
  const fp = focusStatePath(store, sessionId);
  return fp || `mem:${String(sessionId || '')}`;
}

function rememberFocus(key, state) {
  memoryCache.delete(key);
  memoryCache.set(key, structuredClone(state));
  while (memoryCache.size > FOCUS_LRU_MAX_SESSIONS) {
    memoryCache.delete(memoryCache.keys().next().value);
  }
}

export function loadFocusState(store, sessionId) {
  const sid = String(sessionId || '').trim();
  if (!sid) return createEmptyFocusState('');
  const key = cacheKey(store, sid);
  const fp = focusStatePath(store, sid);
  if (fp && fs.existsSync(fp)) {
    try {
      const parsed = JSON.parse(fs.readFileSync(fp, 'utf8'));
      const norm = normalizeFocusState(parsed, sid);
      rememberFocus(key, norm);
      return norm;
    } catch {
      // 损坏时返回内存缓存或空态，不崩主流程
    }
  }
  const cached = memoryCache.get(key);
  if (cached) return normalizeFocusState(cached, sid);
  return createEmptyFocusState(sid);
}

/**
 * 原子写入 <sessionDir>/focus.json。只读模式下严格零写盘（返回 { ok: false, skipped: 'readonly' }）。
 */
export function saveFocusState(store, sessionId, state, { readonly = false } = {}) {
  const sid = typeof sessionId === 'string' ? sessionId.trim() : '';
  if (!isValidSessionId(sid)) {
    return { ok: false, code: 'INVALID_SESSION_ID', persisted: false, error: '非法的 sessionId', state: createEmptyFocusState('') };
  }
  const norm = normalizeFocusState(state, sid);
  norm.updatedAt = nowIso();
  const key = cacheKey(store, sid);
  rememberFocus(key, norm);

  if (readonly === true || readonlyEnabled()) {
    return { ok: false, persisted: false, skipped: 'readonly', state: norm };
  }
  const fp = focusStatePath(store, sid);
  if (!fp) {
    return { ok: true, persisted: false, skipped: 'no_path', state: norm };
  }
  try {
    fs.mkdirSync(path.dirname(fp), { recursive: true });
    const tmp = `${fp}.tmp.${process.pid}.${crypto.randomBytes(4).toString('hex')}`;
    fs.writeFileSync(tmp, JSON.stringify(norm, null, 2) + '\n', 'utf8');
    try {
      fs.renameSync(tmp, fp);
    } catch {
      try { if (fs.existsSync(fp)) fs.unlinkSync(fp); } catch { /* ignore */ }
      fs.renameSync(tmp, fp);
    }
    return { ok: true, persisted: true, path: fp, state: norm };
  } catch (err) {
    return { ok: false, persisted: false, error: String((err && err.message) || err), state: norm };
  }
}

/** 从文本中提取确定性硬约束句（$0 零 LLM）。 */
function extractConstraintClauses(text) {
  const raw = String(text || '').replace(INJECT_WRAPPER_RE, '\n');
  if (!raw.trim() || !HARD_CONSTRAINT_RE.test(raw)) return [];
  const clauses = raw
    .split(/[\r\n]+|[。！？；;]+/)
    .map((s) => cleanSingleLine(s, 120))
    .filter((s) => s.length >= 6 && HARD_CONSTRAINT_RE.test(s));
  return clauses.slice(0, 3);
}

function constraintPriority(c) {
  if (!c) return 0;
  if (c.pinned) return 100;
  if (c.source === 'manual') return 80;
  if (c.source === 'mo_ledger') return 60;
  return 20;
}

function pruneConstraints(list, maxConstraints = DEFAULT_MAX_CONSTRAINTS) {
  const pinned = [];
  const unpinned = [];
  const seenText = new Set();
  for (const item of list.slice().sort((a, b) => constraintPriority(b) - constraintPriority(a))) {
    if (!item || !item.text) continue;
    const normKey = JSON.stringify([item.source, item.scope, item.scopeId, constraintKey(item.text)]);
    if (seenText.has(normKey)) continue;
    seenText.add(normKey);
    if (item.pinned) pinned.push(item);
    else unpinned.push(item);
  }
  unpinned.sort((a, b) => {
    const dp = constraintPriority(b) - constraintPriority(a);
    if (dp !== 0) return dp;
    return String(b.updatedAt || '').localeCompare(String(a.updatedAt || ''));
  });
  const room = Math.max(0, maxConstraints - pinned.length);
  return [...pinned, ...unpinned.slice(0, room)];
}

function pruneActiveFiles(list, maxFiles = DEFAULT_MAX_ACTIVE_FILES) {
  const byPath = new Map();
  for (const item of list) {
    if (!item || !item.path) continue;
    const key = item.path.toLowerCase();
    const prev = byPath.get(key);
    if (!prev) {
      byPath.set(key, { ...item });
    } else {
      byPath.set(key, {
        ...prev,
        ...item,
        op: (prev.op === 'write' || item.op === 'write') ? 'write' : 'read',
        pinned: Boolean(prev.pinned || item.pinned),
        touchedAt: Math.max(Number(prev.touchedAt) || 0, Number(item.touchedAt) || 0),
      });
    }
  }
  const all = [...byPath.values()];
  const pinned = all.filter((x) => x.pinned).sort((a, b) => b.touchedAt - a.touchedAt);
  const unpinned = all.filter((x) => !x.pinned).sort((a, b) => {
    if (a.op !== b.op) return a.op === 'write' ? -1 : 1; // 写优先于读
    return b.touchedAt - a.touchedAt;
  });
  const room = Math.max(0, maxFiles - pinned.length);
  return [...pinned, ...unpinned.slice(0, room)];
}

/**
 * 异步清理工作区中已删除的幽灵 activeFiles（最多核对 maxCheck 个）：
 *   - 非 pinned 且磁盘已不存在（ENOENT/ENOTDIR）→ 自动移除；
 *   - pinned 且磁盘已不存在 → 保留并标记 missing: true；
 *   - 磁盘存在 → 保留并清除旧 missing 标记；
 *   - 无有效 workspaceDir 或路径越出工作区 → 保守保留，绝不误删。
 */
export async function pruneMissingActiveFiles(state, workspaceDir, maxCheck = DEFAULT_MAX_ACTIVE_FILES) {
  if (!state || typeof state !== 'object') return state;
  const next = normalizeFocusState(state, state.sessionId);
  if (!Array.isArray(next.activeFiles) || next.activeFiles.length === 0) return next;
  const wsRaw = typeof workspaceDir === 'string' ? workspaceDir.trim() : '';
  if (!wsRaw) return next;

  const wsAbs = path.resolve(wsRaw);
  let wsReal = wsAbs;
  try {
    wsReal = await fs.promises.realpath(wsAbs);
  } catch {
    wsReal = wsAbs;
  }
  const limit = Math.max(1, Math.min(Math.floor(Number(maxCheck) || DEFAULT_MAX_ACTIVE_FILES), 32));
  const kept = [];
  let checked = 0;
  let changed = false;

  for (const item of next.activeFiles) {
    if (!item || !item.path) continue;
    if (checked >= limit) {
      kept.push(item);
      continue;
    }
    const candidate = path.resolve(wsAbs, item.path);
    if (!isStrictSubpath(wsAbs, candidate)) {
      kept.push(item);
      continue;
    }
    checked += 1;
    let exists = true;
    let isNotFound = false;
    let escapedViaSymlink = false;
    try {
      const realCandidate = await fs.promises.realpath(candidate);
      if (!isStrictSubpath(wsReal, realCandidate)) {
        escapedViaSymlink = true;
      } else {
        await fs.promises.stat(realCandidate);
      }
    } catch (err) {
      const code = err && err.code;
      if (code === 'ENOENT' || code === 'ENOTDIR') {
        try {
          const lst = await fs.promises.lstat(candidate);
          if (lst.isSymbolicLink()) {
            const linkTarget = await fs.promises.readlink(candidate);
            const resolvedLink = path.resolve(path.dirname(candidate), linkTarget);
            if (!isStrictSubpath(wsAbs, resolvedLink) && !isStrictSubpath(wsReal, resolvedLink)) {
              escapedViaSymlink = true;
            }
          }
        } catch { /* normal missing path */ }
        if (!escapedViaSymlink) {
          exists = false;
          isNotFound = true;
        }
      }
    }

    if (escapedViaSymlink) {
      kept.push(item);
      continue;
    }

    if (exists) {
      if (item.missing) {
        const cleaned = { ...item };
        delete cleaned.missing;
        kept.push(cleaned);
        changed = true;
      } else {
        kept.push(item);
      }
    } else if (isNotFound) {
      if (item.pinned) {
        if (!item.missing) changed = true;
        kept.push({ ...item, missing: true });
      } else {
        changed = true;
      }
    } else {
      kept.push(item);
    }
  }

  next.activeFiles = kept;
  if (changed) next.updatedAt = nowIso();
  return next;
}

/** 从单个工具调用提取文件路径及读写类型。 */
function extractFileTouchesFromToolCall(toolName, args, workspaceRoot = '') {
  const out = [];
  if (!args || typeof args !== 'object') return out;
  const op = WRITE_TOOL_RE.test(String(toolName || '')) ? 'write' : 'read';
  for (const key of FILE_ARG_KEYS) {
    const v = args[key];
    if (typeof v === 'string' && v.trim()) {
      const p = sanitizeFocusPath(v, workspaceRoot);
      if (p) out.push({ path: p, op });
    }
  }
  if (Array.isArray(args.paths)) {
    for (const v of args.paths) {
      if (typeof v === 'string' && v.trim()) {
        const p = sanitizeFocusPath(v, workspaceRoot);
        if (p) out.push({ path: p, op });
      }
    }
  }
  return out;
}

/**
 * 确定性增量同步 FocusState（$0 零 LLM）：
 *   1. goal：未 pinned 时从 threads sidecar 或首条/最新有效 USER 帧提炼；pinned 时严格锁定；
 *   2. constraints：候选与有效约束分离，同步《墨》状态；
 *   3. activeFiles：从工具轨迹提取脱敏相对路径 LRU（上限 8，写优先于读）；
 *   4. currentStep：同步 turnSteps。
 */
export function syncFocusStateDeterministic({
  state = null,
  store = null,
  sessionId = '',
  frames = [],
  threadState = null,
  turnSteps = null,
  toolCalls = null,
  turnId = null,
  moConstraints = null,
  ledgerService = null,
  workspaceRoot = '',
  persist = false,
  readonly = false,
  maxConstraints = DEFAULT_MAX_CONSTRAINTS,
  maxActiveFiles = DEFAULT_MAX_ACTIVE_FILES,
} = {}) {
  const sid = String(sessionId || (state && state.sessionId) || '').trim();
  const base = state
    ? normalizeFocusState(state, sid)
    : (store && sid ? loadFocusState(store, sid) : createEmptyFocusState(sid));
  const frameList = Array.isArray(frames) ? frames : [];
  const tsNow = nowIso();
  const nowMs = Date.now();

  // ── 1. Goal（未 pinned 时刷新，pinned 时绝不覆盖） ──
  if (!base.goal.pinned && base.goal.source !== 'manual') {
    let derivedGoal = '';
    let derivedSource = 'auto';

    // 优先尝试从线程 sidecar 的最高权活跃线索提炼
    if (threadState && Array.isArray(threadState.threads) && threadState.threads.length > 0) {
      const sortedThreads = threadState.threads
        .filter((t) => t && t.title)
        .slice()
        .sort((a, b) => (Number(b.weight) || 0) - (Number(a.weight) || 0));
      const top = sortedThreads[0];
      if (top) {
        derivedGoal = cleanSingleLine(top.state ? `${top.title}：${top.state}` : top.title, 120);
        derivedSource = 'thread';
      }
    }

    // 其次从首条有实质内容的 USER 帧提炼
    if (!derivedGoal) {
      for (const f of frameList) {
        if (!f || f.type !== FRAME.USER) continue;
        const clean = cleanSingleLine(f.text || '', 120);
        if (!clean || clean.length < 4 || NOISE_TEXT_RE.test(clean)) continue;
        derivedGoal = clean;
        derivedSource = 'auto';
        break;
      }
    }

    if (derivedGoal) {
      base.goal = {
        text: derivedGoal,
        pinned: false,
        source: derivedSource,
        updatedAt: tsNow,
      };
    }
  }

  // 2. The caller may supply a complete snapshot. A capped ledger page
  // cannot prove that an older, absent row has been revoked.
  let nextConstraints = base.constraints.filter(c => {
    if (c.scope !== 'turn' || !turnId || c.scopeId === turnId) return true;
    recordRetirement(base.constraintHistory, c, 'expired');
    return false;
  });
  let rows = moConstraints;
  let complete = Array.isArray(rows);
  if (!complete && typeof ledgerService?.list === 'function') {
    try {
      const page = ledgerService.list({ type: 'promise', limit: 12 });
      rows = Array.isArray(page) ? page : page?.rows ?? page?.items;
      complete = Array.isArray(rows) && rows.length < 12 && !page?.hasMore
        && !(Number(page?.total) > rows.length);
    } catch { /* retain existing entries on unavailable ledger */ }
  }
  if (Array.isArray(rows)) {
    const activeMoIds = new Set();
    for (const row of rows) {
      if (row == null) continue;
      const text = cleanSingleLine(typeof row === 'string' ? row : row.text || row.content, 120);
      const rowId = row.rowId ?? row.row_id ?? row.id ?? null;
      if (rowId == null && !text) continue;
      const id = rowId == null ? makeShortId('mo', text.toLowerCase()) : 'mo_' + rowId;
      const idx = nextConstraints.findIndex(c => c.source === 'mo_ledger' &&
        (c.id === id || (rowId != null && c.moRowId != null && c.moRowId === Number(rowId))));
      const prior = nextConstraints[idx];
      const entry = readConstraint({
        ...prior, id, text, source: 'mo_ledger', pinned: !!prior?.pinned,
        ref: row.ref || (rowId == null ? null : '墨:' + rowId), moRowId: rowId,
        active: row.active, revoked: row.revoked, status: row.status ?? 'active',
        scope: row.scope ?? prior?.scope, scopeId: row.scopeId ?? prior?.scopeId,
        expiresAt: row.expiresAt ?? prior?.expiresAt, appliedAt: row.appliedAt ?? prior?.appliedAt,
      }, tsNow);
      if (!entry) {
        if (idx >= 0) {
          recordRetirement(base.constraintHistory, prior, 'revoked');
          nextConstraints.splice(idx, 1);
        }
        continue;
      }
      activeMoIds.add(id);
      if (idx >= 0) nextConstraints[idx] = entry;
      else nextConstraints.push(entry);
    }
    if (complete) {
      nextConstraints = nextConstraints.filter(c => {
        if (c.source !== 'mo_ledger' || activeMoIds.has(c.id)) return true;
        recordRetirement(base.constraintHistory, c, 'revoked');
        return false;
      });
    }
  }
  base.constraints = pruneConstraints(nextConstraints, maxConstraints);
  // A tool-only refresh carries no frames and must not reset the review list.
  if (frameList.length) base.constraintCandidates = reviewCandidates(frameList, sid, base.constraints);

  // ── 3. ActiveFiles：从工具轨迹提取脱敏相对路径 LRU（上限 8，写优先于读） ──
  const fileEntries = base.activeFiles.slice();
  let seqTick = 0;
  for (const f of frameList) {
    if (!f || f.type !== FRAME.TOOL_CALL) continue;
    const args = (f.__projectedArgs && typeof f.__projectedArgs === 'object') ? f.__projectedArgs : f.args;
    const touches = extractFileTouchesFromToolCall(f.name, args, workspaceRoot);
    const frameTime = Number.isFinite(Number(f.t)) ? Number(f.t) : (nowMs - 1000 + (++seqTick));
    for (const t of touches) {
      fileEntries.push({
        id: `file:${t.path}`,
        path: t.path,
        op: t.op,
        touchedAt: frameTime,
        pinned: false,
      });
    }
  }
  if (Array.isArray(toolCalls)) {
    for (const call of toolCalls) {
      if (!call) continue;
      const touches = extractFileTouchesFromToolCall(call.name, call.args, workspaceRoot);
      for (const t of touches) {
        fileEntries.push({
          id: `file:${t.path}`,
          path: t.path,
          op: t.op,
          touchedAt: Date.now() + (++seqTick),
          pinned: false,
        });
      }
    }
  }
  base.activeFiles = pruneActiveFiles(fileEntries, maxActiveFiles);

  // ── 4. CurrentStep：同步 turnSteps ──
  if (Array.isArray(turnSteps) && turnSteps.length > 0) {
    const running = turnSteps.find((s) => s && s.status === 'running');
    const latest = running || turnSteps[turnSteps.length - 1];
    const completed = turnSteps.filter((s) => s && s.status === 'done').length;
    if (latest && latest.title) {
      base.currentStep = {
        title: cleanSingleLine(latest.title, 120),
        status: ['pending', 'running', 'done', 'failed'].includes(String(latest.status)) ? String(latest.status) : 'running',
        completed,
        total: turnSteps.length,
        updatedAt: tsNow,
      };
    }
  }

  base.updatedAt = tsNow;
  if (persist && store && sid) {
    saveFocusState(store, sid, base, { readonly });
  } else if (sid) {
    rememberFocus(cacheKey(store, sid), base);
  }
  return base;
}

/**
 * 置顶操作（POST /api/harness/focus/pin）：支持 goal / constraint / file / note。
 */
export function applyPinToFocusState(state, { kind = 'note', id = '', text = '', path: filePath = '', workspaceRoot = '' } = {}) {
  const next = normalizeFocusState(state, state && state.sessionId);
  const k = String(kind || 'note').toLowerCase();
  const ts = nowIso();

  if (k === 'goal') {
    const clean = cleanSingleLine(text || next.goal.text, 160);
    if (!clean) return { ok: false, error: '置顶 goal 需要非空文本' };
    next.goal = { text: clean, pinned: true, source: 'manual', updatedAt: ts };
    next.updatedAt = ts;
    return { ok: true, pinId: 'pin_goal', kind: 'goal', state: next };
  }

  if (k === 'constraint') {
    const clean = cleanSingleLine(text, 140);
    if (!clean && id) {
      let hit = next.constraints.find((c) => c.id === id);
      if (!hit) {
        const candidate = next.constraintCandidates.find(c => c.id === id);
        if (!candidate) return { ok: false, code: 'NOT_FOUND', error: '未找到指定 constraint: ' + id };
        hit = readConstraint({ ...candidate, source: 'manual', pinned: true, status: 'active' }, ts);
        next.constraints = pruneConstraints([hit, ...next.constraints]);
        next.constraintCandidates = next.constraintCandidates.filter(c => c.id !== id);
      }
      hit.pinned = true;
      hit.updatedAt = ts;
      next.updatedAt = ts;
      return { ok: true, pinId: hit.id, kind: 'constraint', state: next };
    }
    if (!clean) return { ok: false, error: '置顶 constraint 需要非空 text' };
    const cid = id ? String(id).trim() : makeShortId('cst', clean);
    const idx = next.constraints.findIndex(c => c.id === cid || (c.source === 'manual' &&
      c.scope === 'session' && constraintKey(c.text) === constraintKey(clean)));
    if (idx >= 0) {
      next.constraints[idx] = { ...next.constraints[idx], text: clean, pinned: true, updatedAt: ts };
    } else {
      next.constraints.unshift(readConstraint({ id: cid, text: clean, source: 'manual', pinned: true }, ts));
    }
    const pinId = idx >= 0 ? next.constraints[idx].id : cid;
    next.constraints = pruneConstraints(next.constraints, DEFAULT_MAX_CONSTRAINTS);
    next.constraintCandidates = readCandidates(next.constraintCandidates, next.constraints);
    next.updatedAt = ts;
    return { ok: true, pinId, kind: 'constraint', state: next };
  }

  if (k === 'file') {
    const p = sanitizeFocusPath(filePath || text, workspaceRoot);
    if (!p) return { ok: false, error: '置顶 file 需要合法文件路径' };
    const fid = id ? String(id).trim() : `file:${p}`;
    const idx = next.activeFiles.findIndex((f) => f.id === fid || f.path.toLowerCase() === p.toLowerCase());
    if (idx >= 0) {
      next.activeFiles[idx] = { ...next.activeFiles[idx], pinned: true, touchedAt: Date.now() };
    } else {
      next.activeFiles.unshift({ id: fid, path: p, op: 'write', touchedAt: Date.now(), pinned: true });
    }
    next.activeFiles = pruneActiveFiles(next.activeFiles, DEFAULT_MAX_ACTIVE_FILES);
    next.updatedAt = ts;
    return { ok: true, pinId: fid, kind: 'file', state: next };
  }

  // 默认：pinnedNotes
  const clean = cleanSingleLine(text, 160);
  if (!clean) return { ok: false, error: '置顶 note 需要非空 text' };
  const pid = id ? String(id).trim() : makeShortId('pin', clean.toLowerCase());
  const existing = next.pinnedNotes.find((n) => n.id === pid);
  if (existing) {
    existing.text = clean;
  } else {
    next.pinnedNotes.push({ id: pid, kind: 'note', text: clean, pinned: true, createdAt: ts });
  }
  next.updatedAt = ts;
  return { ok: true, pinId: pid, kind: 'note', state: next };
}

/**
 * 取消置顶（DELETE /api/harness/focus/pin/:id）。
 */
export function removePinFromFocusState(state, pinId) {
  const target = String(pinId || '').trim();
  if (!target) return { ok: false, error: '缺少 pinId' };
  const next = normalizeFocusState(state, state && state.sessionId);
  const ts = nowIso();
  let removed = false;

  if (target === 'pin_goal' || target === 'goal') {
    if (next.goal.pinned) {
      next.goal.pinned = false;
      removed = true;
    }
  }
  const cIdx = next.constraints.findIndex((c) => c.id === target);
  if (cIdx >= 0) {
    next.constraints[cIdx] = { ...next.constraints[cIdx], pinned: false, updatedAt: ts };
    removed = true;
  }
  const fIdx = next.activeFiles.findIndex((f) => f.id === target || f.path === target);
  if (fIdx >= 0) {
    next.activeFiles[fIdx] = { ...next.activeFiles[fIdx], pinned: false };
    removed = true;
  }
  const nIdx = next.pinnedNotes.findIndex((n) => n.id === target);
  if (nIdx >= 0) {
    next.pinnedNotes.splice(nIdx, 1);
    removed = true;
  }

  if (!removed) {
    return { ok: false, code: 'NOT_FOUND', error: '未找到置顶项: ' + target, state: next };
  }
  next.updatedAt = ts;
  return { ok: true, removedId: target, state: next };
}

/**
 * 手工局部更新 FocusState（POST /api/harness/focus）。
 */
export function patchFocusState(state, patch = {}, { workspaceRoot = '' } = {}) {
  const next = normalizeFocusState(state, state && state.sessionId);
  const ts = nowIso();
  if (patch.goal !== undefined) {
    if (typeof patch.goal === 'string') {
      next.goal = {
        text: cleanSingleLine(patch.goal, 160),
        pinned: patch.goalPinned !== undefined ? Boolean(patch.goalPinned) : next.goal.pinned,
        source: 'manual',
        updatedAt: ts,
      };
    } else if (patch.goal && typeof patch.goal === 'object') {
      next.goal = {
        text: patch.goal.text !== undefined ? cleanSingleLine(patch.goal.text, 160) : next.goal.text,
        pinned: patch.goal.pinned !== undefined ? Boolean(patch.goal.pinned) : next.goal.pinned,
        source: 'manual',
        updatedAt: ts,
      };
    }
  }
  if (Array.isArray(patch.constraints)) {
    const incoming = patch.constraints.map(c => readConstraint(c, ts, next.constraintHistory)).filter(Boolean);
    next.constraints = pruneConstraints(incoming, DEFAULT_MAX_CONSTRAINTS);
    next.constraintCandidates = readCandidates(next.constraintCandidates, next.constraints);
  }
  if (Array.isArray(patch.activeFiles)) {
    const incoming = patch.activeFiles
      .filter(Boolean)
      .map((f) => {
        const p = sanitizeFocusPath(typeof f === 'string' ? f : f.path, workspaceRoot);
        if (!p) return null;
        return {
          id: (typeof f === 'object' && f.id) ? String(f.id) : `file:${p}`,
          path: p,
          op: (typeof f === 'object' && f.op === 'write') ? 'write' : 'read',
          touchedAt: Date.now(),
          pinned: Boolean(typeof f === 'object' && f.pinned),
        };
      })
      .filter(Boolean);
    next.activeFiles = pruneActiveFiles(incoming, DEFAULT_MAX_ACTIVE_FILES);
  }
  if (patch.currentStep !== undefined) {
    if (patch.currentStep === null) {
      next.currentStep = null;
    } else if (typeof patch.currentStep === 'string' && patch.currentStep.trim()) {
      next.currentStep = {
        title: cleanSingleLine(patch.currentStep, 120),
        status: 'running',
        completed: 0,
        total: 1,
        updatedAt: ts,
      };
    } else if (patch.currentStep && typeof patch.currentStep === 'object' && String(patch.currentStep.title || '').trim()) {
      next.currentStep = {
        title: cleanSingleLine(patch.currentStep.title, 120),
        status: ['pending', 'running', 'done', 'failed'].includes(String(patch.currentStep.status))
          ? String(patch.currentStep.status)
          : 'running',
        completed: Math.max(0, Math.floor(Number(patch.currentStep.completed) || 0)),
        total: Math.max(0, Math.floor(Number(patch.currentStep.total) || 0)),
        updatedAt: ts,
      };
    }
  }
  next.updatedAt = ts;
  return next;
}

/**
 * 渲染 FocusState 文本（严格封顶 maxTokens = 400，永不裁剪任何 pinned: true 项）。
 * 当 forRuntimeTail=true 且会话尚无实质聚焦态（仅自动重复了首轮当前输入）时返回空串，保护空包尾零信封契约。
 */
export function renderFocusState(state, {
  maxTokens = DEFAULT_FOCUS_RENDER_MAX_TOKENS,
  scopeIds = {},
  forRuntimeTail = false,
  latestUserText = '',
  hasPriorHistory = false,
} = {}) {
  if (!state || typeof state !== 'object') {
    return { text: '', tokens: 0, truncated: false, pinnedCount: 0, hash: '' };
  }
  const norm = normalizeFocusState(state, state.sessionId);
  const shown = new Set();
  norm.constraints = norm.constraints
    .filter(c => c.scope === 'session' || c.scopeId === scopeIds?.[c.scope])
    .sort((a, b) => constraintPriority(b) - constraintPriority(a))
    .filter(c => {
      const key = constraintKey(c.text);
      if (shown.has(key)) return false;
      shown.add(key);
      return true;
    });
  const budget = Math.max(64, Math.floor(Number(maxTokens) || DEFAULT_FOCUS_RENDER_MAX_TOKENS));

  const hasAnyPinned = Boolean(
    norm.goal.pinned
    || norm.constraints.some((c) => c.pinned)
    || norm.activeFiles.some((f) => f.pinned)
    || norm.pinnedNotes.length > 0
  );
  const hasSubstantiveExtra = Boolean(
    hasAnyPinned
    || norm.constraints.length > 0
    || norm.activeFiles.length > 0
    || (norm.currentStep && norm.currentStep.status === 'running' && norm.currentStep.total > 1)
    || norm.goal.source === 'manual'
    || norm.goal.source === 'thread'
  );

  if (forRuntimeTail && !hasSubstantiveExtra) {
    const goalClean = norm.goal.text;
    const latestClean = cleanSingleLine(latestUserText, 160);
    const goalEchoesCurrentInput = !goalClean
      || (!hasPriorHistory && latestClean && (latestClean.includes(goalClean) || goalClean.includes(latestClean)));
    if (goalEchoesCurrentInput) {
      return { text: '', tokens: 0, truncated: false, pinnedCount: 0, hash: '' };
    }
  }

  // 组装硬保底 pinned 行（永不裁剪）
  const pinnedLines = [];
  if (norm.goal.pinned && norm.goal.text) {
    pinnedLines.push(`目标[置顶]：${norm.goal.text}`);
  }
  for (const c of norm.constraints) {
    if (c.pinned) pinnedLines.push(`约束[置顶]：${c.text}${c.ref ? ` (${c.ref})` : ''}`);
  }
  for (const f of norm.activeFiles) {
    if (f.pinned) pinnedLines.push(`文件[置顶/${f.op}]：${f.path}${f.missing ? ' (missing)' : ''}`);
  }
  for (const n of norm.pinnedNotes) {
    pinnedLines.push(`置顶锚点[${n.id}]：${n.text}`);
  }

  // 组装可按预算裁剪的非 pinned 行（按优先级）
  const optionalLines = [];
  if (!norm.goal.pinned && norm.goal.text) {
    optionalLines.push(`目标：${norm.goal.text}`);
  }
  if (norm.currentStep && norm.currentStep.title) {
    const prog = norm.currentStep.total > 0 ? ` (${norm.currentStep.completed}/${norm.currentStep.total})` : '';
    optionalLines.push(`当前步[${norm.currentStep.status}]${prog}：${norm.currentStep.title}`);
  }
  for (const c of norm.constraints) {
    if (!c.pinned) optionalLines.push(`约束[${c.source}]：${c.text}${c.ref ? ` (${c.ref})` : ''}`);
  }
  const unpinnedFiles = norm.activeFiles.filter((f) => !f.pinned);
  if (unpinnedFiles.length > 0) {
    const fileTokens = unpinnedFiles.map((f) => `${f.op === 'write' ? 'W:' : 'R:'}${f.path}`);
    optionalLines.push(`活跃文件：${fileTokens.join(' | ')}`);
  }

  if (pinnedLines.length === 0 && optionalLines.length === 0) {
    return { text: '', tokens: 0, truncated: false, pinnedCount: 0, hash: '' };
  }

  const lines = [...pinnedLines];
  let truncated = false;
  const header = '===== 当前任务聚焦态（FocusState） =====';

  const buildText = (arr) => `${header}\n${arr.map((l) => `- ${l}`).join('\n')}`;

  for (const optLine of optionalLines) {
    const candidate = [...lines, optLine];
    if (estimateTokens(buildText(candidate)) <= budget) {
      lines.push(optLine);
    } else {
      // 尝试对单行做温和截断塞入剩余预算（仅对非 pinned 项）
      const used = estimateTokens(buildText(lines));
      const remainTokens = budget - used - 4;
      if (remainTokens >= 12) {
        const approxChars = Math.max(16, Math.floor(remainTokens * 1.5));
        const clipped = optLine.length > approxChars ? optLine.slice(0, approxChars - 1) + '…' : optLine;
        if (estimateTokens(buildText([...lines, clipped])) <= budget) {
          lines.push(clipped);
        }
      }
      truncated = true;
    }
  }

  const text = buildText(lines);
  const tokens = estimateTokens(text);
  const hash = crypto.createHash('sha1').update(text, 'utf8').digest('hex').slice(0, 16);
  return {
    text,
    tokens,
    truncated,
    pinnedCount: pinnedLines.length,
    hash,
  };
}

export default {
  FOCUS_STATE_VERSION,
  FOCUS_FILENAME,
  DEFAULT_MAX_CONSTRAINTS,
  DEFAULT_MAX_ACTIVE_FILES,
  DEFAULT_FOCUS_RENDER_MAX_TOKENS,
  isValidSessionId,
  sanitizeFocusPath,
  resolveSessionDir,
  focusStatePath,
  createEmptyFocusState,
  loadFocusState,
  saveFocusState,
  syncFocusStateDeterministic,
  applyPinToFocusState,
  removePinFromFocusState,
  patchFocusState,
  pruneMissingActiveFiles,
  renderFocusState,
};
