// src/powertools/http.mjs —— /powertools 页面、Onyx 共享样式、概览侧栏组件与 /api/powertools/* 接口
//
// 路由清单（鉴权与 Host 白名单沿用内核现有规则：GET 只读不设卡，POST 要 token —— 见 web/auth.mjs）：
//   GET  /powertools                  Powertools 仪表盘页（照其他页面注入 token）
//   GET  /onyx.css                    共享 Onyx 设计 Token
//   GET  /overview-sidebar.js|.css    概览侧栏组件
//   GET  /api/powertools/overview     概览（?range=24h|7d|30d，默认 7d）
//   GET  /api/powertools/events       请求事件（?q&model&status&source&sessionId&cacheDrop&limit&before）
//   GET  /api/powertools/pricing      价格表
//   POST /api/powertools/pricing      保存价格表（整张或部分，如 { "mode": "discount" }）
//   GET  /api/powertools/live         概览侧栏实时状态（?sessionId=，省略 = 最近活跃的 Harness 会话；
//                                     不带 token 时只给状态，标题 / 提问 / 工具参数等内容字段清空）
//
// ★ 所有 GET 都不写盘（价格表没有文件时返回默认空表，不顺手创建）。

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { getPowertools } from './index.mjs';
import { computeOverview, queryEvents, RANGES, EVENTS_DEFAULT_LIMIT, EVENTS_MAX_LIMIT } from './aggregate.mjs';
import { SOURCES, STATUSES } from './telemetry.mjs';
import { resolveRates } from './pricing.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const WEB_DIR = path.resolve(HERE, '..', 'web');
const MAX_BODY = 256 * 1024;
const HISTORY_WAIT_MS = 3000;

const PAGES = new Set(['/powertools', '/powertools.html']);
const STATIC = Object.freeze({
  '/onyx.css': ['onyx.css', 'text/css; charset=utf-8'],
  '/overview-sidebar.css': ['overview-sidebar.css', 'text/css; charset=utf-8'],
  '/overview-sidebar.js': ['overview-sidebar.js', 'application/javascript; charset=utf-8'],
});

export function isPowertoolsPath(p) {
  const s = String(p || '');
  return PAGES.has(s) || Object.prototype.hasOwnProperty.call(STATIC, s) || s === '/api/powertools' || s.startsWith('/api/powertools/');
}

function send(req, res, code, headers, body) {
  if (res.headersSent || res.writableEnded) return true;
  res.writeHead(code, { ...headers, 'Content-Length': Buffer.byteLength(body) });
  if (String(req.method).toUpperCase() === 'HEAD') res.end();
  else res.end(body);
  return true;
}

function sendJson(req, res, code, obj) {
  return send(req, res, code, { 'Content-Type': 'application/json; charset=utf-8', 'Cache-Control': 'no-store' }, JSON.stringify(obj));
}

function bad(req, res, error, field, code = 400) {
  return sendJson(req, res, code, { ok: false, error, ...(field ? { field } : {}) });
}

function readJson(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on('data', (c) => {
      total += c.length;
      if (total > MAX_BODY) { reject(Object.assign(new Error('请求体超过 256KB'), { status: 413 })); req.destroy(); return; }
      chunks.push(c);
    });
    req.on('end', () => {
      if (!total) return resolve({});
      try { resolve(JSON.parse(Buffer.concat(chunks).toString('utf8'))); } catch { reject(Object.assign(new Error('JSON 解析失败'), { status: 400 })); }
    });
    req.on('error', reject);
  });
}

const CTRL = /[\u0000-\u001f\u007f]/;

function textParam(sp, name, max) {
  const v = sp.get(name);
  if (v == null) return { value: '' };
  if (v.length > max || CTRL.test(v)) return { error: name + ' 太长或含控制字符（上限 ' + max + ' 字）' };
  return { value: v.trim() };
}

