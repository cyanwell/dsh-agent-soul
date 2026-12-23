// src/companion/delegation-worker.mjs —— 双脑路线 A 固定后台 Worker 状态机、有界 FIFO 队列与 0-LLM 关窗回灌
//
// ★ 核心设计原则：
//   1. 固定后台会话 workerSid：首次委派经 store.create(cwd, 'standard', ...) 创建并持久化于
//      <dataDir>/companion-worker-state.json（原子写、零密钥），后续全部委派复用同一会话吃满 KV 前缀缓存；
//      若磁盘会话缺失则自动重建。
//   2. 有界 FIFO 队列（上限 2：1 运行 + 1 排队）：第 3 个委派硬拒绝（WORKER_QUEUE_FULL），严禁覆盖运行中任务；
//      提供 replaceQueued 仅替换排队槽位、abortRunning 真实中止并按需拉起队列下一项。
//   3. 任务边界信封与硬熔断：使用 <delegated_task id="..." status="open" foreground_sid="..."> 明确边界，
//      原样透传 attachments 至 harnessRuntime.runTurn；硬上限 180 秒（可配置）与 40 步自动中止推进队列。
//   4. 0-LLM 关窗回灌与边界折叠：仅向前台追加无 text 字段的 FRAME.EVENT(delegated_task_closed)，绝不调 LLM、
//      绝不写 summary/SYSTEM 帧；累计 >= 3 个已结案任务且后台空闲时自动调用 compactNativeSession 折叠正文。

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { FRAME, sanitizeAttachmentRefs } from '../session/frame.mjs';
import { compactNativeSession } from '../agent/context-manager.mjs';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import { getGlobalGrantedReadPathRegistry } from '../security/granted-read-paths.mjs';
import { normalizeDelegateEmotion, resolveCompanionDataDir } from './profile.mjs';

export const DELEGATION_QUEUE_LIMIT = 2;
export const DEFAULT_DELEGATION_MAX_DURATION_MS = 180_000;
export const DEFAULT_DELEGATION_MAX_STEPS = 40;
export const DEFAULT_DELEGATION_COMPACT_THRESHOLD = 3;
export const DELEGATION_TIMEOUT_REASON = 'turn_timeout:delegated';
export const DEFAULT_BUSY_WAIT_TIMEOUT_MS = 1_500;
export const DEFAULT_BUSY_POLL_INTERVAL_MS = 50;

const WORKER_STATE_FILENAME = 'companion-worker-state.json';
const MAX_RECENT_TASKS = 20;

function delayUnref(ms) {
  return new Promise((resolve) => {
    const t = setTimeout(resolve, Math.max(1, Math.floor(Number(ms) || 1)));
    if (t.unref) t.unref();
  });
}

let writeAtomicSeq = 0;

function writeAtomicJson(file, data) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  writeAtomicSeq = (writeAtomicSeq + 1) % 1_000_000;
  const tmp = `${file}.tmp.${process.pid}.${Date.now()}.${writeAtomicSeq}`;
  fs.writeFileSync(tmp, JSON.stringify(data, null, 2) + '\n', 'utf8');
  fs.renameSync(tmp, file);
}

function readJsonSafe(file) {
  try {
    if (!fs.existsSync(file)) return null;
    const raw = fs.readFileSync(file, 'utf8');
    const obj = JSON.parse(raw);
    return obj && typeof obj === 'object' && !Array.isArray(obj) ? obj : null;
  } catch {
    return null;
  }
}

function clipCleanText(raw, maxChars = 500) {
  const s = String(raw == null ? '' : raw)
    .replace(/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]/g, '')
    .replace(/\s+/g, ' ')
    .trim();
  if (!s) return '';
  if (s.length <= maxChars) return s;
  return s.slice(0, maxChars - 1) + '…';
}

function normalizeRecentTurns(rawTurns) {
  if (!Array.isArray(rawTurns) || !rawTurns.length) return [];
  const out = [];
  for (const item of rawTurns) {
    if (!item) continue;
    if (typeof item === 'string') {
      const txt = clipCleanText(item, 600);
      if (txt) out.push({ role: 'user', text: txt });
      continue;
    }
    if (typeof item === 'object') {
      if (typeof item.text === 'string') {
        const txt = clipCleanText(item.text, 600);
        if (txt) {
          const role = String(item.role || '').trim().toLowerCase() === 'assistant' ? 'assistant' : 'user';
          out.push({ role, text: txt });
        }
        continue;
      }
      if (typeof item.user === 'string' && item.user.trim()) {
        out.push({ role: 'user', text: clipCleanText(item.user, 600) });
      }
      if (typeof item.assistant === 'string' && item.assistant.trim()) {
        out.push({ role: 'assistant', text: clipCleanText(item.assistant, 600) });
      }
    }
  }
  // 最多保留最近 3 轮（6 条发言）
  return out.slice(-6);
}

function makeTaskId() {
  return 'dt_' + crypto.randomBytes(6).toString('hex');
}

