// src/plugins/peer-watchdog-plugin.mjs —— Soul 侧双核互备自愈看护插件（PeerWatchdog）
// ============================================================================
// 职责：
//   独立监控对端 DSH（及可配置的自定义对端节点），以 3 级自愈状态机 + 指数退避熔断器实现受控拉回；
//   当熔断跳闸或启动即崩时，严守跨宿主安全红线（HOST_MUTATION_POLICY = 'read-only-proposal'），
//   绝不擅自修改对端任何源码，仅产出结构化救援诊断报告 + 人工审批修复提案 + 原子指针回滚候选列表。
//
// 符合 PluginHost 协议：
//   { id: 'peer-watchdog', name: '双核互备自愈看护', version: '1.0.0', category: 'resilience', activate(ctx), deactivate() }

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawn } from 'node:child_process';
import {
  HOST_MUTATION_POLICY,
  createHostPatchProposal,
  guardHostMutationAction,
} from '../organs/autonomy.mjs';
import { redactBody, redactText } from '../organs/guard.mjs';
import { redactHome } from '../util/redact-home.mjs';

export const WATCHDOG_HOST_MUTATION_POLICY = HOST_MUTATION_POLICY;
export const DEFAULT_FAIL_THRESHOLD = 3;
export const DEFAULT_CIRCUIT_WINDOW_MS = 10 * 60 * 1000; // 10 分钟滑动窗口
export const DEFAULT_MAX_HEALS_IN_WINDOW = 3;            // 10 分钟内最多拉回 3 次
export const DEFAULT_BACKOFF_SCHEDULE_MS = Object.freeze([5000, 15000, 45000]); // 5s → 15s → 45s
export const DEFAULT_PROBE_INTERVAL_MS = 30000;
export const DEFAULT_PROBE_TIMEOUT_MS = 3000;
export const DEFAULT_MAX_LOG_BYTES = 2 * 1024 * 1024; // 单文件 2 MB 自动轮转为 .1
export const DEFAULT_PERSIST_INTERVAL_MS = 30 * 60 * 1000; // 同类连续失败距上次落盘 >= 30m 才再落盘
export const DEFAULT_PERSIST_MILESTONES = Object.freeze([1, 5, 20, 100]);
export const DEFAULT_ALLOWED_LAUNCHERS = Object.freeze([
  'dsh.exe',
  'deepseek harness.exe',
  'deepseek-harness.exe',
  'node.exe',
  'node',
  'dsh-launcher',
]);

