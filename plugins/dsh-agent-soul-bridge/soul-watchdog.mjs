// plugins/dsh-agent-soul-bridge/soul-watchdog.mjs
// ============================================================================
// DSH 侧对称看护模块（零外部依赖 ESM，供 dsh-agent-soul-bridge 直接挂载运行）
//
// 职责：
//   当 AgentSoul 进程（默认 http://127.0.0.1:7310/api/health）失联时，与 Soul 侧
//   PeerWatchdog 对称执行：
//     1. 采集 Soul 崩溃诊断快照（只读 data/shutdown.log 与 data/loop-stall.log 尾段并脱敏）；
//     2. 仅在显式授权 autoHeal: true + 白名单启动器（AgentSoul.exe / node src/index.mjs）
//        + 熔断窗口（10 分钟最多 3 次，指数退避 5s → 15s → 45s）内受控拉起；
//     3. 若反复崩溃跳闸 circuit-open，立即停止拉起并生成人工审批救援提案（requiresHumanApproval: true），
//        支持将 <soulRoot>/app/current.txt 原子回滚到上一健康版本（绝不擅自改写 Soul 任何源码！）。

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawn } from 'node:child_process';

export const HOST_MUTATION_POLICY = 'read-only-proposal';
export const DEFAULT_HEALTH_URL = 'http://127.0.0.1:7310/api/health';
export const DEFAULT_FAIL_THRESHOLD = 3;
export const DEFAULT_CIRCUIT_WINDOW_MS = 10 * 60 * 1000; // 10 分钟
export const DEFAULT_MAX_HEALS_IN_WINDOW = 3;            // 10 分钟最多 3 次
export const DEFAULT_BACKOFF_SCHEDULE_MS = Object.freeze([5000, 15000, 45000]);
export const DEFAULT_PROBE_INTERVAL_MS = 30000;
export const DEFAULT_PROBE_TIMEOUT_MS = 3000;
export const DEFAULT_ALLOWED_LAUNCHERS = Object.freeze([
  'agentsoul.exe',
  'node.exe',
  'node',
]);

