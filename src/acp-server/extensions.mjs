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
import { searchEcho } from '../db/echo.mjs';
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

function matchTerms(haystack, terms, mode) {
  const low = String(haystack || '').toLowerCase();
  if (!terms.length) return false;
  return mode === 'any'
    ? terms.some((t) => low.includes(t))
    : terms.every((t) => low.includes(t));
}

/** 解析并安全校验 file:soul/<相对路径>（严格禁止路径穿越与敏感文件）。 */
function resolveSafeSoulDocPath(roots, relRaw) {
  const cleanRel = String(relRaw || '').replace(/\\/g, '/').replace(/^\/+/, '').trim();
  if (!cleanRel || cleanRel.includes('\0') || cleanRel.startsWith('..') || cleanRel.includes('/../') || cleanRel.endsWith('/..')) {
    throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '门牌文件路径不合法', 'INVALID_POINTER');
  }
  const base = path.basename(cleanRel).toLowerCase();
  if (FORBIDDEN_DOC_BASENAMES.has(base) || /\.(key|pem|pfx|p12|sqlite|db)$/i.test(base)) {
    throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '拒绝访问受保护文件', 'FORBIDDEN_PATH');
  }
  for (const root of roots) {
    if (!root || !fs.existsSync(root)) continue;
    const rootAbs = path.resolve(root);
    const full = path.resolve(rootAbs, cleanRel);
    const relCheck = path.relative(rootAbs, full);
    if (!relCheck || relCheck.startsWith('..') || path.isAbsolute(relCheck)) continue;
    try {
      const lst = fs.lstatSync(full);
      if (lst.isSymbolicLink() || !lst.isFile()) continue;
      return { full, cleanRel };
    } catch { /* try next root */ }
  }
  return null;
}

