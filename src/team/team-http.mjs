// src/team/team-http.mjs —— 原生一等智能体团队 REST & SSE HTTP 路由处理器
//
// 暴露路由（全部本机回环校验；写路由需 X-Soul-Token 鉴权并在只读模式拒绝）：
//   GET  /api/team/overview
//   GET  /api/team/instances
//   POST /api/team/soul/spawn
//   POST /api/team/dual-spawn
//   GET  /api/team/instances/:kind/:id
//   POST /api/team/instances/:kind/:id/steer
//   POST /api/team/instances/:kind/:id/kill
//   GET  /api/team/instances/:kind/:id/stream

import { readonlyEnabled } from '../security/write-manifest.mjs';

const LOOPBACK_ADDRS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1', '::ffff:7f00:1']);
const MAX_BODY_BYTES = 256 * 1024;
const SSE_HEARTBEAT_MS = 15000;
const MAX_SSE_GLOBAL = 24;
const MAX_SSE_PER_IP = 8;

const activeSseCleanups = new Set();
const sseIpCounts = new Map();

export const TEAM_READ_ROUTES = Object.freeze([
  '/api/team/overview',
  '/api/team/instances',
  '/api/team/swarm/templates',
  '/api/team/codex/overview',
  '/api/team/codex/pool',
  '/api/team/codex/sessions',
  '/api/team/codex/report',
]);

export function disposeTeamSse() {
  for (const cleanup of [...activeSseCleanups]) {
    try { cleanup(); } catch {}
  }
  activeSseCleanups.clear();
  sseIpCounts.clear();
}

export function getTeamSseStats() {
  return {
    active: activeSseCleanups.size,
    maxGlobal: MAX_SSE_GLOBAL,
    maxPerIp: MAX_SSE_PER_IP,
  };
}

export function isTeamPath(pathname) {
  const p = String(pathname || '');
  return p === '/api/team' || p.startsWith('/api/team/');
}

function clientIpOf(req) {
  return String((req && req.socket && req.socket.remoteAddress) || 'unknown').trim() || 'unknown';
}

function isLoopbackReq(req) {
  const addr = String((req && req.socket && req.socket.remoteAddress) || '').trim();
  return LOOPBACK_ADDRS.has(addr);
}

function sendJson(res, status, obj, isHead = false, extraHeaders = {}) {
  if (!res || res.writableEnded || res.headersSent) return;
  const body = JSON.stringify(obj);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
    'X-Content-Type-Options': 'nosniff',
    ...extraHeaders,
  });
  if (isHead || res.__isHead) res.end();
  else res.end(body);
}

function readJsonBody(req) {
  if (req && req.body !== undefined) {
    if (req.body && typeof req.body === 'object' && !Array.isArray(req.body)) return Promise.resolve(req.body);
    if (typeof req.body === 'string' && req.body.trim()) {
      try { return Promise.resolve(JSON.parse(req.body)); } catch { return Promise.reject(new Error('JSON 解析失败')); }
    }
    return Promise.resolve({});
  }
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on('data', (c) => {
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(String(c));
      total += buf.length;
      if (total > MAX_BODY_BYTES) {
        try { req.destroy(); } catch {}
        reject(new Error('请求体过大（上限 256KB）'));
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      if (!total) return resolve({});
      try {
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) return resolve(parsed);
        reject(new Error('请求体必须是 JSON 对象'));
      } catch {
        reject(new Error('JSON 解析失败'));
      }
    });
    req.on('error', reject);
  });
}

function parseBoolParam(raw, fallback = false) {
  if (raw === null || raw === undefined || String(raw).trim() === '') return fallback;
  const s = String(raw).trim().toLowerCase();
  if (s === '1' || s === 'true' || s === 'yes' || s === 'on') return true;
  if (s === '0' || s === 'false' || s === 'no' || s === 'off') return false;
  return fallback;
}

function checkWriteAuth(req, res, url, deps) {
  if (!deps || !deps.auth || typeof deps.auth.ok !== 'function') return true;
  if (deps.auth.ok(req, url)) return true;
  sendJson(res, 401, {
    ok: false,
    code: 'AUTH_REQUIRED',
    error: 'missing-or-bad-token',
    message: '该团队写操作需要鉴权 token（请通过 X-Soul-Token 或 Authorization: Bearer 提供）',
  });
  return false;
}