function escapeAttr(val) {
  return String(val == null ? '' : val).replace(/["<>&\r\n]/g, '');
}

function normalizeGrantedReadPathList(raw) {
  if (!Array.isArray(raw) || !raw.length) return [];
  const out = [];
  const seen = new Set();
  for (const item of raw) {
    if (!item) continue;
    let p = '';
    let kind = 'file';
    let displayName = '';
    if (typeof item === 'string') {
      p = item.trim();
      displayName = p ? path.basename(p) : '';
    } else if (typeof item === 'object' && typeof item.path === 'string') {
      p = item.path.trim();
      kind = item.kind === 'dir' ? 'dir' : 'file';
      displayName = typeof item.displayName === 'string' && item.displayName.trim()
        ? item.displayName.trim()
        : (p ? path.basename(p) : '');
    }
    if (!p) continue;
    const key = process.platform === 'win32' ? p.toLowerCase() : p;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({ path: p, kind, displayName });
  }
  return out;
}

/**
 * 构造固定后台 Worker 的任务边界信封：
 * 包含最近 2~3 轮前台对话原文 + 本轮用户原始输入 + 已授权只读外部路径清单，便于长程复用 KV 前缀同时清晰隔离单次任务边界。
 */
export function buildDelegatedTaskEnvelope(task) {
  const id = escapeAttr((task && task.id) || 'dt_unknown');
  const fgSid = escapeAttr((task && task.foregroundSid) || '');
  const turns = normalizeRecentTurns(task && task.recentTurns);
  const rawInput = String((task && task.rawUserInput) || '').trim();
  const atts = Array.isArray(task && task.attachments) ? task.attachments : [];
  const grantedPaths = normalizeGrantedReadPathList(task && task.grantedReadPaths);

  const bodyLines = [];
  if (turns.length) {
    bodyLines.push('【前台近期对话原文（最近 2~3 轮）】');
    for (const t of turns) {
      const speaker = t.role === 'assistant' ? '桌宠' : '用户';
      bodyLines.push(`- ${speaker}：${t.text}`);
    }
    bodyLines.push('');
  }
  bodyLines.push('【本轮用户原始输入】');
  bodyLines.push(rawInput || '（无文字内容，请结合附带附件处理）');
  if (atts.length) {
    bodyLines.push('');
    bodyLines.push(`【附带附件引用】共 ${atts.length} 项（已原样透传至本轮附件上下文）`);
  }
  if (grantedPaths.length) {
    bodyLines.push('');
    bodyLines.push('【已授权只读外部路径清单（仅限只读）】');
    bodyLines.push('以下外部路径已通过当前会话只读授权校验，可直接调用 read_file / read_file_range / list_dir / grep / glob 读取；严禁尝试写入或修改外部文件，并严禁通过 run_shell 修改外部只读文件或读取任何敏感凭证/密钥路径：');
    for (const item of grantedPaths) {
      const kindTag = item.kind === 'dir' ? '[目录]' : '[文件]';
      bodyLines.push(`- ${kindTag} ${item.path}`);
    }
  }

  return [
    `<delegated_task id="${id}" status="open" foreground_sid="${fgSid}">`,
    ...bodyLines,
    '</delegated_task>',
  ].join('\n');
}

function sanitizePersistedTask(raw) {
  if (!raw || typeof raw !== 'object') return null;
  const id = typeof raw.id === 'string' && raw.id.trim() ? raw.id.trim().slice(0, 80) : '';
  if (!id) return null;
  return {
    id,
    foregroundSid: typeof raw.foregroundSid === 'string' ? raw.foregroundSid.trim().slice(0, 120) : '',
    workerSid: typeof raw.workerSid === 'string' && raw.workerSid.trim() ? raw.workerSid.trim().slice(0, 120) : null,
    rawUserInput: clipCleanText(raw.rawUserInput || '', 400),
    recentTurns: [],
    attachments: [],
    attachmentsCount: Number.isFinite(Number(raw.attachmentsCount)) ? Math.max(0, Math.floor(Number(raw.attachmentsCount))) : 0,
    emotion: normalizeDelegateEmotion(raw.emotion, 'think'),
    replyToUser: clipCleanText(raw.replyToUser || '', 240),
    status: typeof raw.status === 'string' ? raw.status.slice(0, 32) : 'completed',
    createdAt: Number.isFinite(Number(raw.createdAt)) ? Number(raw.createdAt) : 0,
    startedAt: Number.isFinite(Number(raw.startedAt)) ? Number(raw.startedAt) : null,
    finishedAt: Number.isFinite(Number(raw.finishedAt)) ? Number(raw.finishedAt) : null,
    closedAt: Number.isFinite(Number(raw.closedAt)) ? Number(raw.closedAt) : null,
    resultText: clipCleanText(raw.resultText || '', 600),
    summaryNote: clipCleanText(raw.summaryNote || '', 500),
    error: raw.error ? clipCleanText(raw.error, 240) : null,
    abortReason: raw.abortReason ? clipCleanText(raw.abortReason, 120) : null,
    steps: Number.isFinite(Number(raw.steps)) ? Math.max(0, Math.floor(Number(raw.steps))) : 0,
    durationMs: Number.isFinite(Number(raw.durationMs)) ? Math.max(0, Math.floor(Number(raw.durationMs))) : 0,
  };
}

export function createDelegationWorkerManager({
  config = {},
  store = null,
  harnessRuntime = null,
  watcher = null,
  grantedReadPaths = null,
  nowFn = () => Date.now(),
  compactFn = null,
  maxDurationMs = DEFAULT_DELEGATION_MAX_DURATION_MS,
  maxSteps = DEFAULT_DELEGATION_MAX_STEPS,
  compactThreshold = DEFAULT_DELEGATION_COMPACT_THRESHOLD,
  busyWaitTimeoutMs = DEFAULT_BUSY_WAIT_TIMEOUT_MS,
  busyPollIntervalMs = DEFAULT_BUSY_POLL_INTERVAL_MS,
  cwd = null,
} = {}) {
  let cfgRef = config || {};
  let storeRef = store || null;
  let harnessRef = harnessRuntime || null;
  let watcherRef = watcher || null;
  let grantedReadPathsRef = grantedReadPaths || null;
  let compactFnRef = typeof compactFn === 'function' ? compactFn : null;
  let maxDurationMsRef = Number.isFinite(Number(maxDurationMs)) && Number(maxDurationMs) > 0
    ? Math.floor(Number(maxDurationMs))
    : DEFAULT_DELEGATION_MAX_DURATION_MS;
  let maxStepsRef = Number.isFinite(Number(maxSteps)) && Number(maxSteps) > 0
    ? Math.floor(Number(maxSteps))
    : DEFAULT_DELEGATION_MAX_STEPS;
  let compactThresholdRef = Number.isFinite(Number(compactThreshold)) && Number(compactThreshold) >= 1
    ? Math.floor(Number(compactThreshold))
    : DEFAULT_DELEGATION_COMPACT_THRESHOLD;
  let busyWaitTimeoutMsRef = Number.isFinite(Number(busyWaitTimeoutMs)) && Number(busyWaitTimeoutMs) >= 0
    ? Math.floor(Number(busyWaitTimeoutMs))
    : DEFAULT_BUSY_WAIT_TIMEOUT_MS;
  let busyPollIntervalMsRef = Number.isFinite(Number(busyPollIntervalMs)) && Number(busyPollIntervalMs) >= 5
    ? Math.floor(Number(busyPollIntervalMs))
    : DEFAULT_BUSY_POLL_INTERVAL_MS;
  let cwdRef = typeof cwd === 'string' && cwd.trim() ? cwd.trim() : null;

  let workerSid = null;
  let modalExpanded = false;
  let activeModalTaskId = null;
  let runningTask = null;
  let queuedTask = null;
  let closedTasksSinceCompact = 0;
  const recentTasks = [];

  let activeExecSeq = 0;
  let activeExecution = null; // { token, task, settled, timer, runPromise, runSettled }
  let lastPendingRunPromise = null;
  let busyWakeTimer = null;
  let loadedDataDir = null;
  let activeWorkerGrantOwner = null; // { taskId, foregroundSid, paths: string[] }

  function stateFilePath() {
    return path.join(resolveCompanionDataDir(cfgRef), WORKER_STATE_FILENAME);
  }

  function resolveWorkerCwd() {
    if (cwdRef) return cwdRef;
    if (cfgRef && typeof cfgRef.cwd === 'string' && cfgRef.cwd.trim()) return cfgRef.cwd.trim();
    return process.cwd();
  }

  function publicTaskView(task) {
    if (!task) return null;
    const attsCount = Array.isArray(task.attachments) && task.attachments.length
      ? task.attachments.length
      : (Number.isFinite(Number(task.attachmentsCount)) ? Number(task.attachmentsCount) : 0);
    return {
      id: task.id,
      taskId: task.id,
      foregroundSid: task.foregroundSid,
      workerSid: task.workerSid || workerSid || null,
      rawUserInput: task.rawUserInput,
      attachmentsCount: attsCount,
      emotion: task.emotion,
      replyToUser: task.replyToUser,
      status: task.status,
      createdAt: task.createdAt,
      startedAt: task.startedAt,
      finishedAt: task.finishedAt,
      closedAt: task.closedAt,
      resultText: task.resultText || '',
      summaryNote: task.summaryNote || '',
      error: task.error || null,
      abortReason: task.abortReason || null,
      steps: task.steps || 0,
      durationMs: task.durationMs || 0,
    };
  }

  function buildQueueState() {
    return {
      queueLimit: DELEGATION_QUEUE_LIMIT,
      runningCount: runningTask ? 1 : 0,
      queuedCount: queuedTask ? 1 : 0,
      occupiedCount: (runningTask ? 1 : 0) + (queuedTask ? 1 : 0),
      isFull: Boolean(runningTask && queuedTask),
      runningTaskId: runningTask ? runningTask.id : null,
      queuedTaskId: queuedTask ? queuedTask.id : null,
    };
  }

  function loadPersistedState({ force = false } = {}) {
    const dir = resolveCompanionDataDir(cfgRef);
    if (!force && loadedDataDir === dir) return;
    loadedDataDir = dir;
    const disk = readJsonSafe(path.join(dir, WORKER_STATE_FILENAME));
    if (!disk) return;
    if (typeof disk.workerSid === 'string' && disk.workerSid.trim()) {
      workerSid = disk.workerSid.trim().slice(0, 120);
    }
    if (Number.isFinite(Number(disk.closedTasksSinceCompact)) && Number(disk.closedTasksSinceCompact) >= 0) {
      closedTasksSinceCompact = Math.floor(Number(disk.closedTasksSinceCompact));
    }
    if (Array.isArray(disk.recentTasks)) {
      recentTasks.length = 0;
      for (const item of disk.recentTasks.slice(-MAX_RECENT_TASKS)) {
        const clean = sanitizePersistedTask(item);
        if (clean) recentTasks.push(clean);
      }
    }
  }

  function persistState() {
    if (readonlyEnabled()) return;
    try {
      const payload = {
        version: 1,
        workerSid: workerSid || null,
        closedTasksSinceCompact,
        modalExpanded: Boolean(modalExpanded),
        activeModalTaskId: activeModalTaskId || null,
        recentTasks: recentTasks.slice(-MAX_RECENT_TASKS).map(publicTaskView),
        updatedAt: nowFn(),
      };
      writeAtomicJson(stateFilePath(), payload);
    } catch (err) {
      // 状态持久化失败不中断主任务，但记录告警避免静默丢失状态
      console.warn('[companion/delegation-worker] 状态持久化失败:', String((err && err.message) || err).slice(0, 160));
    }
  }

  function syncWatcherArbitration() {
    try {
      if (watcherRef && typeof watcherRef.setCompanionFocusArbitration === 'function') {
        watcherRef.setCompanionFocusArbitration({
          workerSessionId: workerSid || null,
          workerModalExpanded: Boolean(modalExpanded),
          workerRunning: Boolean(runningTask),
        });
      }
    } catch { /* 仲裁通知异常绝不阻断状态机 */ }
  }

  function sessionExistsOnDisk(sid) {
    if (!sid || !storeRef) return false;
    try {
      if (typeof storeRef.tailFrames === 'function') {
        return Boolean(storeRef.tailFrames(sid, 1));
      }
      if (typeof storeRef.load === 'function') {
        return Boolean(storeRef.load(sid));
      }
    } catch { /* ignore */ }
    return false;
  }

  function ensureWorkerSession() {
    if (workerSid && (!storeRef || sessionExistsOnDisk(workerSid))) {
      return workerSid;
    }
    if (!storeRef || typeof storeRef.create !== 'function') {
      if (!workerSid) {
        workerSid = 's_worker_' + crypto.randomBytes(6).toString('hex');
        persistState();
        syncWatcherArbitration();
      }
      return workerSid;
    }
    const header = storeRef.create(resolveWorkerCwd(), 'standard', {
      purpose: 'companion_delegation_worker',
      title: '桌宠后台委派（满血会话）',
    });
    const newId = header && header.id ? String(header.id) : null;
    if (!newId) {
      throw new Error('创建固定后台 Worker 会话失败');
    }
    globalThis.__sessCache = null;
    workerSid = newId;
    closedTasksSinceCompact = 0;
    persistState();
    syncWatcherArbitration();
    return workerSid;
  }

  function recordRecentTask(task) {
    if (!task) return;
    const idx = recentTasks.findIndex((t) => t && t.id === task.id);
    if (idx >= 0) {
      recentTasks[idx] = task;
    } else {
      recentTasks.push(task);
      while (recentTasks.length > MAX_RECENT_TASKS) {
        recentTasks.shift();
      }
    }
  }

  function findTaskById(taskId) {
    const id = String(taskId || '').trim();
    if (!id) return null;
    if (runningTask && runningTask.id === id) return runningTask;
    if (queuedTask && queuedTask.id === id) return queuedTask;
    for (let i = recentTasks.length - 1; i >= 0; i--) {
      if (recentTasks[i] && recentTasks[i].id === id) return recentTasks[i];
    }
    return null;
  }

  function resolveGrantedRegistry() {
    if (grantedReadPathsRef && typeof grantedReadPathsRef.copyGrants === 'function') {
      return grantedReadPathsRef;
    }
    return getGlobalGrantedReadPathRegistry();
  }

  function clearWorkerGrants(targetSid = workerSid) {
    activeWorkerGrantOwner = null;
    const sid = String(targetSid || '').trim();
    if (!sid) return;
    const reg = resolveGrantedRegistry();
    if (reg && typeof reg.revoke === 'function') {
      try { reg.revoke(sid); } catch { /* ignore */ }
    }
  }

  /** 仅针对当前前台会话校验并快照本次任务关联的只读路径（入队排队时不提前写入 workerSid，防污染正在运行的其他前台任务） */
  function snapshotForegroundGrants(foregroundSid, extraRawPaths = []) {
    const reg = resolveGrantedRegistry();
    if (!reg) return [];
    const fgSid = String(foregroundSid || '').trim();
    if (Array.isArray(extraRawPaths) && extraRawPaths.length && typeof reg.grant === 'function') {
      if (fgSid) {
        try { reg.grant(fgSid, extraRawPaths); } catch { /* ignore */ }
      } else {
        const probeSid = '__probe_' + crypto.randomBytes(6).toString('hex');
        try {
          const gRes = reg.grant(probeSid, extraRawPaths);
          return normalizeGrantedReadPathList(gRes && gRes.granted);
        } catch {
          return [];
        } finally {
          try { reg.revoke?.(probeSid); } catch { /* ignore */ }
        }
      }
    }
    if (fgSid && typeof reg.list === 'function') {
      try {
        return normalizeGrantedReadPathList(reg.list(fgSid));
      } catch {
        return [];
      }
    }
    return [];
  }

  /** 启动任务前先彻底 revoke workerSid 上一任务遗留授权，再仅写入当前任务归属的已校验只读路径 */
  function syncWorkerGrantsForTask(task, workerSessionId) {
    const reg = resolveGrantedRegistry();
    if (!reg || !workerSessionId) {
      activeWorkerGrantOwner = null;
      return [];
    }
    clearWorkerGrants(workerSessionId);

    const fgSid = String((task && task.foregroundSid) || '').trim();
    const collected = [];
    if (fgSid && typeof reg.copyGrants === 'function') {
      try {
        const res = reg.copyGrants(fgSid, workerSessionId);
        if (res && Array.isArray(res.copiedEntries) && res.copiedEntries.length) {
          collected.push(...res.copiedEntries);
        }
      } catch { /* ignore */ }
    }

    const seedPaths = normalizeGrantedReadPathList(task && task.grantedReadPaths).map((x) => x.path);
    if (!fgSid && seedPaths.length && typeof reg.grant === 'function') {
      try {
        const gRes = reg.grant(workerSessionId, seedPaths);
        if (gRes && Array.isArray(gRes.granted) && gRes.granted.length) {
          collected.push(...gRes.granted);
        }
      } catch { /* ignore */ }
    }

    const normalized = normalizeGrantedReadPathList(collected);
    activeWorkerGrantOwner = normalized.length
      ? {
          taskId: (task && task.id) || null,
          foregroundSid: fgSid,
          paths: normalized.map((x) => x.path),
        }
      : null;
    return normalized;
  }

  function makeTaskRecord({
    taskId = null,
    foregroundSid = '',
    rawUserInput = '',
    recentTurns = [],
    attachments = [],
    grantedReadPaths: taskGrantedReadPaths = [],
    emotion = 'think',
    replyToUser = '',
    status = 'queued',
    now = nowFn(),
  }) {
    const cleanAtts = sanitizeAttachmentRefs(attachments);
    const cleanGranted = normalizeGrantedReadPathList(taskGrantedReadPaths);
    return {
      id: (typeof taskId === 'string' && taskId.trim()) ? taskId.trim().slice(0, 80) : makeTaskId(),
      foregroundSid: String(foregroundSid || '').trim().slice(0, 120),
      workerSid: workerSid || null,
      rawUserInput: String(rawUserInput == null ? '' : rawUserInput),
      recentTurns: normalizeRecentTurns(recentTurns),
      attachments: cleanAtts,
      attachmentsCount: cleanAtts.length,
      grantedReadPaths: cleanGranted,
      emotion: normalizeDelegateEmotion(emotion, 'think'),
      replyToUser: String(replyToUser == null ? '' : replyToUser),
      status,
      createdAt: now,
      startedAt: null,
      finishedAt: null,
      closedAt: null,
      resultText: '',
      summaryNote: '',
      error: null,
      abortReason: null,
      steps: 0,
      durationMs: 0,
    };
  }

  function clearExecTimer(exec) {
    if (exec && exec.timer) {
      clearTimeout(exec.timer);
      exec.timer = null;
    }
  }

  function clearBusyWakeTimer() {
    if (busyWakeTimer) {
      clearTimeout(busyWakeTimer);
      busyWakeTimer = null;
    }
  }

  function isWorkerSessionBusy(sid) {
    if (!sid || !harnessRef) return false;
    try {
      if (harnessRef.activeTurns && typeof harnessRef.activeTurns.has === 'function') {
        if (harnessRef.activeTurns.has(sid)) return true;
      }
      if (typeof harnessRef.isRunning === 'function') {
        if (harnessRef.isRunning(sid)) return true;
      }
      if (typeof harnessRef.view === 'function') {
        const v = harnessRef.view();
        if (v && Array.isArray(v.activeTurns) && v.activeTurns.some((t) => t && t.sessionId === sid)) {
          return true;
        }
      }
    } catch { /* ignore */ }
    return false;
  }

  function scheduleBusyWakePoll() {
    clearBusyWakeTimer();
    if (!queuedTask || runningTask) return;
    busyWakeTimer = setTimeout(() => {
      busyWakeTimer = null;
      if (runningTask || !queuedTask) return;
      const sid = workerSid;
      if (sid && isWorkerSessionBusy(sid)) {
        scheduleBusyWakePoll();
        return;
      }
      const next = queuedTask;
      queuedTask = null;
      startTaskExecution(next);
    }, busyPollIntervalMsRef);
    if (busyWakeTimer.unref) busyWakeTimer.unref();
  }

  function deferRunningTaskOnBusy(token) {
    if (!activeExecution || activeExecution.token !== token || activeExecution.settled) {
      return false;
    }
    const exec = activeExecution;
    const task = exec.task;
    exec.settled = true;
    clearExecTimer(exec);
    activeExecution = null;
    runningTask = null;

    if (!queuedTask) {
      task.status = 'queued';
      task.startedAt = null;
      task.error = null;
      task.abortReason = 'worker_session_busy_deferred';
      queuedTask = task;
      syncWatcherArbitration();
      persistState();
      scheduleBusyWakePoll();
      return true;
    }

    // 队列槽位已被另一项占用时，优雅以可重试忙态结束并推进队列
    const now = nowFn();
    task.status = 'failed';
    task.finishedAt = now;
    task.durationMs = Math.max(0, now - (task.startedAt || task.createdAt || now));
    task.abortReason = 'worker_session_busy';
    task.error = 'WORKER_SESSION_BUSY: 后台工作会话正忙，等待超时，请稍后重试';
    recordRecentTask(task);
    const next = queuedTask;
    queuedTask = null;
    startTaskExecution(next);
    return true;
  }

  function safeRuntimeAbort(sid, reason) {
    if (!sid || !harnessRef || typeof harnessRef.abort !== 'function') return;
    try {
      harnessRef.abort(sid, reason);
    } catch { /* ignore */ }
  }

  function settleActiveExecution(token, {
    status,
    resultText = '',
    error = null,
    abortReason = null,
    steps = 0,
    triggerAbortReason = null,
    runQueuedNext = true,
  }) {
    if (!activeExecution || activeExecution.token !== token || activeExecution.settled) {
      return null;
    }
    const exec = activeExecution;
    const task = exec.task;
    exec.settled = true;
    clearExecTimer(exec);
    activeExecution = null;
    runningTask = null;

    if (triggerAbortReason) {
      safeRuntimeAbort(task.workerSid || workerSid, triggerAbortReason);
      if (!exec.runSettled && exec.runPromise) {
        lastPendingRunPromise = exec.runPromise;
      }
    }

    const now = nowFn();
    task.status = status;
    task.finishedAt = now;
    task.durationMs = Math.max(0, now - (task.startedAt || task.createdAt || now));
    if (resultText) task.resultText = String(resultText);
    if (error) task.error = String(error);
    if (abortReason) task.abortReason = String(abortReason);
    if (Number.isFinite(Number(steps)) && Number(steps) > 0) task.steps = Math.floor(Number(steps));

    recordRecentTask(task);

    let promoted = null;
    if (runQueuedNext && queuedTask) {
      clearBusyWakeTimer();
      promoted = queuedTask;
      queuedTask = null;
      startTaskExecution(promoted);
    } else {
      // 异常结束（失败 / 中止 / 超时）且无后续任务时立刻回收 workerSid 授权，绝不滞留；
      // 仅正常 completed 任务在等待用户关窗（closeTaskModal）或新任务切换前保留当前任务授权以支撑柔接管追问。
      if (status !== 'completed') {
        clearWorkerGrants(task.workerSid || workerSid);
      }
      syncWatcherArbitration();
      persistState();
    }
    try {
      watcherRef?.broadcastDelegationStatus?.(getStatus());
    } catch { /* SSE 状态广播失败绝不中断状态机 */ }
    return { settledTask: task, promotedTask: promoted };
  }

  function startTaskExecution(task) {
    clearBusyWakeTimer();
    const sid = ensureWorkerSession();
    const token = ++activeExecSeq;
    const now = nowFn();

    task.workerSid = sid;
    task.status = 'running';
    task.startedAt = now;
    task.abortReason = null;
    runningTask = task;

    const exec = {
      token,
      task,
      settled: false,
      timer: null,
      runPromise: null,
      runSettled: false,
    };
    activeExecution = exec;

    // 熔断器：硬上限 maxDurationMs（默认 180 秒），超时以 turn_timeout:delegated 自动中止并推进下一项
    exec.timer = setTimeout(() => {
      if (exec.settled) return;
      settleActiveExecution(token, {
        status: 'timed_out',
        abortReason: DELEGATION_TIMEOUT_REASON,
        error: `后台任务超过最大时长 ${maxDurationMsRef}ms 已自动熔断`,
        triggerAbortReason: DELEGATION_TIMEOUT_REASON,
        runQueuedNext: true,
      });
    }, maxDurationMsRef);
    if (exec.timer.unref) exec.timer.unref();

    syncWatcherArbitration();
    persistState();

    const attachments = sanitizeAttachmentRefs(task.attachments);
    const runOpts = {
      maxSteps: maxStepsRef,
      origin: 'companion_delegation',
      parentSessionId: task.foregroundSid || null,
      subtaskId: task.id,
      ...(attachments.length ? { attachments } : {}),
    };

    const callRunTurnOnce = () => {
      if (exec.settled) return Promise.resolve(null);
      if (!harnessRef || typeof harnessRef.runTurn !== 'function') {
        return Promise.resolve({
          ok: false,
          error: '后台 Worker 尚未绑定有效的 harnessRuntime',
        });
      }
      // 仅在真正准备占用空闲 workerSid 执行本任务时才切换授权（绝不在柔接管追问 busy 期间提前覆盖）
      const reg = resolveGrantedRegistry();
      const prevOwner = activeWorkerGrantOwner;
      const prevWorkerPaths = (reg && typeof reg.list === 'function')
        ? normalizeGrantedReadPathList(reg.list(sid))
        : [];
      const restorePrevWorkerGrants = () => {
        clearWorkerGrants(sid);
        const rawPrevPaths = prevWorkerPaths.map((x) => (typeof x === 'string' ? x : x && x.path)).filter(Boolean);
        if (rawPrevPaths.length && reg && typeof reg.grant === 'function') {
          try { reg.grant(sid, rawPrevPaths); } catch { /* ignore */ }
        }
        activeWorkerGrantOwner = prevOwner;
      };

      task.grantedReadPaths = syncWorkerGrantsForTask(task, sid);
      const envelope = buildDelegatedTaskEnvelope(task);
      try {
        return Promise.resolve(
          harnessRef.runTurn(sid, { text: envelope, attachments }, runOpts)
        ).then((res) => {
          // 若偶发竞态撞上 busy，立刻回滚恢复先前运行中会话的 workerSid 授权，绝不残留本任务路径
          if (res && res.busy === true) {
            restorePrevWorkerGrants();
          }
          return res;
        });
      } catch (err) {
        restorePrevWorkerGrants();
        return Promise.reject(err);
      }
    };

    const runWithBusyBackoff = async (firstAttemptPromise = null, prevPendingPromise = null) => {
      const deadline = Date.now() + busyWaitTimeoutMsRef;

      // 1. 先等待上一轮已中止/超时的 runPromise 退出清理（防止 40ms 宽限不足撞 409 busy）
      if (prevPendingPromise) {
        const waitPrevMs = Math.max(busyPollIntervalMsRef, deadline - Date.now());
        await Promise.race([
          prevPendingPromise.catch(() => {}),
          delayUnref(waitPrevMs),
        ]);
        if (exec.settled) return null;
      }

      // 2. 若已发过快速首次调用，先检查其结果是否为 busy
      if (firstAttemptPromise) {
        const firstRes = await firstAttemptPromise;
        if (exec.settled || !(firstRes && firstRes.busy === true)) {
          return firstRes;
        }
      }

      // 3. 有界退避等待 workerSid 释放（覆盖弹窗柔接管追问并发或慢清理场景）
      while (!exec.settled) {
        if (isWorkerSessionBusy(sid)) {
          const remaining = deadline - Date.now();
          if (remaining <= 0) {
            return { ok: false, busy: true, __busyTimeout: true };
          }
          await delayUnref(Math.min(busyPollIntervalMsRef, remaining));
          continue;
        }

        const res = await callRunTurnOnce();
        if (exec.settled || !(res && res.busy === true)) {
          return res;
        }
        const remaining = deadline - Date.now();
        if (remaining <= 0) {
          return { ...res, __busyTimeout: true };
        }
        await delayUnref(Math.min(busyPollIntervalMsRef, remaining));
      }
      return null;
    };

    let runPromise;
    const prevPending = lastPendingRunPromise;
    if (prevPending) {
      lastPendingRunPromise = null;
      runPromise = runWithBusyBackoff(null, prevPending);
    } else if (isWorkerSessionBusy(sid)) {
      runPromise = runWithBusyBackoff(null, null);
    } else {
      // 快路径：无遗留未结 promise 且会话空闲，立即发起 runTurn，仅在偶发返回 busy 时退避重试
      const firstAttempt = callRunTurnOnce();
      runPromise = runWithBusyBackoff(firstAttempt, null);
    }

    exec.runPromise = runPromise;

    runPromise
      .then((res) => {
        exec.runSettled = true;
        if (lastPendingRunPromise === runPromise) lastPendingRunPromise = null;
        if (exec.settled) return;
        const result = res && typeof res === 'object' ? res : {};
        if (result.__busyTimeout || result.busy === true) {
          deferRunningTaskOnBusy(token);
          return;
        }
        if (result.aborted) {
          settleActiveExecution(token, {
            status: 'aborted',
            resultText: String(result.text || ''),
            abortReason: String(result.reason || 'aborted'),
            steps: result.steps,
            runQueuedNext: true,
          });
          return;
        }
        if (result.ok === false || result.error) {
          settleActiveExecution(token, {
            status: 'failed',
            resultText: String(result.text || ''),
            error: String(result.error || '后台任务执行失败'),
            steps: result.steps,
            runQueuedNext: true,
          });
          return;
        }
        settleActiveExecution(token, {
          status: 'completed',
          resultText: String(result.text || ''),
          steps: result.steps,
          runQueuedNext: true,
        });
      })
      .catch((err) => {
        exec.runSettled = true;
        if (lastPendingRunPromise === runPromise) lastPendingRunPromise = null;
        if (exec.settled) return;
        settleActiveExecution(token, {
          status: 'failed',
          error: String((err && err.message) || err || '后台任务执行异常'),
          runQueuedNext: true,
        });
      });

    return exec;
  }

  function enqueue({
    foregroundSid = '',
    rawUserInput = '',
    recentTurns = [],
    attachments = [],
    grantedReadPaths: extraGrantedPaths = [],
    emotion = 'think',
    replyToUser = '',
    taskId = null,
  } = {}) {
    const sid = ensureWorkerSession();
    const now = nowFn();

    if (runningTask && queuedTask) {
      return {
        ok: false,
        accepted: false,
        code: 'WORKER_QUEUE_FULL',
        queueStatus: 'rejected_full',
        taskId: null,
        workerSid: sid,
        runningTask: publicTaskView(runningTask),
        queuedTask: publicTaskView(queuedTask),
        queueState: buildQueueState(),
        rejectedReason: '后台任务队列已满（1 运行 + 1 排队），严禁覆盖运行中任务',
        error: '后台任务队列已满（上限 2：1 运行 + 1 排队），请等待完成、替换排队任务或中止运行中任务',
      };
    }

    // 若前序任务因会话忙暂退回 queuedTask 且当前无 runningTask，先按 FIFO 拉起该队首任务再让新任务排队
    if (!runningTask && queuedTask) {
      const deferredHead = queuedTask;
      queuedTask = null;
      startTaskExecution(deferredHead);
    }

    const taskGrantsSnapshot = snapshotForegroundGrants(foregroundSid, extraGrantedPaths);
    const task = makeTaskRecord({
      taskId,
      foregroundSid,
      rawUserInput,
      recentTurns,
      attachments,
      grantedReadPaths: taskGrantsSnapshot,
      emotion,
      replyToUser,
      status: runningTask ? 'queued' : 'running',
      now,
    });
    task.workerSid = sid;

    if (!runningTask) {
      startTaskExecution(task);
      return {
        ok: true,
        accepted: true,
        taskId: task.id,
        workerSid: sid,
        queueStatus: 'running',
        queueState: buildQueueState(),
        runningTask: publicTaskView(runningTask),
        queuedTask: publicTaskView(queuedTask),
        task: publicTaskView(task),
      };
    }

    queuedTask = task;
    persistState();
    return {
      ok: true,
      accepted: true,
      taskId: task.id,
      workerSid: sid,
      queueStatus: 'queued',
      queueState: buildQueueState(),
      runningTask: publicTaskView(runningTask),
      queuedTask: publicTaskView(queuedTask),
      task: publicTaskView(task),
    };
  }

  function replaceQueued({
    foregroundSid = '',
    rawUserInput = '',
    recentTurns = [],
    attachments = [],
    grantedReadPaths: extraGrantedPaths = [],
    emotion = 'think',
    replyToUser = '',
    taskId = null,
  } = {}) {
    const sid = ensureWorkerSession();
    const now = nowFn();
    const taskGrantsSnapshot = snapshotForegroundGrants(foregroundSid, extraGrantedPaths);

    if (!runningTask) {
      const prevQueued = queuedTask;
      if (prevQueued) {
        clearBusyWakeTimer();
        prevQueued.status = 'replaced';
        prevQueued.finishedAt = now;
        recordRecentTask(prevQueued);
        queuedTask = null;
      }
      const task = makeTaskRecord({
        taskId,
        foregroundSid,
        rawUserInput,
        recentTurns,
        attachments,
        grantedReadPaths: taskGrantsSnapshot,
        emotion,
        replyToUser,
        status: 'running',
        now,
      });
      task.workerSid = sid;
      startTaskExecution(task);
      return {
        ok: true,
        accepted: true,
        replacedTaskId: prevQueued ? prevQueued.id : null,
        taskId: task.id,
        workerSid: sid,
        queueStatus: 'running',
        queueState: buildQueueState(),
        runningTask: publicTaskView(runningTask),
        queuedTask: publicTaskView(queuedTask),
        task: publicTaskView(task),
      };
    }

    const prevQueued = queuedTask;
    if (prevQueued) {
      prevQueued.status = 'replaced';
      prevQueued.finishedAt = now;
      recordRecentTask(prevQueued);
    }

    const nextQueued = makeTaskRecord({
      taskId,
      foregroundSid,
      rawUserInput,
      recentTurns,
      attachments,
      grantedReadPaths: taskGrantsSnapshot,
      emotion,
      replyToUser,
      status: 'queued',
      now,
    });
    nextQueued.workerSid = sid;
    queuedTask = nextQueued;
    persistState();

    return {
      ok: true,
      accepted: true,
      replacedTaskId: prevQueued ? prevQueued.id : null,
      taskId: nextQueued.id,
      workerSid: sid,
      queueStatus: 'queued',
      queueState: buildQueueState(),
      runningTask: publicTaskView(runningTask),
      queuedTask: publicTaskView(queuedTask),
      task: publicTaskView(nextQueued),
    };
  }

  function abortRunning({ taskId = null, runQueuedNext = true } = {}) {
    if (!runningTask || !activeExecution) {
      return {
        ok: false,
        aborted: false,
        code: 'NO_RUNNING_TASK',
        workerSid: workerSid || null,
        runningTask: null,
        queuedTask: publicTaskView(queuedTask),
        queueState: buildQueueState(),
        error: '当前没有运行中的后台任务',
      };
    }

    const wantedId = taskId ? String(taskId).trim() : '';
    if (wantedId && wantedId !== runningTask.id) {
      return {
        ok: false,
        aborted: false,
        code: 'TASK_MISMATCH',
        workerSid: workerSid || null,
        runningTaskId: runningTask.id,
        runningTask: publicTaskView(runningTask),
        queuedTask: publicTaskView(queuedTask),
        queueState: buildQueueState(),
        error: `指定 taskId(${wantedId}) 与当前运行中任务(${runningTask.id})不匹配`,
      };
    }

    const abortedId = runningTask.id;
    const outcome = settleActiveExecution(activeExecution.token, {
      status: 'aborted',
      abortReason: 'user_abort_delegated',
      triggerAbortReason: 'user_abort_delegated',
      runQueuedNext: runQueuedNext !== false,
    });

    return {
      ok: true,
      aborted: true,
      taskId: abortedId,
      workerSid: workerSid || null,
      promotedTaskId: outcome && outcome.promotedTask ? outcome.promotedTask.id : null,
      runningTask: publicTaskView(runningTask),
      queuedTask: publicTaskView(queuedTask),
      queueState: buildQueueState(),
    };
  }

  function resolveDeterministicSummary(task, summaryNote) {
    const explicit = clipCleanText(summaryNote, 500);
    if (explicit) return explicit;

    // 仅当任务为 completed 时，才使用自身 resultText 或回退查 workerSid 最新 FRAME.ASSISTANT；
    // aborted / failed / timed_out / replaced 严禁串读上一条成功任务的后台回复！
    if (task && task.status === 'completed') {
      if (task.resultText) {
        const fromRes = clipCleanText(task.resultText, 500);
        if (fromRes) return fromRes;
      }
      if (storeRef && workerSid && typeof storeRef.recent === 'function') {
        try {
          const frames = storeRef.recent(workerSid, 12);
          for (let i = frames.length - 1; i >= 0; i--) {
            if (frames[i] && frames[i].type === FRAME.ASSISTANT && frames[i].text) {
              const fromStore = clipCleanText(frames[i].text, 500);
              if (fromStore) return fromStore;
            }
          }
        } catch { /* ignore */ }
      }
      return '后台任务已完成处理';
    }

    if (task) {
      if (task.status === 'aborted') {
        return task.abortReason
          ? `用户已中止该后台任务（${clipCleanText(task.abortReason, 120)}）`
          : '用户已中止该后台任务';
      }
      if (task.status === 'timed_out') {
        return task.error
          ? clipCleanText(task.error, 200)
          : '后台任务因超时已自动熔断';
      }
      if (task.status === 'replaced') {
        return '排队中的后台任务已被新任务替换';
      }
      if (task.status === 'failed' || task.error) {
        return '执行失败：' + clipCleanText(task.error || '后台任务执行失败', 200);
      }
    }
    return '后台任务已结束';
  }

  function collapseModalAndSync() {
    modalExpanded = false;
    activeModalTaskId = null;
    syncWatcherArbitration();
    persistState();
  }

  function closeTaskModal({ taskId = '', foregroundSid = '', summaryNote = '' } = {}) {
    const requestedTaskId = String(taskId || '').trim();
    const resolvedTask = requestedTaskId ? findTaskById(requestedTaskId) : null;

    // ③ 未命中任何合法任务：仅收起弹窗并同步 watcher，严禁写空 delegatedTaskId 的伪结案事件
    if (!resolvedTask) {
      collapseModalAndSync();
      return {
        ok: false,
        closed: false,
        code: 'TASK_NOT_FOUND',
        error: '未找到可结案的后台委派任务',
        taskId: requestedTaskId,
        foregroundSid: String(foregroundSid || '').trim(),
        workerSid: workerSid || null,
        eventSeq: null,
        compacted: false,
        closedTasksSinceCompact,
      };
    }

    const cleanTaskId = resolvedTask.id;
    const fgSid = String(foregroundSid || resolvedTask.foregroundSid || '').trim();
    const taskWorkerSid = resolvedTask.workerSid || workerSid || null;

    // ② 运行中 / 排队中任务：仅收起弹窗并同步 watcher，严禁写结案回灌帧或串读旧回复
    if (resolvedTask.status === 'running' || resolvedTask.status === 'queued') {
      collapseModalAndSync();
      return {
        ok: true,
        closed: false,
        reason: 'TASK_STILL_ACTIVE',
        taskId: cleanTaskId,
        foregroundSid: fgSid,
        workerSid: taskWorkerSid,
        eventSeq: null,
        compacted: false,
        closedTasksSinceCompact,
      };
    }

    // ① 已结案幂等保护：双击/重入立即返回，绝不重复写 FRAME.EVENT 或再累加 closedTasksSinceCompact
    if (resolvedTask.closedAt) {
      if (!runningTask) {
        clearWorkerGrants(taskWorkerSid || workerSid);
      }
      collapseModalAndSync();
      return {
        ok: true,
        alreadyClosed: true,
        closed: false,
        taskId: cleanTaskId,
        foregroundSid: fgSid,
        workerSid: taskWorkerSid,
        eventSeq: null,
        compacted: false,
        closedTasksSinceCompact,
      };
    }

    const cleanSummary = resolveDeterministicSummary(resolvedTask, summaryNote);
    const projectedNote = '[后台任务已结案：' + cleanSummary + ']';

    if (readonlyEnabled()) {
      if (!runningTask) {
        clearWorkerGrants(taskWorkerSid || workerSid);
      }
      modalExpanded = false;
      activeModalTaskId = null;
      syncWatcherArbitration();
      return {
        ok: false,
        closed: false,
        code: 'SOUL_READONLY',
        error: '只读模式禁止写入前台结案回灌事件',
        taskId: cleanTaskId,
        foregroundSid: fgSid,
        workerSid: taskWorkerSid,
        eventSeq: null,
        compacted: false,
        closedTasksSinceCompact,
      };
    }

    let eventSeq = null;
    if (storeRef && typeof storeRef.append === 'function' && fgSid) {
      // ★ 0-LLM 关窗回灌铁律：仅追加 1 条标准 FRAME.EVENT，绝不设 text 字段、绝不写 summary/SYSTEM 帧
      const evFrame = storeRef.append(fgSid, FRAME.EVENT, {
        eventType: 'delegated_task_closed',
        delegatedTaskId: cleanTaskId,
        workerSid: taskWorkerSid,
        projectedIntoNextUser: true,
        projectedNote,
      });
      if (evFrame && Number.isFinite(Number(evFrame.seq))) {
        eventSeq = Number(evFrame.seq);
      }
    }

    resolvedTask.closedAt = nowFn();
    resolvedTask.summaryNote = cleanSummary;
    closedTasksSinceCompact += 1;

    let compacted = false;
    let compactResult = null;
    if (
      closedTasksSinceCompact >= compactThresholdRef
      && !runningTask
      && !readonlyEnabled()
      && workerSid
    ) {
      try {
        const res = compactFnRef
          ? compactFnRef({
              store: storeRef,
              sessionId: workerSid,
              reason: 'delegated_tasks_folded',
            })
          : compactNativeSession({
              store: storeRef,
              sessionId: workerSid,
              reason: 'delegated_tasks_folded',
              keepTailFrames: 2,
              ratio: 0.67,
              force: true,
            });
        compactResult = res || null;
        const didCompact = Boolean(res === true || (res && res.ok !== false && res.compacted === true));
        if (didCompact) {
          compacted = true;
          closedTasksSinceCompact = 0;
        }
      } catch {
        compacted = false;
      }
    }

    // 任务结案关窗后，若后台无其他运行中任务（或当前持有的正是该结案任务的授权），立即回收 workerSid 全部只读授权
    if (!runningTask || (activeWorkerGrantOwner && activeWorkerGrantOwner.taskId === cleanTaskId)) {
      clearWorkerGrants(taskWorkerSid || workerSid);
    }

    collapseModalAndSync();

    return {
      ok: true,
      closed: true,
      alreadyClosed: false,
      taskId: cleanTaskId,
      foregroundSid: fgSid,
      workerSid: taskWorkerSid,
      eventSeq,
      projectedNote,
      compacted,
      ...(compactResult ? { compactResult } : {}),
      closedTasksSinceCompact,
    };
  }

  function setModalExpanded(expanded, { taskId = null } = {}) {
    modalExpanded = Boolean(expanded);
    if (modalExpanded) {
      const id = taskId ? String(taskId).trim() : '';
      activeModalTaskId = id
        || (runningTask ? runningTask.id : null)
        || (recentTasks.length ? recentTasks[recentTasks.length - 1].id : null);
    } else {
      activeModalTaskId = null;
    }
    persistState();
    syncWatcherArbitration();
    return {
      ok: true,
      workerSid: workerSid || null,
      modalExpanded,
      taskId: activeModalTaskId,
      workerRunning: Boolean(runningTask),
    };
  }

  function getStatus() {
    return {
      ok: true,
      workerSid: workerSid || null,
      modalExpanded: Boolean(modalExpanded),
      activeModalTaskId: activeModalTaskId || null,
      runningTask: publicTaskView(runningTask),
      queuedTask: publicTaskView(queuedTask),
      recentTasks: recentTasks.map(publicTaskView),
      closedTasksSinceCompact,
      queueLimit: DELEGATION_QUEUE_LIMIT,
      queueState: buildQueueState(),
    };
  }

  function bindRuntimeDeps({
    config: nextCfg,
    store: nextStore,
    harnessRuntime: nextHarness,
    watcher: nextWatcher,
    grantedReadPaths: nextGrantedReadPaths,
    compactFn: nextCompactFn,
    maxDurationMs: nextMaxDurationMs,
    maxSteps: nextMaxSteps,
    compactThreshold: nextCompactThreshold,
    busyWaitTimeoutMs: nextBusyWaitTimeoutMs,
    busyPollIntervalMs: nextBusyPollIntervalMs,
    cwd: nextCwd,
  } = {}) {
    if (nextCfg) {
      cfgRef = nextCfg;
      const nextDir = resolveCompanionDataDir(cfgRef);
      if (!runningTask && (nextDir !== loadedDataDir || !workerSid)) {
        if (nextDir !== loadedDataDir) {
          workerSid = null;
          closedTasksSinceCompact = 0;
          recentTasks.length = 0;
        }
        loadPersistedState({ force: true });
      }
    }
    if (nextStore !== undefined) storeRef = nextStore || null;
    if (nextHarness !== undefined) harnessRef = nextHarness || null;
    if (nextWatcher !== undefined) {
      watcherRef = nextWatcher || null;
      syncWatcherArbitration();
    }
    if (nextGrantedReadPaths !== undefined) {
      grantedReadPathsRef = nextGrantedReadPaths || null;
    }
    if (typeof nextCompactFn === 'function') compactFnRef = nextCompactFn;
    if (Number.isFinite(Number(nextMaxDurationMs)) && Number(nextMaxDurationMs) > 0) {
      maxDurationMsRef = Math.floor(Number(nextMaxDurationMs));
    }
    if (Number.isFinite(Number(nextMaxSteps)) && Number(nextMaxSteps) > 0) {
      maxStepsRef = Math.floor(Number(nextMaxSteps));
    }
    if (Number.isFinite(Number(nextCompactThreshold)) && Number(nextCompactThreshold) >= 1) {
      compactThresholdRef = Math.floor(Number(nextCompactThreshold));
    }
    if (Number.isFinite(Number(nextBusyWaitTimeoutMs)) && Number(nextBusyWaitTimeoutMs) >= 0) {
      busyWaitTimeoutMsRef = Math.floor(Number(nextBusyWaitTimeoutMs));
    }
    if (Number.isFinite(Number(nextBusyPollIntervalMs)) && Number(nextBusyPollIntervalMs) >= 5) {
      busyPollIntervalMsRef = Math.floor(Number(nextBusyPollIntervalMs));
    }
    if (typeof nextCwd === 'string' && nextCwd.trim()) cwdRef = nextCwd.trim();
  }

  function dispose() {
    clearBusyWakeTimer();
    clearWorkerGrants(workerSid);
    if (activeExecution) {
      clearExecTimer(activeExecution);
      activeExecution.settled = true;
      activeExecution = null;
    }
    runningTask = null;
    queuedTask = null;
  }

  // 启动时加载已持久化的固定 workerSid 与计数
  loadPersistedState();

  return {
    bindRuntimeDeps,
    ensureWorkerSession,
    enqueue,
    replaceQueued,
    abortRunning,
    closeTaskModal,
    setModalExpanded,
    getStatus,
    dispose,
  };
}

// —— 进程级单例桥接（零循环依赖，与 session-watcher.mjs 同风格）——
let globalDelegationWorker = null;

export function getGlobalDelegationWorker() {
  if (!globalDelegationWorker) {
    globalDelegationWorker = createDelegationWorkerManager();
  }
  return globalDelegationWorker;
}

export function configureGlobalDelegationWorker({
  config,
  store,
  harnessRuntime,
  watcher,
  grantedReadPaths,
  compactFn,
  maxDurationMs,
  maxSteps,
  compactThreshold,
  cwd,
} = {}) {
  const mgr = getGlobalDelegationWorker();
  mgr.bindRuntimeDeps({
    config,
    store,
    harnessRuntime,
    watcher,
    grantedReadPaths,
    compactFn,
    maxDurationMs,
    maxSteps,
    compactThreshold,
    cwd,
  });
  return mgr;
}