/** 递归收集书房安全文本文件（只读、跳过大目录与敏感文件）。 */
function collectDocFiles(roots, maxFiles = 120) {
  const out = [];
  const seen = new Set();
  for (const root of roots) {
    if (!root || !fs.existsSync(root)) continue;
    const rootAbs = path.resolve(root);
    const stack = [{ dir: rootAbs, rel: '' }];
    while (stack.length && out.length < maxFiles) {
      const { dir, rel } = stack.pop();
      let ents;
      try { ents = fs.readdirSync(dir, { withFileTypes: true }); } catch { continue; }
      for (const e of ents) {
        if (out.length >= maxFiles) break;
        if (e.isSymbolicLink()) continue;
        if (e.name.startsWith('.') || e.name === 'node_modules' || e.name === 'target') continue;
        const nextRel = rel ? `${rel}/${e.name}` : e.name;
        const full = path.join(dir, e.name);
        if (e.isDirectory()) {
          stack.push({ dir: full, rel: nextRel });
        } else if (e.isFile() && /\.(md|txt|markdown)$/i.test(e.name)) {
          if (FORBIDDEN_DOC_BASENAMES.has(e.name.toLowerCase())) continue;
          if (!seen.has(nextRel)) {
            seen.add(nextRel);
            out.push({ full, rel: nextRel });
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
        text: String(r.text || ''),
        ...(r.ref ? { refs: [String(r.ref)] } : {}),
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
        text: String(r.text || ''),
        ...(r.ref ? { refs: [String(r.ref)] } : {}),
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

  function handleEchoSearch(rawParams) {
    if (!isPlainObject(rawParams) || typeof rawParams.query !== 'string' || !rawParams.query.trim()) {
      throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'query 必须是非空字符串', 'INVALID_PARAMS');
    }
    const query = rawParams.query.trim();
    const mode = rawParams.mode === undefined || rawParams.mode === null ? 'all' : rawParams.mode;
    if (mode !== 'all' && mode !== 'any') {
      throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'mode 仅支持 all 或 any', 'INVALID_PARAMS');
    }

    let surfaces = ['sessions', 'ledger', 'docs'];
    if (rawParams.surfaces !== undefined && rawParams.surfaces !== null) {
      if (!Array.isArray(rawParams.surfaces) || !rawParams.surfaces.every((s) => VALID_SURFACES.has(s))) {
        throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'surfaces 仅支持 sessions / ledger / docs 的子集', 'INVALID_PARAMS');
      }
      surfaces = [...new Set(rawParams.surfaces)];
    }

    let limit = 10;
    if (rawParams.limit !== undefined && rawParams.limit !== null) {
      if (!Number.isInteger(rawParams.limit) || rawParams.limit < 1 || rawParams.limit > 50) {
        throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'limit 必须是 1..50 的整数', 'INVALID_PARAMS');
      }
      limit = rawParams.limit;
    }

    const terms = query.toLowerCase().split(/\s+/).filter(Boolean);
    const hits = [];
    const seenPtrs = new Set();
    const pushHit = (ptr, kind, snippet) => {
      if (hits.length >= limit || !ptr || seenPtrs.has(ptr)) return;
      seenPtrs.add(ptr);
      hits.push({ ptr, kind, snippet: clipSnippet(snippet, 120) });
    };

    // 1) sessions 面：优先 ECHO SQLite 索引，降级回退 SessionStore 内存检索
    if (surfaces.includes('sessions') && hits.length < limit) {
      let usedEcho = false;
      const meta = openReadonlyMeta();
      if (meta) {
        try {
          const res = searchEcho(meta.db, { query, surface: 'words', limit });
          const wordHits = Array.isArray(res && res.words) ? res.words : [];
          for (const w of wordHits) {
            const txt = String(w.text || w.snippet || '');
            if (!matchTerms(txt, terms, mode)) continue;
            const sid = String(w.session || '');
            const seq = Number(w.seq);
            const ptr = sid && Number.isFinite(seq) ? `v4log:${sid}#seq=${seq}` : String(w.ptr || '');
            pushHit(ptr, 'session', txt);
          }
          usedEcho = true;
        } catch { /* fallback to store */ }
        finally { try { meta.close(); } catch { /* ignore */ } }
      }
      if ((!usedEcho || hits.length === 0) && store && typeof store.list === 'function') {
        const metas = store.list({ fresh: false }).slice(0, 60);
        for (const m of metas) {
          if (hits.length >= limit) break;
          const loaded = typeof store.tailFrames === 'function' ? store.tailFrames(m.id, 120) : store.load(m.id);
          const frames = Array.isArray(loaded && loaded.frames) ? loaded.frames : [];
          for (let i = frames.length - 1; i >= 0 && hits.length < limit; i--) {
            const f = frames[i];
            if (!f || (f.type !== FRAME.USER && f.type !== FRAME.ASSISTANT)) continue;
            const txt = extractText(f);
            if (matchTerms(txt, terms, mode)) {
              pushHit(`v4log:${m.id}#seq=${f.seq}`, 'session', txt);
            }
          }
        }
      }
    }

    // 2) ledger 面
    if (surfaces.includes('ledger') && hits.length < limit) {
      const { rows } = queryLedgerRows({ after: 0, limit: 200 });
      for (let i = rows.length - 1; i >= 0 && hits.length < limit; i--) {
        const r = rows[i];
        if (matchTerms(r.text, terms, mode)) {
          pushHit(`墨:${r.row}`, 'ledger', r.text);
        }
      }
    }

    // 3) docs 面（安全书房目录）
    if (surfaces.includes('docs') && hits.length < limit) {
      for (const file of collectDocFiles(resolvedDocRoots, 80)) {
        if (hits.length >= limit) break;
        let content;
        try {
          const st = fs.statSync(file.full);
          if (st.size > 512 * 1024) continue;
          content = fs.readFileSync(file.full, 'utf8');
        } catch { continue; }
        const lines = content.split(/\r?\n/);
        for (let idx = 0; idx < lines.length && hits.length < limit; idx++) {
          if (matchTerms(lines[idx], terms, mode)) {
            pushHit(`file:soul/${file.rel}:${idx + 1}`, 'doc', lines[idx]);
          }
        }
      }
    }

    return { hits };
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

    // 1) 会话门牌：v4log:<sid>#seq=<n>（兼容 log:<sid>#seq=<n> 与范围 a-b）
    const mSession = /^(?:v4log|log):([A-Za-z0-9_.-]+)#seq=(\d+)(?:-(\d+))?$/.exec(ptr);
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
        const txt = truncateMobileText(extractText(f) || String(f.text || ''), 4000);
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
          text: String(row.text || ''),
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
          text: rawLines[ln - 1],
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

  /** 将回合 hmm_push / 主动想起事件转换为草案 §7.3 的 _dev.agentsoul/memory_recall 负载。 */
  function formatMemoryRecallNotification(sessionId, ev) {
    if (!ev || typeof ev !== 'object') return null;
    const ptr = String(ev.ptr || ev.pointer || '').trim();
    const snippet = clipSnippet(ev.snippet || ev.text || '', 120);
    if (!ptr || !snippet) return null;
    const reason = ev.reason
      ? String(ev.reason).slice(0, 80)
      : (ev.weight != null ? `联想权重 ${Number(ev.weight).toFixed(2)}` : undefined);
    return {
      sessionId: String(sessionId || ''),
      items: [{ ptr, snippet, ...(reason ? { reason } : {}) }],
    };
  }

  return {
    handleExtensionRequest,
    formatMemoryRecallNotification,
  };
}
