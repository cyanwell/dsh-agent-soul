// src/companion/http.mjs —— /api/companion/* 路由（独立常驻桌宠状态、独立轻量人格、偏好管理、Phase 1 双脑/委派控制与语音识别）
//
// ★ 鉴权与只读闸由外层/web/server.mjs 统一判过（判据在 src/web/auth.mjs 与 src/security/write-manifest.mjs）：
//   · GET  /api/companion/state                   只读状态（生效偏好、人格摘要、心情快照、动作/档位清单、ASR 能力探测、双脑与后台委派状态）
//   · GET  /api/companion/persona                 只读获取桌宠独立人格文本（默认 custom，不沿用主会话）
//   · POST /api/companion/persona                 保存桌宠独立人格文本并可选切换 personaMode（需 token，只读模式拒绝）
//   · POST /api/companion/config                  保存桌宠偏好至 <dataDir>/companion-prefs.json（支持可选 DPAPI 加密保存 asrApiKey）
//   · POST /api/companion/asr                     接收 16kHz 单声道 WAV 音频并返回可插拔语音识别文本（需 token）
//   · GET  /api/companion/delegation/status       只读查询双脑模式与固定后台工作会话任务队列状态
//   · POST /api/companion/brain-mode              切换 route_a/route_b 与附身绑定会话，并同步防自扰仲裁（需 token，只读模式拒绝）
//   · POST /api/companion/delegation/abort        中止后台固定工作会话运行任务（需 token，只读模式拒绝）
//   · POST /api/companion/delegation/replace      覆写替换后台固定工作会话排队任务（需 token，只读模式拒绝）
//   · POST /api/companion/delegation/close-modal  关闭任务接管弹窗，落 0-LLM 事件帧并解除弹窗抑制（需 token，只读模式拒绝）
//   · GET  /api/companion/grant-read-paths        查询指定会话的外部只读白名单（需 header-only token）
//   · POST /api/companion/grant-read-paths        向指定会话授予外部文件/目录只读白名单（需 header-only token，只读模式拒绝）

import {
  COMPANION_DESKTOP_PACES,
  COMPANION_LENGTH_PRESETS,
  COMPANION_PERSONA_MODES,
  COMPANION_TOOL_POLICIES,
  COMPANION_WATCH_LLM_MODES,
  DEFAULT_MINIMAL_COMPANION_PERSONA,
  loadCompanionPrefs,
  readCompanionPersona,
  resolveCompanionDataDir,
  saveCompanionPrefs,
  writeCompanionPersona,
} from './profile.mjs';
import {
  COMPANION_ASR_ENGINES,
  COMPANION_ASR_MAX_BYTES,
  detectAsrCapabilities,
  saveAsrApiKey,
  transcribeCompanionAudio,
} from './asr.mjs';
import {
  ensureGlobalDesktopContextWatcher,
  getGlobalDesktopContextWatcher,
  getGlobalSessionWatcher,
} from './session-watcher.mjs';
import { COMPANION_ACTIONS } from './reply-parser.mjs';
import { createCompanionMood } from './mood-lite.mjs';
import { configureGlobalCompanionBus } from './bus.mjs';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import { configureGlobalGrantedReadPathRegistry } from '../security/granted-read-paths.mjs';

const BODY_LIMIT = 64 * 1024;
const fallbackBrainModeByDir = new Map();

function defaultDelegationStatus() {
  return {
    ok: true,
    available: false,
    workerSid: null,
    modalExpanded: false,
    runningTask: null,
    queuedTask: null,
    recentTasks: [],
    closedTasksSinceCompact: 0,
    queueLimit: 2,
  };
}

function parseBrainModeStrict(raw) {
  if (typeof raw !== 'string') return null;
  const s = raw.trim().toLowerCase();
  if (s === 'route_a' || s === 'route_b') return s;
  return null;
}

function normalizeBoundSessionIdStrict(raw) {
  if (raw === null || raw === '') return { ok: true, value: null };
  if (typeof raw === 'string') {
    const trimmed = raw.trim();
    return { ok: true, value: trimmed || null };
  }
  return { ok: false, value: null };
}

function resolveBrainModeState(config, prefs) {
  if (prefs && (prefs.brainMode === 'route_a' || prefs.brainMode === 'route_b')) {
    const bsid = typeof prefs.boundSessionId === 'string' && prefs.boundSessionId.trim()
      ? prefs.boundSessionId.trim()
      : null;
    return { brainMode: prefs.brainMode, boundSessionId: bsid };
  }
  const dataDir = resolveCompanionDataDir(config);
  const fb = fallbackBrainModeByDir.get(dataDir);
  if (fb) return { brainMode: fb.brainMode, boundSessionId: fb.boundSessionId };
  return { brainMode: 'route_a', boundSessionId: null };
}

