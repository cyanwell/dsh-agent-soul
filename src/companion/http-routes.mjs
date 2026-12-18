/**
 * AgentSoul v4.3.2 — Companion Native Adapter: Self-Contained HTTP Router
 *
 * 暴露端点（供 src/web/server.mjs 以 3 行挂载，零耦合、零副作用）：
 * - GET    /api/companion/presets
 * - GET    /api/companion/selfs
 * - GET    /api/companion/scene
 * - POST   /api/companion/scene
 * - POST   /api/companion/scene/stop
 * - POST   /api/companion/scene/resume
 * - GET    /api/companion/preferences
 * - POST   /api/companion/preferences
 * - PUT    /api/companion/preferences
 * - DELETE /api/companion/preferences
 * - POST   /api/companion/assemble
 *
 * 安全铁律：
 * - 所有涉及用户/角色/场景/偏好/Prompt 的路由均先经服务端认证身份解析；
 * - 缺失、空白、未认证或越权作用域一律 fail-closed 返回 403/401，绝不回落至 OWNER_VIEWER；
 * - 绝不信任未认证请求体中的 userId 来冒充身份。
 */

import { createDefaultSelfRegistry } from './self-registry.mjs';
import { ScopedMemoryStore } from './scoped-memory.mjs';
import { SceneStateMachine } from './scene-state.mjs';
import { assembleCompanionPrompt } from './prompt-assembler.mjs';
import {
  ZHIXIN_PROVIDER_PRESET,
  ZHIXIN_PROVIDER_PRESETS,
  resolveCompanionRuntimeConfig,
} from './zhixin-model-preset.mjs';

const COMPANION_PREFIX = '/api/companion/';

export function isCompanionRoutePath(pathname) {
  const p = String(pathname || '');
  return p === '/api/companion' || p.startsWith(COMPANION_PREFIX);
}

function defaultJson(res, statusCode, payload) {
  const body = JSON.stringify(payload);
  res.writeHead(statusCode, {
    'content-type': 'application/json; charset=utf-8',
    'cache-control': 'no-store',
  });
  res.end(body);
}

async function defaultReadBody(req, maxBytes = 1024 * 1024) {
  if (req && req.body !== undefined && req.body !== null) {
    if (typeof req.body === 'object') return req.body;
    if (typeof req.body === 'string') {
      try { return JSON.parse(req.body); } catch { return null; }
    }
  }
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on('data', (chunk) => {
      total += chunk.length;
      if (total > maxBytes) {
        reject(new Error('PAYLOAD_TOO_LARGE'));
        return;
      }
      chunks.push(chunk);
    });
    req.on('end', () => {
      if (chunks.length === 0) {
        resolve({});
        return;
      }
      const raw = Buffer.concat(chunks).toString('utf8').trim();
      if (!raw) {
        resolve({});
        return;
      }
      try {
        resolve(JSON.parse(raw));
      } catch {
        resolve(null);
      }
    });
    req.on('error', reject);
  });
}

function parseUrl(req, url) {
  if (url && typeof url.pathname === 'string') return url;
  return new URL(String(req?.url || '/'), 'http://127.0.0.1');
}

function isNonEmptyString(v) {
  return typeof v === 'string' && v.trim().length > 0;
}

/**
 * 服务端身份解析：严禁无认证回落到 OWNER_VIEWER。
 */
async function resolveAuthenticatedUser(req, deps) {
  if (typeof deps.authenticateRequest === 'function') {
    const res = await deps.authenticateRequest(req);
    if (!res || res.verified !== true || !isNonEmptyString(res.userId || res.authUserId)) {
      return { ok: false, status: 'access_denied', code: 'UNAUTHORIZED_SCOPE' };
    }
    const uid = String(res.userId || res.authUserId).trim();
    return { ok: true, userId: uid, verified: true };
  }

  if (req && req.companionAuth && req.companionAuth.verified === true) {
    const raw = req.companionAuth.userId || req.companionAuth.authUserId;
    if (isNonEmptyString(raw)) {
      return { ok: true, userId: raw.trim(), verified: true };
    }
  }

  return { ok: false, status: 'access_denied', code: 'UNAUTHORIZED_SCOPE' };
}

function buildVerifiedScope(authUser, requestedPersonaId, requestedUserId = null) {
  if (!authUser || !authUser.ok) {
    return { ok: false, status: 'access_denied', code: 'UNAUTHORIZED_SCOPE' };
  }
  if (requestedUserId !== null && requestedUserId !== undefined && String(requestedUserId).trim() !== '') {
    if (String(requestedUserId).trim() !== authUser.userId) {
      return { ok: false, status: 'access_denied', code: 'UNAUTHORIZED_SCOPE' };
    }
  }
  if (!isNonEmptyString(requestedPersonaId)) {
    return { ok: false, status: 'access_denied', code: 'SCOPE_REQUIRED' };
  }
  return {
    ok: true,
    scope: {
      userId: authUser.userId,
      authUserId: authUser.userId,
      personaId: requestedPersonaId.trim(),
      verified: true,
    },
  };
}

