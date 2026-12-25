// AgentSoul v4 原生 Harness & MCP Client Hub HTTP 管理路由
//
// 路由清单：
//   GET    /api/harness/status                       运行态总览（activeTurns / subtasks / stats / mcpHub / coderTools）
//   GET    /api/harness/engine                       指定会话的六槽位分布 / 99% 前缀缓存遥测 / 模型配置 / 子任务树
//   POST   /api/harness/model                        会话级动态切换 provider / model / reasoningEffort
//   POST   /api/harness/steer                        向活跃或空闲会话注入 Steer 纠偏指令
//   POST   /api/harness/abort                        优雅中止活跃会话回合
//   GET    /api/harness/presets                      列出全部内置与自定义 Preset
//   POST   /api/harness/presets                      新建或更新/克隆覆盖 Preset
//   DELETE /api/harness/presets/:id                  删除自定义 Preset（内置 Preset 仅允许撤销覆盖恢复默认）
//   GET    /api/harness/session/preset?sessionId=... 查看指定会话当前生效的 Preset 与 PTC 状态
//   POST   /api/harness/session/preset               切换指定会话的 Preset 或按需 PTC 开关
//   GET    /api/harness/focus?sessionId=...          查看指定会话当前 FocusState 与渲染预览
//   POST   /api/harness/focus                        更新指定会话 FocusState（目标/约束/文件/步骤，loopback + 只读门禁）
//   POST   /api/harness/focus/pin                    置顶 FocusState 项（loopback + 只读门禁）
//   DELETE /api/harness/focus/pin/:id?sessionId=...  取消置顶 FocusState 项（loopback + 只读门禁）
//   GET    /api/harness/manifests?sessionId=...      读取指定会话最近 CompileManifest 审计清单（默认 limit=20）
//   GET    /api/harness/mcp-servers                  查看外部 MCP Server 列表
//   POST   /api/harness/mcp-servers                  添加并可选立即连接外部 MCP Server（stdio / http）
//   POST   /api/harness/mcp-servers/:id/reconnect    重连指定外部 MCP Server
//   POST   /api/harness/mcp-servers/:id/disconnect   断开指定外部 MCP Server
//   DELETE /api/harness/mcp-servers/:id              移除外部 MCP Server 并彻底回收其命名空间工具

import fs from 'node:fs';
import path from 'node:path';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import { isValidSessionId } from '../memory/huanqi/focus-state.mjs';
import { inspectWorkspace, checkCoreRestartReadiness } from './heavy-dev-tools.mjs';
import { ProjectLedger, inspectProjectMap } from './project-ledger.mjs';

const MAX_BODY_BYTES = 1 * 1024 * 1024;