async function resolveDelegationWorker({ delegationWorker, config, store, harnessRuntime, watcher, grantedReadPaths }) {
  if (delegationWorker && typeof delegationWorker === 'object') {
    return delegationWorker;
  }
  try {
    const mod = await import('./delegation-worker.mjs');
    if (mod && typeof mod.configureGlobalDelegationWorker === 'function') {
      return mod.configureGlobalDelegationWorker({
        config,
        store,
        harnessRuntime,
        watcher,
        ...(grantedReadPaths ? { grantedReadPaths } : {}),
      });
    }
    if (mod && typeof mod.getGlobalDelegationWorker === 'function') {
      return mod.getGlobalDelegationWorker();
    }
  } catch {
    // 并行构建或隔离单测尚未挂载 delegation-worker.mjs 时优雅降级
  }
  return null;
}

async function readWorkerStatusSafe(worker) {
  if (!worker || typeof worker.getStatus !== 'function') {
    return defaultDelegationStatus();
  }
  const raw = await Promise.resolve(worker.getStatus());
  if (raw && typeof raw === 'object') {
    return { ok: true, ...raw };
  }
  return defaultDelegationStatus();
}

function syncWatcherFromWorkerStatus(watcher, workerStatus, extra = {}) {
  if (!watcher || typeof watcher.setCompanionFocusArbitration !== 'function') return null;
  const patch = { ...extra };
  if (workerStatus && typeof workerStatus === 'object') {
    if (patch.workerSessionId === undefined && workerStatus.workerSid !== undefined) {
      patch.workerSessionId = workerStatus.workerSid || null;
    }
    if (patch.workerModalExpanded === undefined && workerStatus.modalExpanded !== undefined) {
      patch.workerModalExpanded = Boolean(workerStatus.modalExpanded);
    }
    if (patch.workerRunning === undefined) {
      patch.workerRunning = Boolean(workerStatus.runningTask);
    }
  }
  return watcher.setCompanionFocusArbitration(patch);
}

function pushDelegationStatusSse(watcher, config, workerStatus, overrides = {}) {
  if (!watcher || typeof watcher.broadcastDelegationStatus !== 'function') return;
  try {
    const prefs = loadCompanionPrefs(config);
    const { brainMode, boundSessionId } = resolveBrainModeState(config, prefs);
    const payload = {
      ...(workerStatus && typeof workerStatus === 'object' ? workerStatus : defaultDelegationStatus()),
      ok: true,
      brainMode,
      boundSessionId,
      ...overrides,
    };
    watcher.broadcastDelegationStatus(payload);
  } catch { /* SSE 推送失败绝不影响主响应 */ }
}

export function isCompanionPath(p) {
  const s = String(p || '');
  return s === '/api/companion' || s.startsWith('/api/companion/');
}

function sendJson(res, status, obj, head = false) {
  if (!res || res.writableEnded) return true;
  const body = JSON.stringify(obj);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  res.end(head ? undefined : body);
  return true;
}

function readJsonBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    let over = false;
    req.on('data', (c) => {
      if (over) return;
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(String(c));
      total += buf.length;
      if (total > BODY_LIMIT) {
        over = true;
        const err = new Error('请求体超过 64 KB 上限');
        err.status = 413;
        reject(err);
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      if (over) return;
      const raw = Buffer.concat(chunks).toString('utf8').trim();
      if (!raw) return resolve({});
      try {
        const parsed = JSON.parse(raw);
        if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) return resolve(parsed);
        const err = new Error('请求体必须是 JSON 对象');
        err.status = 400;
        reject(err);
      } catch {
        const err = new Error('JSON 解析失败');
        err.status = 400;
        reject(err);
      }
    });
    req.on('error', reject);
  });
}

function readRawBody(req, maxBytes) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    let over = false;
    req.on('data', (c) => {
      if (over) return;
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(c);
      total += buf.length;
      if (total > maxBytes) {
        over = true;
        const err = new Error(`请求体超过 ${(maxBytes / (1024 * 1024)).toFixed(1)} MB 上限`);
        err.status = 413;
        reject(err);
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      if (!over) resolve(Buffer.concat(chunks));
    });
    req.on('error', reject);
  });
}