/**
 * 创建自包含 Companion HTTP 路由器。
 * @param {object} [deps]
 */
export function createCompanionRouter(deps = {}) {
  const selfRegistry = deps.selfRegistry || createDefaultSelfRegistry();
  const scopedMemory = deps.scopedMemory || new ScopedMemoryStore(selfRegistry, { dbPath: deps.dbPath || null });
  const sceneMachine = deps.sceneMachine || new SceneStateMachine(selfRegistry, { dbPath: deps.dbPath || null });
  const json = typeof deps.json === 'function' ? deps.json : defaultJson;
  const readBody = typeof deps.readBody === 'function' ? deps.readBody : defaultReadBody;
  const getConfig = typeof deps.getConfig === 'function'
    ? deps.getConfig
    : () => deps.config || null;
  const allowFaultInjection = Boolean(deps.allowFaultInjection);

  async function handle(req, res, incomingUrl = null) {
    const url = parseUrl(req, incomingUrl);
    const p = url.pathname;
    if (!isCompanionRoutePath(p)) return false;

    const method = String(req.method || 'GET').toUpperCase();

    // 1) GET /api/companion/presets（只读静态模型预设，不含任何用户数据）
    if (p === '/api/companion/presets') {
      if (method !== 'GET' && method !== 'HEAD') {
        json(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED' });
        return true;
      }
      const runtime = resolveCompanionRuntimeConfig(getConfig());
      json(res, 200, {
        ok: true,
        companionMode: runtime,
        defaultPreset: ZHIXIN_PROVIDER_PRESET,
        presets: ZHIXIN_PROVIDER_PRESETS,
      });
      return true;
    }

    // 其余所有路由均必须先过服务端认证
    const authUser = await resolveAuthenticatedUser(req, deps);
    if (!authUser.ok) {
      json(res, 403, {
        ok: false,
        status: 'access_denied',
        code: authUser.code,
      });
      return true;
    }

    // 2) GET /api/companion/selfs
    if (p === '/api/companion/selfs') {
      if (method !== 'GET') {
        json(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED' });
        return true;
      }
      const listRes = selfRegistry.listAuthorizedPersonas(authUser.userId, { verified: true });
      json(res, listRes.ok ? 200 : 403, listRes);
      return true;
    }

    const parseJsonBodySafe = async () => {
      try {
        const body = await readBody(req);
        if (body === null || typeof body !== 'object' || Array.isArray(body)) {
          json(res, 400, { ok: false, code: 'INVALID_JSON_BODY' });
          return null;
        }
        return body;
      } catch (err) {
        const code = err?.message === 'PAYLOAD_TOO_LARGE' ? 'PAYLOAD_TOO_LARGE' : 'INVALID_JSON_BODY';
        json(res, code === 'PAYLOAD_TOO_LARGE' ? 413 : 400, { ok: false, code });
        return null;
      }
    };

    // 3) GET / POST /api/companion/scene
    if (p === '/api/companion/scene') {
      if (method === 'GET') {
        const personaId = url.searchParams.get('personaId');
        const sceneId = url.searchParams.get('sceneId');
        const reqUser = url.searchParams.get('userId');
        const scopeRes = buildVerifiedScope(authUser, personaId, reqUser);
        if (!scopeRes.ok) {
          json(res, 403, scopeRes);
          return true;
        }
        const stateRes = sceneMachine.getSceneState(scopeRes.scope, sceneId);
        json(res, stateRes.status === 'access_denied' ? 403 : 200, stateRes);
        return true;
      }

      if (method === 'POST') {
        const body = await parseJsonBodySafe();
        if (!body) return true;
        const scopeRes = buildVerifiedScope(authUser, body.personaId, body.userId);
        if (!scopeRes.ok) {
          json(res, 403, scopeRes);
          return true;
        }
        if (body.action === 'init') {
          const r = sceneMachine.initScene(scopeRes.scope, body.sceneId, body.init || {});
          json(res, r.status === 'access_denied' ? 403 : 200, r);
          return true;
        }
        if (body.action === 'sync') {
          const r = sceneMachine.applyRemoteSyncEvent(scopeRes.scope, body.sceneId, body.event || {});
          json(res, r.status === 'access_denied' ? 403 : 200, r);
          return true;
        }
        if (body.action === 'reconnect') {
          const r = sceneMachine.handleReconnect(scopeRes.scope, body.sceneId, body.reconnect || {});
          json(res, r.status === 'access_denied' ? 403 : 200, r);
          return true;
        }
        const evalRes = sceneMachine.evaluateTurn(scopeRes.scope, body.sceneId, body.input || body);
        json(res, evalRes.status === 'access_denied' ? 403 : 200, evalRes);
        return true;
      }

      json(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED' });
      return true;
    }

    // 4) POST /api/companion/scene/stop
    if (p === '/api/companion/scene/stop') {
      if (method !== 'POST') {
        json(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED' });
        return true;
      }
      const body = await parseJsonBodySafe();
      if (!body) return true;
      const scopeRes = buildVerifiedScope(authUser, body.personaId, body.userId);
      if (!scopeRes.ok) {
        json(res, 403, scopeRes);
        return true;
      }
      const r = sceneMachine.stopScene(scopeRes.scope, body.sceneId, {
        outOfCharacter: body.outOfCharacter === true,
        userText: body.userText || '',
      });
      json(res, r.status === 'access_denied' ? 403 : 200, r);
      return true;
    }

    // 5) POST /api/companion/scene/resume
    if (p === '/api/companion/scene/resume') {
      if (method !== 'POST') {
        json(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED' });
        return true;
      }
      const body = await parseJsonBodySafe();
      if (!body) return true;
      const scopeRes = buildVerifiedScope(authUser, body.personaId, body.userId);
      if (!scopeRes.ok) {
        json(res, 403, scopeRes);
        return true;
      }
      const r = sceneMachine.resumeScene(scopeRes.scope, body.sceneId, {
        resumeFromVersion: body.resumeFromVersion,
        requestedAction: body.requestedAction,
        userText: body.userText || '',
        characterWillingActions: body.characterWillingActions,
      });
      const status = r.status === 'access_denied' ? 403 : (r.ok ? 200 : 409);
      json(res, status, r);
      return true;
    }

    // 6) GET / POST / PUT / DELETE /api/companion/preferences
    if (p === '/api/companion/preferences') {
      if (method === 'GET') {
        const personaId = url.searchParams.get('personaId');
        const reqUser = url.searchParams.get('userId');
        const scopeRes = buildVerifiedScope(authUser, personaId, reqUser);
        if (!scopeRes.ok) {
          json(res, 403, scopeRes);
          return true;
        }
        const r = scopedMemory.getActivePreferences(scopeRes.scope);
        json(res, r.status === 'access_denied' ? 403 : 200, r);
        return true;
      }

      if (method === 'POST' || method === 'PUT') {
        const body = await parseJsonBodySafe();
        if (!body) return true;
        const scopeRes = buildVerifiedScope(authUser, body.personaId, body.userId);
        if (!scopeRes.ok) {
          json(res, 403, scopeRes);
          return true;
        }
        if (body.retryDelete === true) {
          const r = scopedMemory.retryPendingDelete(scopeRes.scope, body.key, {
            injectFailure: allowFaultInjection && body.injectFailure === true,
          });
          const status = r.status === 'access_denied' ? 403 : (r.ok ? 200 : 500);
          json(res, status, r);
          return true;
        }
        const r = scopedMemory.setPreference(scopeRes.scope, body.key, body.value, {
          injectFailure: allowFaultInjection && body.injectFailure === true,
        });
        const status = r.status === 'access_denied' ? 403 : (r.ok ? 200 : (r.code === 'INVALID_PREFERENCE_INPUT' ? 400 : 500));
        json(res, status, r);
        return true;
      }

      if (method === 'DELETE') {
        const body = await parseJsonBodySafe();
        if (!body) return true;
        const personaId = body.personaId || url.searchParams.get('personaId');
        const key = body.key || url.searchParams.get('key');
        const reqUser = body.userId || url.searchParams.get('userId');
        const scopeRes = buildVerifiedScope(authUser, personaId, reqUser);
        if (!scopeRes.ok) {
          json(res, 403, scopeRes);
          return true;
        }
        const r = scopedMemory.deletePreference(scopeRes.scope, key, {
          injectFailure: allowFaultInjection && body.injectFailure === true,
        });
        const status = r.status === 'access_denied' ? 403 : (r.ok ? 200 : (r.code === 'INVALID_PREFERENCE_KEY' ? 400 : 500));
        json(res, status, r);
        return true;
      }

      json(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED' });
      return true;
    }

    // 7) POST /api/companion/assemble
    if (p === '/api/companion/assemble') {
      if (method !== 'POST') {
        json(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED' });
        return true;
      }
      const body = await parseJsonBodySafe();
      if (!body) return true;
      const scopeRes = buildVerifiedScope(authUser, body.personaId, body.userId);
      if (!scopeRes.ok) {
        json(res, 403, scopeRes);
        return true;
      }
      const resAssemble = assembleCompanionPrompt({
        scope: scopeRes.scope,
        sceneId: body.sceneId || 'default_scene',
        selfRegistry,
        scopedMemory,
        sceneMachine,
        echoQuery: body.echoQuery || '',
        echoLimit: body.echoLimit || 5,
        memoryWriteReceipt: body.memoryWriteReceipt || null,
        visibleFacts: body.visibleFacts || '',
        userText: body.userText || '',
        rawContext: body.rawContext || null,
      });
      json(res, resAssemble.status === 'access_denied' ? 403 : 200, resAssemble);
      return true;
    }

    json(res, 404, { ok: false, code: 'COMPANION_ROUTE_NOT_FOUND' });
    return true;
  }

  return {
    selfRegistry,
    scopedMemory,
    sceneMachine,
    isCompanionRoute: isCompanionRoutePath,
    handle,
    close() {
      scopedMemory.close();
      sceneMachine.close();
    },
  };
}
