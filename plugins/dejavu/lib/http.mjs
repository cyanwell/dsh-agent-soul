/**
 * 既视感 3.0 HTTP 路由处理器（同时兼容标准插件路由 /api/p/dejavu/* 与旧薄壳路由 /api/dejavu/*）。
 *
 * 安全策略（即使运行在未改核心的原生 AgentSoul 2.0.0 上也完整闭环）：
 *   1. 所有路由严格限定本机回环（127.0.0.1 / ::1）。
 *   2. 8 条写路由（cards/upsert|archive|rollback、seeds/delete、tick、continuity/arm|disarm|consume）
 *      在插件层二次校验 <dataDir>/token.txt，防止 /api/dejavu/* 兼容别名被无鉴权写入或消费状态。
 *   3. /recall 仅本机回环放行，供 DSH / Antigravity 薄壳低延迟只读召回。
 *   4. GET /api/p/dejavu/ui 与 GET /dejavu 返回内置 Web 管理面板，并在本机回环下同源注入 window.__SOUL_TOKEN。
 */

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { openSqlite } from './db.mjs';
import {
  ensureDejaVuSchema,
  listCards,
  getCard,
  upsertCard,
  setCardStatus,
  listHistory,
  rollbackCard,
  listEvents,
  listSeeds,
  deleteSeed,
} from './store.mjs';
import { cardEmbedText, computeThreshold } from './engine.mjs';

export const WRITE_SUBPATHS = new Set([
  '/cards/upsert',
  '/cards/archive',
  '/cards/rollback',
  '/seeds/delete',
  '/tick',
  '/continuity/arm',
  '/continuity/disarm',
  '/continuity/consume',
]);

function sendJson(res, status, obj) {
  if (!res || res.writableEnded || res.headersSent) return;
  const body = JSON.stringify(obj);
  try {
    res.writeHead(status, {
      'Content-Type': 'application/json; charset=utf-8',
      'Content-Length': Buffer.byteLength(body),
      'Cache-Control': 'no-store',
    });
    res.end(body);
  } catch {}
}

function sendHtml(res, status, html) {
  if (!res || res.writableEnded || res.headersSent) return;
  const body = String(html || '');
  try {
    res.writeHead(status, {
      'Content-Type': 'text/html; charset=utf-8',
      'Content-Length': Buffer.byteLength(body),
      'Cache-Control': 'no-store',
    });
    res.end(body);
  } catch {}
}

async function readJsonBody(req, maxBytes = 262144) {
  if (req && req.body !== undefined) {
    if (req.body && typeof req.body === 'object' && !Array.isArray(req.body)) return req.body;
    if (typeof req.body === 'string' && req.body.trim()) {
      try { return JSON.parse(req.body); } catch { throw new Error('BAD_JSON'); }
    }
    return {};
  }
  if (!req || typeof req.on !== 'function' || req.readableEnded) return {};
  return new Promise((resolve, reject) => {
    let raw = '';
    req.on('data', (chunk) => {
      raw += chunk.toString('utf8');
      if (raw.length > maxBytes) {
        try { req.destroy(); } catch {}
        reject(new Error('BODY_TOO_LARGE'));
      }
    });
    req.on('end', () => {
      if (!raw.trim()) return resolve({});
      try { resolve(JSON.parse(raw)); } catch { reject(new Error('BAD_JSON')); }
    });
    req.on('error', reject);
  });
}

export function isLoopbackReq(req) {
  const ip = String(req?.socket?.remoteAddress || '');
  return ip === '127.0.0.1' || ip === '::1' || ip === '::ffff:127.0.0.1' || ip === '::ffff:7f00:1';
}

export function normalizeDejaVuSubPath(pathname) {
  const p = String(pathname || '');
  if (p === '/dejavu' || p === '/dejavu/') return '/ui';
  for (const prefix of ['/api/p/dejavu', '/api/dejavu']) {
    if (p === prefix || p === prefix + '/') return '';
    if (p.startsWith(prefix + '/')) {
      const rest = p.slice(prefix.length);
      return rest.length > 1 && rest.endsWith('/') ? rest.slice(0, -1) : rest;
    }
  }
  return null;
}

function readDiskToken(dataDir) {
  if (!dataDir) return '';
  try {
    const file = path.join(dataDir, 'token.txt');
    if (!fs.existsSync(file)) return '';
    return String(fs.readFileSync(file, 'utf8') || '').trim();
  } catch {
    return '';
  }
}

function extractPresentedToken(req, urlObj) {
  const h = (req && req.headers) || {};
  const raw = h['x-soul-token'] || h['authorization'];
  if (raw) {
    return String(Array.isArray(raw) ? raw[0] : raw).replace(/^Bearer\s+/i, '').trim();
  }
  try { return String(urlObj.searchParams.get('token') || '').trim(); } catch { return ''; }
}

