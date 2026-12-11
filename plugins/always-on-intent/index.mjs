/**
 * AgentSoul v4 First-Class Plugin Entry: `always-on-intent` (v2.4.0)
 *
 * Dual-compatible with BOTH:
 * - AgentSoul `PluginHost` (v4main / dev primary host)
 * - AgentSoul HPA v1.2 (`src/hpa/*` via `adapter-entrypoint` + `createLegacyBridge` & `http.mjs` DTO routes)
 *
 * Key guarantees:
 * - Fast non-blocking `activate()` (< 50ms, well inside HPA's 5s `PLUGIN_ACTIVATE_TIMEOUT`):
 *   background environment probe & Soul memory profile sync run asynchronously right after mount.
 * - Process-wide singleton runtime pooling keyed by resolved `pluginDataDir` (so `dev`'s dual
 *   `PluginHost` + HPA shadow boot never spawn competing Rust engine processes on `engine.lock`).
 * - Full Soul model catalog integration + DeepSeek Official default + per-stage (`judging`/`expanding`/`audit`)
 *   model/thinking/maxTokens policy control.
 * - Default real Soul session delivery: first proactive trigger auto-creates a persistent Soul session.
 * - Security parity with `dejavu`: loopback-only + `token.txt` timing-safe write auth + loopback
 *   `window.__SOUL_TOKEN` injection on `/ui`.
 */

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRustEngineClient } from './lib/rust-client.mjs';
import { createProfileSync } from './lib/profile-sync.mjs';
import { createEnvProbe } from './lib/env-probe.mjs';
import { createDesktopSensor } from './lib/desktop-sensor.mjs';
import { createDropInSensorRunner } from './lib/sensor-runner.mjs';
import { createEmotionEngine } from './lib/emotion-engine.mjs';
import { createAlwaysOnOrchestrator } from './lib/orchestrator.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
// Process-wide pool across ESM cache-busted imports (PluginHost `?v=...` vs HPA plain import)
const RUNTIME_POOL_SYM = Symbol.for('agentsoul.alwaysOnIntent.runtimePool.v2');
const runtimePool = globalThis[RUNTIME_POOL_SYM] || (globalThis[RUNTIME_POOL_SYM] = new Map());

export const meta = {
  id: 'always-on-intent',
  name: '常驻主动意图状态机（v2.5 · 情绪引擎联动与多模型策略）',
  version: '2.5.0',
  description: '确定性事件触发状态机插件：内置可随时维护的情绪引擎（历史校准/参数微调/逐规则情绪池与审计联动）、全量接入 Soul 模型按环节分设策略、首次触发自动新建 Soul 真会话、开放外挂探针与无上限显性失败审计',
  license: 'MIT',
  ui: {
    webUrl: '/api/p/always-on-intent/ui',
    navLabel: '常驻意图',
  },
};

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

function timingSafeEqualStr(a, b) {
  const x = Buffer.from(String(a || ''));
  const y = Buffer.from(String(b || ''));
  if (!x.length || x.length !== y.length) return false;
  try { return crypto.timingSafeEqual(x, y); } catch { return false; }
}

function extractPresentedToken(req) {
  const h = (req && req.headers) || {};
  const raw = h['x-soul-token'] || h['authorization'];
  if (raw) {
    return String(Array.isArray(raw) ? raw[0] : raw).replace(/^Bearer\s+/i, '').trim();
  }
  return '';
}

function isLoopbackReq(req) {
  const ip = String(req?.socket?.remoteAddress || '');
  return !ip || ip === '127.0.0.1' || ip === '::1' || ip === '::ffff:127.0.0.1' || ip === '::ffff:7f00:1';
}

function readBodyJson(req, maxBytes = 64 * 1024) {
  if (req && req.body && typeof req.body === 'object') return Promise.resolve(req.body);
  if (!req || typeof req.on !== 'function') return Promise.resolve({});
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on('data', (c) => {
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(String(c));
      total += buf.length;
      if (total > maxBytes) {
        reject(new Error('请求体超过 64 KB 上限'));
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      if (!total) return resolve({});
      try {
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        resolve(parsed && typeof parsed === 'object' ? parsed : {});
      } catch {
        reject(new Error('JSON 解析失败'));
      }
    });
    req.on('error', reject);
  });
}

function sendJson(res, status, obj) {
  if (!res || res.writableEnded) return;
  const body = JSON.stringify(obj);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  res.end(body);
}

function sendText(res, status, contentType, text) {
  if (!res || res.writableEnded) return;
  res.writeHead(status, {
    'Content-Type': contentType,
    'Content-Length': Buffer.byteLength(text, 'utf8'),
    'Cache-Control': 'no-store',
  });
  res.end(text);
}

function clearManagedTimer(ctx, handle) {
  if (!handle) return;
  try {
    if (typeof handle === 'function') handle();
    else if (typeof ctx.clearInterval === 'function') ctx.clearInterval(handle);
    else clearInterval(handle);
  } catch {}
}