function parseEventsQuery(sp) {
  const out = {};
  for (const [name, max] of [['q', 200], ['model', 120], ['sessionId', 200]]) {
    const r = textParam(sp, name, max);
    if (r.error) return { error: r.error, field: name };
    out[name] = r.value;
  }
  const status = sp.get('status');
  if (status != null && status !== '' && status !== 'all' && !STATUSES.includes(status)) {
    return { error: 'status 只能是 ok、error、aborted 或 all', field: 'status' };
  }
  out.status = status || 'all';
  const source = sp.get('source');
  if (source != null && source !== '' && source !== 'all' && !SOURCES.includes(source)) {
    return { error: 'source 只能是 ' + SOURCES.join('、') + ' 或 all', field: 'source' };
  }
  out.source = source && source !== 'all' ? source : '';
  const limit = sp.get('limit');
  if (limit == null || limit === '') out.limit = EVENTS_DEFAULT_LIMIT;
  else if (!/^\d{1,4}$/.test(limit) || Number(limit) < 1 || Number(limit) > EVENTS_MAX_LIMIT) {
    return { error: 'limit 必须是 1–' + EVENTS_MAX_LIMIT + ' 的整数', field: 'limit' };
  } else out.limit = Number(limit);
  const before = sp.get('before');
  if (before != null && before !== '' && !/^[A-Za-z0-9_-]{1,64}$/.test(before)) return { error: 'before 必须是上一页返回的 id', field: 'before' };
  out.before = before || '';
  const cd = sp.get('cacheDrop');
  if (cd != null && cd !== '' && !['1', '0', 'true', 'false'].includes(cd)) return { error: 'cacheDrop 只能是 1 / 0', field: 'cacheDrop' };
  out.cacheDrop = cd === '1' || cd === 'true';
  return { value: out };
}

async function waitHistory(store) {
  if (store.isLoaded()) return true;
  let timer = null;
  const timeout = new Promise((r) => { timer = setTimeout(r, HISTORY_WAIT_MS); });
  await Promise.race([store.ready(), timeout]);
  clearTimeout(timer);
  return store.isLoaded();
}

function serveFile(req, res, file, type, transform) {
  let body;
  try { body = fs.readFileSync(file, 'utf8'); } catch {
    return sendJson(req, res, 404, { ok: false, error: '页面文件缺失：src/web/' + path.basename(file) });
  }
  if (typeof transform === 'function') body = transform(body);
  return send(req, res, 200, { 'Content-Type': type, 'Cache-Control': 'no-cache' }, body);
}

/**
 * @param {import('node:http').IncomingMessage} req
 * @param {import('node:http').ServerResponse} res
 * @param {URL} url
 * @param {object} deps  { config, llm, loop, harnessRuntime, store, injectHtml, tokenOk?, powertools?, webDir? }
 *   tokenOk() —— 这次请求是否带了正确的 token（server.mjs 给）；不给按「没带」处理，live 只出状态不出内容
 * @returns {Promise<boolean>} 命中并处理了返回 true
 */