const SEMVER_RE = /^(\d+)\.(\d+)\.(\d+)(?:-[a-zA-Z0-9._-]+)?$/;
const SHELL_META_RE = /[;&|`$><\r\n]/;

/** 零依赖文本脱敏：屏蔽常见凭据与用户主目录，防止诊断快照泄露秘密或隐私路径。 */
export function redactDiagnosticText(input, maxLen = 600) {
  let text = String(input == null ? '' : input);
  const home = os.homedir();
  if (home) {
    const esc = (x) => x.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    for (const v of new Set([home, home.replace(/\\/g, '/'), home.replace(/\//g, '\\')])) {
      text = text.replace(new RegExp(esc(v), process.platform === 'win32' ? 'gi' : 'g'), '~');
    }
  }
  text = text.replace(/[A-Za-z]:[\\/]+Users[\\/]+[^\\/\s:'"]+/gi, '~');
  text = text.replace(/\/(?:Users|home)\/[^/\s:'"]+/g, '~');
  text = text.replace(/bearer\s+[A-Za-z0-9._\-]{6,}/gi, 'Bearer ***');
  text = text.replace(/\b(?:sk|rk|pk)-[A-Za-z0-9._\-]{6,}/g, 'key-***');
  text = text.replace(/\b(?:gh[pousr]|glpat)_[A-Za-z0-9_\-]{16,}/g, 'key-***');
  text = text.replace(/\bxox[abprs]-[A-Za-z0-9\-]{10,}/g, 'key-***');
  text = text.replace(/\bAKIA[0-9A-Z]{16}\b/g, 'key-***');
  text = text.replace(/\b(api[_-]?key|token|secret|password|passwd|cookie|authorization)\s*[=:]\s*[^\s,;'"}]+/gi, '$1=***');
  text = text.replace(/https?:\/\/[^/\s@]+@/g, 'http://***@');
  return maxLen > 0 && text.length > maxLen ? text.slice(0, maxLen) + '…' : text;
}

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

function safeAppendJsonl(filePath, obj) {
  if (!filePath) return false;
  try {
    fs.mkdirSync(path.dirname(filePath), { recursive: true });
    fs.appendFileSync(filePath, JSON.stringify(obj) + '\n', 'utf8');
    return true;
  } catch {
    return false;
  }
}

function readTailLines(filePath, maxBytes = 8192, maxLines = 20) {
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
    const lines = buf.toString('utf8')
      .split(/\r?\n/)
      .filter((l) => l.trim().length > 0)
      .slice(-maxLines)
      .map((l) => redactDiagnosticText(l, 400));
    return {
      file: redactDiagnosticText(filePath, 260),
      sizeBytes: st.size,
      lines,
    };
  } catch {
    return null;
  }
}

/**
 * 扫描 <soulRoot>/app/current.txt 与所有可用历史版本目录（纯只读）。
 */
export function inspectSoulVersions(soulRoot) {
  if (!soulRoot) {
    return { available: false, currentVersion: null, versions: [], recommendedPrevious: null, reason: '未配置 soulRoot' };
  }
  const rootAbs = path.resolve(String(soulRoot));
  const appDir = path.join(rootAbs, 'app');
  const currentTxt = path.join(appDir, 'current.txt');
  if (!fs.existsSync(currentTxt)) {
    return {
      available: false,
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
    entries = fs.readdirSync(appDir, { withFileTypes: true });
  } catch {
    entries = [];
  }

  const allVersions = entries
    .filter((e) => e.isDirectory() && SEMVER_RE.test(e.name))
    .map((e) => e.name)
    .sort(compareSemverDesc);

  const candidates = allVersions.filter((v) => v !== currentVersion);
  const older = candidates.filter((v) => !currentVersion || compareSemverDesc(currentVersion, v) < 0);
  const recommendedPrevious = older[0] || candidates[0] || null;

  return {
    available: Boolean(currentVersion && candidates.length > 0),
    currentVersion: currentVersion || null,
    versions: candidates,
    allVersions,
    recommendedPrevious,
    reason: candidates.length ? null : '未找到可供回滚的上一健康版本',
  };
}

/**
 * 将 <soulRoot>/app/current.txt 原子回滚到上一健康版本（绝不修改任何源码文件）。
 */
export function atomicRollbackSoulVersion(soulRoot, { targetVersion = null, reason = 'soul-watchdog-rollback', nowMs = Date.now() } = {}) {
  if (!soulRoot) {
    return { ok: false, code: 'SOUL_ROOT_MISSING', error: '未配置 soulRoot，无法执行版本回滚' };
  }
  const rootAbs = path.resolve(String(soulRoot));
  const appDir = path.join(rootAbs, 'app');
  const currentTxt = path.join(appDir, 'current.txt');
  const info = inspectSoulVersions(rootAbs);

  if (!info.currentVersion) {
    return { ok: false, code: 'CURRENT_TXT_MISSING', error: info.reason || 'app/current.txt 不存在或为空' };
  }
  if (!info.versions.length) {
    return { ok: false, code: 'NO_ROLLBACK_VERSION', error: '没有可回滚的历史版本目录', currentVersion: info.currentVersion };
  }

  const chosen = targetVersion ? String(targetVersion).trim() : info.recommendedPrevious;
  if (!chosen || !SEMVER_RE.test(chosen)) {
    return { ok: false, code: 'INVALID_TARGET_VERSION', error: '目标版本号格式非法: ' + String(chosen || '') };
  }
  if (chosen === info.currentVersion) {
    return { ok: false, code: 'ALREADY_ON_VERSION', error: '当前指针已是 ' + chosen };
  }
  const targetDir = path.join(appDir, chosen);
  if (!fs.existsSync(targetDir) || !fs.statSync(targetDir).isDirectory()) {
    return { ok: false, code: 'TARGET_VERSION_MISSING', error: '目标版本目录不存在: ' + chosen, availableVersions: info.versions };
  }

  // 原子写临时文件 + rename 覆盖 current.txt；版本目录内源码 0 改动
  const tmpFile = currentTxt + '.tmp-' + process.pid + '-' + crypto.randomBytes(3).toString('hex');
  try {
    fs.writeFileSync(tmpFile, chosen + '\n', 'utf8');
    fs.renameSync(tmpFile, currentTxt);
  } catch (e) {
    try { if (fs.existsSync(tmpFile)) fs.unlinkSync(tmpFile); } catch {}
    return { ok: false, code: 'ATOMIC_SWAP_FAILED', error: redactDiagnosticText((e && e.message) || e) };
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
    pointerFile: redactDiagnosticText(currentTxt, 260),
    fromVersion: info.currentVersion,
    toVersion: chosen,
    reason: String(reason || 'soul-watchdog-rollback').slice(0, 200),
    at: new Date(nowMs).toISOString(),
  };
}

/**
 * 解析受控白名单内的 AgentSoul 启动计划（AgentSoul.exe / build/AgentSoul.exe / node src/index.mjs）。
 */
export function resolveSoulLaunchPlan({ soulRoot = '', nodeBin = process.execPath, command = '', args = [], allowedLaunchers = DEFAULT_ALLOWED_LAUNCHERS } = {}) {
  const allowSet = new Set(
    (Array.isArray(allowedLaunchers) && allowedLaunchers.length ? allowedLaunchers : DEFAULT_ALLOWED_LAUNCHERS)
      .map((x) => String(x || '').trim().toLowerCase())
      .filter(Boolean),
  );

  const validatePlan = (cmd, cmdArgs, cwd, kind) => {
    if (!cmd || SHELL_META_RE.test(cmd)) {
      return { ok: false, code: 'LAUNCHER_REJECTED', error: '启动命令为空或含非法 Shell 元字符' };
    }
    for (const a of cmdArgs || []) {
      if (SHELL_META_RE.test(String(a))) {
        return { ok: false, code: 'LAUNCHER_REJECTED', error: '启动参数含非法 Shell 元字符' };
      }
    }
    const base = path.basename(cmd).toLowerCase();
    if (!allowSet.has(base) && !allowSet.has(cmd.toLowerCase())) {
      return {
        ok: false,
        code: 'LAUNCHER_NOT_WHITELISTED',
        error: `启动器 "${base}" 不在允许白名单 [${[...allowSet].join(', ')}] 内`,
      };
    }
    return { ok: true, command: cmd, args: cmdArgs || [], cwd: cwd || undefined, launcher: base, kind };
  };

  if (command) {
    return validatePlan(String(command).trim(), Array.isArray(args) ? args.map(String) : [], soulRoot ? path.resolve(soulRoot) : undefined, 'explicit');
  }

  if (!soulRoot) {
    return { ok: false, code: 'SOUL_ROOT_MISSING', error: '未配置 soulRoot 且未显式指定启动命令' };
  }

  const rootAbs = path.resolve(String(soulRoot));
  const exeCandidates = [
    path.join(rootAbs, 'AgentSoul.exe'),
    path.join(rootAbs, 'build', 'AgentSoul.exe'),
  ];
  for (const exe of exeCandidates) {
    if (fs.existsSync(exe)) {
      return validatePlan(exe, [], rootAbs, 'shell-exe');
    }
  }

  // 若存在 app/current.txt 指向载荷目录，优先启动载荷里的 src/index.mjs，其次启动 <soulRoot>/src/index.mjs
  const verInfo = inspectSoulVersions(rootAbs);
  const scriptCandidates = [
    ...(verInfo.currentVersion ? [path.join(rootAbs, 'app', verInfo.currentVersion, 'src', 'index.mjs')] : []),
    path.join(rootAbs, 'src', 'index.mjs'),
  ];
  for (const entry of scriptCandidates) {
    if (fs.existsSync(entry)) {
      return validatePlan(nodeBin || 'node', [entry], rootAbs, 'node-entry');
    }
  }

  return {
    ok: false,
    code: 'LAUNCH_TARGET_NOT_FOUND',
    error: '在 soulRoot 下未找到 AgentSoul.exe 或 src/index.mjs',
  };
}

function createSoulPatchProposal({ reason, snapshot, rollbackInfo, nowMs }) {
  return Object.freeze({
    schema: 'agent-soul/host-patch-proposal/v1',
    policy: HOST_MUTATION_POLICY,
    mode: 'read-only',
    host: 'agent-soul',
    hostId: 'agent-soul',
    anomaly: 'soul-watchdog-circuit-open',
    reason: redactDiagnosticText(reason || 'AgentSoul 在熔断窗口内反复失联或启动即崩，已停止拉起并禁止自动改写源码', 400),
    suggestedChanges: [
      { summary: '检查采集到的 shutdown.log 与 loop-stall.log 诊断尾段定位崩溃根因' },
      ...(rollbackInfo && rollbackInfo.recommendedPrevious
        ? [{ summary: `可将 app/current.txt 原子回滚至上一健康版本 ${rollbackInfo.recommendedPrevious} 后再重启` }]
        : [{ summary: '人工排查修复后手动重启 AgentSoul' }]),
    ],
    targetFiles: [],
    riskLevel: 'high',
    diagnostics: snapshot || null,
    availableRollbackVersions: rollbackInfo ? rollbackInfo.versions : [],
    recommendedRollbackVersion: rollbackInfo ? rollbackInfo.recommendedPrevious : null,
    requiresHumanApproval: true,
    autoApplied: false,
    autoRestarted: false,
    sourceCodeModified: false,
    createdAt: new Date(nowMs).toISOString(),
  });
}

/**
 * 创建 DSH 侧对称 Soul 看护实例。
 */
export function createSoulWatchdog(opts = {}) {
  const o = opts && typeof opts === 'object' ? opts : {};
  const healthUrl = String(o.healthUrl || DEFAULT_HEALTH_URL).trim();
  const soulRoot = o.soulRoot ? path.resolve(String(o.soulRoot)) : '';
  const dataDir = o.dataDir
    ? path.resolve(String(o.dataDir))
    : (soulRoot ? path.join(soulRoot, 'data') : '');
  const receiptDir = o.receiptDir
    ? path.resolve(String(o.receiptDir))
    : (dataDir ? path.join(dataDir, 'watchdog') : '');

  const incidentsFile = receiptDir ? path.join(receiptDir, 'soul-incidents.jsonl') : null;
  const rollbacksFile = receiptDir ? path.join(receiptDir, 'soul-rollbacks.jsonl') : null;

  const autoHeal = Boolean(o.autoHeal);
  const autoRollbackOnCircuitOpen = Boolean(o.autoRollbackOnCircuitOpen);
  const failThreshold = Math.max(1, Number(o.failThreshold) || DEFAULT_FAIL_THRESHOLD);
  const circuitWindowMs = Math.max(1000, Number(o.circuitWindowMs) || DEFAULT_CIRCUIT_WINDOW_MS);
  const maxHealsInWindow = Math.max(1, Number(o.maxHealsInWindow) || DEFAULT_MAX_HEALS_IN_WINDOW);
  const backoffScheduleMs = Array.isArray(o.backoffScheduleMs) && o.backoffScheduleMs.length
    ? o.backoffScheduleMs.map((n) => Math.max(0, Number(n) || 0))
    : [...DEFAULT_BACKOFF_SCHEDULE_MS];
  const probeIntervalMs = o.probeIntervalMs === undefined ? DEFAULT_PROBE_INTERVAL_MS : Number(o.probeIntervalMs);
  const probeTimeoutMs = Math.max(200, Number(o.probeTimeoutMs) || DEFAULT_PROBE_TIMEOUT_MS);
  const allowedLaunchers = Array.isArray(o.allowedLaunchers) && o.allowedLaunchers.length
    ? o.allowedLaunchers
    : [...DEFAULT_ALLOWED_LAUNCHERS];
  const explicitCommand = o.command ? String(o.command).trim() : '';
  const explicitArgs = Array.isArray(o.args) ? o.args.map(String) : [];
  const nodeBin = o.nodeBin || process.execPath;
  const nowFn = typeof o.nowFn === 'function' ? o.nowFn : Date.now;
  const log = typeof o.log === 'function' ? o.log : () => {};
  const onStateChange = typeof o.onStateChange === 'function' ? o.onStateChange : null;

  const state = {
    phase: 'healthy',            // 'healthy' | 'degraded' | 'healing' | 'circuit-open'
    rescueNeeded: false,
    consecutiveFailures: 0,
    totalProbes: 0,
    totalFailures: 0,
    totalHeals: 0,
    healTimestamps: [],
    nextHealAllowedAt: 0,
    lastProbeAt: null,
    lastHealthyAt: null,
    lastFailureAt: null,
    lastLatencyMs: null,
    lastError: null,
    lastIncident: null,
    lastProposal: null,
    lastHealResult: null,
    lastRollback: null,
    probing: false,
  };

  let timer = null;

  function nowMs() {
    const t = Number(nowFn());
    return Number.isFinite(t) ? t : Date.now();
  }

  function nowIso(ms = nowMs()) {
    return new Date(ms).toISOString();
  }

  function emitLog(msg) {
    try { log('[soul-watchdog] ' + redactDiagnosticText(msg, 300)); } catch {}
  }

  function transition(nextPhase, detail = {}) {
    const prev = state.phase;
    state.phase = nextPhase;
    state.rescueNeeded = nextPhase === 'circuit-open';
    if (prev !== nextPhase && onStateChange) {
      try {
        onStateChange({ from: prev, to: nextPhase, rescueNeeded: state.rescueNeeded, at: nowIso(), ...detail });
      } catch {}
    }
  }

  function pruneHealWindow(t) {
    const cutoff = t - circuitWindowMs;
    state.healTimestamps = state.healTimestamps.filter((ts) => ts > cutoff);
  }

  /**
   * 采集 Soul 崩溃诊断快照（只读 shutdown.log / loop-stall.log + 版本信息，全程脱敏）。
   */
  function collectCrashSnapshot(extra = {}) {
    const t = nowMs();
    const shutdownLog = dataDir ? readTailLines(path.join(dataDir, 'shutdown.log')) : null;
    const loopStallLog = dataDir ? readTailLines(path.join(dataDir, 'loop-stall.log')) : null;
    const versionInfo = inspectSoulVersions(soulRoot);

    const snapshot = {
      incidentId: 'soul-inc-' + t.toString(36) + '-' + crypto.randomBytes(3).toString('hex'),
      target: 'agent-soul',
      healthUrl,
      at: nowIso(t),
      phase: state.phase,
      consecutiveFailures: state.consecutiveFailures,
      lastHealthyAt: state.lastHealthyAt,
      lastError: state.lastError,
      healsInWindow: state.healTimestamps.length,
      maxHealsInWindow,
      currentVersion: versionInfo.currentVersion,
      availableRollbackVersions: versionInfo.versions,
      recommendedRollbackVersion: versionInfo.recommendedPrevious,
      hostMutationPolicy: HOST_MUTATION_POLICY,
      sourceCodeModified: false,
      logs: {
        shutdown: shutdownLog,
        loopStall: loopStallLog,
      },
      ...extra,
    };

    state.lastIncident = snapshot;
    safeAppendJsonl(incidentsFile, snapshot);
    return snapshot;
  }

  async function defaultProbe() {
    const t0 = Date.now();
    const ctl = new AbortController();
    const timerId = setTimeout(() => ctl.abort(), probeTimeoutMs);
    if (timerId.unref) timerId.unref();
    try {
      const resp = await fetch(healthUrl, { method: 'GET', signal: ctl.signal });
      clearTimeout(timerId);
      const latencyMs = Date.now() - t0;
      if (!resp.ok) {
        return { ok: false, latencyMs, statusCode: resp.status, error: 'HTTP ' + resp.status };
      }
      let body = null;
      try { body = await resp.json(); } catch {}
      return { ok: true, latencyMs, statusCode: resp.status, health: body };
    } catch (e) {
      clearTimeout(timerId);
      return {
        ok: false,
        latencyMs: Date.now() - t0,
        error: redactDiagnosticText((e && e.message) || String(e), 200),
      };
    }
  }

  async function defaultLaunch(plan) {
    return new Promise((resolve) => {
      try {
        const child = spawn(plan.command, plan.args, {
          cwd: plan.cwd,
          detached: true,
          windowsHide: true,
          stdio: 'ignore',
        });
        let settled = false;
        child.on('error', (err) => {
          if (settled) return;
          settled = true;
          resolve({ ok: false, crashOnStart: true, error: redactDiagnosticText((err && err.message) || err) });
        });
        child.unref();
        if (!settled) {
          settled = true;
          resolve({ ok: true, pid: child.pid || null, launcher: plan.launcher, kind: plan.kind });
        }
      } catch (e) {
        resolve({ ok: false, crashOnStart: true, error: redactDiagnosticText((e && e.message) || e) });
      }
    });
  }

  function rollback({ targetVersion = null, reason = 'soul-watchdog-rollback' } = {}) {
    const res = atomicRollbackSoulVersion(soulRoot, {
      targetVersion,
      reason,
      nowMs: nowMs(),
    });
    if (res.ok) {
      state.lastRollback = res;
      safeAppendJsonl(rollbacksFile, res);
      emitLog(`已原子回滚 AgentSoul 指针：${res.fromVersion} -> ${res.toVersion}（0 源码修改）`);
    }
    return res;
  }

  function openCircuitAndRescue(snapshot, reason) {
    const t = nowMs();
    transition('circuit-open', { reason });
    const versionInfo = inspectSoulVersions(soulRoot);
    let autoRollbackRes = null;
    if (autoRollbackOnCircuitOpen && versionInfo.available) {
      autoRollbackRes = rollback({
        targetVersion: versionInfo.recommendedPrevious,
        reason: 'auto-rollback-on-circuit-open',
      });
    }
    const proposal = createSoulPatchProposal({
      reason,
      snapshot,
      rollbackInfo: inspectSoulVersions(soulRoot),
      nowMs: t,
    });
    state.lastProposal = proposal;
    emitLog('AgentSoul 守护已跳闸 circuit-open，停止继续拉起（绝不修改 Soul 源码）');
    return {
      ok: false,
      healed: false,
      code: 'CIRCUIT_OPEN',
      phase: 'circuit-open',
      rescueNeeded: true,
      healsInWindow: state.healTimestamps.length,
      maxHealsInWindow,
      patchProposal: proposal,
      rollback: autoRollbackRes || inspectSoulVersions(soulRoot),
    };
  }

  async function attemptHeal({ manual = false, force = false, snapshot = null } = {}) {
    const t = nowMs();
    pruneHealWindow(t);

    if (!manual && !autoHeal) {
      const proposal = createSoulPatchProposal({
        reason: 'AgentSoul 失联但 autoHeal=false（未授权自动拉起），仅采集诊断快照与只读提案',
        snapshot,
        rollbackInfo: inspectSoulVersions(soulRoot),
        nowMs: t,
      });
      state.lastProposal = proposal;
      return {
        ok: false,
        healed: false,
        code: 'AUTO_HEAL_DISABLED',
        phase: state.phase,
        patchProposal: proposal,
      };
    }

    // 校验熔断窗口（10 分钟最多 3 次）
    if (!force && state.healTimestamps.length >= maxHealsInWindow) {
      return openCircuitAndRescue(
        snapshot,
        `熔断跳闸：${Math.round(circuitWindowMs / 60000)} 分钟内已拉起 ${state.healTimestamps.length}/${maxHealsInWindow} 次仍失联，停止继续拉起`,
      );
    }

    // 校验指数退避冷却（5s → 15s → 45s）
    if (!force && state.nextHealAllowedAt > t) {
      const retryAfterMs = state.nextHealAllowedAt - t;
      transition('healing', { reason: 'BACKOFF_COOLDOWN' });
      return {
        ok: false,
        healed: false,
        code: 'BACKOFF_COOLDOWN',
        phase: state.phase,
        retryAfterMs,
        nextHealAllowedAt: nowIso(state.nextHealAllowedAt),
      };
    }

    // 白名单校验（即使使用自定义 launcherFn 也先解析并校验启动计划，除非调用方只传了自定义 launcherFn 且未配 soulRoot/command）
    const plan = resolveSoulLaunchPlan({
      soulRoot,
      nodeBin,
      command: explicitCommand,
      args: explicitArgs,
      allowedLaunchers,
    });
    if (!plan.ok && (typeof o.launcherFn !== 'function' || plan.code === 'LAUNCHER_NOT_WHITELISTED' || plan.code === 'LAUNCHER_REJECTED')) {
      return openCircuitAndRescue(snapshot, plan.error || '启动计划未通过白名单校验');
    }

    const attemptIndex = state.healTimestamps.length;
    const backoffMs = backoffScheduleMs[Math.min(attemptIndex, backoffScheduleMs.length - 1)] || 5000;
    transition('healing', { attempt: attemptIndex + 1, backoffMs });
    state.healTimestamps.push(t);
    state.nextHealAllowedAt = t + backoffMs;
    state.totalHeals += 1;

    let launchRes;
    try {
      if (typeof o.launcherFn === 'function') {
        launchRes = await o.launcherFn(plan.ok ? plan : { soulRoot, command: explicitCommand || 'AgentSoul.exe', args: explicitArgs }, {
          attempt: attemptIndex + 1,
          healsInWindow: state.healTimestamps.length,
          maxHealsInWindow,
          backoffMs,
          manual,
          snapshot,
        });
      } else {
        launchRes = await defaultLaunch(plan);
      }
    } catch (e) {
      launchRes = { ok: false, crashOnStart: true, error: redactDiagnosticText((e && e.message) || e) };
    }

    const ok = Boolean(launchRes && launchRes.ok !== false);
    const crashOnStart = Boolean(launchRes && launchRes.crashOnStart === true);
    state.lastHealResult = {
      at: nowIso(t),
      attempt: attemptIndex + 1,
      backoffMs,
      manual,
      ok,
      crashOnStart,
      pid: launchRes && launchRes.pid ? launchRes.pid : null,
      launcher: plan.ok ? plan.launcher : (launchRes && launchRes.launcher) || null,
      error: ok ? null : redactDiagnosticText((launchRes && launchRes.error) || 'launch-failed', 240),
      sourceCodeModified: false,
    };

    if (!ok && crashOnStart && state.healTimestamps.length >= maxHealsInWindow) {
      return openCircuitAndRescue(snapshot, 'AgentSoul 启动即崩且已耗尽熔断配额');
    }

    emitLog(`已尝试受控拉起 AgentSoul #${attemptIndex + 1}/${maxHealsInWindow}（ok=${ok}, 下次退避=${backoffMs}ms）`);
    return {
      ok,
      healed: ok,
      code: ok ? 'HEAL_LAUNCHED' : 'HEAL_FAILED',
      phase: state.phase,
      attempt: attemptIndex + 1,
      healsInWindow: state.healTimestamps.length,
      maxHealsInWindow,
      backoffMs,
      nextHealAllowedAt: nowIso(state.nextHealAllowedAt),
      healResult: state.lastHealResult,
    };
  }

  async function probeNow() {
    if (state.probing) {
      return { ok: true, skipped: true, reason: 'probe-in-progress', phase: state.phase };
    }
    state.probing = true;
    const t = nowMs();
    try {
      const probe = typeof o.probeFn === 'function' ? o.probeFn : defaultProbe;
      let res;
      try {
        res = await probe({ healthUrl, nowMs: t });
      } catch (e) {
        res = { ok: false, latencyMs: 0, error: redactDiagnosticText((e && e.message) || e, 200) };
      }

      state.totalProbes += 1;
      state.lastProbeAt = nowIso(t);
      state.lastLatencyMs = res && Number.isFinite(res.latencyMs) ? res.latencyMs : null;

      if (res && res.ok === true) {
        state.consecutiveFailures = 0;
        state.lastHealthyAt = nowIso(t);
        state.lastError = null;
        if (state.phase !== 'healthy') {
          emitLog(`AgentSoul 已恢复健康（${state.phase} -> healthy）`);
          transition('healthy', { recovered: true });
        }
        return {
          ok: true,
          phase: state.phase,
          rescueNeeded: false,
          latencyMs: state.lastLatencyMs,
          consecutiveFailures: 0,
        };
      }

      state.totalFailures += 1;
      state.consecutiveFailures += 1;
      state.lastFailureAt = nowIso(t);
      state.lastError = redactDiagnosticText((res && res.error) || 'health-probe-failed', 240);

      if (state.consecutiveFailures < failThreshold) {
        transition('degraded', { consecutiveFailures: state.consecutiveFailures });
        return {
          ok: false,
          phase: state.phase,
          rescueNeeded: false,
          consecutiveFailures: state.consecutiveFailures,
          failThreshold,
          lastError: state.lastError,
        };
      }

      const snapshot = collectCrashSnapshot({ probeLatencyMs: state.lastLatencyMs });
      const heal = await attemptHeal({ manual: false, force: false, snapshot });
      return {
        ok: false,
        phase: state.phase,
        rescueNeeded: state.rescueNeeded,
        consecutiveFailures: state.consecutiveFailures,
        snapshot,
        heal,
      };
    } finally {
      state.probing = false;
    }
  }

  async function healNow({ force = false } = {}) {
    const snapshot = collectCrashSnapshot({ trigger: 'manual' });
    return attemptHeal({ manual: true, force: Boolean(force), snapshot });
  }

  function start() {
    if (timer) return;
    if (!Number.isFinite(probeIntervalMs) || probeIntervalMs <= 0) return;
    timer = setInterval(() => {
      probeNow().catch((e) => emitLog('周期探活异常: ' + String((e && e.message) || e)));
    }, probeIntervalMs);
    if (timer.unref) timer.unref();
    emitLog(`已启动 AgentSoul 对称守护（目标 ${healthUrl}，间隔 ${probeIntervalMs}ms，autoHeal=${autoHeal}）`);
  }

  function stop() {
    if (timer) {
      clearInterval(timer);
      timer = null;
    }
  }

  function status() {
    const t = nowMs();
    pruneHealWindow(t);
    return {
      ok: true,
      target: 'agent-soul',
      healthUrl,
      phase: state.phase,
      rescueNeeded: state.rescueNeeded,
      autoHeal,
      autoRollbackOnCircuitOpen,
      hostMutationPolicy: HOST_MUTATION_POLICY,
      sourceCodeModified: false,
      failThreshold,
      consecutiveFailures: state.consecutiveFailures,
      totalProbes: state.totalProbes,
      totalFailures: state.totalFailures,
      totalHeals: state.totalHeals,
      healsInWindow: state.healTimestamps.length,
      maxHealsInWindow,
      circuitWindowMs,
      backoffScheduleMs,
      nextHealAllowedAt: state.nextHealAllowedAt > t ? nowIso(state.nextHealAllowedAt) : null,
      lastProbeAt: state.lastProbeAt,
      lastHealthyAt: state.lastHealthyAt,
      lastFailureAt: state.lastFailureAt,
      lastLatencyMs: state.lastLatencyMs,
      lastError: state.lastError,
      lastIncident: state.lastIncident,
      lastProposal: state.lastProposal,
      lastHealResult: state.lastHealResult,
      lastRollback: state.lastRollback,
      versions: inspectSoulVersions(soulRoot),
      running: Boolean(timer),
    };
  }

  return {
    start,
    stop,
    probeNow,
    healNow,
    rollback,
    collectCrashSnapshot,
    listRollbackVersions: () => inspectSoulVersions(soulRoot),
    status,
    files: Object.freeze({
      incidentsFile,
      rollbacksFile,
    }),
  };
}