function acquireRuntime(ctx, log) {
  const hostConfig = (ctx.config && typeof ctx.config === 'object') ? ctx.config : {};
  const isHpaShadow = Boolean(ctx.meta && ctx.meta.legacy);
  const explicitDataDir = ctx.dataDir || hostConfig.dataDir || '';
  const explicitPluginDataDir = ctx.pluginDataDir || hostConfig.pluginDataDir || '';

  // In `dev`, core-entry boots PluginHost first and then HPA shadow runtime in the same process.
  // When HPA activates without explicit paths while a primary runtime is already alive, reuse it
  // instead of spawning a second engine process or writing stray files inside the repo.
  // ★ 借用不占引用计数：运行时的生死只归主实例（PluginHost）管。以前这里 refCount += 1，
  //   用户在插件页停用时主实例只把 2 减到 1，dispose 永远不跑，桌面感知 / 模型判定 /
  //   主动搭话一直跑到重启。现在主实例一释放就整体 dispose，借用方随之失效（见 isDisposed）。
  if (isHpaShadow && !explicitPluginDataDir && !explicitDataDir && runtimePool.size > 0) {
    let pickKey = null;
    for (const [k, v] of runtimePool.entries()) {
      if (v.runtime && v.runtime.dataDir) pickKey = k;
    }
    if (!pickKey) pickKey = [...runtimePool.keys()].pop();
    const entry = runtimePool.get(pickKey);
    return { poolKey: pickKey, runtime: entry.runtime, reused: true, borrowed: true };
  }

  // ★ 没有数据目录就拒绝激活，绝不回退到系统临时目录：
  //   <pluginDataDir>/sensors/*.mjs 会被 import 执行，临时目录谁都能往里放脚本。
  if (!explicitDataDir && !explicitPluginDataDir) {
    throw new Error('always-on-intent 缺少数据目录（dataDir / pluginDataDir），且没有可借用的主实例，拒绝在临时目录装载');
  }
  const dataDir = explicitDataDir || '';
  const pluginDataDir = path.resolve(
    explicitPluginDataDir || path.join(dataDir, 'plugins', 'always-on-intent', 'data')
  );

  if (runtimePool.has(pluginDataDir)) {
    const entry = runtimePool.get(pluginDataDir);
    entry.refCount += 1;
    if (Array.isArray(entry.owners)) entry.owners.push(ctx);
    return { poolKey: pluginDataDir, runtime: entry.runtime, reused: true };
  }

  const engineDataDir = path.join(pluginDataDir, 'engine');
  const builtinSensorsDir = path.join(HERE, 'sensors-builtin');
  // 宿主服务（llm / store / bus / dejavu）只从「仍持有引用的宿主上下文」取：
  //   · 共同持有者先卸载时，自动改用还活着的那个 ctx，不再抓着已卸载的 ctx 不放；
  //   · 运行时 dispose 之后一律取不到 —— 借用方的定时器、路由或残留回调还可能摸到这份运行时，
  //     不能让它们继续调模型、写会话。
  let disposed = false;
  const owners = [ctx];
  const hostService = (name) => {
    if (disposed) return null;
    for (let i = owners.length - 1; i >= 0; i--) {
      const owner = owners[i];
      if (owner && typeof owner.getService === 'function') return owner.getService(name);
    }
    return null;
  };
  const rust = createRustEngineClient({
    pluginRoot: HERE,
    dataDir: engineDataDir,
    intervalHours: 12,
    log,
  });
  rust.start();

  const identityPath = String(
    hostConfig.identityPath || hostConfig.personaFile || process.env.SOUL_IDENTITY_PATH || ''
  );

  const profileSync = createProfileSync({
    dataDir,
    pluginDataDir,
    identityPath,
    getDejaVu: () => hostService('dejavu'),
    getStore: () => hostService('store'),
    log,
  });

  const envProbe = createEnvProbe({ dataDir, pluginDataDir, builtinSensorsDir, log });
  const emotionEngine = createEmotionEngine({ pluginDataDir, dataDir, log });

  let orchestrator = null;
  let dropInRunner = null;

  const sensor = createDesktopSensor({
    enabled: false,
    onSignal: (sig) => {
      if (orchestrator) {
        orchestrator.handleSignal(sig).catch((e) => log(`信号处理异常：${String(e?.message || e)}`, 'warn'));
      }
    },
    onTypingResumed: ({ appCategory, nowMs }) => {
      rust
        .rpc({
          cmd: 'observe_postwatch',
          observation: { kind: 'typing_resumed', appCategory, textForAnchorCheck: '', nowMs },
        })
        .catch(() => {});
    },
    onRawSample: (sample) => {
      if (dropInRunner) dropInRunner.dispatchDesktopSample(sample);
    },
    log,
  });

  orchestrator = createAlwaysOnOrchestrator({
    rust,
    profileSync,
    envProbe,
    emotionEngine,
    sensor,
    pluginDataDir,
    getLlm: () => hostService('llm'),
    getStore: () => hostService('store'),
    getBus: () => hostService('bus'),
    getHostConfig: () => hostConfig,
    appStartedAtMs: Date.now(),
    log,
  });

  dropInRunner = createDropInSensorRunner({
    sensorsDir: envProbe.getSensorsDir(),
    getDesktopSnapshot: () => sensor.getSnapshot(),
    isPaused: () => sensor.isPaused(),
    onSignal: (sig) => {
      orchestrator.handleSignal(sig).catch((e) => log(`外挂探针信号处理异常：${String(e?.message || e)}`, 'warn'));
    },
    log,
  });

  // Non-blocking background warm-up so `activate()` finishes in < 50ms (HPA PLUGIN_ACTIVATE_TIMEOUT = 5s)
  const warmupTimer = setTimeout(async () => {
    if (disposed) return;
    try {
      orchestrator.ensureBusSubscribed();
      await orchestrator.ensureAutoBootstrap();
    } catch (e) {
      log(`后台自动冷启动初始化异常：${String(e?.message || e)}`, 'warn');
    }
    if (disposed) return;
    try {
      await envProbe.probe(false);
      if (!disposed) dropInRunner.reload(envProbe.getLoadedModules());
    } catch (e) {
      log(`后台环境探针初始化异常：${String(e?.message || e)}`, 'warn');
    }
    if (disposed) return;
    try {
      await profileSync.refresh();
    } catch (e) {
      log(`后台画像冷启动同步异常：${String(e?.message || e)}`, 'warn');
    }
  }, 50);
  if (typeof warmupTimer.unref === 'function') warmupTimer.unref();

  const runtime = {
    dataDir,
    pluginDataDir,
    rust,
    profileSync,
    envProbe,
    emotionEngine,
    sensor,
    dropInRunner,
    orchestrator,
    isDisposed: () => disposed,
    async dispose() {
      disposed = true;
      clearTimeout(warmupTimer);
      try { orchestrator.dispose(); } catch {}
      dropInRunner.dispose();
      sensor.dispose();
      await rust.dispose();
    },
  };

  runtimePool.set(pluginDataDir, { refCount: 1, owners, runtime });
  return { poolKey: pluginDataDir, runtime, reused: false };
}