export async function handlePowertoolsHttp(req, res, url, deps = {}) {
  const p = url.pathname;
  if (!isPowertoolsPath(p)) return false;
  const method = String(req.method || 'GET').toUpperCase();
  const isRead = method === 'GET' || method === 'HEAD';
  const webDir = deps.webDir || WEB_DIR;

  try {
    if (PAGES.has(p)) {
      if (!isRead) return bad(req, res, '只支持 GET', null, 405);
      return serveFile(req, res, path.join(webDir, 'powertools.html'), 'text/html; charset=utf-8', deps.injectHtml);
    }
    if (STATIC[p]) {
      if (!isRead) return bad(req, res, '只支持 GET', null, 405);
      const [name, type] = STATIC[p];
      return serveFile(req, res, path.join(webDir, name), type);
    }

    const pt = deps.powertools || getPowertools({
      dataDir: deps.config && deps.config.dataDir,
      loop: deps.loop || null,
      harnessRuntime: deps.harnessRuntime || null,
      sessionStore: deps.store || null,
    });
    const sub = p.slice('/api/powertools'.length).replace(/^\/+/, '').replace(/\/+$/, '');
    const sp = url.searchParams;

    if (sub === 'overview') {
      if (!isRead) return bad(req, res, '只支持 GET', null, 405);
      const range = sp.get('range') || '7d';
      if (!Object.prototype.hasOwnProperty.call(RANGES, range)) return bad(req, res, 'range 只能是 24h、7d 或 30d', 'range');
      const historyLoaded = await waitHistory(pt.requestStore);
      return sendJson(req, res, 200, computeOverview({ store: pt.requestStore, pricing: pt.pricing.get(), range, now: Date.now(), historyLoaded }));
    }

    if (sub === 'events') {
      if (!isRead) return bad(req, res, '只支持 GET', null, 405);
      const parsed = parseEventsQuery(sp);
      if (parsed.error) return bad(req, res, parsed.error, parsed.field);
      await waitHistory(pt.requestStore);
      return sendJson(req, res, 200, queryEvents({ store: pt.requestStore, pricing: pt.pricing.get(), ...parsed.value }));
    }

    if (sub === 'pricing') {
      if (isRead) {
        const view = pt.pricing.view();
        return sendJson(req, res, 200, { ...view, seenModels: seenModels(pt) });
      }
      if (method !== 'POST') return bad(req, res, '只支持 GET 或 POST', null, 405);
      let body;
      try { body = await readJson(req); } catch (e) { return bad(req, res, e.message, null, e.status || 400); }
      const r = pt.pricing.update(body);
      if (!r.ok) return bad(req, res, r.error, r.field, r.status || 400);
      return sendJson(req, res, 200, { ...r.table, seenModels: seenModels(pt) });
    }

    if (sub === 'live') {
      if (!isRead) return bad(req, res, '只支持 GET', null, 405);
      const r = textParam(sp, 'sessionId', 200);
      if (r.error) return bad(req, res, r.error, 'sessionId');
      const snap = pt.live.snapshot(r.value || null);
      // ★ 读照旧不设卡，但没带 token 的只给状态、不给内容（见 redactLive）。两端客户端都带 token，拿到的是完整数据。
      const authed = typeof deps.tokenOk === 'function' ? Boolean(deps.tokenOk()) : false;
      return sendJson(req, res, 200, authed ? snap : redactLive(snap));
    }

    return bad(req, res, '未知 Powertools 路由：' + p, null, 404);
  } catch (e) {
    return sendJson(req, res, 500, { ok: false, error: String((e && e.message) || e).slice(0, 200) });
  }
}

/**
 * 没带 token 的 live 读：形状不变，带内容的字段清空 ——
 *   回合标题（用户消息的头 60 字）、报错摘要 / 待回答的问题、待办正文、工具参数（路径 / 命令）、
 *   子代理任务和后台命令。会话内容在内核里本来就要 token（GET /api/session/* 设卡），这里不能开个侧门。
 *   状态、阶段、计时、计数、额度照给：本机脚本不带 token 也能看「在不在忙」。
 */
export function redactLive(snap) {
  if (!snap || typeof snap !== 'object') return snap;
  const task = snap.task ? {
    ...snap.task,
    title: '',
    detail: null,
    progress: snap.task.progress ? { ...snap.task.progress, current: null } : null,
  } : snap.task;
  return {
    ...snap,
    task,
    timeline: (snap.timeline || []).map((e) => ({ ...e, detail: '' })),
    subagents: (snap.subagents || []).map((s) => ({ ...s, title: '子代理' })),
    background: (snap.background || []).map((b) => ({ ...b, title: '后台任务' })),
    questions: (snap.questions || []).map((q) => ({ ...q, question: '' })),
    redacted: true,
  };
}

/** 价格页「已用但未定价」的模型：最近记录里出现过、按当前价格表算不出单价的。 */
function seenModels(pt) {
  const table = pt.pricing.get();
  const seen = new Map();
  for (const r of pt.requestStore.records()) {
    if (!r.model || r.preflight) continue;   // 没发出去的调用不算「用过」
    const k = r.model.toLowerCase();
    let s = seen.get(k);
    if (!s) { s = { model: r.model, provider: r.provider, requests: 0, thinking: new Set(), priced: Boolean(resolveRates(table, r.model)) }; seen.set(k, s); }
    s.requests++;
    if (r.thinking && r.thinking !== 'off') s.thinking.add(r.thinking);
  }
  return [...seen.values()]
    .sort((a, b) => b.requests - a.requests)
    .slice(0, 50)
    .map((s) => ({ model: s.model, provider: s.provider, requests: s.requests, thinking: [...s.thinking], priced: s.priced }));
}
