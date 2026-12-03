// src/web/ledger-http.mjs —— 《墨》SQLite 主动记忆账本 HTTP 处理器
// ============================================================================
// 路由（全部以 SQLite mo_ledger 为唯一权威真源，0 字节写 JSONL）：
//   GET  /api/ledger/list?type=...&limit=60&since=...&q=...
//   GET  /api/ledger/stats
//   GET  /api/ledger/migration-status
//   GET  /api/ledger/trace/:rowId  (亦支持 ?rowId=...)
//   POST /api/ledger/append        (受外层鉴权闸 + 只读闸 + LedgerService 双闸门保护)

import { LABEL } from '../organs/ledger.mjs';

function sendJson(res, status, payload) {
  const body = JSON.stringify(payload);
  try {
    res.writeHead(status, {
      'Content-Type': 'application/json; charset=utf-8',
      'Content-Length': Buffer.byteLength(body),
      'Cache-Control': 'no-store',
    });
    res.end(body);
  } catch {}
}

function readJsonBody(req, maxBytes = 128 * 1024) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on('data', (c) => {
      total += c.length;
      if (total > maxBytes) {
        reject(Object.assign(new Error('request body too large'), { status: 413, code: 'BODY_TOO_LARGE' }));
        try { req.destroy(); } catch {}
        return;
      }
      chunks.push(c);
    });
    req.on('end', () => {
      const raw = Buffer.concat(chunks).toString('utf8').trim();
      if (!raw) return resolve({});
      try { resolve(JSON.parse(raw)); }
      catch { reject(Object.assign(new Error('invalid JSON body'), { status: 400, code: 'INVALID_JSON' })); }
    });
    req.on('error', reject);
  });
}

function clampInt(raw, fallback, min, max) {
  if (raw === null || raw === undefined || String(raw).trim() === '') return fallback;
  const n = Number(raw);
  if (!Number.isFinite(n)) return fallback;
  if (min >= 1 && n <= 0) return fallback;
  return Math.max(min, Math.min(max, Math.floor(n)));
}

function enrichRow(r) {
  if (!r || typeof r !== 'object') return r;
  return {
    ...r,
    label: LABEL[r.type] || r.type || '?',
  };
}

/**
 * 处理 /api/ledger/* 请求；匹配并处理后返回 true，否则返回 false。
 *
 * @param {import('node:http').IncomingMessage} req
 * @param {import('node:http').ServerResponse} res
 * @param {{ ledgerService?: object|null, getEchoStore?: ()=>any, readonly?: boolean }} deps
 */
export async function handleLedgerHttp(req, res, deps = {}) {
  let u;
  try { u = new URL(req.url, 'http://x'); } catch { return false; }
  const p = u.pathname;
  if (!p.startsWith('/api/ledger/')) return false;

  const svc = typeof deps.ledgerService === 'function' ? deps.ledgerService() : deps.ledgerService;
  if (!svc) {
    sendJson(res, 503, {
      ok: false,
      code: 'LEDGER_SERVICE_UNAVAILABLE',
      message: 'SQLite 《墨》账本服务尚未就绪（请确认 meta.sqlite 已初始化）',
    });
    return true;
  }

  try {
    // 1. GET /api/ledger/list
    if (req.method === 'GET' && p === '/api/ledger/list') {
      const type = (u.searchParams.get('type') || '').trim() || null;
      const since = (u.searchParams.get('since') || '').trim() || null;
      const q = (u.searchParams.get('q') || '').trim() || null;
      const limit = clampInt(u.searchParams.get('limit'), 60, 1, 200);
      const rows = svc.list({ type, limit, since, q }).map(enrichRow);
      const stats = svc.stats();
      sendJson(res, 200, {
        ok: true,
        backend: svc.backend || 'sqlite',
        readonly: Boolean(svc.readonly || deps.readonly),
        rows,
        count: rows.length,
        total: stats.total,
        stats,
      });
      return true;
    }

    // 2. GET /api/ledger/stats
    if (req.method === 'GET' && p === '/api/ledger/stats') {
      sendJson(res, 200, { ok: true, ...svc.stats() });
      return true;
    }

    // 3. GET /api/ledger/migration-status
    if (req.method === 'GET' && p === '/api/ledger/migration-status') {
      sendJson(res, 200, { ok: true, ...svc.migrationStatus() });
      return true;
    }

    // 4. GET /api/ledger/trace/:rowId 或 /api/ledger/trace?rowId=...
    if (req.method === 'GET' && (p === '/api/ledger/trace' || p.startsWith('/api/ledger/trace/'))) {
      const rawId = p === '/api/ledger/trace'
        ? u.searchParams.get('rowId')
        : decodeURIComponent(p.slice('/api/ledger/trace/'.length));
      const rowId = (rawId === null || rawId === undefined || String(rawId).trim() === '') ? NaN : Number(rawId);
      if (!Number.isInteger(rowId) || rowId <= 0) {
        sendJson(res, 400, { ok: false, code: 'INVALID_ROW_ID', message: 'rowId 必须是正整数' });
        return true;
      }
      let echoStore = null;
      try {
        echoStore = typeof deps.getEchoStore === 'function' ? deps.getEchoStore() : null;
      } catch { echoStore = null; }
      try {
        const traced = await svc.traceRef(rowId, { echoStore });
        const status = traced && (traced.code === 'NOT_FOUND' || traced.code === 'ROW_NOT_FOUND') ? 404 : 200;
        sendJson(res, status, traced);
      } finally {
        try { if (echoStore && typeof echoStore.close === 'function') echoStore.close(); } catch {}
      }
      return true;
    }

    // 5. POST /api/ledger/append
    if (req.method === 'POST' && p === '/api/ledger/append') {
      if (deps.readonly || svc.readonly) {
        sendJson(res, 403, {
          ok: false,
          status: 'rejected',
          code: 'SOUL_READONLY',
          message: '当前处于只读模式，禁止写入《墨》账本',
        });
        return true;
      }
      const body = await readJsonBody(req);
      const resAppend = await svc.append({
        type: body.type,
        text: body.text,
        sessionId: body.sessionId,
        ref: body.ref,
        feel: body.feel,
        byUser: body.byUser === true,
        allowPromise: body.allowPromise === true,
      });
      if (!resAppend || !resAppend.ok) {
        const code = (resAppend && resAppend.code) || 'LEDGER_APPEND_FAILED';
        const status = (code === 'READONLY' || code === 'PROMISE_HUMAN_REQUIRED' || code === 'MO_PROMISE_DELEGATED' || code === 'MO_NOT_CURRENT_LEAD' || code === 'MO_NO_LEAD')
          ? 403
          : (code === 'META_LOCK_BUSY' ? 409 : 400);
        sendJson(res, status, resAppend || { ok: false, code, message: '写入失败' });
        return true;
      }
      sendJson(res, 200, {
        ...resAppend,
        row: enrichRow(resAppend.row),
      });
      return true;
    }

    sendJson(res, 404, { ok: false, code: 'NOT_FOUND', message: '未知的 /api/ledger 路由' });
    return true;
  } catch (err) {
    const status = Number(err && err.status) || 500;
    sendJson(res, status, {
      ok: false,
      code: (err && err.code) || 'LEDGER_HTTP_ERROR',
      message: String((err && err.message) || err || '内部错误').slice(0, 240),
    });
    return true;
  }
}