export async function handleCompanionHttp(
  req,
  res,
  pathname,
  {
    config = {},
    llm = null,
    store = null,
    loop = null,
    control = null,
    url = null,
    harnessRuntime = null,
    delegationWorker = null,
    watcher = null,
    companionBus = null,
    grantedReadPaths = null,
  } = {}
) {
  const p = String(pathname || '');
  if (!isCompanionPath(p)) return false;

  const resolveGrantedRegistry = () => {
    if (grantedReadPaths && typeof grantedReadPaths.grant === 'function') {
      return grantedReadPaths;
    }
    const dataDir = resolveCompanionDataDir(config);
    return configureGlobalGrantedReadPathRegistry(
      dataDir ? { sensitiveDirs: [dataDir] } : {}
    );
  };

  // The runtime owns watcher lifecycle. Merely inspecting health or
  // preferences must not start media probes, OS subprocesses or host polls.
  const activeWatcher = watcher || getGlobalSessionWatcher();
  const resolveActiveBus = async () => {
    if (companionBus && typeof companionBus.status === 'function') return companionBus;
    const worker = await resolveDelegationWorker({
      delegationWorker,
      config,
      store,
      harnessRuntime,
      watcher: activeWatcher,
      grantedReadPaths: resolveGrantedRegistry(),
    });
    return configureGlobalCompanionBus({
      config,
      store,
      loop,
      harnessRuntime,
      watcher: activeWatcher,
      delegationWorker: worker,
    });
  };
  const method = String((req && req.method) || 'GET').toUpperCase();
  const isHead = method === 'HEAD';
  const queryUrl = url || (() => {
    try { return new URL(String((req && req.url) || p), 'http://127.0.0.1'); } catch { return null; }
  })();

  try {
    if (p === '/api/companion' || p === '/api/companion/state') {
      if (method !== 'GET' && !isHead) {
        return sendJson(res, 405, { ok: false, error: '只支持 GET' });
      }
      const prefs = loadCompanionPrefs(config);
      const { brainMode, boundSessionId } = resolveBrainModeState(config, prefs);
      const persona = readCompanionPersona(config);
      const mood = createCompanionMood({ dataDir: resolveCompanionDataDir(config) }).snapshot();
      const asrCapabilities = detectAsrCapabilities(config, prefs.asr || {});
      const watchSnapshot = activeWatcher.computeSnapshot();
      const deskWatcher = getGlobalDesktopContextWatcher();
      const desktopSnapshot = deskWatcher ? deskWatcher.computeContextSnapshot() : null;
      const worker = await resolveDelegationWorker({
        delegationWorker,
        config,
        store,
        harnessRuntime,
        watcher: activeWatcher,
        grantedReadPaths: resolveGrantedRegistry(),
      });
      const delegation = await readWorkerStatusSafe(worker);
      const activeBus = await resolveActiveBus();
      const busStatus = activeBus && typeof activeBus.status === 'function' ? activeBus.status() : null;
      return sendJson(res, 200, {
        ok: true,
        brainMode,
        boundSessionId,
        delegation,
        bus: busStatus,
        prefs,
        asrCapabilities,
        watchSnapshot,
        desktopSnapshot,
        persona: {
          mode: persona.mode,
          fileName: persona.fileName,
          hasCustom: persona.hasCustom,
          chars: persona.chars,
          maxChars: persona.maxChars,
          updatedAt: persona.updatedAt,
        },
        mood,
        catalog: {
          personaModes: COMPANION_PERSONA_MODES,
          lengthPresets: Object.values(COMPANION_LENGTH_PRESETS),
          toolPolicies: COMPANION_TOOL_POLICIES,
          actions: COMPANION_ACTIONS,
          asrEngines: COMPANION_ASR_ENGINES,
          watchLlmModes: COMPANION_WATCH_LLM_MODES,
          desktopPaces: COMPANION_DESKTOP_PACES,
        },
      }, isHead);
    }

    if (p === '/api/companion/persona') {
      if (method === 'GET' || isHead) {
        const persona = readCompanionPersona(config);
        return sendJson(res, 200, {
          ok: true,
          ...persona,
          defaultFallback: DEFAULT_MINIMAL_COMPANION_PERSONA,
        }, isHead);
      }
      if (method === 'POST') {
        if (readonlyEnabled()) {
          return sendJson(res, 403, {
            ok: false,
            status: 'rejected',
            reason: 'UNAVAILABLE',
            code: 'SOUL_READONLY',
            error: '只读模式禁止修改桌宠人格设定',
          });
        }
        const body = await readJsonBody(req);
        const text = body.text !== undefined ? body.text : (body.personaText !== undefined ? body.personaText : '');
        const persona = writeCompanionPersona(config, text, {
          ...(body.personaMode !== undefined ? { personaMode: body.personaMode } : {}),
        });
        return sendJson(res, 200, { ok: true, ...persona });
      }
      return sendJson(res, 405, { ok: false, error: '只支持 GET 或 POST' });
    }

    if (p === '/api/companion/config') {
      if (method === 'GET' || isHead) {
        const prefs = loadCompanionPrefs(config);
        return sendJson(res, 200, {
          ok: true,
          prefs,
          asrCapabilities: detectAsrCapabilities(config, prefs.asr || {}),
        }, isHead);
      }
      if (method === 'POST') {
        if (readonlyEnabled()) {
          return sendJson(res, 403, {
            ok: false,
            status: 'rejected',
            reason: 'UNAVAILABLE',
            code: 'SOUL_READONLY',
            error: '只读模式禁止修改桌宠配置',
          });
        }
        const body = await readJsonBody(req);
        if (body.asrApiKey !== undefined) {
          await saveAsrApiKey(config, body.asrApiKey);
        }
        const prefs = saveCompanionPrefs(config, body);
        if (body.brainMode !== undefined || body.boundSessionId !== undefined) {
          const cur = resolveBrainModeState(config, prefs);
          const nextMode = body.brainMode !== undefined ? (parseBrainModeStrict(body.brainMode) || cur.brainMode) : cur.brainMode;
          const bParsed = body.boundSessionId !== undefined ? normalizeBoundSessionIdStrict(body.boundSessionId) : { ok: true, value: cur.boundSessionId };
          const nextBound = bParsed.ok ? bParsed.value : cur.boundSessionId;
          const dataDir = resolveCompanionDataDir(config);
          if (prefs.brainMode === undefined) {
            fallbackBrainModeByDir.set(dataDir, { brainMode: nextMode, boundSessionId: nextBound });
          } else {
            fallbackBrainModeByDir.delete(dataDir);
          }
          activeWatcher.setCompanionFocusArbitration({ brainMode: nextMode, boundSessionId: nextBound });
        }
        const dw = getGlobalDesktopContextWatcher();
        if (dw) dw.configure({ config, llm });
        return sendJson(res, 200, {
          ok: true,
          prefs,
          asrCapabilities: detectAsrCapabilities(config, prefs.asr || {}),
        });
      }
      return sendJson(res, 405, { ok: false, error: '只支持 GET 或 POST' });
    }

    if (p === '/api/companion/asr') {
      if (method !== 'POST') {
        return sendJson(res, 405, { ok: false, error: '只支持 POST' });
      }
      const ctype = String((req && req.headers && req.headers['content-type']) || '').toLowerCase();
      const prefs = loadCompanionPrefs(config);
      let wavBuffer;
      let engineOverride = '';

      if (ctype.includes('application/json')) {
        const rawBuf = await readRawBody(req, Math.ceil(COMPANION_ASR_MAX_BYTES * 1.4));
        let parsed;
        try {
          parsed = JSON.parse(rawBuf.toString('utf8'));
        } catch {
          return sendJson(res, 400, { ok: false, error: 'ASR 请求 JSON 解析失败' });
        }
        if (!parsed || typeof parsed.audioBase64 !== 'string' || !parsed.audioBase64.trim()) {
          return sendJson(res, 400, { ok: false, error: '缺少 audioBase64 字段' });
        }
        wavBuffer = Buffer.from(parsed.audioBase64.trim(), 'base64');
        engineOverride = typeof parsed.engine === 'string' ? parsed.engine : '';
      } else {
        wavBuffer = await readRawBody(req, COMPANION_ASR_MAX_BYTES);
        engineOverride = String((req && req.headers && req.headers['x-companion-asr-engine']) || '');
      }

      const result = await transcribeCompanionAudio({
        wavBuffer,
        config,
        asrPrefs: prefs.asr || {},
        engineOverride,
      });
      return sendJson(res, 200, result);
    }

    if (p === '/api/companion/brain-mode') {
      if (method !== 'POST') {
        return sendJson(res, 405, { ok: false, error: '只支持 POST' });
      }
      if (readonlyEnabled()) {
        return sendJson(res, 403, {
          ok: false,
          status: 'rejected',
          reason: 'UNAVAILABLE',
          code: 'SOUL_READONLY',
          error: '只读模式禁止切换桌宠双脑路线',
        });
      }
      const body = await readJsonBody(req);
      const curState = resolveBrainModeState(config, loadCompanionPrefs(config));
      let nextBrainMode = curState.brainMode;
      let nextBoundSessionId = curState.boundSessionId;

      if (body.brainMode !== undefined) {
        const parsedMode = parseBrainModeStrict(body.brainMode);
        if (!parsedMode) {
          return sendJson(res, 400, {
            ok: false,
            code: 'INVALID_BRAIN_MODE',
            error: 'brainMode 仅支持 route_a 或 route_b',
          });
        }
        nextBrainMode = parsedMode;
      }

      if (body.boundSessionId !== undefined) {
        const parsedSid = normalizeBoundSessionIdStrict(body.boundSessionId);
        if (!parsedSid.ok) {
          return sendJson(res, 400, {
            ok: false,
            code: 'INVALID_BOUND_SESSION_ID',
            error: 'boundSessionId 必须是字符串或 null',
          });
        }
        nextBoundSessionId = parsedSid.value;
      }

      if (body.modalExpanded !== undefined && typeof body.modalExpanded !== 'boolean') {
        return sendJson(res, 400, {
          ok: false,
          code: 'INVALID_MODAL_EXPANDED',
          error: 'modalExpanded 必须是布尔值',
        });
      }

      const savedPrefs = saveCompanionPrefs(config, {
        brainMode: nextBrainMode,
        boundSessionId: nextBoundSessionId,
      });
      const dataDir = resolveCompanionDataDir(config);
      if (savedPrefs && (savedPrefs.brainMode === 'route_a' || savedPrefs.brainMode === 'route_b')) {
        fallbackBrainModeByDir.delete(dataDir);
      } else {
        fallbackBrainModeByDir.set(dataDir, {
          brainMode: nextBrainMode,
          boundSessionId: nextBoundSessionId,
        });
      }

      const worker = await resolveDelegationWorker({
        delegationWorker,
        config,
        store,
        harnessRuntime,
        watcher: activeWatcher,
        grantedReadPaths: resolveGrantedRegistry(),
      });
      const taskId = typeof body.taskId === 'string' && body.taskId.trim() ? body.taskId.trim() : undefined;
      if (body.modalExpanded !== undefined && worker && typeof worker.setModalExpanded === 'function') {
        await Promise.resolve(worker.setModalExpanded(body.modalExpanded, { ...(taskId ? { taskId } : {}) }));
      }
      const workerStatus = await readWorkerStatusSafe(worker);
      const workerModalExpanded = body.modalExpanded !== undefined
        ? body.modalExpanded
        : Boolean(workerStatus.modalExpanded);
      const arbitration = syncWatcherFromWorkerStatus(activeWatcher, workerStatus, {
        brainMode: nextBrainMode,
        boundSessionId: nextBoundSessionId,
        workerModalExpanded,
        workerRunning: Boolean(workerStatus.runningTask),
      });
      const responseStatus = {
        ...workerStatus,
        ok: true,
        brainMode: nextBrainMode,
        boundSessionId: nextBoundSessionId,
        modalExpanded: workerModalExpanded,
      };
      activeWatcher.broadcastDelegationStatus?.(responseStatus);

      return sendJson(res, 200, {
        ...responseStatus,
        arbitration: arbitration || activeWatcher.computeSnapshot().arbitration,
      });
    }

    if (p === '/api/companion/delegation/status') {
      if (method !== 'GET' && !isHead) {
        return sendJson(res, 405, { ok: false, error: '只支持 GET' });
      }
      const prefs = loadCompanionPrefs(config);
      const { brainMode, boundSessionId } = resolveBrainModeState(config, prefs);
      const worker = await resolveDelegationWorker({
        delegationWorker,
        config,
        store,
        harnessRuntime,
        watcher: activeWatcher,
        grantedReadPaths: resolveGrantedRegistry(),
      });
      const workerStatus = await readWorkerStatusSafe(worker);
      return sendJson(res, 200, {
        ...workerStatus,
        ok: true,
        brainMode,
        boundSessionId,
      }, isHead);
    }

    if (p === '/api/companion/delegation/abort') {
      if (method !== 'POST') {
        return sendJson(res, 405, { ok: false, error: '只支持 POST' });
      }
      if (readonlyEnabled()) {
        return sendJson(res, 403, {
          ok: false,
          status: 'rejected',
          reason: 'UNAVAILABLE',
          code: 'SOUL_READONLY',
          error: '只读模式禁止中止后台委派任务',
        });
      }
      const body = await readJsonBody(req);
      const worker = await resolveDelegationWorker({
        delegationWorker,
        config,
        store,
        harnessRuntime,
        watcher: activeWatcher,
        grantedReadPaths: resolveGrantedRegistry(),
      });
      if (!worker || typeof worker.abortRunning !== 'function') {
        return sendJson(res, 503, {
          ok: false,
          code: 'DELEGATION_WORKER_UNAVAILABLE',
          error: '后台委派工作器尚未就绪',
        });
      }
      const out = await Promise.resolve(worker.abortRunning({
        ...(typeof body.taskId === 'string' && body.taskId.trim() ? { taskId: body.taskId.trim() } : {}),
        ...(body.runQueuedNext !== undefined ? { runQueuedNext: Boolean(body.runQueuedNext) } : {}),
      }));
      const workerStatus = await readWorkerStatusSafe(worker);
      syncWatcherFromWorkerStatus(activeWatcher, workerStatus);
      pushDelegationStatusSse(activeWatcher, config, workerStatus);
      const statusCode = out && Number.isInteger(out.statusCode) ? out.statusCode : 200;
      return sendJson(res, statusCode, out && typeof out === 'object' ? out : { ok: true });
    }

    if (p === '/api/companion/delegation/replace') {
      if (method !== 'POST') {
        return sendJson(res, 405, { ok: false, error: '只支持 POST' });
      }
      if (readonlyEnabled()) {
        return sendJson(res, 403, {
          ok: false,
          status: 'rejected',
          reason: 'UNAVAILABLE',
          code: 'SOUL_READONLY',
          error: '只读模式禁止替换后台委派排队任务',
        });
      }
      const body = await readJsonBody(req);
      const worker = await resolveDelegationWorker({
        delegationWorker,
        config,
        store,
        harnessRuntime,
        watcher: activeWatcher,
        grantedReadPaths: resolveGrantedRegistry(),
      });
      if (!worker || typeof worker.replaceQueued !== 'function') {
        return sendJson(res, 503, {
          ok: false,
          code: 'DELEGATION_WORKER_UNAVAILABLE',
          error: '后台委派工作器尚未就绪',
        });
      }
      const rawUserInput = typeof body.rawUserInput === 'string' ? body.rawUserInput : '';
      const attachments = Array.isArray(body.attachments) ? body.attachments : undefined;
      if (!rawUserInput.trim() && (!attachments || !attachments.length)) {
        return sendJson(res, 400, {
          ok: false,
          code: 'INVALID_REPLACE_PAYLOAD',
          error: '缺少 rawUserInput 或 attachments',
        });
      }
      const payload = {
        ...(typeof body.foregroundSid === 'string' && body.foregroundSid.trim() ? { foregroundSid: body.foregroundSid.trim() } : {}),
        rawUserInput,
        ...(Array.isArray(body.recentTurns) ? { recentTurns: body.recentTurns } : {}),
        ...(attachments ? { attachments } : {}),
        ...(typeof body.emotion === 'string' && body.emotion.trim() ? { emotion: body.emotion.trim() } : {}),
        ...(typeof body.replyToUser === 'string' ? { replyToUser: body.replyToUser } : {}),
      };
      const out = await Promise.resolve(worker.replaceQueued(payload));
      const workerStatus = await readWorkerStatusSafe(worker);
      syncWatcherFromWorkerStatus(activeWatcher, workerStatus);
      pushDelegationStatusSse(activeWatcher, config, workerStatus);
      const statusCode = out && Number.isInteger(out.statusCode) ? out.statusCode : 200;
      return sendJson(res, statusCode, out && typeof out === 'object' ? out : { ok: true });
    }

    if (p === '/api/companion/delegation/close-modal') {
      if (method !== 'POST') {
        return sendJson(res, 405, { ok: false, error: '只支持 POST' });
      }
      if (readonlyEnabled()) {
        return sendJson(res, 403, {
          ok: false,
          status: 'rejected',
          reason: 'UNAVAILABLE',
          code: 'SOUL_READONLY',
          error: '只读模式禁止关闭并记录后台委派任务弹窗',
        });
      }
      const body = await readJsonBody(req);
      const worker = await resolveDelegationWorker({
        delegationWorker,
        config,
        store,
        harnessRuntime,
        watcher: activeWatcher,
        grantedReadPaths: resolveGrantedRegistry(),
      });
      if (!worker || typeof worker.closeTaskModal !== 'function') {
        return sendJson(res, 503, {
          ok: false,
          code: 'DELEGATION_WORKER_UNAVAILABLE',
          error: '后台委派工作器尚未就绪',
        });
      }
      const taskId = typeof body.taskId === 'string' && body.taskId.trim() ? body.taskId.trim() : undefined;
      const out = await Promise.resolve(worker.closeTaskModal({
        ...(taskId ? { taskId } : {}),
        ...(typeof body.foregroundSid === 'string' && body.foregroundSid.trim() ? { foregroundSid: body.foregroundSid.trim() } : {}),
        ...(typeof body.summaryNote === 'string' ? { summaryNote: body.summaryNote } : {}),
      }));
      let workerStatus = await readWorkerStatusSafe(worker);
      if (workerStatus.modalExpanded && typeof worker.setModalExpanded === 'function') {
        await Promise.resolve(worker.setModalExpanded(false, { ...(taskId ? { taskId } : {}) }));
        workerStatus = await readWorkerStatusSafe(worker);
      }
      const arbitration = syncWatcherFromWorkerStatus(activeWatcher, workerStatus, {
        workerModalExpanded: false,
      });
      pushDelegationStatusSse(activeWatcher, config, workerStatus, { modalExpanded: false });
      const statusCode = out && Number.isInteger(out.statusCode) ? out.statusCode : 200;
      return sendJson(res, statusCode, {
        ...(out && typeof out === 'object' ? out : { ok: true }),
        modalExpanded: false,
        arbitration: arbitration || activeWatcher.computeSnapshot().arbitration,
      });
    }

    if (p === '/api/companion/grant-read-paths') {
      if (method === 'GET' || isHead) {
        const sessionId = queryUrl ? String(queryUrl.searchParams.get('sessionId') || '').trim() : '';
        if (!sessionId) {
          return sendJson(res, 400, {
            ok: false,
            code: 'INVALID_SESSION_ID',
            error: '缺少有效的 sessionId 查询参数',
          }, isHead);
        }
        const reg = resolveGrantedRegistry();
        return sendJson(res, 200, {
          ok: true,
          sessionId,
          granted: reg.list(sessionId),
        }, isHead);
      }
      if (method === 'POST') {
        if (readonlyEnabled()) {
          return sendJson(res, 403, {
            ok: false,
            status: 'rejected',
            reason: 'UNAVAILABLE',
            code: 'SOUL_READONLY',
            error: '只读模式禁止授予外部只读路径白名单',
          });
        }
        const body = await readJsonBody(req);
        const sessionId = typeof body.sessionId === 'string' ? body.sessionId.trim() : '';
        if (!sessionId) {
          return sendJson(res, 400, {
            ok: false,
            code: 'INVALID_SESSION_ID',
            error: '缺少有效的 sessionId 字段',
          });
        }
        if (!Array.isArray(body.paths)) {
          return sendJson(res, 400, {
            ok: false,
            code: 'INVALID_PATHS',
            error: 'paths 必须是路径字符串数组',
          });
        }
        const reg = resolveGrantedRegistry();
        const result = reg.grant(sessionId, body.paths);
        return sendJson(res, 200, {
          ok: true,
          sessionId: result.sessionId,
          granted: result.granted,
          rejected: result.rejected,
        });
      }
      return sendJson(res, 405, { ok: false, error: '只支持 GET 或 POST' });
    }

    if (p === '/api/companion/bus/status') {
      if (method !== 'GET' && !isHead) {
        return sendJson(res, 405, { ok: false, error: '只支持 GET' });
      }
      const activeBus = await resolveActiveBus();
      return sendJson(res, 200, activeBus.status(), isHead);
    }

    if (p === '/api/companion/bus/commands') {
      if (method !== 'GET' && !isHead) {
        return sendJson(res, 405, { ok: false, error: '只支持 GET' });
      }
      const activeBus = await resolveActiveBus();
      const st = activeBus.status();
      return sendJson(res, 200, {
        ok: true,
        enabled: Boolean(st && st.prefs && st.prefs.enabled !== false),
        commands: activeBus.listCommands(),
      }, isHead);
    }

    if (p === '/api/companion/bus/invoke') {
      if (method !== 'POST') {
        return sendJson(res, 405, { ok: false, error: '只支持 POST' });
      }
      if (readonlyEnabled()) {
        return sendJson(res, 403, {
          ok: false,
          status: 'rejected',
          reason: 'UNAVAILABLE',
          code: 'SOUL_READONLY',
          error: '只读模式禁止执行桌宠插件主动调用指令',
        });
      }
      const body = await readJsonBody(req);
      const activeBus = await resolveActiveBus();
      const out = await activeBus.invokeCommand({
        command: body.command !== undefined ? body.command : body.name,
        args: body.args !== undefined ? body.args : '',
        rawText: body.rawText !== undefined ? body.rawText : '',
        sessionId: body.sessionId !== undefined ? body.sessionId : '',
        source: body.source || 'pet-input',
      });
      const statusCode = out && out.ok === false
        ? (out.code === 'SOUL_READONLY'
          ? 403
          : (out.code === 'COMMAND_NOT_FOUND'
            ? 404
            : (out.code === 'COMMAND_HANDLER_ERROR' ? 500 : 400)))
        : 200;
      return sendJson(res, statusCode, out);
    }

    if (p === '/api/companion/bus/emit') {
      if (method !== 'POST') {
        return sendJson(res, 405, { ok: false, error: '只支持 POST' });
      }
      if (readonlyEnabled()) {
        return sendJson(res, 403, {
          ok: false,
          status: 'rejected',
          reason: 'UNAVAILABLE',
          code: 'SOUL_READONLY',
          error: '只读模式禁止调用桌宠开放总线推送写面',
        });
      }
      const body = await readJsonBody(req);
      const activeBus = await resolveActiveBus();
      const out = await activeBus.emit({
        ...body,
        source: body.source || 'http',
      });
      const statusCode = out && out.ok === false
        ? (out.code === 'SOUL_READONLY' ? 403 : 400)
        : 200;
      return sendJson(res, statusCode, out);
    }

    if (p === '/api/companion/bus/ask') {
      if (method !== 'POST') {
        return sendJson(res, 405, { ok: false, error: '只支持 POST' });
      }
      if (readonlyEnabled()) {
        return sendJson(res, 403, {
          ok: false,
          status: 'rejected',
          reason: 'UNAVAILABLE',
          code: 'SOUL_READONLY',
          error: '只读模式禁止通过桌宠开放总线发起模型请求',
        });
      }
      const body = await readJsonBody(req);
      const activeBus = await resolveActiveBus();
      const out = await activeBus.ask({
        ...body,
        source: body.source || 'http',
      });
      const statusCode = out && out.ok === false
        ? (out.code === 'SOUL_READONLY'
          ? 403
          : (out.code === 'COMPANION_RUNTIME_UNAVAILABLE' || out.code === 'COMPANION_SESSION_UNAVAILABLE'
            ? 503
            : (out.code === 'COMPANION_TURN_FAILED' ? 502 : 400)))
        : 200;
      return sendJson(res, statusCode, out);
    }

    if (p === '/api/companion/watch' || p === '/api/companion/watch/state') {
      if (method !== 'GET' && !isHead) {
        return sendJson(res, 405, { ok: false, error: '只支持 GET' });
      }
      const ignoreSession = queryUrl ? String(queryUrl.searchParams.get('ignoreSession') || '').trim() : '';
      if (ignoreSession) activeWatcher.registerIgnoredSession(ignoreSession);
      return sendJson(res, 200, activeWatcher.computeSnapshot(), isHead);
    }

    if (p === '/api/companion/watch/stream') {
      if (method !== 'GET' && !isHead) {
        return sendJson(res, 405, { ok: false, error: '只支持 GET' });
      }
      if (isHead) {
        res.writeHead(200, {
          'Content-Type': 'text/event-stream; charset=utf-8',
          'Cache-Control': 'no-cache',
        });
        res.end();
        return true;
      }
      const ignoreSession = queryUrl ? String(queryUrl.searchParams.get('ignoreSession') || '').trim() : '';
      const ok = activeWatcher.attachSse(req, res, { ignoreSession });
      if (!ok) {
        return sendJson(res, 503, { ok: false, error: '监听事件流连接数已满，请稍后再试' });
      }
      return true;
    }

    if (p === '/api/companion/watch/test') {
      if (method !== 'POST') {
        return sendJson(res, 405, { ok: false, error: '只支持 POST' });
      }
      const body = await readJsonBody(req);
      const out = await activeWatcher.triggerTestEvent({
        eventType: typeof body.eventType === 'string' ? body.eventType : 'ask_user',
        title: typeof body.title === 'string' ? body.title : '多会话试测',
        detail: typeof body.detail === 'string' ? body.detail : '代码重构分支等你拍板是否继续执行',
      });
      return sendJson(res, 200, out);
    }

    if (p === '/api/companion/desktop' || p === '/api/companion/desktop/state') {
      if (method !== 'GET' && !isHead) {
        return sendJson(res, 405, { ok: false, error: '只支持 GET' });
      }
      const dw = await ensureGlobalDesktopContextWatcher({ config, llm });
      if (!dw) return sendJson(res, 503, { ok: false, error: '桌面感知模块未就绪' }, isHead);
      return sendJson(res, 200, dw.computeContextSnapshot(), isHead);
    }

    if (p === '/api/companion/desktop/report') {
      if (method !== 'POST') {
        return sendJson(res, 405, { ok: false, error: '只支持 POST' });
      }
      const body = await readJsonBody(req);
      const dw = await ensureGlobalDesktopContextWatcher({ config, llm });
      if (!dw) return sendJson(res, 503, { ok: false, error: '桌面感知模块未就绪' });
      dw.reportDesktopSample(body);
      const snap = dw.computeContextSnapshot();
      return sendJson(res, 200, {
        ok: true,
        hostIdle: snap.hostIdle,
        stability: snap.stability,
        sceneKey: snap.sceneKey,
        sceneLabel: snap.sceneLabel,
        remainingSec: snap.scheduler.remainingSec,
      });
    }

    if (p === '/api/companion/desktop/test') {
      if (method !== 'POST') {
        return sendJson(res, 405, { ok: false, error: '只支持 POST' });
      }
      const dw = await ensureGlobalDesktopContextWatcher({ config, llm });
      if (!dw) return sendJson(res, 503, { ok: false, error: '桌面感知模块未就绪' });
      const out = await dw.triggerTestChatter();
      return sendJson(res, 200, out);
    }

    return sendJson(res, 404, { ok: false, error: '未知桌宠接口: ' + p });
  } catch (e) {
    const status = (e && Number.isInteger(e.status)) ? e.status : 400;
    return sendJson(res, status, { ok: false, error: String((e && e.message) || e).slice(0, 300) });
  }
}