function sendJson(res, code, obj) {
  if (!res || res.writableEnded || res.headersSent) return;
  const body = JSON.stringify(obj);
  res.writeHead(code, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  res.end(body);
}

function readJsonBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on('data', (c) => {
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(String(c));
      total += buf.length;
      if (total > MAX_BODY_BYTES) {
        try { req.destroy(); } catch {}
        reject(new Error('请求体超过上限'));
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

function isLoopbackRequest(req) {
  const addr = req && req.socket && typeof req.socket.remoteAddress === 'string'
    ? req.socket.remoteAddress.trim().toLowerCase()
    : '';
  // 无 socket 地址（纯内存单测直调）默认放行；有真实 socket 时严格限制回环地址
  if (!addr) return true;
  return (
    addr === '127.0.0.1'
    || addr === '::1'
    || addr === '::ffff:127.0.0.1'
    || addr === 'localhost'
    || addr.startsWith('127.')
  );
}

export function isHarnessPath(pathname) {
  const p = String(pathname || '');
  return p === '/api/harness' || p.startsWith('/api/harness/');
}

function isStrictLoopbackRequest(req) {
  const address = String(req?.socket?.remoteAddress || '').trim().toLowerCase();
  return address === '127.0.0.1' || address.startsWith('127.') || address === '::1' || address === '::ffff:127.0.0.1';
}

function authorizeComputerUseRequest(req, url, deps) {
  if (!isStrictLoopbackRequest(req)) return { ok: false, status: 403, code: 'LOOPBACK_ONLY' };
  if (!req?.headers?.['x-soul-token'] || typeof deps?.auth?.ok !== 'function' || deps.auth.ok(req, url) !== true) {
    return { ok: false, status: 401, code: 'UNAUTHORIZED' };
  }
  return { ok: true };
}

function ownerContextFromBody(body) {
  const raw = body?.context && typeof body.context === 'object' ? body.context : body;
  return {
    sessionId: String(raw?.sessionId || ''),
    channel: String(raw?.channel || ''),
    identityDomain: String(raw?.identityDomain || ''),
    sourceTrust: String(raw?.sourceTrust || ''),
    isExternal: raw?.isExternal === true,
  };
}

export async function handleHarnessApi(req, res, pathname, { harnessRuntime = null, mcpHub = null, pluginHost = null, workspace = null, dataDir = null, projectLedgerDbPath = null, computerUse = null, cuaApprovalQueue = null, auth = null } = {}) {
  const p = String(pathname || '');
  if (!isHarnessPath(p)) return false;

  const method = String((req && req.method) || 'GET').toUpperCase();

  try {
    const requestUrl = new URL((req && req.url) || p, 'http://127.0.0.1');

    if (p.startsWith('/api/harness/computer-use/')) {
      const deps = { auth };
      const authz = authorizeComputerUseRequest(req, requestUrl, deps);
      if (!authz.ok) {
        sendJson(res, authz.status, { ok: false, code: authz.code, error: 'Computer Use control requires loopback and a valid X-Soul-Token' });
        return true;
      }
      const cua = computerUse;
      const queue = cuaApprovalQueue;
      if (!cua || !queue) {
        sendJson(res, 503, { ok: false, code: 'CUA_UNAVAILABLE' });
        return true;
      }
      if (p === '/api/harness/computer-use/approvals') {
        if (method !== 'GET') { sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED' }); return true; }
        sendJson(res, 200, { ok: true, approvals: queue.list() });
        return true;
      }
      const approvalMatch = /^\/api\/harness\/computer-use\/approvals\/([^/]+)\/(approve|reject)$/u.exec(p);
      if (approvalMatch) {
        if (method !== 'POST') { sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED' }); return true; }
        const body = await readJsonBody(req);
        const result = approvalMatch[2] === 'approve'
          ? queue.approve(decodeURIComponent(approvalMatch[1]), { humanApproved: body.humanApproved === true })
          : queue.reject(decodeURIComponent(approvalMatch[1]));
        sendJson(res, result.ok ? 200 : 403, result);
        return true;
      }
      if (method !== 'POST') { sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED' }); return true; }
      const body = await readJsonBody(req);
      const context = ownerContextFromBody(body);
      const action = p.slice('/api/harness/computer-use/'.length);
      let result;
      if (action === 'emergency-stop') result = await cua.emergencyStop(context, body.reason || 'owner-request');
      else if (action === 'windows') result = await cua.listWindows(context);
      else if (action === 'action') result = await cua.action(context, body.action || body);
      else if (action === 'inspect') result = await cua.inspectWindow(context, body.hwnd, { maxDepth: body.maxDepth });
      else if (action === 'capture') result = await cua.captureWindow(context, body.hwnd);
      else if (action === 'grant') result = await cua.grantWindow(context, body.hwnd, { scope: body.scope });
      else { sendJson(res, 404, { ok: false, code: 'NOT_FOUND' }); return true; }
      sendJson(res, 200, { ok: true, result });
      return true;
    }

    if (p === '/api/harness/runs') {
      const manager = harnessRuntime?.taskRunManager;
      if (!manager) { sendJson(res, 503, { ok: false, code: 'RUN_STORE_UNAVAILABLE' }); return true; }
      if (method === 'GET' || method === 'HEAD') {
        const runs = manager.store.listRuns().slice(0, 100).map((run) => manager.getRunSnapshot(run.runId));
        sendJson(res, 200, { ok: true, count: runs.length, runs }, method === 'HEAD'); return true;
      }
      if (method === 'POST') {
        if (readonlyEnabled()) { sendJson(res, 403, { ok: false, code: 'SOUL_READONLY' }); return true; }
        const body = await readJsonBody(req);
        const run = manager.startRun(body);
        sendJson(res, 201, { ok: true, run }); return true;
      }
      sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED' }); return true;
    }

    const runRoute = /^\/api\/harness\/runs\/([^/]+)(?:\/(events|resume))?$/u.exec(p);
    if (runRoute) {
      const manager = harnessRuntime?.taskRunManager;
      const runId = decodeURIComponent(runRoute[1]);
      if (!manager) { sendJson(res, 503, { ok: false, code: 'RUN_STORE_UNAVAILABLE' }); return true; }
      if (runRoute[2] === 'events' && (method === 'GET' || method === 'HEAD')) {
        const afterSeq = Number(requestUrl.searchParams.get('afterSeq') || 0);
        sendJson(res, 200, { ok: true, events: manager.store.getEvents(runId, afterSeq) }, method === 'HEAD'); return true;
      }
      if (runRoute[2] === 'resume' && method === 'POST') {
        const body = await readJsonBody(req);
        const result = await manager.resumeRun(runId, body.expectedRevision, body.options || {});
        sendJson(res, result.ok === false ? 409 : 200, result); return true;
      }
      if (!runRoute[2] && (method === 'GET' || method === 'HEAD')) {
        const run = manager.getRunSnapshot(runId);
        sendJson(res, run ? 200 : 404, run ? { ok: true, run } : { ok: false, code: 'RUN_NOT_FOUND' }, method === 'HEAD'); return true;
      }
      sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED' }); return true;
    }

    if (p === '/api/harness/session/side') {
      if (method !== 'POST') { sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED' }); return true; }
      const body = await readJsonBody(req);
      const branch = harnessRuntime?.createSideSession?.(body);
      if (!branch) { sendJson(res, 503, { ok: false, code: 'SESSION_BRANCH_UNAVAILABLE' }); return true; }
      sendJson(res, 201, { ok: true, branch }); return true;
    }
    if (p === '/api/harness/session/resume') {
      if (method !== 'POST') { sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED' }); return true; }
      const body = await readJsonBody(req);
      const result = await harnessRuntime?.resumeSession?.(body);
      sendJson(res, result ? (result.ok ? 200 : 409) : 503, result || { ok: false, code: 'SESSION_RESUME_UNAVAILABLE' }); return true;
    }
    if (p.startsWith('/api/harness/trace/')) {
      if (method !== 'GET' && method !== 'HEAD') { sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED' }); return true; }
      const sessionId = decodeURIComponent(p.slice('/api/harness/trace/'.length));
      const limit = Number(requestUrl.searchParams.get('limit') || 500);
      const traces = harnessRuntime?.getPromptTrace?.(sessionId, { limit, after: requestUrl.searchParams.get('after') });
      sendJson(res, traces ? 200 : 503, traces ? { ok: true, sessionId, traces } : { ok: false, code: 'TRACE_UNAVAILABLE' }, method === 'HEAD'); return true;
    }

    if (p === '/api/harness/readiness') {
      if (method !== 'GET' && method !== 'HEAD') {
        sendJson(res, 405, { ok: false, error: '只支持 GET' });
        return true;
      }
      const cwdParam = String(requestUrl.searchParams.get('cwd') || '').trim();
      const targetWs = cwdParam || workspace || null;
      const report = checkCoreRestartReadiness({
        harnessRuntime,
        pluginHost,
        workspace: targetWs,
      });
      sendJson(res, 200, report);
      return true;
    }

    if (p === '/api/harness/drain') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, error: '只支持 POST' });
        return true;
      }
      if (!isLoopbackRequest(req)) {
        sendJson(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: '核心排空控制仅限本机回环访问' });
        return true;
      }
      if (readonlyEnabled()) {
        sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: '只读模式禁止执行核心排空操作' });
        return true;
      }
      if (!harnessRuntime || typeof harnessRuntime.drainForRestart !== 'function') {
        sendJson(res, 503, { ok: false, error: '原生 Harness 运行态未挂载排空协调器' });
        return true;
      }
      const body = await readJsonBody(req);
      const act = String(body.action || 'drain').trim().toLowerCase();
      if (act === 'cancel') {
        sendJson(res, 200, harnessRuntime.cancelDrain());
        return true;
      }
      const r = await harnessRuntime.drainForRestart({
        timeoutMs: body.timeoutMs,
        abortAfterTimeout: body.abortAfterTimeout === true,
        reason: body.reason || 'api-drain',
      });
      sendJson(res, r.ok ? 200 : 409, r);
      return true;
    }

    if (p === '/api/harness/workspace') {
      if (method !== 'GET' && method !== 'HEAD') {
        sendJson(res, 405, { ok: false, error: '只支持 GET' });
        return true;
      }
      const cwdParam = String(requestUrl.searchParams.get('cwd') || '').trim();
      const targetWs = cwdParam || workspace || process.cwd();
      const info = inspectWorkspace(targetWs);
      sendJson(res, info.ok ? 200 : 400, info);
      return true;
    }

    if (p === '/api/harness/projects') {
      if (method !== 'GET' && method !== 'HEAD') {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' });
        return true;
      }
      if (!isLoopbackRequest(req)) {
        sendJson(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: '项目执行账本查询仅允许本机回环访问' });
        return true;
      }
      const projectIdParam = String(requestUrl.searchParams.get('projectId') || '').trim() || null;
      const includeEvents = ['1', 'true', 'yes'].includes(String(requestUrl.searchParams.get('events') || '').trim().toLowerCase());
      const includeMap = ['1', 'true', 'yes'].includes(String(requestUrl.searchParams.get('inspect') || '').trim().toLowerCase());
      const targetWs = String(requestUrl.searchParams.get('cwd') || '').trim() || workspace || null;

      if (harnessRuntime && harnessRuntime.projectLedger && typeof harnessRuntime.projectLedger.listProjects === 'function') {
        const ledger = harnessRuntime.projectLedger;
        if (projectIdParam) {
          const project = ledger.getProject(projectIdParam);
          if (!project) {
            sendJson(res, 404, { ok: false, code: 'PROJECT_NOT_FOUND', error: `未找到项目: ${projectIdParam}` });
            return true;
          }
          const events = includeEvents && typeof ledger.listEvents === 'function' ? ledger.listEvents(projectIdParam, 50) : undefined;
          sendJson(res, 200, { ok: true, available: true, readOnly: true, project, ...(events ? { events } : {}) });
          return true;
        }
        const projects = ledger.listProjects();
        sendJson(res, 200, {
          ok: true,
          available: true,
          readOnly: true,
          count: projects.length,
          projects,
          ...(includeMap && targetWs ? { workspaceMap: inspectProjectMap(targetWs) } : {}),
        });
        return true;
      }

      const resolvedDataDir = dataDir || harnessRuntime?.dataDir || process.env.AGENT_SOUL_DATA || null;
      const candidatePaths = [];
      if (projectLedgerDbPath) candidatePaths.push(path.resolve(String(projectLedgerDbPath)));
      if (resolvedDataDir) {
        const absData = path.resolve(String(resolvedDataDir));
        candidatePaths.push(path.join(absData, 'project-ledger.sqlite'));
        candidatePaths.push(path.join(absData, 'harness', 'project-ledger.sqlite'));
      }
      const existingDbPath = candidatePaths.find((c) => c && fs.existsSync(c)) || null;
      if (!existingDbPath) {
        sendJson(res, 200, {
          ok: true,
          available: false,
          readOnly: true,
          count: 0,
          projects: [],
          ...(includeMap && targetWs ? { workspaceMap: inspectProjectMap(targetWs) } : {}),
        });
        return true;
      }

      let ledger = null;
      try {
        ledger = new ProjectLedger(existingDbPath, { readOnly: true });
        const hasTable = Boolean(ledger.db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name='projects'").get());
        if (!hasTable) {
          sendJson(res, 200, {
            ok: true,
            available: false,
            readOnly: true,
            count: 0,
            projects: [],
            ...(includeMap && targetWs ? { workspaceMap: inspectProjectMap(targetWs) } : {}),
          });
          return true;
        }
        if (projectIdParam) {
          const project = ledger.getProject(projectIdParam);
          if (!project) {
            sendJson(res, 404, { ok: false, code: 'PROJECT_NOT_FOUND', error: `未找到项目: ${projectIdParam}` });
            return true;
          }
          const events = includeEvents ? ledger.listEvents(projectIdParam, 50) : undefined;
          sendJson(res, 200, { ok: true, available: true, readOnly: true, project, ...(events ? { events } : {}) });
          return true;
        }
        const projects = ledger.listProjects();
        sendJson(res, 200, {
          ok: true,
          available: true,
          readOnly: true,
          count: projects.length,
          projects,
          ...(includeMap && targetWs ? { workspaceMap: inspectProjectMap(targetWs) } : {}),
        });
        return true;
      } finally {
        if (ledger) { try { ledger.close(); } catch {} }
      }
    }

    if (p === '/api/harness/status' || p === '/api/harness') {
      if (method !== 'GET' && method !== 'HEAD') {
        sendJson(res, 405, { ok: false, error: '只支持 GET' });
        return true;
      }
      const view = harnessRuntime && typeof harnessRuntime.view === 'function'
        ? harnessRuntime.view()
        : { ok: true, activeTurns: [], subtasks: [], stats: {} };
      const hubView = mcpHub && typeof mcpHub.view === 'function' ? mcpHub.view() : { servers: [], totalTools: 0 };
      sendJson(res, 200, { ok: true, ...view, mcpHub: view.mcpHub || hubView });
      return true;
    }

    if (p === '/api/harness/engine') {
      if (method !== 'GET' && method !== 'HEAD') {
        sendJson(res, 405, { ok: false, error: '只支持 GET' });
        return true;
      }
      let sid = '';
      try {
        const u = new URL((req && req.url) || p, 'http://127.0.0.1');
        sid = String(u.searchParams.get('sessionId') || '').trim();
      } catch {}
      const snap = (harnessRuntime && typeof harnessRuntime.getSessionEngineSnapshot === 'function')
        ? harnessRuntime.getSessionEngineSnapshot(sid)
        : { ok: true, sessionId: sid || null, active: false, cache: null, sixSlotBreakdown: null, subtasks: [] };
      sendJson(res, 200, snap);
      return true;
    }

    if (p === '/api/harness/model') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, error: '只支持 POST' });
        return true;
      }
      if (readonlyEnabled()) {
        sendJson(res, 403, { ok: false, status: 'rejected', reason: 'UNAVAILABLE', code: 'SOUL_READONLY', error: '只读模式禁止修改会话模型配置' });
        return true;
      }
      if (!harnessRuntime || typeof harnessRuntime.setSessionModelConfig !== 'function') {
        sendJson(res, 503, { ok: false, error: '原生 Harness 运行态未挂载' });
        return true;
      }
      const body = await readJsonBody(req);
      const sid = String(body.sessionId || '').trim();
      if (!sid) {
        sendJson(res, 400, { ok: false, error: '缺 sessionId' });
        return true;
      }
      const patch = {};
      if (body.provider !== undefined) patch.provider = String(body.provider || '').trim();
      if (body.model !== undefined) patch.model = String(body.model || '').trim();
      if (body.reasoningEffort !== undefined) patch.reasoningEffort = body.reasoningEffort;
      if (body.permissionMode !== undefined) patch.permissionMode = body.permissionMode;
      const updated = harnessRuntime.setSessionModelConfig(sid, patch);
      sendJson(res, updated && updated.ok === false ? 400 : 200, updated);
      return true;
    }

    if (p === '/api/harness/permission') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, error: '只支持 POST' });
        return true;
      }
      if (readonlyEnabled()) {
        sendJson(res, 403, { ok: false, status: 'rejected', reason: 'UNAVAILABLE', code: 'SOUL_READONLY', error: '只读模式禁止修改会话权限档位' });
        return true;
      }
      if (!harnessRuntime || typeof harnessRuntime.setSessionModelConfig !== 'function') {
        sendJson(res, 503, { ok: false, error: '原生 Harness 运行态未挂载' });
        return true;
      }
      const body = await readJsonBody(req);
      const sid = String(body.sessionId || '').trim();
      if (!sid) {
        sendJson(res, 400, { ok: false, error: '缺 sessionId' });
        return true;
      }
      const updated = harnessRuntime.setSessionModelConfig(sid, { permissionMode: body.permissionMode });
      sendJson(res, updated && updated.ok === false ? 400 : 200, updated);
      return true;
    }

    if (p === '/api/harness/steer') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, error: '只支持 POST' });
        return true;
      }
      if (!harnessRuntime) {
        sendJson(res, 503, { ok: false, error: '原生 Harness 运行态未挂载' });
        return true;
      }
      const body = await readJsonBody(req);
      const sid = String(body.sessionId || '').trim();
      const text = String(body.text || '').trim();
      if (!sid || !text) {
        sendJson(res, 400, { ok: false, error: '缺少 sessionId 或 text' });
        return true;
      }
      const actor = req.headers?.['x-agentsoul-input'] === 'desktop-composer' ? 'operator' : 'uncertain';
      const r = harnessRuntime.steer(sid, text, body.meta || {}, actor);
      sendJson(res, r && r.ok !== false ? 200 : 400, r || { ok: true });
      return true;
    }

    if (p === '/api/harness/abort') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, error: '只支持 POST' });
        return true;
      }
      if (!harnessRuntime) {
        sendJson(res, 503, { ok: false, error: '原生 Harness 运行态未挂载' });
        return true;
      }
      const body = await readJsonBody(req);
      const sid = String(body.sessionId || '').trim();
      if (!sid) {
        sendJson(res, 400, { ok: false, error: '缺少 sessionId' });
        return true;
      }
      const r = harnessRuntime.abort(sid, body.reason || 'api-abort', { cascade: body.cascade !== false });
      sendJson(res, 200, r);
      return true;
    }

    if (p === '/api/harness/presets') {
      if (!harnessRuntime || typeof harnessRuntime.listPresets !== 'function') {
        sendJson(res, 503, { ok: false, error: '原生 Harness 运行态未挂载 Preset 系统' });
        return true;
      }
      if (method === 'GET' || method === 'HEAD') {
        const presets = harnessRuntime.listPresets();
        sendJson(res, 200, { ok: true, count: presets.length, presets });
        return true;
      }
      if (method === 'POST') {
        if (readonlyEnabled()) {
          sendJson(res, 403, { ok: false, status: 'rejected', code: 'SOUL_READONLY', error: '只读模式禁止修改 Preset' });
          return true;
        }
        const body = await readJsonBody(req);
        const r = harnessRuntime.upsertPreset(body);
        sendJson(res, r && r.ok !== false ? 200 : 400, r);
        return true;
      }
      sendJson(res, 405, { ok: false, error: '只支持 GET 或 POST' });
      return true;
    }

    if (p.startsWith('/api/harness/presets/')) {
      if (!harnessRuntime || typeof harnessRuntime.deletePreset !== 'function') {
        sendJson(res, 503, { ok: false, error: '原生 Harness 运行态未挂载 Preset 系统' });
        return true;
      }
      const id = decodeURIComponent(p.slice('/api/harness/presets/'.length).replace(/\/+$/, ''));
      if (!id) {
        sendJson(res, 400, { ok: false, error: '缺少 presetId' });
        return true;
      }
      if (method === 'GET' || method === 'HEAD') {
        const one = typeof harnessRuntime.getPreset === 'function' ? harnessRuntime.getPreset(id) : null;
        if (!one) {
          sendJson(res, 404, { ok: false, error: '未找到 Preset: ' + id });
          return true;
        }
        sendJson(res, 200, { ok: true, preset: one });
        return true;
      }
      if (method === 'DELETE') {
        if (readonlyEnabled()) {
          sendJson(res, 403, { ok: false, status: 'rejected', code: 'SOUL_READONLY', error: '只读模式禁止删除 Preset' });
          return true;
        }
        const r = harnessRuntime.deletePreset(id);
        const code = r && r.ok !== false ? 200 : (r?.code === 'NOT_FOUND' ? 404 : 400);
        sendJson(res, code, r);
        return true;
      }
      sendJson(res, 405, { ok: false, error: '只支持 GET 或 DELETE' });
      return true;
    }

    if (p === '/api/harness/session/preset') {
      if (!harnessRuntime || typeof harnessRuntime.getSessionPreset !== 'function') {
        sendJson(res, 503, { ok: false, error: '原生 Harness 运行态未挂载 Preset 系统' });
        return true;
      }
      if (method === 'GET' || method === 'HEAD') {
        let sid = '';
        try {
          const u = new URL((req && req.url) || p, 'http://127.0.0.1');
          sid = String(u.searchParams.get('sessionId') || '').trim();
        } catch {}
        sendJson(res, 200, harnessRuntime.getSessionPreset(sid));
        return true;
      }
      if (method === 'POST') {
        if (readonlyEnabled()) {
          sendJson(res, 403, { ok: false, status: 'rejected', code: 'SOUL_READONLY', error: '只读模式禁止修改会话 Preset' });
          return true;
        }
        const body = await readJsonBody(req);
        const sid = String(body.sessionId || '').trim();
        if (!sid) {
          sendJson(res, 400, { ok: false, error: '缺少 sessionId' });
          return true;
        }
        const r = harnessRuntime.setSessionPreset(sid, {
          ...(body.presetId !== undefined ? { presetId: body.presetId } : {}),
          ...(body.ptcEnabled !== undefined ? { ptcEnabled: body.ptcEnabled } : {}),
        });
        sendJson(res, r && r.ok !== false ? 200 : 400, r);
        return true;
      }
      sendJson(res, 405, { ok: false, error: '只支持 GET 或 POST' });
      return true;
    }

    if (p === '/api/harness/focus') {
      if (!isLoopbackRequest(req)) {
        sendJson(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: 'FocusState 接口仅允许本机回环访问' });
        return true;
      }
      if (!harnessRuntime || typeof harnessRuntime.getFocusState !== 'function') {
        sendJson(res, 503, { ok: false, error: '原生 Harness 运行态未挂载 FocusState' });
        return true;
      }
      if (method === 'GET' || method === 'HEAD') {
        let sid = '';
        try {
          const u = new URL((req && req.url) || p, 'http://127.0.0.1');
          sid = String(u.searchParams.get('sessionId') || '').trim();
        } catch {}
        if (!sid) {
          sendJson(res, 400, { ok: false, error: '缺少 sessionId' });
          return true;
        }
        if (!isValidSessionId(sid)) {
          sendJson(res, 400, { ok: false, code: 'INVALID_SESSION_ID', error: '非法的 sessionId（禁止路径穿越与特殊字符）' });
          return true;
        }
        sendJson(res, 200, harnessRuntime.getFocusState(sid));
        return true;
      }
      if (method === 'POST') {
        if (readonlyEnabled()) {
          sendJson(res, 403, { ok: false, status: 'rejected', code: 'SOUL_READONLY', error: '只读模式禁止修改 FocusState' });
          return true;
        }
        const body = await readJsonBody(req);
        const sid = typeof body.sessionId === 'string' ? body.sessionId.trim() : '';
        if (!sid) {
          sendJson(res, 400, { ok: false, error: '缺少 sessionId' });
          return true;
        }
        if (!isValidSessionId(sid)) {
          sendJson(res, 400, { ok: false, code: 'INVALID_SESSION_ID', error: '非法的 sessionId（禁止路径穿越与特殊字符）' });
          return true;
        }
        const r = harnessRuntime.updateFocusState(sid, body);
        sendJson(res, r && r.ok !== false ? 200 : 400, r);
        return true;
      }
      sendJson(res, 405, { ok: false, error: '只支持 GET 或 POST' });
      return true;
    }

    if (p === '/api/harness/focus/pin') {
      if (!isLoopbackRequest(req)) {
        sendJson(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: 'FocusState 置顶接口仅允许本机回环访问' });
        return true;
      }
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, error: '只支持 POST' });
        return true;
      }
      if (readonlyEnabled()) {
        sendJson(res, 403, { ok: false, status: 'rejected', code: 'SOUL_READONLY', error: '只读模式禁止置顶 FocusState 项' });
        return true;
      }
      if (!harnessRuntime || typeof harnessRuntime.pinFocusItem !== 'function') {
        sendJson(res, 503, { ok: false, error: '原生 Harness 运行态未挂载 FocusState' });
        return true;
      }
      const body = await readJsonBody(req);
      const sid = typeof body.sessionId === 'string' ? body.sessionId.trim() : '';
      if (!sid) {
        sendJson(res, 400, { ok: false, error: '缺少 sessionId' });
        return true;
      }
      if (!isValidSessionId(sid)) {
        sendJson(res, 400, { ok: false, code: 'INVALID_SESSION_ID', error: '非法的 sessionId（禁止路径穿越与特殊字符）' });
        return true;
      }
      const r = harnessRuntime.pinFocusItem(sid, body);
      const code = r && r.ok !== false ? 200 : (r?.code === 'NOT_FOUND' ? 404 : 400);
      sendJson(res, code, r);
      return true;
    }

    if (p.startsWith('/api/harness/focus/pin/')) {
      if (!isLoopbackRequest(req)) {
        sendJson(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: 'FocusState 取消置顶接口仅允许本机回环访问' });
        return true;
      }
      if (method !== 'DELETE') {
        sendJson(res, 405, { ok: false, error: '只支持 DELETE' });
        return true;
      }
      if (readonlyEnabled()) {
        sendJson(res, 403, { ok: false, status: 'rejected', code: 'SOUL_READONLY', error: '只读模式禁止取消置顶 FocusState 项' });
        return true;
      }
      if (!harnessRuntime || typeof harnessRuntime.unpinFocusItem !== 'function') {
        sendJson(res, 503, { ok: false, error: '原生 Harness 运行态未挂载 FocusState' });
        return true;
      }
      const pinId = decodeURIComponent(p.slice('/api/harness/focus/pin/'.length).replace(/\/+$/, ''));
      if (!pinId) {
        sendJson(res, 400, { ok: false, error: '缺少 pinId' });
        return true;
      }
      let sid = '';
      try {
        const u = new URL((req && req.url) || p, 'http://127.0.0.1');
        sid = String(u.searchParams.get('sessionId') || '').trim();
      } catch {}
      if (!sid) {
        const body = await readJsonBody(req).catch(() => ({}));
        sid = typeof (body && body.sessionId) === 'string' ? body.sessionId.trim() : '';
      }
      if (!sid) {
        sendJson(res, 400, { ok: false, error: '缺少 sessionId' });
        return true;
      }
      if (!isValidSessionId(sid)) {
        sendJson(res, 400, { ok: false, code: 'INVALID_SESSION_ID', error: '非法的 sessionId（禁止路径穿越与特殊字符）' });
        return true;
      }
      const r = harnessRuntime.unpinFocusItem(sid, pinId);
      const code = r && r.ok !== false ? 200 : (r?.code === 'NOT_FOUND' ? 404 : 400);
      sendJson(res, code, r);
      return true;
    }

    if (p === '/api/harness/manifests') {
      if (!isLoopbackRequest(req)) {
        sendJson(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: 'CompileManifest 接口仅允许本机回环访问' });
        return true;
      }
      if (method !== 'GET' && method !== 'HEAD') {
        sendJson(res, 405, { ok: false, error: '只支持 GET' });
        return true;
      }
      if (!harnessRuntime || typeof harnessRuntime.listCompileManifests !== 'function') {
        sendJson(res, 503, { ok: false, error: '原生 Harness 运行态未挂载 CompileManifest' });
        return true;
      }
      let sid = '';
      let limit = 20;
      try {
        const u = new URL((req && req.url) || p, 'http://127.0.0.1');
        sid = String(u.searchParams.get('sessionId') || '').trim();
        const rawLimit = Number(u.searchParams.get('limit'));
        if (Number.isFinite(rawLimit) && rawLimit > 0) limit = Math.min(100, Math.floor(rawLimit));
      } catch {}
      if (!sid) {
        sendJson(res, 400, { ok: false, error: '缺少 sessionId' });
        return true;
      }
      if (!isValidSessionId(sid)) {
        sendJson(res, 400, { ok: false, code: 'INVALID_SESSION_ID', error: '非法的 sessionId（禁止路径穿越与特殊字符）' });
        return true;
      }
      sendJson(res, 200, harnessRuntime.listCompileManifests(sid, { limit }));
      return true;
    }

    if (p === '/api/harness/mcp-servers') {
      if (!mcpHub) {
        sendJson(res, 503, { ok: false, error: 'MCP Client Hub 未挂载' });
        return true;
      }
      if (method === 'GET' || method === 'HEAD') {
        sendJson(res, 200, { ok: true, ...mcpHub.view() });
        return true;
      }
      if (method === 'POST') {
        const body = await readJsonBody(req);
        const added = mcpHub.addServer(body);
        let conn = null;
        if (body.connect !== false) {
          conn = await mcpHub.connect(added.id || body.id);
        }
        sendJson(res, 200, { ok: true, server: added, connect: conn, hub: mcpHub.view() });
        return true;
      }
      sendJson(res, 405, { ok: false, error: '只支持 GET 或 POST' });
      return true;
    }

    if (p.startsWith('/api/harness/mcp-servers/')) {
      if (!mcpHub) {
        sendJson(res, 503, { ok: false, error: 'MCP Client Hub 未挂载' });
        return true;
      }
      const rest = p.slice('/api/harness/mcp-servers/'.length);
      const parts = rest.split('/').filter(Boolean);
      const id = decodeURIComponent(parts[0] || '');
      if (!id) {
        sendJson(res, 400, { ok: false, error: '缺少 serverId' });
        return true;
      }
      if (parts.length === 1 && method === 'DELETE') {
        const r = await mcpHub.removeServer(id);
        sendJson(res, 200, { ok: true, removed: r, hub: mcpHub.view() });
        return true;
      }
      if (parts.length === 2 && method === 'POST') {
        const action = parts[1];
        if (action === 'reconnect' || action === 'connect') {
          const r = action === 'reconnect' ? await mcpHub.reconnect(id) : await mcpHub.connect(id);
          sendJson(res, r && r.ok !== false ? 200 : 502, { ...r, hub: mcpHub.view() });
          return true;
        }
        if (action === 'disconnect') {
          const r = await mcpHub.disconnect(id);
          sendJson(res, 200, { ok: true, result: r, hub: mcpHub.view() });
          return true;
        }
      }
    }

    sendJson(res, 404, { ok: false, error: '未知 Harness 路由: ' + p });
    return true;
  } catch (e) {
    sendJson(res, 400, { ok: false, error: String((e && e.message) || e).slice(0, 300) });
    return true;
  }
}