const SEMVER_RE = /^(\d+)\.(\d+)\.(\d+)(?:-[a-zA-Z0-9._-]+)?$/;
const SHELL_META_RE = /[;&|`$><\r\n]/;

function compareSemverDesc(a, b) {
  const ma = SEMVER_RE.exec(String(a || ''));
  const mb = SEMVER_RE.exec(String(b || ''));
  if (!ma && !mb) return String(b).localeCompare(String(a));
  if (!ma) return 1;
  if (!mb) return -1;
  for (let i = 1; i <= 3; i++) {
    const diff = Number(mb[i]) - Number(ma[i]);
    if (diff !== 0) return diff;
  }
  return String(b).localeCompare(String(a));
}

const fileWriteQueues = new Map();

/**
 * 异步追加 JSONL（按路径串行防竞态）+ 超过 maxLogBytes（默认 2 MB）自动轮转为 .1 备份并重开。
 */
export function safeAppendJsonlAsync(filePath, obj, maxLogBytes = DEFAULT_MAX_LOG_BYTES) {
  if (!filePath) return Promise.resolve(false);
  const line = JSON.stringify(obj) + '\n';
  const limit = Number.isFinite(Number(maxLogBytes)) && Number(maxLogBytes) > 0
    ? Number(maxLogBytes)
    : DEFAULT_MAX_LOG_BYTES;
  const prev = fileWriteQueues.get(filePath) || Promise.resolve();
  const task = prev.catch(() => {}).then(async () => {
    try {
      await fs.promises.mkdir(path.dirname(filePath), { recursive: true });
      try {
        const st = await fs.promises.stat(filePath);
        if (st.isFile() && st.size >= limit) {
          const backup = filePath + '.1';
          try { await fs.promises.rm(backup, { force: true }); } catch {}
          await fs.promises.rename(filePath, backup);
        }
      } catch { /* 文件不存在，无需轮转 */ }
      await fs.promises.appendFile(filePath, line, 'utf8');
      return true;
    } catch {
      return false;
    }
  });
  fileWriteQueues.set(filePath, task);
  task.finally(() => {
    if (fileWriteQueues.get(filePath) === task) fileWriteQueues.delete(filePath);
  });
  return task;
}

function readTailLinesRedacted(filePath, maxBytes = 8192, maxLines = 20) {
  if (!filePath) return null;
  try {
    if (!fs.existsSync(filePath) || !fs.statSync(filePath).isFile()) return null;
    const st = fs.statSync(filePath);
    const start = Math.max(0, st.size - maxBytes);
    const len = st.size - start;
    const fd = fs.openSync(filePath, 'r');
    const buf = Buffer.alloc(len);
    try {
      fs.readSync(fd, buf, 0, len, start);
    } finally {
      try { fs.closeSync(fd); } catch {}
    }
    const rawLines = buf.toString('utf8').split(/\r?\n/).filter((l) => l.trim().length > 0);
    return {
      file: redactHome(filePath),
      lines: rawLines.slice(-maxLines).map((l) => redactHome(redactBody(l)).slice(0, 400)),
    };
  } catch {
    return null;
  }
}

function samplePeerLogs(logFiles) {
  const out = [];
  if (!Array.isArray(logFiles)) return out;
  for (const f of logFiles) {
    const sampled = readTailLinesRedacted(f);
    if (sampled && sampled.lines.length) out.push(sampled);
  }
  return out;
}

/**
 * 扫描目标安装目录 <appDir>/app/current.txt 与同级历史健康版本目录（纯只读）。
 */
export function inspectRollbackCandidates(appDir) {
  if (!appDir) {
    return { available: false, appDir: null, currentVersion: null, versions: [], recommendedPrevious: null, reason: '未配置 appDir' };
  }
  const resolvedRoot = path.resolve(String(appDir));
  const appSubDir = path.join(resolvedRoot, 'app');
  const currentTxt = path.join(appSubDir, 'current.txt');
  if (!fs.existsSync(currentTxt)) {
    return {
      available: false,
      appDir: redactHome(resolvedRoot),
      currentVersion: null,
      versions: [],
      recommendedPrevious: null,
      reason: '缺少 app/current.txt',
    };
  }

  let currentVersion = '';
  try {
    currentVersion = fs.readFileSync(currentTxt, 'utf8').replace(/^\uFEFF/, '').trim();
  } catch {
    currentVersion = '';
  }

  let entries = [];
  try {
    entries = fs.readdirSync(appSubDir, { withFileTypes: true });
  } catch {
    entries = [];
  }

  const allVersions = entries
    .filter((e) => e.isDirectory() && SEMVER_RE.test(e.name))
    .map((e) => e.name)
    .sort(compareSemverDesc);

  const rollbackCandidates = allVersions.filter((v) => v !== currentVersion);
  const olderThanCurrent = rollbackCandidates.filter((v) => !currentVersion || compareSemverDesc(currentVersion, v) < 0);
  const recommendedPrevious = olderThanCurrent[0] || rollbackCandidates[0] || null;

  return {
    available: Boolean(currentVersion && rollbackCandidates.length > 0),
    appDir: redactHome(resolvedRoot),
    currentVersion: currentVersion || null,
    versions: rollbackCandidates,
    allVersions,
    recommendedPrevious,
    reason: rollbackCandidates.length ? null : '没有可供回滚的上一健康版本目录',
  };
}

/**
 * 原子切换 <appDir>/app/current.txt 指针至上一健康版本（绝不修改任何源码目录内容）。
 */
export function performAtomicPointerRollback(appDir, { targetVersion = null, reason = 'manual-rollback', nowMs = Date.now() } = {}) {
  if (!appDir) {
    return { ok: false, code: 'APP_DIR_MISSING', error: '目标对端未配置 appDir，无法回滚' };
  }
  const resolvedRoot = path.resolve(String(appDir));
  const appSubDir = path.join(resolvedRoot, 'app');
  const currentTxt = path.join(appSubDir, 'current.txt');
  const info = inspectRollbackCandidates(resolvedRoot);
  if (!info.currentVersion) {
    return { ok: false, code: 'CURRENT_TXT_MISSING', error: info.reason || 'app/current.txt 不存在或为空' };
  }
  if (!info.versions.length) {
    return { ok: false, code: 'NO_ROLLBACK_VERSION', error: '未发现可供回滚的上一健康版本目录', currentVersion: info.currentVersion };
  }

  const chosen = targetVersion ? String(targetVersion).trim() : info.recommendedPrevious;
  if (!chosen || !SEMVER_RE.test(chosen)) {
    return { ok: false, code: 'INVALID_TARGET_VERSION', error: '目标版本号格式非法: ' + String(chosen || '') };
  }
  if (chosen === info.currentVersion) {
    return { ok: false, code: 'ALREADY_ON_VERSION', error: '当前已运行在版本 ' + chosen };
  }
  const targetDir = path.join(appSubDir, chosen);
  if (!fs.existsSync(targetDir) || !fs.statSync(targetDir).isDirectory()) {
    return { ok: false, code: 'TARGET_VERSION_MISSING', error: '目标版本目录不存在: ' + chosen, availableVersions: info.versions };
  }

  // 原子写入临时文件后 rename 替换 current.txt；绝不触碰版本目录内源码
  const tmpFile = currentTxt + '.tmp-' + process.pid + '-' + crypto.randomBytes(3).toString('hex');
  try {
    fs.writeFileSync(tmpFile, chosen + '\n', 'utf8');
    fs.renameSync(tmpFile, currentTxt);
  } catch (e) {
    try { if (fs.existsSync(tmpFile)) fs.unlinkSync(tmpFile); } catch {}
    return { ok: false, code: 'ATOMIC_SWAP_FAILED', error: redactHome(String((e && e.message) || e)) };
  }

  let verified = '';
  try { verified = fs.readFileSync(currentTxt, 'utf8').trim(); } catch {}
  if (verified !== chosen) {
    return { ok: false, code: 'VERIFY_MISMATCH', error: `回滚校验失败：期望 ${chosen}，实读 ${verified}` };
  }

  return {
    ok: true,
    hostMutationPolicy: HOST_MUTATION_POLICY,
    sourceCodeModified: false,
    pointerFile: redactHome(currentTxt),
    fromVersion: info.currentVersion,
    toVersion: chosen,
    reason: String(reason || 'manual-rollback').slice(0, 200),
    at: new Date(nowMs).toISOString(),
  };
}

function normalizePeerConfig(raw, globalCfg) {
  const r = raw && typeof raw === 'object' ? raw : {};
  const id = String(r.id || 'dsh').trim().toLowerCase() || 'dsh';
  const allowedLaunchers = Array.isArray(r.allowedLaunchers)
    ? r.allowedLaunchers
    : (Array.isArray(globalCfg.allowedLaunchers) ? globalCfg.allowedLaunchers : DEFAULT_ALLOWED_LAUNCHERS);
  const backoff = Array.isArray(r.backoffScheduleMs) && r.backoffScheduleMs.length
    ? r.backoffScheduleMs.map((n) => Math.max(0, Number(n) || 0))
    : (Array.isArray(globalCfg.backoffScheduleMs) && globalCfg.backoffScheduleMs.length
      ? globalCfg.backoffScheduleMs.map((n) => Math.max(0, Number(n) || 0))
      : [...DEFAULT_BACKOFF_SCHEDULE_MS]);

  return {
    id,
    name: String(r.name || (id === 'dsh' ? 'DeepSeek Harness (DSH)' : id)),
    healthUrl: r.healthUrl ? String(r.healthUrl).trim() : '',
    healthPath: String(r.healthPath || '/health'),
    appDir: r.appDir ? String(r.appDir) : '',
    logFiles: Array.isArray(r.logFiles) ? r.logFiles.map(String).filter(Boolean) : [],
    autoHeal: r.autoHeal !== undefined ? Boolean(r.autoHeal) : Boolean(globalCfg.autoHeal),
    launcherId: String(r.launcherId || r.command || (id === 'dsh' ? 'dsh.exe' : '')).trim(),
    command: r.command ? String(r.command).trim() : '',
    args: Array.isArray(r.args) ? r.args.map(String) : [],
    cwd: r.cwd ? String(r.cwd) : '',
    allowedLaunchers: allowedLaunchers.map((x) => String(x || '').trim().toLowerCase()).filter(Boolean),
    failThreshold: Math.max(1, Number(r.failThreshold ?? globalCfg.failThreshold) || DEFAULT_FAIL_THRESHOLD),
    circuitWindowMs: Math.max(1000, Number(r.circuitWindowMs ?? globalCfg.circuitWindowMs) || DEFAULT_CIRCUIT_WINDOW_MS),
    maxHealsInWindow: Math.max(1, Number(r.maxHealsInWindow ?? globalCfg.maxHealsInWindow) || DEFAULT_MAX_HEALS_IN_WINDOW),
    backoffScheduleMs: backoff,
    probeTimeoutMs: Math.max(200, Number(r.probeTimeoutMs ?? globalCfg.probeTimeoutMs) || DEFAULT_PROBE_TIMEOUT_MS),
  };
}

function checkLauncherWhitelist(peerCfg) {
  const token = String(peerCfg.launcherId || peerCfg.command || '').trim();
  if (!token) return { allowed: false, reason: '未配置启动器标识或可执行命令（白名单拒绝）' };
  if (SHELL_META_RE.test(token)) {
    return { allowed: false, reason: '启动器命令包含非法 Shell 元字符，已拒绝' };
  }
  for (const arg of peerCfg.args || []) {
    if (SHELL_META_RE.test(String(arg))) {
      return { allowed: false, reason: '启动器参数包含非法 Shell 元字符，已拒绝' };
    }
  }
  const base = path.basename(token).toLowerCase();
  const fullLower = token.toLowerCase();
  const hit = peerCfg.allowedLaunchers.some((w) => w === base || w === fullLower);
  if (!hit) {
    return {
      allowed: false,
      reason: `启动器 "${base}" 不在白名单 [${peerCfg.allowedLaunchers.join(', ')}] 内，拒绝拉起`,
    };
  }
  return { allowed: true, launcher: base };
}

async function defaultProbePeer(peerCfg, { control }) {
  const t0 = Date.now();
  let wsConnected = false;
  let hostOrigin = null;

  if (control) {
    try {
      const snap = typeof control.snapshot === 'function' ? control.snapshot() : [];
      if (Array.isArray(snap)) {
        wsConnected = snap.some((h) => h && String(h.host || '').toLowerCase() === peerCfg.id);
      }
      if (peerCfg.id === 'dsh' && typeof control.hostOrigin === 'function') {
        hostOrigin = control.hostOrigin();
      }
    } catch {}
  }

  let url = peerCfg.healthUrl;
  if (!url && hostOrigin) {
    const cleanPath = peerCfg.healthPath.startsWith('/') ? peerCfg.healthPath : '/' + peerCfg.healthPath;
    url = hostOrigin.replace(/\/+$/, '') + cleanPath;
  }

  if (url) {
    const ctl = new AbortController();
    const timer = setTimeout(() => ctl.abort(), peerCfg.probeTimeoutMs);
    if (timer.unref) timer.unref();
    try {
      const resp = await fetch(url, { method: 'GET', signal: ctl.signal });
      clearTimeout(timer);
      const latencyMs = Date.now() - t0;
      // ★★ 2026-12-09：404 / 405 不等于「对端挂了」，而是「该对端没有这个健康端点」。
      //   DSH 侧只有带鉴权的 /api/health，没有 /health —— 原来这里一律判故障，
      //   实测 dsh 这条腿连续 2830 次 degraded、lastHealthyAt 永远是 null，看门狗等于失效。
      //   现在：404/405 且 WS 控制通道在线 → 判活（via 标出这段来历）；WS 也不在线 → 仍然判故障。
      if ((resp.status === 404 || resp.status === 405) && wsConnected) {
        return { ok: true, latencyMs, statusCode: resp.status, wsConnected: true, via: 'ws-control(no-health-endpoint)' };
      }
      if (resp.ok) {
        return { ok: true, latencyMs, statusCode: resp.status, wsConnected, via: 'http' };
      }
      return {
        ok: false,
        latencyMs,
        statusCode: resp.status,
        wsConnected,
        via: 'http',
        error: `HTTP ${resp.status}`,
      };
    } catch (e) {
      clearTimeout(timer);
      return {
        ok: false,
        latencyMs: Date.now() - t0,
        wsConnected,
        via: 'http',
        error: redactText((e && e.message) || String(e), 200),
      };
    }
  }

  if (wsConnected) {
    return { ok: true, latencyMs: Date.now() - t0, wsConnected: true, via: 'ws-control' };
  }

  return {
    ok: false,
    latencyMs: Date.now() - t0,
    wsConnected: false,
    via: 'ws-control',
    error: '对端 WS 未连接且未解析到 healthUrl',
  };
}

async function defaultSpawnLauncher(peerCfg) {
  if (!peerCfg.command) {
    return { ok: false, error: '未配置可执行命令 command，无法拉起对端进程' };
  }
  return new Promise((resolve) => {
    try {
      const child = spawn(peerCfg.command, peerCfg.args || [], {
        cwd: peerCfg.cwd || (peerCfg.appDir || undefined),
        detached: true,
        windowsHide: true,
        stdio: 'ignore',
      });
      let settled = false;
      child.on('error', (err) => {
        if (settled) return;
        settled = true;
        resolve({ ok: false, crashOnStart: true, error: redactHome(String((err && err.message) || err)) });
      });
      child.unref();
      if (!settled) {
        settled = true;
        resolve({ ok: true, pid: child.pid || null, command: path.basename(peerCfg.command) });
      }
    } catch (e) {
      resolve({ ok: false, crashOnStart: true, error: redactHome(String((e && e.message) || e)) });
    }
  });
}

/**
 * 创建 Soul 侧双核互备自愈看护插件（PeerWatchdog）。
 */
export function createPeerWatchdogPlugin({
  dataDir = null,
  control = null,
  config = {},
  probeFn = null,
  launcherFn = null,
  log = () => {},
  nowFn = Date.now,
  onStateChange = null,
} = {}) {
  const cfg = config && typeof config === 'object' ? config : {};
  const maxLogBytes = Number.isFinite(Number(cfg.maxLogBytes)) && Number(cfg.maxLogBytes) > 0
    ? Number(cfg.maxLogBytes)
    : DEFAULT_MAX_LOG_BYTES;
  const persistIntervalMs = Number.isFinite(Number(cfg.persistIntervalMs)) && Number(cfg.persistIntervalMs) >= 0
    ? Number(cfg.persistIntervalMs)
    : DEFAULT_PERSIST_INTERVAL_MS;
  const persistMilestones = new Set(
    Array.isArray(cfg.persistMilestones) && cfg.persistMilestones.length
      ? cfg.persistMilestones.map((n) => Math.max(1, Math.floor(Number(n) || 1)))
      : DEFAULT_PERSIST_MILESTONES,
  );
  const watchdogDir = dataDir ? path.join(path.resolve(dataDir), 'watchdog') : null;
  const incidentsFile = watchdogDir ? path.join(watchdogDir, 'incidents.jsonl') : null;
  const proposalsFile = watchdogDir ? path.join(watchdogDir, 'proposals.jsonl') : null;
  const rollbacksFile = watchdogDir ? path.join(watchdogDir, 'rollbacks.jsonl') : null;
  const pendingWrites = new Set();

  function enqueuePersist(filePath, obj) {
    if (!filePath) return Promise.resolve(false);
    const p = safeAppendJsonlAsync(filePath, obj, maxLogBytes);
    pendingWrites.add(p);
    p.finally(() => pendingWrites.delete(p));
    return p;
  }

  async function flushWrites() {
    while (pendingWrites.size > 0) {
      await Promise.allSettled([...pendingWrites]);
    }
  }

  function makeThrottleTracker() {
    return {
      count: 0,
      lastPersistAt: 0,
      lastState: null,
      lastSignature: null,
      persistedCount: 0,
      suppressedCount: 0,
    };
  }

  function evaluatePersistThrottle(tracker, { state, signature, now, force = false }) {
    if (force) {
      tracker.count = 1;
      tracker.lastPersistAt = now;
      tracker.lastState = state;
      tracker.lastSignature = signature;
      tracker.persistedCount += 1;
      return { persist: true, reason: 'forced', streak: tracker.count };
    }
    const changed = tracker.lastState !== state || tracker.lastSignature !== signature;
    if (changed) {
      tracker.count = 1;
      tracker.lastPersistAt = now;
      tracker.lastState = state;
      tracker.lastSignature = signature;
      tracker.persistedCount += 1;
      return { persist: true, reason: 'transition', streak: 1 };
    }
    tracker.count += 1;
    const hitMilestone = persistMilestones.has(tracker.count) || (tracker.count > 100 && tracker.count % 100 === 0);
    const hitInterval = persistIntervalMs > 0 && (now - tracker.lastPersistAt) >= persistIntervalMs;
    if (hitMilestone || hitInterval) {
      tracker.lastPersistAt = now;
      tracker.persistedCount += 1;
      return { persist: true, reason: hitMilestone ? 'milestone' : 'interval', streak: tracker.count };
    }
    tracker.suppressedCount += 1;
    return { persist: false, reason: 'throttled', streak: tracker.count };
  }

  const rawPeers = Array.isArray(cfg.peers) && cfg.peers.length
    ? cfg.peers
    : [{ id: cfg.peerId || 'dsh', ...cfg }];

  const peers = new Map();
  for (const rp of rawPeers) {
    const pCfg = normalizePeerConfig(rp, cfg);
    peers.set(pCfg.id, {
      config: pCfg,
      state: 'healthy',            // 'healthy' | 'degraded' | 'healing' | 'circuit-open'
      rescueNeeded: false,
      consecutiveFailures: 0,
      totalProbes: 0,
      totalFailures: 0,
      totalHeals: 0,
      healTimestamps: [],          // 10 分钟滑动窗口内的拉回时间戳
      nextHealAllowedAt: 0,        // 指数退避下一次允许拉回时间
      lastProbeAt: null,
      lastHealthyAt: null,
      lastFailureAt: null,
      lastLatencyMs: null,
      lastError: null,
      lastWsConnected: null,
      lastIncident: null,
      lastProposal: null,
      lastHealResult: null,
      lastRollback: null,
      probing: false,
      incidentThrottle: makeThrottleTracker(),
      proposalThrottle: makeThrottleTracker(),
    });
  }

  const recentIncidents = [];
  const recentProposals = [];
  const recentRollbacks = [];
  let activeTimer = null;
  let activeCtx = null;
  const manualDisposers = [];

  function nowMs() {
    const t = Number(nowFn());
    return Number.isFinite(t) ? t : Date.now();
  }

  function nowIso(ms = nowMs()) {
    return new Date(ms).toISOString();
  }

  function emitLog(msg) {
    const line = '[peer-watchdog] ' + redactHome(String(msg || ''));
    try {
      if (activeCtx && typeof activeCtx.log === 'function') activeCtx.log(line);
      else log(line);
    } catch {}
  }

  function transition(rec, nextState, detail = {}) {
    const prev = rec.state;
    rec.state = nextState;
    rec.rescueNeeded = nextState === 'circuit-open';
    if (prev !== nextState && typeof onStateChange === 'function') {
      try {
        onStateChange({
          peerId: rec.config.id,
          from: prev,
          to: nextState,
          rescueNeeded: rec.rescueNeeded,
          at: nowIso(),
          ...detail,
        });
      } catch {}
    }
  }

  function pruneHealWindow(rec, t) {
    const cutoff = t - rec.config.circuitWindowMs;
    rec.healTimestamps = rec.healTimestamps.filter((ts) => ts > cutoff);
  }

  function recordIncident(rec, probeRes, extra = {}) {
    const t = nowMs();
    const errText = redactText((probeRes && probeRes.error) || rec.lastError || 'unknown', 240);
    const forcePersist = Boolean(extra && extra.trigger === 'manual');
    const decision = evaluatePersistThrottle(rec.incidentThrottle, {
      state: rec.state,
      signature: errText,
      now: t,
      force: forcePersist,
    });
    const incident = {
      incidentId: 'inc-' + t.toString(36) + '-' + crypto.randomBytes(3).toString('hex'),
      peerId: rec.config.id,
      at: nowIso(t),
      state: rec.state,
      consecutiveFailures: rec.consecutiveFailures,
      lastHealthyAt: rec.lastHealthyAt,
      lastLatencyMs: probeRes && Number.isFinite(probeRes.latencyMs) ? probeRes.latencyMs : rec.lastLatencyMs,
      lastError: errText,
      wsConnected: probeRes && typeof probeRes.wsConnected === 'boolean' ? probeRes.wsConnected : rec.lastWsConnected,
      healsInWindow: rec.healTimestamps.length,
      maxHealsInWindow: rec.config.maxHealsInWindow,
      hostMutationPolicy: HOST_MUTATION_POLICY,
      sourceCodeModified: false,
      logTail: decision.persist ? samplePeerLogs(rec.config.logFiles) : [],
      persisted: decision.persist,
      persistReason: decision.reason,
      ...extra,
    };
    rec.lastIncident = incident;
    recentIncidents.push(incident);
    if (recentIncidents.length > 50) recentIncidents.shift();
    if (decision.persist) {
      enqueuePersist(incidentsFile, incident);
    }
    return incident;
  }

  function createRescueReport(rec, incident, reason) {
    const t = nowMs();
    const rollbackInfo = inspectRollbackCandidates(rec.config.appDir);
    const reasonText = String(reason || '对端在熔断窗口内反复失联或启动即崩，已停止自动拉起并严禁自动修改源码');
    const decision = evaluatePersistThrottle(rec.proposalThrottle, {
      state: rec.state,
      signature: reasonText,
      now: t,
      force: Boolean(incident && incident.trigger === 'manual'),
    });
    // 严格调用 autonomy.mjs 的跨宿主只读修复提案生成器，确保硬不变量一致
    const patchProposal = createHostPatchProposal({
      host: rec.config.name,
      hostId: rec.config.id,
      anomaly: 'peer-watchdog-circuit-open',
      reason: reasonText,
      riskLevel: 'high',
      now: t,
      suggestedChanges: [
        { summary: '人工检查诊断快照（incidents.jsonl）与对端退出日志定位根因' },
        ...(rollbackInfo.recommendedPrevious
          ? [{ summary: `可使用 dualcore_rollback 将 app/current.txt 原子回滚至上一健康版本 ${rollbackInfo.recommendedPrevious}` }]
          : [{ summary: '修复对端故障后由人工确认并重新拉起服务' }]),
      ],
      diagnostics: {
        incidentId: incident ? incident.incidentId : null,
        consecutiveFailures: rec.consecutiveFailures,
        healsInWindow: rec.healTimestamps.length,
        maxHealsInWindow: rec.config.maxHealsInWindow,
        circuitWindowMs: rec.config.circuitWindowMs,
        lastError: rec.lastError,
        lastHealthyAt: rec.lastHealthyAt,
        availableRollbackVersions: rollbackInfo.versions,
        recommendedRollbackVersion: rollbackInfo.recommendedPrevious,
      },
    });

    const report = {
      reportId: 'rescue-' + t.toString(36) + '-' + crypto.randomBytes(3).toString('hex'),
      peerId: rec.config.id,
      at: nowIso(t),
      state: rec.state,
      rescueNeeded: true,
      hostMutationPolicy: HOST_MUTATION_POLICY,
      sourceCodeModified: false,
      incidentId: incident ? incident.incidentId : null,
      persisted: decision.persist,
      persistReason: decision.reason,
      patchProposal,
      rollback: rollbackInfo,
    };
    rec.lastProposal = report;
    recentProposals.push(report);
    if (recentProposals.length > 30) recentProposals.shift();
    if (decision.persist) {
      enqueuePersist(proposalsFile, report);
    }
    return report;
  }

  async function attemptHeal(rec, { manual = false, force = false, incident = null } = {}) {
    const t = nowMs();
    pruneHealWindow(rec, t);

    // 绝对安全红线：禁止任何源码修改动作（二次校验 autonomy.guardHostMutationAction）
    const codeGuard = guardHostMutationAction({
      action: 'peer-process-heal',
      host: rec.config.name,
      hostId: rec.config.id,
      autonomous: !manual,
      mutatesHostSource: false,
      mutatesHostPlugin: false,
      restartsHost: false,
    });
    if (!codeGuard.allowed) {
      return { ok: false, healed: false, code: 'HOST_MUTATION_FORBIDDEN', patchProposal: codeGuard.patchProposal };
    }

    // 1. 授权开关校验（自动模式必须 autoHeal: true）
    if (!manual && !rec.config.autoHeal) {
      const rescue = createRescueReport(rec, incident, '对端连续失联但 autoHeal=false（未授权自动拉起），仅生成只读诊断提案');
      return {
        ok: false,
        healed: false,
        code: 'AUTO_HEAL_DISABLED',
        state: rec.state,
        rescueNeeded: true,
        patchProposal: rescue.patchProposal,
        rollback: rescue.rollback,
      };
    }

    // 2. 启动器白名单校验
    const wl = checkLauncherWhitelist(rec.config);
    if (!wl.allowed) {
      transition(rec, 'circuit-open', { reason: wl.reason });
      const rescue = createRescueReport(rec, incident, wl.reason);
      return {
        ok: false,
        healed: false,
        code: 'LAUNCHER_NOT_WHITELISTED',
        error: wl.reason,
        state: rec.state,
        rescueNeeded: true,
        patchProposal: rescue.patchProposal,
        rollback: rescue.rollback,
      };
    }

    // 3. 熔断器窗口校验（10 分钟内最多 3 次）
    if (!force && rec.healTimestamps.length >= rec.config.maxHealsInWindow) {
      transition(rec, 'circuit-open', { reason: 'CIRCUIT_BREAKER_OPEN' });
      const rescue = createRescueReport(
        rec,
        incident,
        `熔断跳闸：${Math.round(rec.config.circuitWindowMs / 60000)} 分钟内已拉回 ${rec.healTimestamps.length}/${rec.config.maxHealsInWindow} 次仍失联，已停止自动拉起，需人工介入（0 源码修改）`,
      );
      emitLog(`对端 ${rec.config.id} 触发熔断 circuit-open（窗口内已拉回 ${rec.healTimestamps.length} 次），已生成人工审批救援提案`);
      return {
        ok: false,
        healed: false,
        code: 'CIRCUIT_OPEN',
        state: 'circuit-open',
        rescueNeeded: true,
        healsInWindow: rec.healTimestamps.length,
        maxHealsInWindow: rec.config.maxHealsInWindow,
        patchProposal: rescue.patchProposal,
        rollback: rescue.rollback,
      };
    }

    // 4. 指数退避冷却校验（5s → 15s → 45s）
    if (!force && rec.nextHealAllowedAt > t) {
      const retryAfterMs = rec.nextHealAllowedAt - t;
      transition(rec, 'healing', { reason: 'BACKOFF_COOLDOWN' });
      return {
        ok: false,
        healed: false,
        code: 'BACKOFF_COOLDOWN',
        state: rec.state,
        retryAfterMs,
        nextHealAllowedAt: nowIso(rec.nextHealAllowedAt),
      };
    }

    // 5. 执行受控拉起
    const attemptIndex = rec.healTimestamps.length; // 0, 1, 2
    const backoffMs = rec.config.backoffScheduleMs[Math.min(attemptIndex, rec.config.backoffScheduleMs.length - 1)] || 5000;
    transition(rec, 'healing', { attempt: attemptIndex + 1, backoffMs });
    rec.healTimestamps.push(t);
    rec.nextHealAllowedAt = t + backoffMs;
    rec.totalHeals += 1;

    const launcher = typeof launcherFn === 'function' ? launcherFn : defaultSpawnLauncher;
    let launchRes;
    try {
      launchRes = await launcher(rec.config, {
        attempt: attemptIndex + 1,
        healsInWindow: rec.healTimestamps.length,
        maxHealsInWindow: rec.config.maxHealsInWindow,
        backoffMs,
        manual,
        incident,
      });
    } catch (e) {
      launchRes = { ok: false, crashOnStart: true, error: redactHome(String((e && e.message) || e)) };
    }

    const ok = Boolean(launchRes && launchRes.ok !== false);
    const crashOnStart = Boolean(launchRes && launchRes.crashOnStart === true);
    rec.lastHealResult = {
      at: nowIso(t),
      attempt: attemptIndex + 1,
      backoffMs,
      manual,
      ok,
      crashOnStart,
      pid: launchRes && launchRes.pid ? launchRes.pid : null,
      error: ok ? null : redactText((launchRes && launchRes.error) || 'launcher-failed', 240),
      sourceCodeModified: false,
    };

    if (!ok && crashOnStart && rec.healTimestamps.length >= rec.config.maxHealsInWindow) {
      transition(rec, 'circuit-open', { reason: 'CRASH_ON_START_CIRCUIT_OPEN' });
      const rescue = createRescueReport(rec, incident, '对端启动即崩且已耗尽熔断窗口配额，已切换 circuit-open 等待人工审批');
      return {
        ok: false,
        healed: false,
        code: 'CIRCUIT_OPEN',
        state: 'circuit-open',
        rescueNeeded: true,
        healResult: rec.lastHealResult,
        patchProposal: rescue.patchProposal,
        rollback: rescue.rollback,
      };
    }

    emitLog(`对端 ${rec.config.id} 执行受控拉回 #${attemptIndex + 1}/${rec.config.maxHealsInWindow}（ok=${ok}, 下次退避=${backoffMs}ms）`);
    return {
      ok,
      healed: ok,
      code: ok ? 'HEAL_LAUNCHED' : 'HEAL_FAILED',
      state: rec.state,
      attempt: attemptIndex + 1,
      healsInWindow: rec.healTimestamps.length,
      maxHealsInWindow: rec.config.maxHealsInWindow,
      backoffMs,
      nextHealAllowedAt: nowIso(rec.nextHealAllowedAt),
      healResult: rec.lastHealResult,
    };
  }

  async function probeOne(rec) {
    if (rec.probing) {
      return { ok: true, skipped: true, reason: 'probe-in-progress', peerId: rec.config.id, state: rec.state };
    }
    rec.probing = true;
    const t = nowMs();
    try {
      const probe = typeof probeFn === 'function' ? probeFn : defaultProbePeer;
      let res;
      try {
        res = await probe(rec.config, { control, nowMs: t });
      } catch (e) {
        res = { ok: false, latencyMs: 0, error: redactText((e && e.message) || String(e), 200) };
      }

      rec.totalProbes += 1;
      rec.lastProbeAt = nowIso(t);
      rec.lastLatencyMs = res && Number.isFinite(res.latencyMs) ? res.latencyMs : null;
      if (res && typeof res.wsConnected === 'boolean') rec.lastWsConnected = res.wsConnected;

      if (res && res.ok === true) {
        rec.consecutiveFailures = 0;
        rec.lastHealthyAt = nowIso(t);
        rec.lastError = null;
        rec.incidentThrottle.count = 0;
        rec.incidentThrottle.lastState = 'healthy';
        rec.incidentThrottle.lastSignature = null;
        rec.proposalThrottle.count = 0;
        rec.proposalThrottle.lastState = 'healthy';
        rec.proposalThrottle.lastSignature = null;
        if (rec.state !== 'healthy') {
          emitLog(`对端 ${rec.config.id} 已恢复健康（${rec.state} -> healthy）`);
          transition(rec, 'healthy', { recovered: true });
        }
        return {
          ok: true,
          peerId: rec.config.id,
          state: rec.state,
          rescueNeeded: false,
          latencyMs: rec.lastLatencyMs,
          consecutiveFailures: 0,
        };
      }

      // 探活失败
      rec.totalFailures += 1;
      rec.consecutiveFailures += 1;
      rec.lastFailureAt = nowIso(t);
      rec.lastError = redactText((res && res.error) || 'probe-failed', 240);

      // 级联状态 1：degraded（1 .. failThreshold - 1）
      if (rec.consecutiveFailures < rec.config.failThreshold) {
        transition(rec, 'degraded', { consecutiveFailures: rec.consecutiveFailures });
        return {
          ok: false,
          peerId: rec.config.id,
          state: rec.state,
          rescueNeeded: false,
          consecutiveFailures: rec.consecutiveFailures,
          failThreshold: rec.config.failThreshold,
          lastError: rec.lastError,
          logSample: samplePeerLogs(rec.config.logFiles),
        };
      }

      // 级联状态 2/3：达到失联阈值 → 节流异步落盘崩溃诊断快照 → 受控拉回或熔断救援
      const incident = recordIncident(rec, res);
      const healOutcome = await attemptHeal(rec, { manual: false, force: false, incident });
      await flushWrites();
      return {
        ok: false,
        peerId: rec.config.id,
        state: rec.state,
        rescueNeeded: rec.rescueNeeded,
        consecutiveFailures: rec.consecutiveFailures,
        incident,
        heal: healOutcome,
      };
    } finally {
      rec.probing = false;
    }
  }

  async function probeNow(peerId = null) {
    if (peerId) {
      const rec = peers.get(String(peerId).trim().toLowerCase());
      if (!rec) return { ok: false, code: 'PEER_NOT_FOUND', error: '未监控该对端: ' + peerId };
      return probeOne(rec);
    }
    const results = {};
    for (const [id, rec] of peers.entries()) {
      results[id] = await probeOne(rec);
    }
    return {
      ok: true,
      at: nowIso(),
      hostMutationPolicy: HOST_MUTATION_POLICY,
      results,
    };
  }

  async function healNow(peerId = null, opts = {}) {
    const id = String(peerId || [...peers.keys()][0] || 'dsh').trim().toLowerCase();
    const rec = peers.get(id);
    if (!rec) return { ok: false, code: 'PEER_NOT_FOUND', error: '未监控该对端: ' + id };
    const incident = recordIncident(rec, { ok: false, error: 'manual-heal-trigger' }, { trigger: 'manual' });
    const out = await attemptHeal(rec, { manual: true, force: Boolean(opts && opts.force), incident });
    await flushWrites();
    return out;
  }

  function rollback(peerId = null, opts = {}) {
    const id = String(peerId || [...peers.keys()][0] || 'dsh').trim().toLowerCase();
    const rec = peers.get(id);
    if (!rec) return { ok: false, code: 'PEER_NOT_FOUND', error: '未监控该对端: ' + id };
    const res = performAtomicPointerRollback(rec.config.appDir, {
      targetVersion: opts && opts.targetVersion ? opts.targetVersion : null,
      reason: (opts && opts.reason) || 'dualcore-rollback',
      nowMs: nowMs(),
    });
    if (res.ok) {
      const receipt = {
        peerId: id,
        ...res,
      };
      rec.lastRollback = receipt;
      recentRollbacks.push(receipt);
      if (recentRollbacks.length > 30) recentRollbacks.shift();
      enqueuePersist(rollbacksFile, receipt);
      emitLog(`对端 ${id} 已完成原子指针回滚：${res.fromVersion} -> ${res.toVersion}（0 源码修改）`);
      return receipt;
    }
    return { peerId: id, ...res };
  }

  function status() {
    const t = nowMs();
    const peerViews = {};
    for (const [id, rec] of peers.entries()) {
      pruneHealWindow(rec, t);
      peerViews[id] = {
        id,
        name: rec.config.name,
        state: rec.state,
        rescueNeeded: rec.rescueNeeded,
        autoHeal: rec.config.autoHeal,
        failThreshold: rec.config.failThreshold,
        consecutiveFailures: rec.consecutiveFailures,
        totalProbes: rec.totalProbes,
        totalFailures: rec.totalFailures,
        totalHeals: rec.totalHeals,
        healsInWindow: rec.healTimestamps.length,
        maxHealsInWindow: rec.config.maxHealsInWindow,
        circuitWindowMs: rec.config.circuitWindowMs,
        backoffScheduleMs: rec.config.backoffScheduleMs,
        nextHealAllowedAt: rec.nextHealAllowedAt > t ? nowIso(rec.nextHealAllowedAt) : null,
        lastProbeAt: rec.lastProbeAt,
        lastHealthyAt: rec.lastHealthyAt,
        lastFailureAt: rec.lastFailureAt,
        lastLatencyMs: rec.lastLatencyMs,
        lastError: rec.lastError,
        lastWsConnected: rec.lastWsConnected,
        lastIncident: rec.lastIncident,
        lastProposal: rec.lastProposal,
        lastHealResult: rec.lastHealResult,
        lastRollback: rec.lastRollback,
        persistStats: {
          incidentsPersisted: rec.incidentThrottle.persistedCount,
          incidentsSuppressed: rec.incidentThrottle.suppressedCount,
          proposalsPersisted: rec.proposalThrottle.persistedCount,
          proposalsSuppressed: rec.proposalThrottle.suppressedCount,
        },
        rollback: inspectRollbackCandidates(rec.config.appDir),
      };
    }

    return {
      ok: true,
      plugin: 'peer-watchdog',
      version: '1.0.0',
      at: nowIso(t),
      hostMutationPolicy: HOST_MUTATION_POLICY,
      sourceCodeModified: false,
      peers: peerViews,
      recentIncidents: recentIncidents.slice(-10),
      recentProposals: recentProposals.slice(-10),
      recentRollbacks: recentRollbacks.slice(-10),
    };
  }

  function activate(ctx) {
    activeCtx = ctx || null;

    // 1. 注册 3 个双核互备控制与诊断工具
    const registerTool = (def) => {
      if (ctx && typeof ctx.registerTool === 'function') {
        ctx.registerTool(def);
      } else if (ctx && ctx.tools && typeof ctx.tools.register === 'function') {
        const dispose = ctx.tools.register(def);
        if (typeof dispose === 'function') manualDisposers.push(dispose);
      }
    };

    registerTool({
      name: 'dualcore_status',
      description: '查看双核互备看护状态、对端 3 级自愈状态机、熔断计数、最近崩溃诊断快照与可用回滚版本（只读）',
      parameters: {
        type: 'object',
        properties: {
          peerId: { type: 'string', description: '可选：只看指定对端 ID（如 dsh）' },
        },
      },
      digest: {
        kind: 'json',
        targetArgs: ['peerId'],
        foldPolicy: 'turn-end',
        supersedeKey: (args) => `dualcore_status:${(args && args.peerId) || '*'}`,
      },
      handler: async (args = {}) => {
        const s = status();
        if (args && args.peerId) {
          const pid = String(args.peerId).trim().toLowerCase();
          return {
            ok: Boolean(s.peers[pid]),
            hostMutationPolicy: HOST_MUTATION_POLICY,
            peer: s.peers[pid] || null,
          };
        }
        return s;
      },
    });

    registerTool({
      name: 'dualcore_heal_now',
      description: '人工触发对端受控拉回（仍受启动器白名单校验与熔断安全保护，绝不修改对端源码）',
      parameters: {
        type: 'object',
        properties: {
          peerId: { type: 'string', description: '可选：对端 ID（默认 dsh）' },
          force: { type: 'boolean', description: '可选：true 时绕过退避与熔断冷却强制尝试一次受控拉回（白名单仍强制）' },
        },
      },
      digest: {
        kind: 'json',
        targetArgs: ['peerId', 'force'],
        foldPolicy: 'turn-end',
      },
      handler: async (args = {}) => healNow(args && args.peerId, { force: Boolean(args && args.force) }),
    });

    registerTool({
      name: 'dualcore_rollback',
      description: '执行对端 app/current.txt 原子指针回滚至上一健康版本（仅在存在 app/current.txt 与上一健康版本时执行，0 源码修改，写入回滚回执）',
      parameters: {
        type: 'object',
        properties: {
          peerId: { type: 'string', description: '可选：对端 ID（默认 dsh）' },
          targetVersion: { type: 'string', description: '可选：指定回滚目标版本号（留空自动选上一健康版本）' },
          reason: { type: 'string', description: '可选：回滚说明' },
        },
      },
      digest: {
        kind: 'json',
        targetArgs: ['peerId', 'targetVersion'],
        foldPolicy: 'turn-end',
      },
      handler: async (args = {}) => rollback(args && args.peerId, {
        targetVersion: args && args.targetVersion,
        reason: args && args.reason,
      }),
    });

    // 2. 注册共享服务（供其他插件查询）
    if (ctx && typeof ctx.registerService === 'function') {
      ctx.registerService('peer-watchdog', { status, probeNow, healNow, rollback });
    }

    // 3. 注册 3 条动态 HTTP 路由
    if (ctx && typeof ctx.registerRoute === 'function') {
      ctx.registerRoute('GET', '/api/p/watchdog/status', () => status());
      ctx.registerRoute('POST', '/api/p/watchdog/probe', async (req) => {
        const body = (req && req.body && typeof req.body === 'object') ? req.body : {};
        return probeNow(body.peerId || null);
      });
      ctx.registerRoute('POST', '/api/p/watchdog/heal', async (req) => {
        const body = (req && req.body && typeof req.body === 'object') ? req.body : {};
        return healNow(body.peerId || null, { force: Boolean(body.force) });
      });
    }

    // 4. 启动周期探活定时器（绝不阻塞主循环，支持配置 autoStartTimer: false 供测试手动驱动）
    const intervalMs = cfg.intervalMs === undefined ? DEFAULT_PROBE_INTERVAL_MS : Number(cfg.intervalMs);
    if (cfg.autoStartTimer !== false && Number.isFinite(intervalMs) && intervalMs > 0) {
      const tick = () => {
        probeNow().catch((e) => emitLog('周期探活异常: ' + String((e && e.message) || e)));
      };
      if (ctx && typeof ctx.setInterval === 'function') {
        ctx.setInterval(tick, intervalMs);
      } else {
        activeTimer = setInterval(tick, intervalMs);
        if (activeTimer.unref) activeTimer.unref();
      }
    }

    if (ctx && typeof ctx.onDispose === 'function') {
      ctx.onDispose(() => {
        deactivate();
      });
    }

    emitLog('双核互备自愈看护插件已激活（监控节点: ' + [...peers.keys()].join(', ') + '）');
  }

  function deactivate() {
    if (activeTimer) {
      clearInterval(activeTimer);
      activeTimer = null;
    }
    while (manualDisposers.length) {
      const fn = manualDisposers.pop();
      try { fn(); } catch {}
    }
    activeCtx = null;
  }

  return {
    id: 'peer-watchdog',
    name: '双核互备自愈看护',
    version: '1.0.0',
    description: '独立监控对端 DSH 及自定义对端节点：3 级自愈状态机 + 指数退避熔断拉回 + 只读救援提案 + 原子版本回滚',
    category: 'resilience',
    ns: 'standard',
    spc: '1.0',
    isolation: 'worker',
    enabled: true,
    capabilities: ['tool', 'route', 'service', 'timer'],
    requires: [],
    optional: [],
    meta: {
      hostMutationPolicy: HOST_MUTATION_POLICY,
      routes: ['/api/p/watchdog/status', '/api/p/watchdog/probe', '/api/p/watchdog/heal'],
      tools: ['dualcore_status', 'dualcore_heal_now', 'dualcore_rollback'],
      ui: {
        nativePanel: 'dualcore',
        webUrl: null,
        navLabel: '双核看护',
      },
    },
    activate,
    deactivate,
    // 直接暴露方法供测试与 Lead 接入
    status,
    probeNow,
    healNow,
    rollback,
    flushWrites,
    getIncidents(limit = 20) { return recentIncidents.slice(-Math.max(1, Number(limit) || 20)); },
    getProposals(limit = 20) { return recentProposals.slice(-Math.max(1, Number(limit) || 20)); },
    getRollbacks(limit = 20) { return recentRollbacks.slice(-Math.max(1, Number(limit) || 20)); },
    files: Object.freeze({
      dir: watchdogDir,
      incidentsFile,
      proposalsFile,
      rollbacksFile,
    }),
  };
}