function timingSafeEqualStr(a, b) {
  const x = Buffer.from(String(a || ''));
  const y = Buffer.from(String(b || ''));
  if (!x.length || x.length !== y.length) return false;
  try { return crypto.timingSafeEqual(x, y); } catch { return false; }
}

export function createDejaVuHttpHandler(deps = {}) {
  const {
    engine,
    worker,
    continuity,
    dbPath,
    dataDir = '',
    uiHtmlPath = '',
    verifyToken = null,
    allowUnauthenticatedForTest = false,
    readonly = false,
    log = () => {},
  } = deps;

  function openDbForRead() {
    if (!dbPath) return null;
    if (readonly) {
      if (!fs.existsSync(dbPath)) return null;
      return openSqlite(dbPath, { mode: 'readonly' });
    }
    const db = openSqlite(dbPath, { mode: 'readwrite' });
    ensureDejaVuSchema(db);
    return db;
  }

  function checkWriteAuth(req, urlObj) {
    if (typeof verifyToken === 'function') {
      return Boolean(verifyToken(req, urlObj));
    }
    const expected = readDiskToken(dataDir);
    // 安全兜底（fail-closed）：未配置 token.txt 时默认拒绝写操作，仅显式测试开关允许放行
    if (!expected) return allowUnauthenticatedForTest === true;
    const given = extractPresentedToken(req, urlObj);
    return timingSafeEqualStr(given, expected);
  }

  return async function handleDejaVuRoute(req, res, routeCtx = {}) {
    const pathname = String(routeCtx.pathname || req.pathname || (() => {
      try { return new URL(req.url || '/', 'http://127.0.0.1').pathname; } catch { return ''; }
    })());

    const sub = normalizeDejaVuSubPath(pathname);
    if (sub === null) {
      sendJson(res, 404, { ok: false, error: 'unknown dejavu route: ' + pathname });
      return;
    }

    if (!isLoopbackReq(req)) {
      sendJson(res, 403, { ok: false, error: 'loopback only' });
      return;
    }

    const method = String(req.method || 'GET').toUpperCase();
    let u;
    try { u = new URL(req.url || pathname, 'http://127.0.0.1'); } catch { u = new URL('http://127.0.0.1' + pathname); }

    if (method !== 'GET' && method !== 'HEAD' && WRITE_SUBPATHS.has(sub)) {
      if (readonly || process.env.AGENT_SOUL_READONLY === '1') {
        sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: '只读模式（AGENT_SOUL_READONLY）已开启，禁止执行既视感写操作' });
        return;
      }
      if (!checkWriteAuth(req, u)) {
        sendJson(res, 401, { ok: false, error: 'unauthorized: valid soul token required' });
        return;
      }
    }

    try {
      // 0. 插件自带 Web 管理界面（零核心改动也能完整使用）
      if (sub === '/ui' && (method === 'GET' || method === 'HEAD')) {
        if (!uiHtmlPath || !fs.existsSync(uiHtmlPath)) {
          sendJson(res, 404, { ok: false, error: 'dejavu ui asset missing' });
          return;
        }
        let html = fs.readFileSync(uiHtmlPath, 'utf8');
        const tok = readDiskToken(dataDir);
        if (tok) {
          const inject = `<script>window.__SOUL_TOKEN=${JSON.stringify(tok)};</script>`;
          html = html.includes('</head>') ? html.replace('</head>', inject + '\n</head>') : (inject + html);
        }
        sendHtml(res, 200, html);
        return;
      }

      // 1. 实时既视感召回
      if (sub === '/recall' && method === 'POST') {
        if (!engine) { sendJson(res, 503, { ok: false, hit: false, error: 'dejavu engine not ready' }); return; }
        const body = await readJsonBody(req, 65536);
        const r = await engine.recall({
          text: body.text ?? body.query ?? '',
          sessionId: body.sessionId ?? body.conversationId ?? '',
          dryRun: Boolean(body.dryRun),
          skipCooldown: Boolean(body.skipCooldown),
        });
        sendJson(res, 200, r);
        return;
      }

      // 2. 状态总览
      if ((sub === '' || sub === '/status') && method === 'GET') {
        const counts = { active: 0, archived: 0, seeds: 0, events: 0 };
        const db = openDbForRead();
        if (db) {
          try {
            counts.active = Number(db.prepare("SELECT COUNT(*) n FROM belief_cards WHERE status='active'").get().n) || 0;
            counts.archived = Number(db.prepare("SELECT COUNT(*) n FROM belief_cards WHERE status='archived'").get().n) || 0;
            counts.seeds = Number(db.prepare('SELECT COUNT(*) n FROM topic_seeds').get().n) || 0;
            counts.events = Number(db.prepare('SELECT COUNT(*) n FROM belief_events').get().n) || 0;
          } catch { /* 只读空库或尚未建表时返回 0 */ } finally { try { db.close(); } catch {} }
        }
        sendJson(res, 200, {
          ok: true,
          readonly: Boolean(readonly),
          engine: engine ? engine.status() : null,
          worker: worker ? worker.view() : null,
          counts,
        });
        return;
      }

      // 3. 认识卡列表
      if (sub === '/cards' && method === 'GET') {
        if (!dbPath) { sendJson(res, 503, { ok: false, error: 'dbPath missing' }); return; }
        const statusFilter = u.searchParams.get('status') || null;
        const withHistory = u.searchParams.get('history') !== '0';
        const db = openDbForRead();
        if (!db) {
          sendJson(res, 200, { ok: true, count: 0, cards: [] });
          return;
        }
        try {
          const cards = listCards(db, { status: statusFilter }).map((c) => ({
            ...c,
            threshold: computeThreshold(c.cardKind, c.confirmCount, engine?.cfg),
            history: withHistory ? listHistory(db, c.cardId, 10) : undefined,
          }));
          sendJson(res, 200, { ok: true, count: cards.length, cards });
        } catch {
          sendJson(res, 200, { ok: true, count: 0, cards: [] });
        } finally { try { db.close(); } catch {} }
        return;
      }

      // 4. 种子孵化池列表
      if (sub === '/seeds' && method === 'GET') {
        if (!dbPath) { sendJson(res, 503, { ok: false, error: 'dbPath missing' }); return; }
        const db = openDbForRead();
        if (!db) {
          sendJson(res, 200, { ok: true, count: 0, seeds: [] });
          return;
        }
        try {
          const seeds = listSeeds(db, false);
          sendJson(res, 200, { ok: true, count: seeds.length, seeds });
        } catch {
          sendJson(res, 200, { ok: true, count: 0, seeds: [] });
        } finally { try { db.close(); } catch {} }
        return;
      }

      // 5. 审计事件列表
      if (sub === '/events' && method === 'GET') {
        if (!dbPath) { sendJson(res, 503, { ok: false, error: 'dbPath missing' }); return; }
        const limit = Number(u.searchParams.get('limit')) || 80;
        const cardId = u.searchParams.get('cardId') || null;
        const db = openDbForRead();
        if (!db) {
          sendJson(res, 200, { ok: true, count: 0, events: [] });
          return;
        }
        try {
          const events = listEvents(db, limit, cardId);
          sendJson(res, 200, { ok: true, count: events.length, events });
        } catch {
          sendJson(res, 200, { ok: true, count: 0, events: [] });
        } finally { try { db.close(); } catch {} }
        return;
      }

      // 6. 新建/修改认识卡
      if (sub === '/cards/upsert' && method === 'POST') {
        if (!dbPath) { sendJson(res, 503, { ok: false, error: 'dbPath missing' }); return; }
        const body = await readJsonBody(req, 65536);
        const topic = String(body.topic || '').trim();
        const scope = String(body.scope || '').trim();
        const currentText = String(body.currentText ?? body.current_text ?? '').trim();
        if (!topic || !currentText) {
          sendJson(res, 400, { ok: false, error: 'topic and currentText are required' });
          return;
        }
        const cardId = String(body.cardId || body.card_id || ('bc:' + Date.now().toString(36))).trim();
        const vecText = cardEmbedText({ topic, scope, currentText });
        let vec = null;
        if (engine) {
          try { [vec] = await engine.embedCls([vecText], false); } catch (e) { log('[dejavu] 向量计算失败：' + e.message); }
        }
        const db = openSqlite(dbPath, { mode: 'readwrite' });
        try {
          ensureDejaVuSchema(db);
          const prev = getCard(db, cardId);
          const saved = upsertCard(db, {
            ...(prev || {}),
            cardId,
            topic,
            scope: scope || prev?.scope || `仅记录「${topic}」的核心现状与结论`,
            cardKind: body.cardKind || prev?.cardKind || 'status',
            status: body.status || prev?.status || 'active',
            currentText,
            updatedAt: new Date().toISOString(),
            evidencePtrs: body.evidencePtrs ?? prev?.evidencePtrs ?? [],
            vec: vec || undefined,
          });
          if (engine) engine.reload(true);
          sendJson(res, 200, { ok: true, card: saved });
        } finally { try { db.close(); } catch {} }
        return;
      }

      // 7. 归档/重新激活
      if (sub === '/cards/archive' && method === 'POST') {
        if (!dbPath) { sendJson(res, 503, { ok: false, error: 'dbPath missing' }); return; }
        const body = await readJsonBody(req, 65536);
        const cardId = String(body.cardId || '').trim();
        const status = body.status === 'active' ? 'active' : 'archived';
        if (!cardId) { sendJson(res, 400, { ok: false, error: 'cardId is required' }); return; }
        const db = openSqlite(dbPath, { mode: 'readwrite' });
        try {
          ensureDejaVuSchema(db);
          const card = setCardStatus(db, cardId, status);
          if (!card) { sendJson(res, 404, { ok: false, error: 'card not found' }); return; }
          if (engine) engine.reload(true);
          sendJson(res, 200, { ok: true, card });
        } finally { try { db.close(); } catch {} }
        return;
      }

      // 8. 一键回滚
      if (sub === '/cards/rollback' && method === 'POST') {
        if (!dbPath) { sendJson(res, 503, { ok: false, error: 'dbPath missing' }); return; }
        const body = await readJsonBody(req, 65536);
        const cardId = String(body.cardId || '').trim();
        const historyId = body.historyId ? Number(body.historyId) : null;
        if (!cardId) { sendJson(res, 400, { ok: false, error: 'cardId is required' }); return; }
        const db = openSqlite(dbPath, { mode: 'readwrite' });
        try {
          ensureDejaVuSchema(db);
          const r = rollbackCard(db, cardId, historyId, null);
          if (!r.ok) { sendJson(res, 400, r); return; }
          if (engine && r.card) {
            try {
              const [vec] = await engine.embedCls([cardEmbedText(r.card)], false);
              upsertCard(db, { ...r.card, vec });
            } catch {}
            engine.reload(true);
          }
          sendJson(res, 200, r);
        } finally { try { db.close(); } catch {} }
        return;
      }

      // 9. 删除种子
      if (sub === '/seeds/delete' && method === 'POST') {
        if (!dbPath) { sendJson(res, 503, { ok: false, error: 'dbPath missing' }); return; }
        const body = await readJsonBody(req, 65536);
        const seedId = String(body.seedId || '').trim();
        if (!seedId) { sendJson(res, 400, { ok: false, error: 'seedId is required' }); return; }
        const db = openSqlite(dbPath, { mode: 'readwrite' });
        try {
          ensureDejaVuSchema(db);
          deleteSeed(db, seedId);
          sendJson(res, 200, { ok: true, deleted: seedId });
        } finally { try { db.close(); } catch {} }
        return;
      }

      // 10. 手动触发提炼
      if (sub === '/tick' && method === 'POST') {
        if (!worker) { sendJson(res, 503, { ok: false, error: 'dejavu worker not configured' }); return; }
        const r = await worker.runOnce('manual-http');
        sendJson(res, 200, { ok: true, result: r });
        return;
      }

      // 11. 新会话记忆初始化（既视感 3.0）
      if (sub === '/continuity/status' && method === 'GET') {
        if (!continuity) { sendJson(res, 503, { ok: false, error: 'dejavu continuity not configured' }); return; }
        sendJson(res, 200, continuity.status());
        return;
      }

      if (sub === '/continuity/preview' && method === 'POST') {
        if (!continuity) { sendJson(res, 503, { ok: false, error: 'dejavu continuity not configured' }); return; }
        const body = await readJsonBody(req, 65536);
        const r = continuity.preview(body);
        sendJson(res, r.ok ? 200 : 400, r);
        return;
      }

      if (sub === '/continuity/consume' && method === 'POST') {
        if (!continuity) { sendJson(res, 503, { ok: false, injected: false, error: 'dejavu continuity not configured' }); return; }
        const body = await readJsonBody(req, 65536);
        const r = continuity.consume({
          host: body.host || 'unknown',
          sessionId: body.sessionId ?? body.conversationId ?? '',
          isNewSession: Boolean(body.isNewSession),
          firstUserText: body.firstUserText ?? body.text ?? '',
        });
        sendJson(res, 200, r);
        return;
      }

      if (sub === '/continuity/arm' && method === 'POST') {
        if (!continuity) { sendJson(res, 503, { ok: false, error: 'dejavu continuity not configured' }); return; }
        const body = await readJsonBody(req, 262144);
        const r = continuity.arm(body);
        sendJson(res, r.ok ? 200 : 400, r);
        return;
      }

      if (sub === '/continuity/disarm' && method === 'POST') {
        if (!continuity) { sendJson(res, 503, { ok: false, error: 'dejavu continuity not configured' }); return; }
        const r = continuity.disarm();
        sendJson(res, 200, r);
        return;
      }

      sendJson(res, 404, { ok: false, error: 'unknown dejavu route: ' + pathname });
    } catch (e) {
      log('[dejavu-http] 异常：' + String(e?.message || e).slice(0, 180));
      sendJson(res, 500, { ok: false, error: String(e?.message || e).slice(0, 200) });
    }
  };
}