async function releaseRuntime(poolKey, log, ctx) {
  const entry = runtimePool.get(poolKey);
  if (!entry) return;
  if (Array.isArray(entry.owners)) {
    const idx = entry.owners.lastIndexOf(ctx);
    if (idx >= 0) entry.owners.splice(idx, 1);
  }
  entry.refCount -= 1;
  if (entry.refCount <= 0) {
    runtimePool.delete(poolKey);
    await entry.runtime.dispose();
    log('always-on-intent 插件已安全卸载，状态机锁、外挂探针与桌面探针已释放');
  }
}

export async function activate(ctx) {
  const log = (msg, level = 'info') => {
    try { ctx.log(String(msg || ''), level); } catch {}
  };
  const envRo = ['1', 'true', 'on', 'yes'].includes(String(process.env.AGENT_SOUL_READONLY || '').trim().toLowerCase());
  const isReadonly = Boolean(ctx.readonly || (ctx.meta && ctx.meta.readonly) || envRo);
  if (isReadonly) {
    // 只读模式（AGENT_SOUL_READONLY=1）：零子进程、零定时器、零落盘，仅提供只读状态响应
    const roHandler = async (req, res) => {
      if (!isLoopbackReq(req)) { sendJson(res, 403, { ok: false, error: '仅允许本机回环访问' }); return; }
      const method = String((req && req.method) || 'GET').toUpperCase();
      if (method !== 'GET' && method !== 'HEAD') {
        sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: '只读模式已开启，禁止修改常驻意图状态' });
        return;
      }
      sendJson(res, 200, { ok: true, readonly: true, running: false, message: '只读模式下常驻意图后台引擎未启动' });
    };
    ctx.registerRoute('*', '/api/p/always-on-intent', roHandler);
    ctx.registerRoute('*', '/api/p/always-on-intent/*', roHandler);
    log('always-on-intent 已以只读模式挂载（未启动后台引擎与定时器）');
    return;
  }
  const isHpaLegacy = Boolean(ctx.meta && ctx.meta.legacy);
  const { poolKey, runtime, reused, borrowed = false } = acquireRuntime(ctx, log);
  const { dataDir, rust, profileSync, envProbe, emotionEngine, sensor, dropInRunner, orchestrator } = runtime;
  // 借用方（HPA 影子）的周期任务由主实例负责，这里只登记不干活；运行时被主实例释放后也一律停手
  const timersLive = () => !borrowed && !(typeof runtime.isDisposed === 'function' && runtime.isDisposed());

  const uiPath = path.join(HERE, 'ui', 'panel.html');
  const userDocPath = path.join(HERE, 'docs', 'USER-INIT-GUIDE.md');
  const modelDocPath = path.join(HERE, 'docs', 'MODEL-INIT-GUIDE.md');
  const sensorSpecPath = path.join(HERE, 'docs', 'SENSOR-EXT-SPEC.md');
  const playbookDocPath = path.join(HERE, 'docs', 'AI-COLDSTART-PLAYBOOK.md');

  // 1. Register shared service (`capability: service`)
  ctx.registerService('alwaysOnIntent', {
    orchestrator,
    profileSync,
    envProbe,
    emotionEngine,
    rust,
    sensor,
  });

  // 2. Register `<runtime_tail>` provider when running under PluginHost (zero KV cache break)
  if (typeof ctx.registerTailProvider === 'function') {
    ctx.registerTailProvider({
      id: 'always-on-intent',
      timeoutMs: 1200,
      handler: async (params) => await orchestrator.onSessionTailHook(params),
    });
  }

  // 3. Managed timers (`capability: timer`)
  const tickTimer = ctx.setInterval(() => {
    if (!timersLive()) return;
    rust.rpc({ cmd: 'tick_runtime', nowMs: Date.now() }).catch(() => {});
  }, 15_000);
  const auditTimer = ctx.setInterval(() => {
    if (!timersLive()) return;
    orchestrator.runAuditIfDue({ force: false }).catch((e) => log(`定时审计检查异常：${String(e?.message || e)}`, 'warn'));
  }, 5 * 60_000);
  const profileTimer = ctx.setInterval(() => {
    if (!timersLive()) return;
    profileSync.refresh().catch(() => {});
  }, 6 * 3600_000);

  // Core pure-JSON API dispatcher (shared by PluginHost HTTP & HPA Gateway DTO routes)
  async function dispatchJsonApi(method, p, body) {
    if (method === 'GET' && p === '/api/p/always-on-intent/status') {
      return { status: 200, data: await orchestrator.getFullStatus() };
    }
    if (method === 'GET' && p === '/api/p/always-on-intent/models') {
      return {
        status: 200,
        data: {
          ok: true,
          modelCatalog: orchestrator.getModelCatalog(),
          modelPolicy: orchestrator.getEffectiveModelPolicy(),
        },
      };
    }
    if (method === 'GET' && p === '/api/p/always-on-intent/session') {
      return { status: 200, data: { ok: true, session: orchestrator.getSessionStatus() } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/model-policy') {
      return { status: 200, data: orchestrator.updateModelPolicy(body) };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/session/rotate') {
      const r = orchestrator.rotateSession({ createNow: body.createNow !== false });
      return { status: r.ok ? 200 : 400, data: r };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/session/bind') {
      const r = orchestrator.bindSession(body.sessionId);
      return { status: r.ok ? 200 : 400, data: r };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/init') {
      return { status: 200, data: await orchestrator.applyInitProfile(body) };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/coldstart/mode') {
      return { status: 200, data: orchestrator.setColdStartMode(String(body.mode || 'ai_accelerated')) };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/signal') {
      const r = await orchestrator.handleSignal(body);
      return { status: r.ok === false ? 502 : 200, data: r };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/desktop-sample') {
      const payload = (body && typeof body === 'object') ? body : {};
      const hasProcessName = Boolean(String(payload.processName || '').trim());
      if (payload.probeNow === true || !hasProcessName) {
        const probed = await sensor.probeOnceNow({
          timeoutMs: Number(payload.timeoutMs) || 4500,
        });
        if (!probed.ok) {
          return {
            status: 422,
            data: {
              ok: false,
              probed: false,
              error: probed.error || '当前运行环境无法读取桌面前台窗口句柄（可传入手动模拟样本）',
              snapshot: null,
            },
          };
        }
        return {
          status: 200,
          data: { ok: true, probed: true, snapshot: probed.snapshot },
        };
      }
      const snap = sensor.injectSample(payload, {
        force: payload.force !== false,
        allowSelfSnapshot: true,
      });
      if (!snap) {
        return {
          status: 422,
          data: {
            ok: false,
            probed: false,
            error: '无法应用模拟样本（请确认 processName 非空且探针未停止）',
            snapshot: null,
          },
        };
      }
      return { status: 200, data: { ok: true, probed: false, simulated: true, snapshot: snap } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/feedback') {
      const r = await orchestrator.handleFeedback(body);
      return { status: r.ok ? 200 : 400, data: r };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/trigger/approve') {
      const r = await rust.rpc({
        cmd: 'approve_trigger',
        id: String(body.id || ''),
        toActive: Boolean(body.toActive),
        nowMs: Date.now(),
      });
      return { status: 200, data: { ok: true, ...r } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/trigger/reject') {
      const r = await rust.rpc({
        cmd: 'reject_trigger',
        id: String(body.id || ''),
        reason: String(body.reason || 'user_rejected'),
        nowMs: Date.now(),
      });
      return { status: 200, data: { ok: true, ...r } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/audit') {
      const r = await orchestrator.runAuditIfDue({ force: Boolean(body.force) });
      return { status: r.ok === false ? 502 : 200, data: r };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/alerts/clear') {
      return { status: 200, data: orchestrator.clearHealthAlerts(body) };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/sensor') {
      return { status: 200, data: orchestrator.updateSensorConfig(body) };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/profile/refresh') {
      const snap = await profileSync.refresh({ resetUserEdits: Boolean(body.resetUserEdits) });
      return { status: 200, data: { ok: true, profile: snap } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/profile/entry/upsert') {
      return { status: 200, data: { ok: true, profile: profileSync.upsertEntry(body) } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/profile/entry/toggle') {
      return { status: 200, data: { ok: true, profile: profileSync.toggleEntry(String(body.id || ''), body) } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/profile/entry/delete') {
      return { status: 200, data: { ok: true, profile: profileSync.deleteEntry(String(body.id || '')) } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/profile/suggestion/resolve') {
      const snap = profileSync.resolveSuggestion(String(body.id || ''), String(body.action || 'reject'));
      return { status: 200, data: { ok: true, profile: snap } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/rule/upsert') {
      const rule = body.rule || body;
      const r = await rust.rpc({
        cmd: 'upsert_user_rule',
        rule: {
          id: String(rule.id || `rb_user_${Date.now().toString(36)}`),
          owner: 'user',
          pinned: Boolean(rule.pinned),
          enabled: rule.enabled !== false,
          priority: Number(rule.priority || 60),
          title: String(rule.title || ''),
          domain: String(rule.domain || 'mixed'),
          rationale: String(rule.rationale || ''),
          createdAtMs: Number(rule.createdAtMs || Date.now()),
          hitCount: Number(rule.hitCount || 0),
          helpfulCount: Number(rule.helpfulCount || 0),
          harmfulCount: Number(rule.harmfulCount || 0),
          evidenceRunIds: Array.isArray(rule.evidenceRunIds) && rule.evidenceRunIds.length ? rule.evidenceRunIds : ['user_workbench'],
          when: {
            triggerKind: Array.isArray(rule.when?.triggerKind) ? rule.when.triggerKind : [],
            appCategory: Array.isArray(rule.when?.appCategory) ? rule.when.appCategory : [],
            targetApps: Array.isArray(rule.when?.targetApps) ? rule.when.targetApps : [],
            signalTags: Array.isArray(rule.when?.signalTags) ? rule.when.signalTags : [],
            rhythm: Array.isArray(rule.when?.rhythm) ? rule.when.rhythm : [],
            minDwellSec: rule.when?.minDwellSec != null && rule.when.minDwellSec !== '' ? Number(rule.when.minDwellSec) : null,
            timeBucket: Array.isArray(rule.when?.timeBucket) ? rule.when.timeBucket : [],
          },
          then: {
            outreach: String(rule.then?.outreach || 'OUT_AMBIENT'),
            tonePreset: String(rule.then?.tonePreset || 'gentle_short'),
            cooldownMultiplier: Number(rule.then?.cooldownMultiplier || 1.0),
          },
        },
        nowMs: Date.now(),
      });
      return { status: 200, data: { ok: true, ...r } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/rule/toggle') {
      const r = await rust.rpc({
        cmd: 'toggle_rule',
        id: String(body.id || ''),
        enabled: typeof body.enabled === 'boolean' ? body.enabled : null,
        pinned: typeof body.pinned === 'boolean' ? body.pinned : null,
        nowMs: Date.now(),
      });
      return { status: 200, data: { ok: true, ...r } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/rule/delete') {
      const rid = String(body.id || '');
      const r = await rust.rpc({ cmd: 'delete_user_rule', id: rid, nowMs: Date.now() });
      emotionEngine.resetRulePool(rid);
      return { status: 200, data: { ok: true, ...r } };
    }
    if (method === 'GET' && p === '/api/p/always-on-intent/emotion') {
      const rb = await rust.rpc({ cmd: 'get_rulebook' }).catch(() => ({ rules: [] }));
      return { status: 200, data: { ok: true, emotion: emotionEngine.getStatusSnapshot(rb?.rules || []) } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/emotion/toggle') {
      const res = emotionEngine.setEnabled(Boolean(body.enabled));
      const rb = await rust.rpc({ cmd: 'get_rulebook' }).catch(() => ({ rules: [] }));
      return { status: 200, data: { ...res, emotion: emotionEngine.getStatusSnapshot(rb?.rules || []) } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/emotion/calibration-config') {
      const res = emotionEngine.updateCalibrationConfig(body || {});
      const rb = await rust.rpc({ cmd: 'get_rulebook' }).catch(() => ({ rules: [] }));
      return { status: 200, data: { ...res, emotion: emotionEngine.getStatusSnapshot(rb?.rules || []) } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/emotion/calibrate') {
      const res = emotionEngine.calibrate(body || {});
      const rb = await rust.rpc({ cmd: 'get_rulebook' }).catch(() => ({ rules: [] }));
      return { status: 200, data: { ...res, emotion: emotionEngine.getStatusSnapshot(rb?.rules || []) } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/emotion/profile') {
      const res = emotionEngine.updateProfile(body || {});
      const rb = await rust.rpc({ cmd: 'get_rulebook' }).catch(() => ({ rules: [] }));
      return { status: 200, data: { ...res, emotion: emotionEngine.getStatusSnapshot(rb?.rules || []) } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/emotion/rule-pool/upsert') {
      const rb = await rust.rpc({ cmd: 'get_rulebook' }).catch(() => ({ rules: [] }));
      const ruleId = String(body.ruleId || '');
      const matchedRule = (rb?.rules || []).find((r) => r.id === ruleId) || null;
      const res = emotionEngine.upsertRulePool({
        ruleId,
        items: Array.isArray(body.items) ? body.items : [],
        locked: typeof body.locked === 'boolean' ? body.locked : null,
        rule: matchedRule,
      });
      return {
        status: res.ok ? 200 : 400,
        data: { ...res, emotion: emotionEngine.getStatusSnapshot(rb?.rules || []) },
      };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/emotion/rule-pool/toggle-lock') {
      const rb = await rust.rpc({ cmd: 'get_rulebook' }).catch(() => ({ rules: [] }));
      const ruleId = String(body.ruleId || '');
      const matchedRule = (rb?.rules || []).find((r) => r.id === ruleId) || null;
      const res = emotionEngine.toggleRulePoolLock(ruleId, Boolean(body.locked), matchedRule);
      return {
        status: res.ok ? 200 : 400,
        data: { ...res, emotion: emotionEngine.getStatusSnapshot(rb?.rules || []) },
      };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/emotion/rule-pool/reset') {
      const res = emotionEngine.resetRulePool(String(body.ruleId || ''));
      const rb = await rust.rpc({ cmd: 'get_rulebook' }).catch(() => ({ rules: [] }));
      return {
        status: res.ok ? 200 : 400,
        data: { ...res, emotion: emotionEngine.getStatusSnapshot(rb?.rules || []) },
      };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/trigger/upsert') {
      const r = await rust.rpc({
        cmd: 'upsert_trigger',
        id: String(body.id || `trg_user_${Date.now().toString(36)}`),
        source: body.source === 'model_timer' ? 'model_timer' : 'model_watch',
        kind: String(body.kind || 'custom:watch'),
        target: String(body.target || 'custom'),
        cooldownSec: Number(body.cooldownSec || 900),
        status: String(body.status || 'ACTIVE'),
        label: String(body.label || ''),
        domain: String(body.domain || 'mixed'),
        description: String(body.description || ''),
        sensorKey: String(body.sensorKey || 'custom'),
        nowMs: Date.now(),
      });
      return { status: 200, data: { ok: true, trigger: r } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/trigger/toggle') {
      const r = await rust.rpc({
        cmd: 'toggle_trigger',
        id: String(body.id || ''),
        status: body.status ? String(body.status) : null,
        cooldownSec: body.cooldownSec != null ? Number(body.cooldownSec) : null,
        label: typeof body.label === 'string' ? body.label : null,
        description: typeof body.description === 'string' ? body.description : null,
        nowMs: Date.now(),
      });
      return { status: 200, data: { ok: true, trigger: r } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/trigger/tombstone/remove') {
      const r = await rust.rpc({ cmd: 'remove_tombstone', key: String(body.key || ''), nowMs: Date.now() });
      return { status: 200, data: { ok: true, ...r } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/env/probe') {
      const cat = await envProbe.probe(true);
      const activeDropInCount = dropInRunner.reload(envProbe.getLoadedModules());
      return { status: 200, data: { ok: true, envCatalog: cat, activeDropInCount } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/sensor-registry/rescan') {
      const cat = await envProbe.rescan();
      const activeDropInCount = dropInRunner.reload(envProbe.getLoadedModules());
      return { status: 200, data: { ok: true, envCatalog: cat, activeDropInCount } };
    }
    if (method === 'POST' && p === '/api/p/always-on-intent/sensor-registry/toggle') {
      const cat = await envProbe.setSensorEnabled(String(body.sensorKey || ''), Boolean(body.enabled));
      const activeDropInCount = dropInRunner.reload(envProbe.getLoadedModules());
      return { status: 200, data: { ok: true, envCatalog: cat, activeDropInCount } };
    }
    return null;
  }

  // 4. Register HTTP workbench & API routes (`capability: route`)
  // Supports BOTH PluginHost `(req, res, routeCtx)` AND HPA Gateway pure-DTO `(payload)`!
  const httpHandler = async (reqOrPayload, res, routeCtx = {}) => {
    const isHpaDto = !res || typeof res.writeHead !== 'function';
    if (isHpaDto) {
      const payload = (reqOrPayload && typeof reqOrPayload === 'object') ? reqOrPayload : {};
      const method = String(payload.method || 'GET').toUpperCase();
      const rawPath = String(payload.path || '/api/p/always-on-intent/status').replace(/\/+$/, '') || '/';
      const p = rawPath === '/api/p/always-on-intent' ? '/api/p/always-on-intent/status' : rawPath;
      const body = (payload.body && typeof payload.body === 'object') ? payload.body : {};
      const hit = await dispatchJsonApi(method, p, body);
      if (hit) return hit.data;
      return { ok: false, error: 'always-on-intent 路由不存在: ' + rawPath };
    }

    const req = reqOrPayload;
    if (!isLoopbackReq(req)) {
      return sendJson(res, 403, { ok: false, error: 'loopback only' });
    }
    const rawPath =
      typeof routeCtx === 'string'
        ? routeCtx
        : (routeCtx && routeCtx.pathname) ||
          req.pathname ||
          (() => {
            try { return new URL(req.url || '/', 'http://127.0.0.1').pathname; } catch { return ''; }
          })();
    const p = String(rawPath || '').replace(/\/+$/, '') || '/';
    const method = String(req.method || 'GET').toUpperCase();

    // Defense-in-depth write auth matching `dejavu/lib/http.mjs`: when token.txt exists on disk, require valid header
    if (method !== 'GET' && method !== 'HEAD') {
      const expectedTok = readDiskToken(dataDir);
      if (expectedTok) {
        const givenTok = extractPresentedToken(req);
        if (!timingSafeEqualStr(givenTok, expectedTok)) {
          return sendJson(res, 401, { ok: false, error: 'unauthorized: valid soul token required' });
        }
      }
    }

    try {
      if (method === 'GET' && (p === '/api/p/always-on-intent/ui' || p === '/api/p/always-on-intent')) {
        let html = fs.readFileSync(uiPath, 'utf8');
        const tok = readDiskToken(dataDir);
        if (tok) {
          const inject = `<script>window.__SOUL_TOKEN=${JSON.stringify(tok)};</script>`;
          html = html.includes('</head>') ? html.replace('</head>', inject + '\n</head>') : (inject + html);
        }
        return sendText(res, 200, 'text/html; charset=utf-8', html);
      }
      if (method === 'GET' && p === '/api/p/always-on-intent/docs/user') {
        const md = fs.existsSync(userDocPath) ? fs.readFileSync(userDocPath, 'utf8') : 'User guide not found';
        return sendText(res, 200, 'text/markdown; charset=utf-8', md);
      }
      if (method === 'GET' && p === '/api/p/always-on-intent/docs/model') {
        const md = fs.existsSync(modelDocPath) ? fs.readFileSync(modelDocPath, 'utf8') : 'Model guide not found';
        return sendText(res, 200, 'text/markdown; charset=utf-8', md);
      }
      if (method === 'GET' && p === '/api/p/always-on-intent/docs/sensor-spec') {
        const md = fs.existsSync(sensorSpecPath) ? fs.readFileSync(sensorSpecPath, 'utf8') : 'Sensor spec not found';
        return sendText(res, 200, 'text/markdown; charset=utf-8', md);
      }
      if (method === 'GET' && p === '/api/p/always-on-intent/docs/playbook') {
        const md = fs.existsSync(playbookDocPath) ? fs.readFileSync(playbookDocPath, 'utf8') : 'AI cold-start playbook not found';
        return sendText(res, 200, 'text/markdown; charset=utf-8', md);
      }
      if (method === 'GET' && p === '/api/p/always-on-intent/events') {
        res.writeHead(200, {
          'Content-Type': 'text/event-stream; charset=utf-8',
          'Cache-Control': 'no-cache',
          Connection: 'keep-alive',
        });
        res.write(`event: hello\ndata: ${JSON.stringify({ ok: true })}\n\n`);
        orchestrator.addSseClient(res);
        req.on('close', () => orchestrator.removeSseClient(res));
        return;
      }

      const body = method === 'GET' || method === 'HEAD' ? {} : await readBodyJson(req);
      const hit = await dispatchJsonApi(method, p, body);
      if (hit) return sendJson(res, hit.status, hit.data);
      return sendJson(res, 404, { ok: false, error: 'always-on-intent 路由不存在: ' + p });
    } catch (e) {
      return sendJson(res, 500, { ok: false, error: String(e?.message || e) });
    }
  };

  ctx.registerRoute('*', '/api/p/always-on-intent', httpHandler);
  if (!isHpaLegacy) {
    ctx.registerRoute('*', '/api/p/always-on-intent/*', httpHandler);
  }

  // 5. Register Agent Tools (`capability: tool`, every tool carries Harness `digest`) & MCP Tool (`capability: mcp`)
  ctx.registerTool({
    name: 'always_on_status',
    description: '查看常驻主动意图状态机的规则书、触发器、Soul 模型列表与各环节策略、绑定真会话状态、画像快照及下次审计时间（只读）。',
    parameters: { type: 'object', properties: {} },
    digest: { kind: 'json', targetArgs: [], foldPolicy: 'turn-end' },
    handler: async () => await orchestrator.getFullStatus(),
  });

  // Distinct read-only MCP probe name avoids TOOL_ALREADY_EXISTS under HPA legacyBridge
  if (typeof ctx.registerMcpTool === 'function') {
    ctx.registerMcpTool({
      name: 'always_on_intent_snapshot',
      description: '只读获取常驻主动意图状态机当前快照（规则书版本、模型策略、绑定会话、活跃搭话与审计健康度）。',
      readOnly: true,
      inputSchema: { type: 'object', properties: {} },
      digest: { kind: 'json', targetArgs: [], foldPolicy: 'turn-end' },
      handler: async () => await orchestrator.getFullStatus(),
    });
  }

  ctx.registerTool({
    name: 'always_on_init_profile',
    description: '经用户确认后，应用常驻主动意图的冷启动起步档位与用户置顶勿扰底线（pinned）。',
    parameters: {
      type: 'object',
      properties: {
        preset: {
          type: 'string',
          enum: ['companion_balanced', 'troubleshoot_only', 'observe_48h', 'manual_direct'],
          description: '起步档位：companion_balanced / troubleshoot_only / observe_48h / manual_direct',
        },
        dndCategories: {
          type: 'array',
          items: { type: 'string' },
          description: '绝对勿扰的应用类别列表（如 ["game"]）',
        },
      },
      required: ['preset'],
    },
    digest: { kind: 'json', targetArgs: ['preset', 'dndCategories'], foldPolicy: 'turn-end' },
    handler: async (args = {}) => await orchestrator.applyInitProfile(args),
  });

  ctx.registerTool({
    name: 'always_on_feedback',
    description: '记录用户对最近一次主动搭话或轻气泡的反馈（accept / reject / dismiss / ambient_escalated / ambient_dismissed），供 12h 审计闭环迭代。',
    parameters: {
      type: 'object',
      properties: {
        action: {
          type: 'string',
          enum: ['accept', 'reject', 'dismiss', 'ambient_escalated', 'ambient_dismissed'],
        },
        appCategory: { type: 'string', description: '可选应用类别（ambient 反馈时）' },
      },
      required: ['action'],
    },
    digest: { kind: 'json', targetArgs: ['action', 'appCategory'], foldPolicy: 'turn-end' },
    handler: async (args = {}) => await orchestrator.handleFeedback(args),
  });

  ctx.registerTool({
    name: 'always_on_model_policy',
    description: '查询或更新常驻状态机三个环节（judging / expanding / audit）的模型、思考强度与 maxTokens（null 表示不限）。',
    parameters: {
      type: 'object',
      properties: {
        resetToDefault: { type: 'boolean', description: '设为 true 时恢复默认策略（优先 DeepSeek 官 Key）' },
        judging: { type: 'object', description: '{ provider, model, thinking, maxTokens }' },
        expanding: { type: 'object', description: '{ provider, model, thinking, maxTokens }' },
        audit: { type: 'object', description: '{ provider, model, thinking, maxTokens }' },
      },
    },
    digest: { kind: 'json', targetArgs: ['resetToDefault'], foldPolicy: 'turn-end' },
    handler: async (args = {}) => {
      if (!args || (!args.resetToDefault && !args.judging && !args.expanding && !args.audit)) {
        return {
          ok: true,
          modelPolicy: orchestrator.getEffectiveModelPolicy(),
          modelCatalog: orchestrator.getModelCatalog(),
        };
      }
      return orchestrator.updateModelPolicy(args);
    },
  });

  ctx.registerTool({
    name: 'always_on_propose_trigger',
    description: '向用户提交一条新的持久型可扩展触发点提案（仅允许基于本机 envCatalog 中 available=true 的探针，严格进入 PROPOSED 待用户审批）。',
    parameters: {
      type: 'object',
      properties: {
        id: { type: 'string', description: '唯一 ID（ASCII 字母/数字/_/-）' },
        source: { type: 'string', enum: ['model_timer', 'model_watch'] },
        kind: { type: 'string', description: '触发类型（内置或 sensor:/life:/task:/custom:<slug>）' },
        target: { type: 'string', description: '目标进程或任务简短标识' },
        cooldownSec: { type: 'number', description: '建议冷却秒数（300~21600）' },
        label: { type: 'string', description: '给用户看的简短中文名称（<=24字）' },
        domain: { type: 'string', enum: ['task', 'life', 'mixed'] },
        description: { type: 'string', description: '简短说明触发条件与价值（<=80字）' },
        sensorKey: { type: 'string', description: '对应 envCatalog 中可用的 sensorKey' },
      },
      required: ['id', 'source', 'target'],
    },
    digest: { kind: 'json', targetArgs: ['id', 'kind', 'sensorKey'], foldPolicy: 'turn-end' },
    handler: async (args = {}) => {
      const src = args.source === 'model_timer' ? 'model_timer' : 'model_watch';
      return await rust.rpc({
        cmd: 'propose_trigger',
        id: String(args.id || ''),
        source: src,
        kind: String(args.kind || src),
        target: String(args.target || ''),
        cooldownSec: Number(args.cooldownSec || 900),
        label: String(args.label || ''),
        domain: String(args.domain || 'mixed'),
        description: String(args.description || ''),
        sensorKey: String(args.sensorKey || src),
        nowMs: Date.now(),
      });
    },
  });

  ctx.registerTool({
    name: 'always_on_emotion_config',
    description: '查看或维护常驻状态机情绪引擎：支持开关、设置初始化倾向系数并按本机历史语料校准、直接微调情绪参数（灵敏度/门槛/张力/防复读）以及编辑或锁定单条规则的情绪池。',
    parameters: {
      type: 'object',
      properties: {
        action: {
          type: 'string',
          enum: ['status', 'toggle', 'calibrate', 'update_profile', 'upsert_rule_pool', 'toggle_rule_lock', 'reset_rule_pool'],
          description: '操作类型（默认 status 只读查看）',
        },
        enabled: { type: 'boolean', description: 'action=toggle 时启停情绪引擎' },
        biasPreset: { type: 'string', enum: ['balanced', 'lively', 'gentle', 'tsundere', 'calm'] },
        sensitivityOverrides: { type: 'object', description: '校准初始化时按情绪锁定的倾向系数（0.30~2.00）' },
        sampleLimit: { type: 'number', description: '历史语料采样上限（20~500）' },
        autoDampDominant: { type: 'boolean', description: '是否自动阻尼占比超 48% 的单一未锁定情绪' },
        profilePatch: { type: 'object', description: 'action=update_profile 时要更新的参数（含 emotionSensitivities / applyPreset / importProfile）' },
        ruleId: { type: 'string', description: '目标规则 ID' },
        items: { type: 'array', description: '逐规则情绪池项数组 [{ emotion, weight }]（1~3 项不同情绪簇）' },
        locked: { type: 'boolean', description: '是否锁定该规则的情绪池，防止 12h 审计覆盖' },
      },
    },
    digest: { kind: 'json', targetArgs: ['action', 'biasPreset', 'ruleId'], foldPolicy: 'turn-end' },
    handler: async (args = {}) => {
      const act = String(args.action || 'status').toLowerCase();
      const rb = await rust.rpc({ cmd: 'get_rulebook' }).catch(() => ({ rules: [] }));
      const rules = rb?.rules || [];
      if (act === 'toggle') {
        const r = emotionEngine.setEnabled(Boolean(args.enabled));
        return { ...r, emotion: emotionEngine.getStatusSnapshot(rules) };
      }
      if (act === 'calibrate') {
        const r = emotionEngine.calibrate({
          biasPreset: args.biasPreset,
          sensitivityOverrides: args.sensitivityOverrides,
          sampleLimit: args.sampleLimit,
          autoDampDominant: args.autoDampDominant,
        });
        return { ...r, emotion: emotionEngine.getStatusSnapshot(rules) };
      }
      if (act === 'update_profile') {
        const r = emotionEngine.updateProfile(args.profilePatch || {});
        return { ...r, emotion: emotionEngine.getStatusSnapshot(rules) };
      }
      if (act === 'upsert_rule_pool') {
        const matchedRule = rules.find((r) => r.id === String(args.ruleId || '')) || null;
        const r = emotionEngine.upsertRulePool({
          ruleId: args.ruleId,
          items: Array.isArray(args.items) ? args.items : [],
          locked: typeof args.locked === 'boolean' ? args.locked : null,
          rule: matchedRule,
        });
        return { ...r, emotion: emotionEngine.getStatusSnapshot(rules) };
      }
      if (act === 'toggle_rule_lock') {
        const matchedRule = rules.find((r) => r.id === String(args.ruleId || '')) || null;
        const r = emotionEngine.toggleRulePoolLock(args.ruleId, Boolean(args.locked), matchedRule);
        return { ...r, emotion: emotionEngine.getStatusSnapshot(rules) };
      }
      if (act === 'reset_rule_pool') {
        const r = emotionEngine.resetRulePool(args.ruleId);
        return { ...r, emotion: emotionEngine.getStatusSnapshot(rules) };
      }
      return { ok: true, emotion: emotionEngine.getStatusSnapshot(rules) };
    },
  });

  ctx.onDispose(async () => {
    clearManagedTimer(ctx, tickTimer);
    clearManagedTimer(ctx, auditTimer);
    clearManagedTimer(ctx, profileTimer);
    // 借用方没占引用计数，解除时不能去减主实例的计数
    if (!borrowed) await releaseRuntime(poolKey, log, ctx);
  });

  const info = rust.info();
  const curSettings = orchestrator.getSettings();
  log(
    `always-on-intent v2.5.0 已激活（引擎=${info.backend}${info.pid ? ` PID=${info.pid}` : ''}，复用=${reused}，情绪引擎=${emotionEngine.isEnabled() ? '开启' : '停用'}，实时感知=${curSettings.sensorEnabled ? '开启' : '暂停'}，默认出口=Soul真会话）`
  );
}

export function deactivate() {
  // 资源清理均由 ctx.onDispose / HPA resource 托管精确回收
}
