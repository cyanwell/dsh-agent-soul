// src/acp-server/extensions.mjs —— 第一期自家扩展 _dev.agentsoul/*（纯只读 + 主动想起通知）
//
// 严格对齐草案 §7.2 & §7.3：
//   - _dev.agentsoul/ledger/list   { after?: int>=0, limit?: 1..200, type?: string }
//   - _dev.agentsoul/echo/search   { query: string, mode?: 'all'|'any', surfaces?: ['sessions','ledger','docs'], limit?: 1..50 }
//   - _dev.agentsoul/pointer/open  { ptr: string, context?: 0..20 }
//   - _dev.agentsoul/memory_recall { sessionId, items: [{ ptr, snippet, reason? }] } (PC -> 手机通知)

import fs from 'node:fs';
import path from 'node:path';
import { FRAME, extractText } from '../session/frame.mjs';
import { openMetaStore } from '../db/index.mjs';
import { resolveMetaDbPath } from '../db/meta-path.mjs';
import { searchEcho, openEchoPtr } from '../db/echo.mjs';
import {
  echoHybridSearch,
  classifyQueryIntent,
  evaluateTextOverlap,
  evaluateCragGate,
} from '../db/echo-hybrid-search.mjs';
import { redactBeforePersist } from '../security/audience-policy.mjs';
import { redactHome } from '../util/redact-home.mjs';
import {
  RPC_ERR,
  isPlainObject,
  toIsoTimestamp,
  truncateMobileText,
} from './protocol.mjs';

const VALID_SURFACES = new Set(['sessions', 'ledger', 'docs']);
const FORBIDDEN_DOC_BASENAMES = new Set([
  'token.txt', '.env', 'config.json', 'chat-devices.json', 'memsync-state.json',
]);

function makeRpcFailure(code, message, dataCode) {
  const err = new Error(message);
  err.rpcCode = code;
  err.dataCode = dataCode;
  return err;
}

function clipSnippet(raw, maxLen = 120) {
  const s = String(raw == null ? '' : raw).replace(/\s+/g, ' ').trim();
  if (s.length <= maxLen) return s;
  return s.slice(0, Math.max(0, maxLen - 1)) + '…';
}