function isReadonlyMode(deps) {
  if (deps && typeof deps.readonly === 'boolean') return deps.readonly;
  return readonlyEnabled();
}

export async function handleTeamHttp(req, res, url, deps = {}) {
  const p = String((url && url.pathname) || '');
  if (!isTeamPath(p)) return false;

  const method = String((req && req.method) || 'GET').toUpperCase();
  const isHead = method === 'HEAD';
  const isGetOrHead = method === 'GET' || isHead;

  if (!isLoopbackReq(req)) {
    sendJson(res, 403, {
      ok: false,
      code: 'LOOPBACK_ONLY',
      error: 'loopback-only',
      message: '团队指挥台接口仅允许本机回环访问',
    }, isHead);
    return true;
  }

  const hub = deps && deps.teamHub;
  if (!hub) {
    sendJson(res, 503, {
      ok: false,
      code: 'TEAM_HUB_UNAVAILABLE',
      error: 'team-hub-unavailable',
      message: '原生团队内核尚未挂载',
    }, isHead);
    return true;
  }

  try {
    // 1. GET /api/team/overview
    if (p === '/api/team/overview') {
      if (!isGetOrHead) {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' });
        return true;
      }
      const data = await hub.overview();
      sendJson(res, 200, data, isHead);
      return true;
    }

    // 2. GET /api/team/instances
    if (p === '/api/team/instances') {
      if (!isGetOrHead) {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' });
        return true;
      }
      const kind = url.searchParams.get('kind') || null;
      const status = url.searchParams.get('status') || null;
      const includeLinkedSwarms = parseBoolParam(url.searchParams.get('includeLinkedSwarms'), true);
      const data = await hub.listInstances({ kind, status, includeLinkedSwarms });
      sendJson(res, 200, data, isHead);
      return true;
    }

    // 2.2 POST /api/team/soul/spawn —— 原生一键唤起 Soul 本体会话专家
    if (p === '/api/team/soul/spawn') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
        return true;
      }
      if (!checkWriteAuth(req, res, url, deps)) return true;
      if (isReadonlyMode(deps)) {
        sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止唤起 Soul 专家' });
        return true;
      }
      let body;
      try { body = await readJsonBody(req); }
      catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
      if (typeof hub.spawnSoulTeamMember !== 'function') {
        sendJson(res, 503, { ok: false, code: 'SOUL_SPAWN_UNAVAILABLE', error: '团队内核未提供 Soul 专家唤起能力' });
        return true;
      }
      const r = await hub.spawnSoulTeamMember(body);
      sendJson(res, r.ok ? 200 : (r.status || 400), r);
      return true;
    }

    // 2.3 POST /api/team/dual-spawn —— 双引擎并发拉起（CLI 侧 + Soul 本体侧同群协作）
    if (p === '/api/team/dual-spawn') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
        return true;
      }
      if (!checkWriteAuth(req, res, url, deps)) return true;
      if (isReadonlyMode(deps)) {
        sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止发起双引擎联合作战' });
        return true;
      }
      let body;
      try { body = await readJsonBody(req); }
      catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
      if (typeof hub.spawnDualBatchTeam !== 'function') {
        sendJson(res, 503, { ok: false, code: 'DUAL_SPAWN_UNAVAILABLE', error: '团队内核未提供双引擎联合作战能力' });
        return true;
      }
      const r = await hub.spawnDualBatchTeam(body);
      sendJson(res, r.ok ? 200 : (r.status || 400), r);
      return true;
    }

    // 2.4 GET /api/team/swarm/templates —— 列出内置红队守门与多路蜂群编排模板
    if (p === '/api/team/swarm/templates') {
      if (!isGetOrHead) {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' });
        return true;
      }
      const data = typeof hub.listSwarmTemplates === 'function'
        ? await hub.listSwarmTemplates()
        : { ok: true, templates: [] };
      sendJson(res, 200, data, isHead);
      return true;
    }

    // 2.5 Codex 专家台原生路由 /api/team/codex/*
    if (p === '/api/team/codex' || p.startsWith('/api/team/codex/')) {
      const cx = typeof hub.getCodexEngine === 'function' ? hub.getCodexEngine() : hub.codexEngine || null;
      if (!cx) {
        sendJson(res, 503, {
          ok: false,
          code: 'CODEX_ENGINE_UNAVAILABLE',
          error: 'codex-engine-unavailable',
          message: 'Codex 专家台引擎尚未挂载',
        }, isHead);
        return true;
      }

      const safeErr = (err) => {
        const raw = String((err && err.message) || err || '请求失败');
        return typeof cx._redact === 'function' ? cx._redact(raw).slice(0, 300) : raw.slice(0, 300);
      };

      // GET /api/team/codex/overview
      if (p === '/api/team/codex/overview') {
        if (!isGetOrHead) {
          sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' });
          return true;
        }
        const ov = cx.getOverview();
        sendJson(res, 200, { ok: true, ...ov }, isHead);
        return true;
      }

      // GET / POST /api/team/codex/pool
      if (p === '/api/team/codex/pool') {
        if (isGetOrHead) {
          sendJson(res, 200, { ok: true, pool: cx.getPoolStatus() }, isHead);
          return true;
        }
        if (method !== 'POST') {
          sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET 或 POST' });
          return true;
        }
        if (!checkWriteAuth(req, res, url, deps)) return true;
        if (isReadonlyMode(deps)) {
          sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止修改三池配置' });
          return true;
        }
        let body;
        try { body = await readJsonBody(req); }
        catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
        try {
          const pool = cx.setPoolConfig(body);
          sendJson(res, 200, { ok: true, pool });
        } catch (e) {
          sendJson(res, e?.status || 400, { ok: false, code: e?.code || 'POOL_CONFIG_ERROR', error: safeErr(e) });
        }
        return true;
      }

      // POST /api/team/codex/spawn
      if (p === '/api/team/codex/spawn') {
        if (method !== 'POST') {
          sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
          return true;
        }
        if (!checkWriteAuth(req, res, url, deps)) return true;
        if (isReadonlyMode(deps)) {
          sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止拉起 Codex 专家' });
          return true;
        }
        let body;
        try { body = await readJsonBody(req); }
        catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
        const bindSwarmId = body && body.swarmId ? String(body.swarmId).trim() : '';
        if (bindSwarmId) {
          if (typeof hub.ensureSwarmEngine === 'function') {
            await hub.ensureSwarmEngine();
          }
          if (typeof hub.checkSwarmMutable === 'function') {
            const check = hub.checkSwarmMutable(bindSwarmId);
            if (!check.ok) {
              sendJson(res, check.status || 403, check);
              return true;
            }
          }
        }
        try {
          const agent = cx.spawnAgent(body);
          let linked = false;
          if (bindSwarmId && typeof hub.linkCodexToSwarm === 'function') {
            const linkRes = hub.linkCodexToSwarm(bindSwarmId, agent.id);
            linked = Boolean(linkRes && linkRes.ok);
            const sw = typeof hub.getSwarm === 'function' ? hub.getSwarm() : null;
            if (linked && sw && typeof sw.post === 'function') {
              Promise.resolve(sw.post(bindSwarmId, {
                agent: 'system',
                channel: 'general',
                kind: 'system',
                text: `CLI 专家 ${agent.name} 已加入群聊（池: ${agent.provider}，角色: ${agent.rolePreset || 'custom'}，id: ${agent.id}）`,
                meta: { event: 'cli_joined', agentId: agent.id, provider: agent.provider, rolePreset: agent.rolePreset || null },
                autoWake: false,
              })).catch(() => {});
            }
          }
          sendJson(res, 200, { ok: true, agent, ...(bindSwarmId ? { swarmId: bindSwarmId, linked } : {}) });
        } catch (e) {
          sendJson(res, e?.status || 400, { ok: false, code: e?.code || 'SPAWN_FAILED', error: safeErr(e) });
        }
        return true;
      }

      // POST /api/team/codex/council
      if (p === '/api/team/codex/council') {
        if (method !== 'POST') {
          sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
          return true;
        }
        if (!checkWriteAuth(req, res, url, deps)) return true;
        if (isReadonlyMode(deps)) {
          sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止召开红蓝议会' });
          return true;
        }
        let body;
        try { body = await readJsonBody(req); }
        catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
        try {
          const result = cx.startCouncil(body);
          sendJson(res, 200, { ok: true, councilId: result.councilId, agents: result.agents });
        } catch (e) {
          sendJson(res, e?.status || 400, { ok: false, code: e?.code || 'COUNCIL_FAILED', error: safeErr(e) });
        }
        return true;
      }

      // POST /api/team/codex/pipeline
      if (p === '/api/team/codex/pipeline') {
        if (method !== 'POST') {
          sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
          return true;
        }
        if (!checkWriteAuth(req, res, url, deps)) return true;
        if (isReadonlyMode(deps)) {
          sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止启动流水线' });
          return true;
        }
        let body;
        try { body = await readJsonBody(req); }
        catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
        try {
          const pipeline = cx.startPipeline(body);
          sendJson(res, 200, { ok: true, pipeline });
        } catch (e) {
          sendJson(res, e?.status || 400, { ok: false, code: e?.code || 'PIPELINE_FAILED', error: safeErr(e) });
        }
        return true;
      }

      // POST /api/team/codex/clear
      if (p === '/api/team/codex/clear') {
        if (method !== 'POST') {
          sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
          return true;
        }
        if (!checkWriteAuth(req, res, url, deps)) return true;
        if (isReadonlyMode(deps)) {
          sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止清理专家记录' });
          return true;
        }
        const cleared = cx.clearFinishedAgents();
        sendJson(res, 200, { ok: true, removed: cleared.removed, removedIds: cleared.removedIds });
        return true;
      }

      // GET /api/team/codex/sessions
      if (p === '/api/team/codex/sessions') {
        if (!isGetOrHead) {
          sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' });
          return true;
        }
        const days = Number(url.searchParams.get('days')) || 14;
        const limit = Number(url.searchParams.get('limit')) || 40;
        const query = url.searchParams.get('query') || '';
        const cwdFilter = url.searchParams.get('cwd') || '';
        const sessions = cx.listSessions({ days, limit, cwdFilter, query });
        sendJson(res, 200, { ok: true, sessions }, isHead);
        return true;
      }

      // POST /api/team/codex/sessions/resume
      if (p === '/api/team/codex/sessions/resume') {
        if (method !== 'POST') {
          sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
          return true;
        }
        if (!checkWriteAuth(req, res, url, deps)) return true;
        if (isReadonlyMode(deps)) {
          sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止恢复会话' });
          return true;
        }
        let body;
        try { body = await readJsonBody(req); }
        catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
        try {
          const agent = cx.resumeSession(body);
          sendJson(res, 200, { ok: true, agent });
        } catch (e) {
          sendJson(res, e?.status || 400, { ok: false, code: e?.code || 'RESUME_FAILED', error: safeErr(e) });
        }
        return true;
      }

      // GET /api/team/codex/report
      if (p === '/api/team/codex/report') {
        if (!isGetOrHead) {
          sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' });
          return true;
        }
        const idsRaw = url.searchParams.get('ids') || '';
        const agentIds = idsRaw ? idsRaw.split(',').map((s) => s.trim()).filter(Boolean) : null;
        const markdown = cx.buildMarkdownReport({ agentIds });
        sendJson(res, 200, { ok: true, markdown }, isHead);
        return true;
      }

      // 匹配 /api/team/codex/agents/:id/(steer|switch-provider|stop|diff)
      const cm = /^\/api\/team\/codex\/agents\/([^/]+)\/(steer|switch-provider|stop|diff)$/.exec(p);
      if (cm) {
        let agentId = '';
        try { agentId = decodeURIComponent(cm[1]); }
        catch {
          sendJson(res, 400, { ok: false, code: 'BAD_URI_ENCODING', error: '非法路径参数编码' }, isHead);
          return true;
        }
        const subAction = cm[2];

        if (subAction === 'diff') {
          if (!isGetOrHead) {
            sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' });
            return true;
          }
          try {
            const relFile = url.searchParams.get('file') || '';
            const { summary, fileDiff } = await cx.getAgentDiff(agentId, relFile);
            if (fileDiff && fileDiff.ok === false && (fileDiff.code === 'PATH_TRAVERSAL_DENIED' || fileDiff.code === 'SYMLINK_ESCAPE_DENIED')) {
              sendJson(res, 400, { ok: false, code: fileDiff.code, error: fileDiff.error, summary, fileDiff }, isHead);
              return true;
            }
            sendJson(res, 200, { ok: true, summary, fileDiff }, isHead);
          } catch (e) {
            sendJson(res, e?.status || 400, { ok: false, code: e?.code || 'DIFF_FAILED', error: safeErr(e) }, isHead);
          }
          return true;
        }

        if (method !== 'POST') {
          sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
          return true;
        }
        if (!checkWriteAuth(req, res, url, deps)) return true;
        if (isReadonlyMode(deps)) {
          sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止操作 Codex 专家' });
          return true;
        }

        let body;
        try { body = await readJsonBody(req); }
        catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }

        try {
          if (subAction === 'steer') {
            const agent = cx.steerAgent(agentId, body.message ?? body.text ?? '');
            sendJson(res, 200, { ok: true, agent });
            return true;
          }
          if (subAction === 'switch-provider') {
            const agent = cx.switchAgentProvider(agentId, body.targetProvider, {
              extraInstruction: body.extraInstruction || '',
            });
            sendJson(res, 200, { ok: true, agent });
            return true;
          }
          if (subAction === 'stop') {
            const agent = cx.stopAgent(agentId, { remove: Boolean(body.remove) });
            sendJson(res, 200, { ok: true, agent });
            return true;
          }
        } catch (e) {
          sendJson(res, e?.status || 400, { ok: false, code: e?.code || 'CODEX_ACTION_FAILED', error: safeErr(e) });
          return true;
        }
      }

      sendJson(res, 404, { ok: false, code: 'NOT_FOUND', error: '未知 Codex 专家台路由: ' + p }, isHead);
      return true;
    }

    // 2.8 Swarm v2 深度融合子路由 /api/team/instances/swarm/:id/(board|plan|channels|knock|stall-check|members/:name/(model|seat))
    const swMemberMatch = /^\/api\/team\/instances\/swarm\/([^/]+)\/members\/([^/]+)\/(model|seat)$/.exec(p);
    if (swMemberMatch) {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
        return true;
      }
      if (!checkWriteAuth(req, res, url, deps)) return true;
      if (isReadonlyMode(deps)) {
        sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止操作蜂群成员' });
        return true;
      }
      let swarmId = '';
      let memberName = '';
      try {
        swarmId = decodeURIComponent(swMemberMatch[1]);
        memberName = decodeURIComponent(swMemberMatch[2]);
      } catch {
        sendJson(res, 400, { ok: false, code: 'BAD_URI_ENCODING', error: '非法路径参数编码' });
        return true;
      }
      let body;
      try { body = await readJsonBody(req); }
      catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
      const sub = swMemberMatch[3];
      const r = sub === 'model'
        ? await hub.switchSwarmMemberModel(swarmId, memberName, body)
        : await hub.manageSwarmMemberSeat(swarmId, memberName, body);
      sendJson(res, r.ok ? 200 : (r.status || 400), r);
      return true;
    }

    const swSubMatch = /^\/api\/team\/instances\/swarm\/([^/]+)\/(board|plan|channels|knock|stall-check)$/.exec(p);
    if (swSubMatch) {
      let swarmId = '';
      try { swarmId = decodeURIComponent(swSubMatch[1]); }
      catch {
        sendJson(res, 400, { ok: false, code: 'BAD_URI_ENCODING', error: '非法路径参数编码' }, isHead);
        return true;
      }
      const sub = swSubMatch[2];

      if (sub === 'board') {
        if (isGetOrHead) {
          const sinceRaw = url.searchParams.get('since') ?? url.searchParams.get('sinceSeq');
          const r = await hub.readSwarmBoard(swarmId, {
            since: sinceRaw !== null ? Number(sinceRaw) : 0,
            seqs: url.searchParams.get('seqs') || null,
            channel: url.searchParams.get('channel') || null,
            agent: url.searchParams.get('agent') || null,
            reader: url.searchParams.get('reader') || null,
            limit: Number(url.searchParams.get('limit')) || 50,
          });
          sendJson(res, r.ok ? 200 : (r.status || 400), r, isHead);
          return true;
        }
        if (method !== 'POST') {
          sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET 或 POST' });
          return true;
        }
        if (!checkWriteAuth(req, res, url, deps)) return true;
        if (isReadonlyMode(deps)) {
          sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止写消息板' });
          return true;
        }
        let body;
        try { body = await readJsonBody(req); }
        catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
        const r = await hub.postSwarmBoard(swarmId, body);
        sendJson(res, r.ok ? 200 : (r.status || 400), r);
        return true;
      }

      if (sub === 'plan') {
        if (isGetOrHead) {
          const r = await hub.getSwarmPlan(swarmId);
          sendJson(res, r.ok ? 200 : (r.status || 400), r, isHead);
          return true;
        }
        if (method !== 'POST' && method !== 'PUT') {
          sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET、POST 或 PUT' });
          return true;
        }
        if (!checkWriteAuth(req, res, url, deps)) return true;
        if (isReadonlyMode(deps)) {
          sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止修改作战总览' });
          return true;
        }
        let body;
        try { body = await readJsonBody(req); }
        catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
        const r = await hub.updateSwarmPlan(swarmId, body);
        sendJson(res, r.ok ? 200 : (r.status || 400), r);
        return true;
      }

      if (sub === 'channels') {
        if (isGetOrHead) {
          const r = await hub.listSwarmChannels(swarmId, {
            includeArchived: parseBoolParam(url.searchParams.get('includeArchived'), false),
          });
          sendJson(res, r.ok ? 200 : (r.status || 400), r, isHead);
          return true;
        }
        if (method !== 'POST') {
          sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET 或 POST' });
          return true;
        }
        if (!checkWriteAuth(req, res, url, deps)) return true;
        if (isReadonlyMode(deps)) {
          sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止管理频道' });
          return true;
        }
        let body;
        try { body = await readJsonBody(req); }
        catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
        const r = await hub.manageSwarmChannel(swarmId, body);
        sendJson(res, r.ok ? 200 : (r.status || 400), r);
        return true;
      }

      if (sub === 'knock' || sub === 'stall-check') {
        if (method !== 'POST') {
          sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
          return true;
        }
        if (!checkWriteAuth(req, res, url, deps)) return true;
        if (isReadonlyMode(deps)) {
          sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止触发敲门或破僵看门狗' });
          return true;
        }
        let body;
        try { body = await readJsonBody(req); }
        catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
        const r = sub === 'knock'
          ? await hub.knockSwarmMembers(swarmId, body)
          : await hub.checkSwarmStall(swarmId, body);
        sendJson(res, r.ok ? 200 : (r.status || 400), r);
        return true;
      }
    }

    // 匹配 /api/team/instances/:kind/:id[/steer|/kill|/stream]
    const m = /^\/api\/team\/instances\/([^/]+)\/([^/]+)(?:\/(steer|kill|stream))?$/.exec(p);
    if (!m) {
      sendJson(res, 404, { ok: false, code: 'NOT_FOUND', error: '未知团队路由: ' + p }, isHead);
      return true;
    }

    let kind = '';
    let id = '';
    try {
      kind = decodeURIComponent(m[1]);
      id = decodeURIComponent(m[2]);
    } catch {
      sendJson(res, 400, { ok: false, code: 'BAD_URI_ENCODING', error: '非法路径参数编码' }, isHead);
      return true;
    }
    const action = m[3] || '';

    // 3. GET /api/team/instances/:kind/:id
    if (!action) {
      if (!isGetOrHead) {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' });
        return true;
      }
      const detail = await hub.getInstanceDetail(kind, id, {
        includeKilled: parseBoolParam(url.searchParams.get('includeKilled'), true),
        includeAcked: parseBoolParam(url.searchParams.get('includeAcked'), false),
        recentBoard: Number(url.searchParams.get('recentBoard')) || 50,
        logLimit: Number(url.searchParams.get('logLimit')) || 25,
      });
      sendJson(res, detail.ok ? 200 : (detail.status || 400), detail, isHead);
      return true;
    }

    // 4. POST /api/team/instances/:kind/:id/steer
    if (action === 'steer') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
        return true;
      }
      if (!checkWriteAuth(req, res, url, deps)) return true;
      if (isReadonlyMode(deps)) {
        sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止团队纠偏' });
        return true;
      }
      let body;
      try { body = await readJsonBody(req); }
      catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
      const r = await hub.steerInstance(kind, id, body);
      sendJson(res, r.ok ? 200 : (r.status || 400), r);
      return true;
    }

    // 5. POST /api/team/instances/:kind/:id/kill
    if (action === 'kill') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
        return true;
      }
      if (!checkWriteAuth(req, res, url, deps)) return true;
      if (isReadonlyMode(deps)) {
        sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止终止团队或成员' });
        return true;
      }
      let body;
      try { body = await readJsonBody(req); }
      catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
      const r = await hub.killInstance(kind, id, body);
      sendJson(res, r.ok ? 200 : (r.status || 400), r);
      return true;
    }

    // 6. GET /api/team/instances/:kind/:id/stream (SSE)
    if (action === 'stream') {
      if (method !== 'GET') {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' });
        return true;
      }
      const ip = clientIpOf(req);
      if (activeSseCleanups.size >= MAX_SSE_GLOBAL) {
        sendJson(res, 429, {
          ok: false,
          code: 'TOO_MANY_CONNECTIONS',
          error: `团队 SSE 全局并发连接已达上限 ${MAX_SSE_GLOBAL}`,
        }, false, { 'Retry-After': '5' });
        return true;
      }
      if ((sseIpCounts.get(ip) || 0) >= MAX_SSE_PER_IP) {
        sendJson(res, 429, {
          ok: false,
          code: 'TOO_MANY_CONNECTIONS_PER_IP',
          error: `单 IP 团队 SSE 连接已达上限 ${MAX_SSE_PER_IP}`,
        }, false, { 'Retry-After': '5' });
        return true;
      }
      if (req.destroyed || res.destroyed || res.writableEnded) return true;

      let closed = false;
      let seq = 0;
      let heartbeat = null;
      let subRef = null;
      let registered = false;

      const cleanup = () => {
        if (closed) return;
        closed = true;
        if (heartbeat) {
          clearInterval(heartbeat);
          heartbeat = null;
        }
        if (subRef) {
          try { subRef.unsubscribe(); } catch {}
          subRef = null;
        }
        if (registered) {
          registered = false;
          activeSseCleanups.delete(cleanup);
          const nextCnt = (sseIpCounts.get(ip) || 0) - 1;
          if (nextCnt <= 0) sseIpCounts.delete(ip);
          else sseIpCounts.set(ip, nextCnt);
        }
        try { if (!res.writableEnded) res.end(); } catch {}
      };

      const writeEvent = (eventName, data) => {
        if (closed || res.writableEnded || res.destroyed) {
          cleanup();
          return;
        }
        seq += 1;
        try {
          res.write(`id: ${seq}\nevent: ${eventName}\ndata: ${JSON.stringify(data)}\n\n`);
        } catch {
          cleanup();
        }
      };

      const sub = await hub.subscribeStream(kind, id, writeEvent);
      if (!sub.ok) {
        sendJson(res, sub.status || 404, sub);
        return true;
      }
      subRef = sub;

      // M2 竞态防护：await subscribeStream 期间客户端若已断开，立刻退订释放资源，绝不留悬挂监听器！
      if (req.destroyed || res.destroyed || res.writableEnded || res.headersSent) {
        cleanup();
        return true;
      }

      registered = true;
      activeSseCleanups.add(cleanup);
      sseIpCounts.set(ip, (sseIpCounts.get(ip) || 0) + 1);

      res.writeHead(200, {
        'Content-Type': 'text/event-stream; charset=utf-8',
        'Cache-Control': 'no-cache, no-store',
        Connection: 'keep-alive',
        'X-Accel-Buffering': 'no',
        'X-Content-Type-Options': 'nosniff',
      });
      try {
        res.write(': connected\n\n');
        res.write('retry: 5000\n\n');
      } catch {
        cleanup();
        return true;
      }
      writeEvent('snapshot', sub.snapshot);

      heartbeat = setInterval(() => {
        if (closed || res.writableEnded || res.destroyed) {
          cleanup();
          return;
        }
        try { res.write(': ping\n\n'); } catch { cleanup(); }
      }, SSE_HEARTBEAT_MS);
      heartbeat.unref?.();

      req.on('close', cleanup);
      res.on('close', cleanup);
      res.on('error', cleanup);
      return true;
    }

    sendJson(res, 404, { ok: false, code: 'NOT_FOUND', error: '未知团队路由: ' + p }, isHead);
    return true;
  } catch (e) {
    sendJson(res, 500, {
      ok: false,
      code: 'TEAM_INTERNAL_ERROR',
      error: String((e && e.message) || e).slice(0, 200),
    }, isHead);
    return true;
  }
}