/** 出站隐私脱敏：清除凭据字面量、JWT、Cookie 与本机用户/数据目录绝对路径。 */
export function sanitizeOutboundText(raw, extraDirs = []) {
  let out = redactBeforePersist(String(raw == null ? '' : raw))
    .replace(/\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b/g, '[REDACTED_TOKEN]');
  out = redactHome(out);
  for (const d of extraDirs || []) {
    const clean = String(d || '').trim();
    if (!clean || clean.length < 4) continue;
    const esc = (x) => x.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const variants = new Set([clean, clean.replace(/\\/g, '/'), clean.replace(/\//g, '\\')]);
    for (const v of variants) {
      out = out.replace(new RegExp(esc(v), process.platform === 'win32' ? 'gi' : 'g'), '<data>');
    }
  }
  out = out.replace(/\b[A-Za-z]:\\Users\\[^\\\s"'`<>|]+/gi, '~');
  out = out.replace(/\/(?:Users|home)\/[^/\s"'`<>|]+/g, '~');
  return out;
}

function buildSimpleUnits(query, intent) {
  const raw = String(query || '').trim();
  const asciiWords = [...new Set((raw.toLowerCase().match(/[a-z0-9_.-]{2,}/g) || []))];
  const zhChunks = raw.replace(/[A-Za-z0-9_./:@#\-]+/g, ' ').replace(/[^\p{L}\p{N}\s]+/gu, ' ').split(/\s+/).filter(Boolean);
  const zhBigrams = [];
  const seen = new Set();
  for (const seg of zhChunks) {
    const chars = Array.from(seg);
    for (let i = 0; i + 1 < chars.length; i++) {
      const bg = chars[i] + chars[i + 1];
      if (!seen.has(bg)) { seen.add(bg); zhBigrams.push(bg); }
    }
  }
  return {
    exactLowers: (intent && intent.exactSymbols ? intent.exactSymbols : []).map((s) => s.toLowerCase()),
    asciiWords,
    zhSegments: zhChunks.filter((s) => Array.from(s).length >= 2),
    zhBigrams,
  };
}

function summarizeCrag(crag) {
  if (!crag || typeof crag !== 'object') {
    return { verdict: 'unknown', confidence: 0, abstained: false, needsVerification: false };
  }
  return {
    verdict: String(crag.verdict || 'unknown'),
    confidence: Number.isFinite(Number(crag.confidence)) ? Number(Number(crag.confidence).toFixed(4)) : 0,
    abstained: Boolean(crag.abstained),
    needsVerification: Boolean(crag.needsVerification),
    ...(crag.abstainReason ? { abstainReason: String(crag.abstainReason) } : {}),
  };
}

function normalizeHybridKind(item) {
  const ptr = String((item && item.ptr) || '');
  if (ptr.startsWith('墨:')) return 'ledger';
  if (ptr.startsWith('file:')) return 'doc';
  if (item && (item.kind === 'mo_ledger' || item.surface === 'ledger')) return 'ledger';
  return 'session';
}

function normalizeHybridSource(item) {
  const k = normalizeHybridKind(item);
  if (k === 'ledger') return 'ledger';
  if (k === 'doc') return 'docs';
  return 'sessions';
}

function matchTerms(haystack, terms, mode) {
  const low = String(haystack || '').toLowerCase();
  if (!terms.length) return false;
  return mode === 'any'
    ? terms.some((t) => low.includes(t))
    : terms.every((t) => low.includes(t));
}

function isRealPathWithinRoot(realRoot, realTarget) {
  if (!realRoot || !realTarget) return false;
  const normRoot = process.platform === 'win32' ? realRoot.toLowerCase() : realRoot;
  const normTarget = process.platform === 'win32' ? realTarget.toLowerCase() : realTarget;
  const rel = path.relative(normRoot, normTarget);
  return Boolean(rel) && !rel.startsWith('..') && !path.isAbsolute(rel);
}

function isForbiddenDocFile(filePath) {
  const base = path.basename(String(filePath || '')).toLowerCase();
  return !base || FORBIDDEN_DOC_BASENAMES.has(base) || /\.(key|pem|pfx|p12|sqlite|db)$/i.test(base);
}

/** 解析并安全校验 file:soul/<相对路径>（逐段拦截符号链接/Windows Junction + realpathSync 真实根目录边界校验）。 */
function resolveSafeSoulDocPath(roots, relRaw) {
  const cleanRel = String(relRaw || '').replace(/\\/g, '/').replace(/^\/+/, '').trim();
  if (!cleanRel || cleanRel.includes('\0') || cleanRel.startsWith('..') || cleanRel.includes('/../') || cleanRel.endsWith('/..')) {
    throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '门牌文件路径不合法', 'INVALID_POINTER');
  }
  const segments = cleanRel.split('/').filter(Boolean);
  if (!segments.length || segments.some((seg) => seg === '.' || seg === '..')) {
    throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '门牌文件路径不合法', 'INVALID_POINTER');
  }
  if (isForbiddenDocFile(cleanRel)) {
    throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '拒绝访问受保护文件', 'FORBIDDEN_PATH');
  }

  let sawForbiddenReparse = false;
  for (const root of roots) {
    if (!root || !fs.existsSync(root)) continue;
    let realRoot;
    try {
      realRoot = fs.realpathSync(root);
    } catch {
      continue;
    }
    const rootAbs = path.resolve(root);
    const full = path.resolve(rootAbs, ...segments);
    const relCheck = path.relative(rootAbs, full);
    if (!relCheck || relCheck.startsWith('..') || path.isAbsolute(relCheck)) continue;

    // 1) 逐段 lstat 检查：拒绝任何中间目录或末段文件的符号链接 / Windows Junction 重解析点
    let cur = rootAbs;
    let missing = false;
    let reparseHit = false;
    for (const seg of segments) {
      cur = path.join(cur, seg);
      let lst;
      try {
        lst = fs.lstatSync(cur);
      } catch (e) {
        if (e && e.code === 'ENOENT') {
          missing = true;
          break;
        }
        missing = true;
        break;
      }
      if (lst.isSymbolicLink()) {
        reparseHit = true;
        break;
      }
    }
    if (reparseHit) {
      sawForbiddenReparse = true;
      continue;
    }
    if (missing) continue;

    // 2) 对最终目标取 realpathSync 并验证严格落在 realRoot 真实根目录内
    try {
      const realTarget = fs.realpathSync(full);
      if (!isRealPathWithinRoot(realRoot, realTarget) || isForbiddenDocFile(realTarget)) {
        sawForbiddenReparse = true;
        continue;
      }
      const st = fs.statSync(realTarget);
      if (!st.isFile()) continue;
      return { full: realTarget, cleanRel: segments.join('/') };
    } catch {
      continue;
    }
  }
  if (sawForbiddenReparse) {
    throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '拒绝访问越界符号链接或重解析点路径', 'FORBIDDEN_PATH');
  }
  return null;
}

/** 递归收集书房安全文本文件（只读、跳过大目录、符号链接/Junction 与敏感文件，校验 realpathSync 边界）。 */
function collectDocFiles(roots, maxFiles = 120, deadlineAt = 0) {
  const out = [];
  const seen = new Set();
  for (const root of roots) {
    if (deadlineAt > 0 && Date.now() >= deadlineAt) break;
    if (!root || !fs.existsSync(root)) continue;
    let realRoot;
    try { realRoot = fs.realpathSync(root); } catch { continue; }
    const stack = [{ dir: realRoot, rel: '' }];
    while (stack.length && out.length < maxFiles) {
      if (deadlineAt > 0 && Date.now() >= deadlineAt) break;
      const { dir, rel } = stack.pop();
      let ents;
      try { ents = fs.readdirSync(dir, { withFileTypes: true }); } catch { continue; }
      for (const e of ents) {
        if (out.length >= maxFiles || (deadlineAt > 0 && Date.now() >= deadlineAt)) break;
        if (e.isSymbolicLink()) continue;
        if (e.name.startsWith('.') || e.name === 'node_modules' || e.name === 'target') continue;
        const nextRel = rel ? `${rel}/${e.name}` : e.name;
        const full = path.join(dir, e.name);
        let lst;
        try { lst = fs.lstatSync(full); } catch { continue; }
        if (lst.isSymbolicLink()) continue;
        let realFull;
        try { realFull = fs.realpathSync(full); } catch { continue; }
        if (!isRealPathWithinRoot(realRoot, realFull)) continue;
        if (lst.isDirectory()) {
          stack.push({ dir: realFull, rel: nextRel });
        } else if (lst.isFile() && /\.(md|txt|markdown)$/i.test(e.name)) {
          if (isForbiddenDocFile(realFull)) continue;
          if (!seen.has(nextRel)) {
            seen.add(nextRel);
            out.push({ full: realFull, rel: nextRel });
          }
        }
      }
    }
  }
  return out;
}

export function createExtensionsHandler({
  store = null,
  ledgerService = null,
  config = null,
  docRoots = null,
} = {}) {
  const dataDir = String((config && config.dataDir) || (store && store.dataDir) || '').trim();
  const resolvedDocRoots = Array.isArray(docRoots) && docRoots.length
    ? docRoots
    : [
        ...(dataDir ? [path.join(dataDir, 'soul'), path.join(dataDir, 'docs')] : []),
        ...(config && config.selfDir ? [String(config.selfDir)] : []),
      ].filter(Boolean);

  const redactDirs = [dataDir, ...resolvedDocRoots].filter(Boolean);

  function sanitizeText(raw) {
    return sanitizeOutboundText(raw, redactDirs);
  }

  function calibrateHybridScore(it, { maxRawScore, cragSummary, intent, units, cleanText }) {
    const rawNum = Number(it && it.score);
    const rawScore = Number.isFinite(rawNum) ? Number(rawNum.toFixed(6)) : 0;
    let lexCov = 0;
    const ov = it && it.overlap && typeof it.overlap === 'object'
      ? it.overlap
      : (() => {
          try { return evaluateTextOverlap(cleanText || '', intent, units); } catch { return null; }
        })();
    if (ov) {
      lexCov = Math.max(
        Number(ov.weightedLexicalCoverage) || 0,
        Number(ov.exactSymbolCoverage) || 0,
        Number(ov.lexicalCoverage) || 0,
      );
    }
    const vecSim = Number.isFinite(Number(it && it.vectorScore))
      ? Math.max(0, Math.min(1, Number(it.vectorScore)))
      : 0;
    const rerankSim = Number.isFinite(Number(it && it.rerankScore))
      ? Math.max(0, Math.min(1, Number(it.rerankScore)))
      : 0;
    const rrfRel = maxRawScore > 0 && rawScore > 0 ? Math.min(1, rawScore / maxRawScore) : 0;

    let norm = Math.max(lexCov, vecSim, rerankSim);
    if (rawScore > 0.25 && rawScore <= 1.0) {
      norm = Math.max(norm, rawScore);
    }
    if (cragSummary && !cragSummary.abstained && rrfRel > 0) {
      const conf = Number.isFinite(Number(cragSummary.confidence)) && Number(cragSummary.confidence) > 0
        ? Number(cragSummary.confidence)
        : 0.72;
      const calibrated = Math.min(0.96, Math.max(0.58, conf * (0.78 + 0.22 * rrfRel)));
      norm = Math.max(norm, calibrated);
    } else if (rrfRel > 0 && rawScore > 0 && (!cragSummary || !cragSummary.abstained)) {
      norm = Math.max(norm, Math.min(0.85, 0.40 + 0.42 * rrfRel));
    }
    const normalizedScore = Number(Math.max(0, Math.min(1, norm)).toFixed(4));
    return { rawScore, normalizedScore };
  }

  function openReadonlyMeta() {
    const dbPath = resolveMetaDbPath(config || { dataDir });
    if (!dbPath || !fs.existsSync(dbPath)) return null;
    try { return openMetaStore({ path: dbPath, mode: 'readonly' }); } catch { return null; }
  }

  function queryLedgerRows({ after = 0, limit = 50, type = null } = {}) {
    const svc = typeof ledgerService === 'function' ? ledgerService() : ledgerService;
    if (svc && typeof svc.all === 'function') {
      const allRows = svc.all();
      const filtered = [];
      for (const r of allRows) {
        const rowId = Number(r.rowId ?? r.row_id ?? r.row);
        if (!Number.isFinite(rowId) || rowId <= after) continue;
        if (type && String(r.type || '') !== type) continue;
        filtered.push(r);
        if (filtered.length > limit) break;
      }
      const hasMore = filtered.length > limit;
      const page = filtered.slice(0, limit).map((r) => ({
        row: Number(r.rowId ?? r.row_id ?? r.row),
        type: String(r.type || 'fact'),
        text: sanitizeText(r.text || ''),
        ...(r.ref ? { refs: [sanitizeText(r.ref)] } : {}),
        at: toIsoTimestamp(r.t),
      }));
      return { rows: page, hasMore };
    }

    const meta = openReadonlyMeta();
    if (!meta) return { rows: [], hasMore: false };
    try {
      const where = ['row_id > ?'];
      const params = [after];
      if (type) { where.push('type = ?'); params.push(type); }
      const raw = meta.db.prepare(
        `SELECT row_id, t, type, text, ref FROM mo_ledger WHERE ${where.join(' AND ')} ORDER BY row_id ASC LIMIT ?`
      ).all(...params, limit + 1);
      const hasMore = raw.length > limit;
      const rows = raw.slice(0, limit).map((r) => ({
        row: Number(r.row_id),
        type: String(r.type || 'fact'),
        text: sanitizeText(r.text || ''),
        ...(r.ref ? { refs: [sanitizeText(r.ref)] } : {}),
        at: toIsoTimestamp(r.t),
      }));
      return { rows, hasMore };
    } catch {
      return { rows: [], hasMore: false };
    } finally {
      try { meta.close(); } catch { /* ignore */ }
    }
  }

  function handleLedgerList(rawParams) {
    const p = rawParams === undefined || rawParams === null ? {} : rawParams;
    if (!isPlainObject(p)) throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '参数必须是对象', 'INVALID_PARAMS');

    let after = 0;
    if (p.after !== undefined && p.after !== null) {
      if (!Number.isInteger(p.after) || p.after < 0) {
        throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'after 必须是非负整数', 'INVALID_PARAMS');
      }
      after = p.after;
    }

    let limit = 50;
    if (p.limit !== undefined && p.limit !== null) {
      if (!Number.isInteger(p.limit) || p.limit < 1 || p.limit > 200) {
        throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'limit 必须是 1..200 的整数', 'INVALID_PARAMS');
      }
      limit = p.limit;
    }

    let type = null;
    if (p.type !== undefined && p.type !== null && p.type !== '') {
      if (typeof p.type !== 'string') {
        throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'type 必须是字符串', 'INVALID_PARAMS');
      }
      type = p.type.trim();
    }

    return queryLedgerRows({ after, limit, type });
  }

  function handleEchoSearch(rawParams, { deadlineAt = 0, allowDocPointers = true } = {}) {
    if (!isPlainObject(rawParams) || typeof rawParams.query !== 'string' || !rawParams.query.trim()) {
      throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'query 必须是非空字符串', 'INVALID_PARAMS');
    }
    const query = rawParams.query.trim();
    const mode = rawParams.mode === undefined || rawParams.mode === null ? 'all' : rawParams.mode;
    if (mode !== 'all' && mode !== 'any') {
      throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'mode 仅支持 all 或 any', 'INVALID_PARAMS');
    }

    let surfaces = allowDocPointers ? ['sessions', 'ledger', 'docs'] : ['sessions', 'ledger'];
    if (rawParams.surfaces !== undefined && rawParams.surfaces !== null) {
      if (!Array.isArray(rawParams.surfaces) || !rawParams.surfaces.every((s) => VALID_SURFACES.has(s))) {
        throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'surfaces 仅支持 sessions / ledger / docs 的子集', 'INVALID_PARAMS');
      }
      surfaces = [...new Set(rawParams.surfaces)];
      if (!allowDocPointers) surfaces = surfaces.filter((s) => s !== 'docs');
    }

    let limit = 10;
    if (rawParams.limit !== undefined && rawParams.limit !== null) {
      if (!Number.isInteger(rawParams.limit) || rawParams.limit < 1 || rawParams.limit > 50) {
        throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'limit 必须是 1..50 的整数', 'INVALID_PARAMS');
      }
      limit = rawParams.limit;
    }

    const overBudget = () => deadlineAt > 0 && Date.now() >= deadlineAt;
    const terms = query.toLowerCase().split(/\s+/).filter(Boolean);
    const intent = (() => { try { return classifyQueryIntent(query); } catch { return { query, intent: 'balanced', exactSymbols: [], strongSymbols: [], weakSymbols: [], hasNegation: false }; } })();
    const units = buildSimpleUnits(query, intent);
    const hits = [];
    const seenPtrs = new Set();
    const scoreOf = (text, bonus = 0) => {
      try {
        const ov = evaluateTextOverlap(text, intent, units);
        const base = Math.max(ov.weightedLexicalCoverage || 0, ov.exactSymbolCoverage || 0, ov.lexicalCoverage || 0);
        return Number(Math.min(1, Math.max(0.15, base + bonus)).toFixed(4));
      } catch {
        return Number(Math.min(1, 0.5 + bonus).toFixed(4));
      }
    };
    const pushHit = (ptr, kind, snippet, { channels = ['fts'], score = null, t = null, source = null } = {}) => {
      if (hits.length >= limit || !ptr || seenPtrs.has(ptr)) return;
      if (!allowDocPointers && String(ptr).startsWith('file:')) return;
      seenPtrs.add(ptr);
      // 先脱敏再截断
      const clean = sanitizeText(snippet);
      const finalScore = score !== null && Number.isFinite(Number(score)) ? Number(Number(score).toFixed(4)) : scoreOf(clean);
      hits.push({
        ptr,
        kind,
        snippet: clipSnippet(clean, 120),
        score: finalScore,
        rawScore: finalScore,
        normalizedScore: finalScore,
        channels: Array.isArray(channels) && channels.length ? channels : ['fts'],
        source: source || (kind === 'ledger' ? 'ledger' : (kind === 'doc' ? 'docs' : 'sessions')),
        ...(t ? { t: toIsoTimestamp(t) } : {}),
      });
    };

    // 1) sessions 面：优先 ECHO SQLite 索引，降级回退 SessionStore 内存检索
    if (surfaces.includes('sessions') && hits.length < limit && !overBudget()) {
      let usedEcho = false;
      const meta = openReadonlyMeta();
      if (meta) {
        try {
          const remainingMs = deadlineAt > 0 ? Math.max(50, deadlineAt - Date.now()) : 0;
          const res = searchEcho(meta.db, {
            query,
            surface: 'words',
            limit,
            ...(remainingMs > 0 ? { budgetMs: remainingMs } : {}),
          });
          // P1-19: 正确读取 res.words.results 与 rawText，并保留原始 ptr 与来源
          const wordHits = Array.isArray(res && res.words && res.words.results)
            ? res.words.results
            : (Array.isArray(res && res.words) ? res.words : []);
          for (const w of wordHits) {
            if (hits.length >= limit || overBudget()) break;
            const txt = String(w.rawText ?? w.text ?? w.snippet ?? '');
            if (!matchTerms(txt, terms, mode)) continue;
            const sid = String(w.session || '');
            const seq = Number(w.seq);
            const rawPtr = String(w.ptr || '').trim();
            const ptr = rawPtr || (sid && Number.isFinite(seq) ? `v4log:${sid}#seq=${seq}` : '');
            const src = (w.source && typeof w.source === 'object' && w.source.echoSourceId)
              ? String(w.source.echoSourceId)
              : (typeof w.source === 'string' && w.source.trim() ? w.source.trim() : 'sessions');
            pushHit(ptr, 'session', txt, { channels: ['fts'], t: w.t || null, source: src });
          }
          usedEcho = true;
        } catch { /* fallback to store */ }
        finally { try { meta.close(); } catch { /* ignore */ } }
      }
      if ((!usedEcho || hits.length === 0) && !overBudget() && store && typeof store.list === 'function') {
        const metas = store.list({ fresh: false }).slice(0, 60);
        for (const m of metas) {
          if (hits.length >= limit || overBudget()) break;
          const loaded = typeof store.tailFrames === 'function' ? store.tailFrames(m.id, 120) : store.load(m.id);
          const frames = Array.isArray(loaded && loaded.frames) ? loaded.frames : [];
          for (let i = frames.length - 1; i >= 0 && hits.length < limit; i--) {
            if (overBudget()) break;
            const f = frames[i];
            if (!f || (f.type !== FRAME.USER && f.type !== FRAME.ASSISTANT)) continue;
            const txt = extractText(f);
            if (matchTerms(txt, terms, mode)) {
              pushHit(`v4log:${m.id}#seq=${f.seq}`, 'session', txt, { channels: ['store'], t: f.t || null, source: 'sessions' });
            }
          }
        }
      }
    }

    // 2) ledger 面
    if (surfaces.includes('ledger') && hits.length < limit && !overBudget()) {
      const { rows } = queryLedgerRows({ after: 0, limit: 200 });
      for (let i = rows.length - 1; i >= 0 && hits.length < limit; i--) {
        if (overBudget()) break;
        const r = rows[i];
        if (matchTerms(r.text, terms, mode)) {
          pushHit(`墨:${r.row}`, 'ledger', r.text, { channels: ['ledger'], score: scoreOf(r.text, 0.1), t: r.at || null, source: 'ledger' });
        }
      }
    }

    // 3) docs 面（安全书房目录，HTTP 联邦模式默认禁止返回不可回读的 file: 门牌）
    if (allowDocPointers && surfaces.includes('docs') && hits.length < limit && !overBudget()) {
      for (const file of collectDocFiles(resolvedDocRoots, 80, deadlineAt)) {
        if (hits.length >= limit || overBudget()) break;
        let content;
        try {
          const st = fs.statSync(file.full);
          if (st.size > 512 * 1024) continue;
          content = fs.readFileSync(file.full, 'utf8');
        } catch { continue; }
        const lines = content.split(/\r?\n/);
        for (let idx = 0; idx < lines.length && hits.length < limit; idx++) {
          if (overBudget()) break;
          if (matchTerms(lines[idx], terms, mode)) {
            pushHit(`file:soul/${file.rel}:${idx + 1}`, 'doc', lines[idx], { channels: ['docs'], source: 'docs' });
          }
        }
      }
    }

    let crag = { verdict: hits.length > 0 ? 'high' : 'abstain', confidence: hits.length > 0 ? Number(hits[0].score || 0.5) : 0, abstained: hits.length === 0, needsVerification: false };
    try {
      const cands = hits.map((h) => ({
        ptr: h.ptr,
        text: h.snippet,
        score: (Number(h.score) || 0.5) / 61,
        channels: h.channels,
        overlap: evaluateTextOverlap(h.snippet, intent, units),
      }));
      crag = summarizeCrag(evaluateCragGate({ query, intent, candidates: cands, channels: { fts: { available: true } } }));
    } catch { /* keep fallback crag */ }

    const activeChannels = [...new Set(hits.flatMap((h) => h.channels || []))];
    return {
      hits: hits.map((h) => ({ ...h, crag })),
      engine: 'echo-lexical-fallback',
      mode,
      channels: activeChannels,
      crag,
      timedOut: overBudget(),
    };
  }

  /** 异步混合联邦检索：优先调用 PC 端 echoHybridSearch（FTS5+向量+《墨》+CRAG），不可用/无向量/失败时按剩余预算平滑回落到 searchEcho。 */
  async function handleEchoSearchHybrid(
    rawParams = {},
    { signal = null, timeoutMs = 2500, includeNonDialogue = false, allowDocPointers = true } = {},
  ) {
    if (!isPlainObject(rawParams) || typeof rawParams.query !== 'string' || !rawParams.query.trim()) {
      throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'query 必须是非空字符串', 'INVALID_PARAMS');
    }
    const query = rawParams.query.trim();
    const reqMode = String(rawParams.mode || 'hybrid').trim().toLowerCase();
    const limit = Number.isInteger(rawParams.limit)
      ? Math.max(1, Math.min(50, rawParams.limit))
      : 6;
    let surfaces = Array.isArray(rawParams.surfaces) && rawParams.surfaces.length
      ? rawParams.surfaces.filter((s) => VALID_SURFACES.has(s))
      : (allowDocPointers ? ['sessions', 'ledger', 'docs'] : ['sessions', 'ledger']);
    if (!allowDocPointers) surfaces = surfaces.filter((s) => s !== 'docs');
    const useHybrid = reqMode === 'hybrid' && typeof echoHybridSearch === 'function';
    const budgetTotalMs = Math.max(200, Number(timeoutMs) || 2500);
    const deadlineAt = Date.now() + budgetTotalMs;

    const intent = (() => { try { return classifyQueryIntent(query); } catch { return { query, intent: 'balanced', exactSymbols: [], strongSymbols: [], weakSymbols: [], hasNegation: false }; } })();
    const units = buildSimpleUnits(query, intent);

    let hybridTimedOut = false;
    const meta = useHybrid ? openReadonlyMeta() : null;
    if (meta) {
      let timer = null;
      const ac = new AbortController();
      const onOuterAbort = () => { try { ac.abort(signal.reason); } catch {} };
      if (signal) {
        if (signal.aborted) ac.abort(signal.reason);
        else signal.addEventListener('abort', onOuterAbort, { once: true });
      }
      try {
        const remainingForHybrid = Math.max(50, deadlineAt - Date.now());
        const timeoutPromise = new Promise((_, reject) => {
          timer = setTimeout(() => {
            try { ac.abort(new Error('ECHO_RECALL_TIMEOUT')); } catch {}
            reject(Object.assign(new Error('ECHO_RECALL_TIMEOUT'), { code: 'ECHO_RECALL_TIMEOUT' }));
          }, remainingForHybrid);
          if (typeof timer.unref === 'function') timer.unref();
        });
        const hybridRes = await Promise.race([
          echoHybridSearch(meta.db, query, {
            limit,
            includeNonDialogue: Boolean(includeNonDialogue || rawParams.includeNonDialogue),
            signal: ac.signal,
            budgetMs: remainingForHybrid,
          }),
          timeoutPromise,
        ]);
        const rawItems = Array.isArray(hybridRes && (hybridRes.results || hybridRes.items))
          ? (hybridRes.results || hybridRes.items)
          : [];
        const cragSummary = summarizeCrag(hybridRes && hybridRes.crag);
        const maxRawScore = rawItems.reduce((mx, it) => {
          const s = Number(it && it.score);
          return Number.isFinite(s) && s > mx ? s : mx;
        }, 0);
        const mapped = [];
        const seen = new Set();
        for (const it of rawItems) {
          const ptr = String((it && it.ptr) || '').trim();
          if (!ptr || seen.has(ptr)) continue;
          if (!allowDocPointers && ptr.startsWith('file:')) continue;
          const kind = normalizeHybridKind(it);
          const src = normalizeHybridSource(it);
          if (surfaces.length && !surfaces.includes(src)) continue;
          seen.add(ptr);
          // 先脱敏再截断
          const cleanFull = sanitizeText(it.snippet || it.text || '');
          const cleanSnippet = clipSnippet(cleanFull, 220);
          const ch = Array.isArray(it.channels) && it.channels.length ? it.channels.map(String) : ['fts'];
          const { rawScore, normalizedScore } = calibrateHybridScore(it, {
            maxRawScore,
            cragSummary,
            intent,
            units,
            cleanText: cleanFull,
          });
          mapped.push({
            ptr,
            kind,
            snippet: cleanSnippet,
            score: normalizedScore,
            rawScore,
            normalizedScore,
            source: src,
            channels: ch,
            t: it.t ? toIsoTimestamp(it.t) : null,
            crag: cragSummary,
            attributedTo: 'pc',
          });
          if (mapped.length >= limit) break;
        }
        // 如果混合检索成功执行并拿到结果（或明确判定有效 CRAG 弃权且数据库确有索引），直接返回；
        // 若零召回且外部存在 store/ledger 内存数据（例如单测未建 meta.sqlite 索引表），平滑回落到 lexical 兜底。
        const hasMetaCounts = Boolean(hybridRes && hybridRes.counts && (hybridRes.counts.fts > 0 || hybridRes.counts.vector > 0 || hybridRes.counts.ledger > 0));
        if (mapped.length > 0 || (cragSummary.abstained && hasMetaCounts)) {
          const chNames = Object.entries((hybridRes && hybridRes.channels) || {})
            .filter(([, v]) => v && v.available)
            .map(([k]) => k);
          return {
            hits: mapped,
            items: mapped,
            engine: (hybridRes && hybridRes.engine) || 'echo-hybrid-p0',
            mode: 'hybrid',
            channels: chNames.length ? chNames : ['fts'],
            crag: cragSummary,
          };
        }
      } catch (err) {
        if (err && err.code === 'ECHO_RECALL_TIMEOUT') hybridTimedOut = true;
      } finally {
        if (timer) clearTimeout(timer);
        if (signal) { try { signal.removeEventListener('abort', onOuterAbort); } catch {} }
        try { meta.close(); } catch { /* ignore */ }
      }
    }

    // P1-20：检查剩余时间预算；混合检索已耗尽预算时不再触发同步全表词法扫描阻塞事件循环
    const remainingMs = deadlineAt - Date.now();
    if (hybridTimedOut || remainingMs <= 30) {
      const emptyCrag = { verdict: 'abstain', confidence: 0, abstained: true, needsVerification: false, abstainReason: 'timeout' };
      return {
        hits: [],
        items: [],
        engine: 'echo-hybrid-timeout',
        mode: 'timeout',
        channels: [],
        crag: emptyCrag,
        timedOut: true,
      };
    }

    const lexicalMode = reqMode === 'any' ? 'any' : 'all';
    const fb = handleEchoSearch(
      { query, mode: lexicalMode, surfaces, limit },
      { deadlineAt, allowDocPointers },
    );
    const items = (fb.hits || []).map((h) => ({
      ptr: h.ptr,
      kind: h.kind,
      snippet: h.snippet,
      score: h.normalizedScore ?? h.score,
      rawScore: h.rawScore ?? h.score,
      normalizedScore: h.normalizedScore ?? h.score,
      source: h.source,
      channels: h.channels,
      t: h.t || null,
      crag: h.crag || fb.crag,
      attributedTo: 'pc',
    }));
    return {
      hits: items,
      items,
      engine: fb.engine,
      mode: reqMode === 'lexical' ? 'lexical' : 'fallback',
      channels: fb.channels,
      crag: fb.crag,
      ...(fb.timedOut ? { timedOut: true } : {}),
    };
  }

  /** 只读打开轻量联邦门牌（仅允许 log:/v4log:/idx:/墨:，严格隔离 log: 与 v4log:，歧义/权限拒绝绝不降级读本地）。 */
  function openFederatedPointer(rawPtr, rawContext = 1) {
    const ptr = String(rawPtr || '').trim();
    if (!ptr || ptr.includes('\0') || ptr.includes('..') || ptr.includes('\\') || ptr.length > 256) {
      throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '门牌格式不合法', 'INVALID_POINTER');
    }
    const context = Number.isInteger(Number(rawContext))
      ? Math.max(0, Math.min(20, Number(rawContext)))
      : 1;

    // 严格白名单与命名空间分离：仅允许 log: / v4log: / idx: / 墨:
    const isV4Log = /^v4log:([A-Za-z0-9_.-]+)#seq=(\d+)(?:-(\d+))?$/.test(ptr);
    const isLegacyLog = /^log:([A-Za-z0-9_.-]+)#seq=(\d+)(?:-(\d+))?$/.test(ptr);
    const isIdx = /^idx:[A-Za-z0-9_.:-]+$/.test(ptr);
    const isLedger = /^墨:([1-9]\d{0,11})$/.test(ptr);
    if (!isV4Log && !isLegacyLog && !isIdx && !isLedger) {
      throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '仅支持 log: / v4log: / idx: / 墨: 门牌', 'INVALID_POINTER');
    }

    // 1) 账本门牌：优先复用 handlePointerOpen（只读，已脱敏）
    if (isLedger) {
      const opened = handlePointerOpen({ ptr, context });
      const segs = (opened.segments || []).map((s) => ({
        ...s,
        text: sanitizeText(s.text),
      }));
      const text = segs.map((s) => s.text).join('\n');
      return {
        ptr,
        text,
        meta: {
          kind: 'ledger',
          source: '墨',
          segments: segs,
          truncated: Boolean(opened.truncated),
        },
      };
    }

    // 2) idx: 或 log:/v4log:：优先查询 meta.sqlite 的 openEchoPtr（纯只读）
    //    P0-23: 仅允许 v4log: 在明确 NOT_FOUND 时回退本地 SessionStore；
    //    log: 绝不混退到 v4log:/SessionStore；任何歧义/权限拒绝/异常一律立即失败终止！
    const meta = openReadonlyMeta();
    let allowV4StoreFallback = !meta && isV4Log;
    if (meta) {
      try {
        const opened = openEchoPtr(meta.db, ptr, {
          includeV4Fallback: isV4Log,
          sessionStore: isV4Log ? (store || null) : null,
          dataDir: isV4Log ? (dataDir || null) : null,
          contextRadius: context,
        });
        if (opened && opened.ok) {
          if (opened.kind === 'summary' && opened.summary) {
            const sumText = sanitizeText(opened.summary.summary || '');
            const seg = { ptr, label: `idx:${opened.summary.cmpId || ''}`, text: sumText, focus: true };
            return {
              ptr,
              text: sumText,
              meta: {
                kind: 'summary',
                source: String(opened.summary.session || 'echo'),
                t: opened.summary.t ? toIsoTimestamp(opened.summary.t) : null,
                cmpId: opened.summary.cmpId || null,
                srcSeqs: Array.isArray(opened.summary.srcSeqs) ? opened.summary.srcSeqs : [],
                segments: [seg],
                truncated: false,
              },
            };
          }
          if (opened.word) {
            const segs = [];
            for (const b of (opened.context && opened.context.before) || []) {
              segs.push({
                ptr: String(b.ptr || ''),
                label: String(b.kind || 'context'),
                text: sanitizeText(b.snippet || b.text || ''),
                focus: false,
              });
            }
            const focusText = sanitizeText(opened.word.text || '');
            segs.push({
              ptr,
              label: String(opened.word.kind || 'frame'),
              text: focusText,
              focus: true,
            });
            for (const a of (opened.context && opened.context.after) || []) {
              segs.push({
                ptr: String(a.ptr || ''),
                label: String(a.kind || 'context'),
                text: sanitizeText(a.snippet || a.text || ''),
                focus: false,
              });
            }
            return {
              ptr,
              text: focusText,
              meta: {
                kind: 'session',
                source: String(opened.word.session || ''),
                seq: opened.word.seq != null ? Number(opened.word.seq) : null,
                t: opened.word.t ? toIsoTimestamp(opened.word.t) : null,
                segments: segs,
                truncated: false,
              },
            };
          }
        }
        throw makeRpcFailure(RPC_ERR.NOT_FOUND, `未找到门牌 ${ptr}`, 'NOT_FOUND');
      } catch (e) {
        if (e && e.rpcCode) throw e;
        const code = e && e.code;
        if (code === 'ECHO_PTR_AMBIGUOUS') {
          throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '门牌匹配到多个来源，存在歧义，已拒绝回退', 'AMBIGUOUS_POINTER');
        }
        if (code === 'ECHO_ACCESS_DENIED') {
          throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '无权访问该门牌', 'FORBIDDEN_PATH');
        }
        if (code === 'ECHO_PTR_MALFORMED') {
          throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '门牌格式不合法', 'INVALID_POINTER');
        }
        if (code === 'ECHO_PTR_NOT_FOUND') {
          if (isV4Log) {
            allowV4StoreFallback = true;
          } else {
            throw makeRpcFailure(RPC_ERR.NOT_FOUND, `未找到门牌 ${ptr}`, 'NOT_FOUND');
          }
        } else {
          // 遇到任何非 NOT_FOUND 异常（索引损坏、SQLite 锁、I/O 错误等）一律 fail-closed，绝不降级读本地
          throw makeRpcFailure(RPC_ERR.INTERNAL, '门牌读取失败', 'POINTER_OPEN_FAILED');
        }
      } finally {
        try { meta.close(); } catch { /* ignore */ }
      }
    }

    if (!allowV4StoreFallback) {
      throw makeRpcFailure(RPC_ERR.NOT_FOUND, `未找到门牌 ${ptr}`, 'NOT_FOUND');
    }

    // 3) 仅限 v4log: 在明确 NOT_FOUND（或未建 meta.sqlite）时回退本地 SessionStore 只读帧读取
    const opened = handlePointerOpen({ ptr, context });
    const segs = (opened.segments || []).map((s) => ({
      ...s,
      text: sanitizeText(s.text),
    }));
    const focusSegs = segs.filter((s) => s.focus);
    const text = (focusSegs.length ? focusSegs : segs).map((s) => s.text).join('\n');
    return {
      ptr,
      text,
      meta: {
        kind: opened.kind,
        source: String(opened.source || ''),
        segments: segs,
        truncated: Boolean(opened.truncated),
      },
    };
  }

  function handlePointerOpen(rawParams) {
    if (!isPlainObject(rawParams) || typeof rawParams.ptr !== 'string' || !rawParams.ptr.trim()) {
      throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'ptr 必须是非空字符串', 'INVALID_PARAMS');
    }
    const ptr = rawParams.ptr.trim();
    let context = 1;
    if (rawParams.context !== undefined && rawParams.context !== null) {
      if (!Number.isInteger(rawParams.context) || rawParams.context < 0 || rawParams.context > 20) {
        throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'context 必须是 0..20 的整数', 'INVALID_PARAMS');
      }
      context = rawParams.context;
    }

    // 1a) 历史 ECHO 会话门牌：log:<sid>#seq=<n>（严格留在 log: 命名空间，绝不混退到 v4log:/SessionStore）
    const mLegacyLog = /^log:([A-Za-z0-9_.-]+)#seq=(\d+)(?:-(\d+))?$/.exec(ptr);
    if (mLegacyLog) {
      const meta = openReadonlyMeta();
      if (!meta) {
        throw makeRpcFailure(RPC_ERR.NOT_FOUND, `未找到门牌 ${ptr}`, 'NOT_FOUND');
      }
      try {
        const opened = openEchoPtr(meta.db, ptr, {
          includeV4Fallback: false,
          contextRadius: context,
        });
        if (!opened || !opened.ok || !opened.word) {
          throw makeRpcFailure(RPC_ERR.NOT_FOUND, `未找到门牌 ${ptr}`, 'NOT_FOUND');
        }
        const segments = [];
        for (const b of (opened.context && opened.context.before) || []) {
          segments.push({
            ptr: String(b.ptr || ''),
            label: String(b.kind || 'context'),
            text: truncateMobileText(sanitizeText(b.snippet || b.text || ''), 4000),
            focus: false,
          });
        }
        segments.push({
          ptr,
          label: String(opened.word.kind || 'frame'),
          text: truncateMobileText(sanitizeText(opened.word.text || ''), 4000),
          focus: true,
        });
        for (const a of (opened.context && opened.context.after) || []) {
          segments.push({
            ptr: String(a.ptr || ''),
            label: String(a.kind || 'context'),
            text: truncateMobileText(sanitizeText(a.snippet || a.text || ''), 4000),
            focus: false,
          });
        }
        return { kind: 'session', source: String(opened.word.session || mLegacyLog[1]), segments, truncated: false };
      } catch (e) {
        if (e && e.rpcCode) throw e;
        const code = e && e.code;
        if (code === 'ECHO_PTR_AMBIGUOUS') throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '门牌存在歧义', 'AMBIGUOUS_POINTER');
        if (code === 'ECHO_ACCESS_DENIED') throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '无权访问该门牌', 'FORBIDDEN_PATH');
        if (code === 'ECHO_PTR_MALFORMED') throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '门牌格式不合法', 'INVALID_POINTER');
        if (code === 'ECHO_PTR_NOT_FOUND') throw makeRpcFailure(RPC_ERR.NOT_FOUND, `未找到门牌 ${ptr}`, 'NOT_FOUND');
        throw makeRpcFailure(RPC_ERR.INTERNAL, '门牌读取失败', 'POINTER_OPEN_FAILED');
      } finally {
        try { meta.close(); } catch { /* ignore */ }
      }
    }

    // 1b) v4 会话门牌：v4log:<sid>#seq=<n>（含范围 a-b）
    const mSession = /^v4log:([A-Za-z0-9_.-]+)#seq=(\d+)(?:-(\d+))?$/.exec(ptr);
    if (mSession) {
      const sid = mSession[1];
      const seqStart = Number(mSession[2]);
      const seqEnd = mSession[3] ? Number(mSession[3]) : seqStart;
      const loaded = store && typeof store.load === 'function' ? store.load(sid) : null;
      if (!loaded || !Array.isArray(loaded.frames)) {
        throw makeRpcFailure(RPC_ERR.NOT_FOUND, `未找到会话 ${sid}`, 'NOT_FOUND');
      }
      const readable = loaded.frames.filter((f) => f && f.type !== FRAME.SESSION);
      const focusIndices = [];
      for (let i = 0; i < readable.length; i++) {
        if (readable[i].seq >= seqStart && readable[i].seq <= seqEnd) focusIndices.push(i);
      }
      if (!focusIndices.length) {
        throw makeRpcFailure(RPC_ERR.NOT_FOUND, `未找到门牌 ${ptr}`, 'NOT_FOUND');
      }
      const lo = Math.max(0, focusIndices[0] - context);
      const hi = Math.min(readable.length - 1, focusIndices[focusIndices.length - 1] + context);
      const segments = [];
      for (let i = lo; i <= hi; i++) {
        const f = readable[i];
        // P0-21: 先脱敏再截断
        const txt = truncateMobileText(sanitizeText(extractText(f) || String(f.text || '')), 4000);
        segments.push({
          ptr: `v4log:${sid}#seq=${f.seq}`,
          label: String(f.type || 'frame'),
          text: txt,
          focus: f.seq >= seqStart && f.seq <= seqEnd,
        });
      }
      return { kind: 'session', source: sid, segments, truncated: false };
    }

    // 2) 账本门牌：墨:<行号>
    const mLedger = /^墨:(\d+)$/.exec(ptr);
    if (mLedger) {
      const rowId = Number(mLedger[1]);
      if (!Number.isSafeInteger(rowId) || rowId < 1) {
        throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '账本行号必须是正整数', 'INVALID_POINTER');
      }
      const svc = typeof ledgerService === 'function' ? ledgerService() : ledgerService;
      let row = svc && typeof svc.getByRowId === 'function' ? svc.getByRowId(rowId) : null;
      if (!row) {
        const meta = openReadonlyMeta();
        if (meta) {
          try {
            const raw = meta.db.prepare('SELECT row_id, t, type, text, ref FROM mo_ledger WHERE row_id = ?').get(rowId);
            if (raw) row = { rowId: Number(raw.row_id), type: raw.type, text: raw.text, ref: raw.ref, t: raw.t };
          } catch { /* ignore */ }
          finally { try { meta.close(); } catch { /* ignore */ } }
        }
      }
      if (!row) throw makeRpcFailure(RPC_ERR.NOT_FOUND, `未找到账本行 墨:${rowId}`, 'NOT_FOUND');
      return {
        kind: 'ledger',
        source: '墨',
        segments: [{
          ptr: `墨:${rowId}`,
          label: String(row.type || 'fact'),
          text: truncateMobileText(sanitizeText(row.text || ''), 4000),
          focus: true,
        }],
        truncated: false,
      };
    }

    // 3) 书房门牌：file:soul/<路径>:<行>（行号可选）
    const mDoc = /^file:soul\/([^:\r\n]+?)(?::(\d+))?$/.exec(ptr);
    if (mDoc) {
      const rel = mDoc[1];
      const lineNo = mDoc[2] ? Number(mDoc[2]) : 1;
      if (!Number.isSafeInteger(lineNo) || lineNo < 1) {
        throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '文件行号必须是正整数', 'INVALID_POINTER');
      }
      const hit = resolveSafeSoulDocPath(resolvedDocRoots, rel);
      if (!hit) throw makeRpcFailure(RPC_ERR.NOT_FOUND, `未找到文件 ${rel}`, 'NOT_FOUND');
      const rawLines = fs.readFileSync(hit.full, 'utf8').split(/\r?\n/);
      if (lineNo > rawLines.length) {
        throw makeRpcFailure(RPC_ERR.NOT_FOUND, `行号越界: ${lineNo}`, 'NOT_FOUND');
      }
      const lo = Math.max(1, lineNo - context);
      const hi = Math.min(rawLines.length, lineNo + context);
      const segments = [];
      for (let ln = lo; ln <= hi; ln++) {
        segments.push({
          ptr: `file:soul/${hit.cleanRel}:${ln}`,
          label: `L${ln}`,
          text: truncateMobileText(sanitizeText(rawLines[ln - 1]), 4000),
          focus: ln === lineNo,
        });
      }
      return { kind: 'doc', source: `file:soul/${hit.cleanRel}`, segments, truncated: false };
    }

    throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, `无法识别的门牌格式：${ptr}`, 'INVALID_POINTER');
  }

  function handleExtensionRequest(method, params) {
    if (method === '_dev.agentsoul/ledger/list') return handleLedgerList(params);
    if (method === '_dev.agentsoul/echo/search') return handleEchoSearch(params);
    if (method === '_dev.agentsoul/pointer/open') return handlePointerOpen(params);
    throw makeRpcFailure(RPC_ERR.METHOD_NOT_FOUND, `Unsupported extension method: ${method}`, 'METHOD_NOT_FOUND');
  }

  /** 将回合 hmm_push / 主动想起事件转换为草案 §7.3 的 _dev.agentsoul/memory_recall 负载（先脱敏再截断）。 */
  function formatMemoryRecallNotification(sessionId, ev) {
    if (!ev || typeof ev !== 'object') return null;
    const ptr = String(ev.ptr || ev.pointer || '').trim();
    const snippet = clipSnippet(sanitizeText(ev.snippet || ev.text || ''), 120);
    if (!ptr || !snippet) return null;
    const reason = ev.reason
      ? sanitizeText(ev.reason).slice(0, 80)
      : (ev.weight != null ? `联想权重 ${Number(ev.weight).toFixed(2)}` : undefined);
    return {
      sessionId: String(sessionId || ''),
      items: [{ ptr, snippet, ...(reason ? { reason } : {}) }],
    };
  }

  return {
    handleExtensionRequest,
    handleEchoSearchHybrid,
    openFederatedPointer,
    formatMemoryRecallNotification,
  };
}
