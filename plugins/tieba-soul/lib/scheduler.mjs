// plugins/tieba-soul/lib/scheduler.mjs
// 贴吧插件定时任务调度器：
// - 支持 4 类独立任务：browse（定时刷贴）、learn（定时语料学习）、sign（定时签到）、post（定时发帖，受 postingEnabled 强锁）
// - 支持周期（intervalMinutes）与每日定时（dailyTime HH:MM）
// - 支持全局暂停/恢复、单任务开关、执行前安全守门、任务取消、失败原因落盘与任务日志
// - 支持 Soul 未启动期间错过任务的恢复策略（catchup_once / skip）

import crypto from 'node:crypto';

const clamp = (n, a, b) => Math.max(a, Math.min(b, Number(n) || a));

export const DEFAULT_SCHEDULE = {
  enabled: false,
  paused: false,
  missedPolicy: 'catchup_once', // 'catchup_once' | 'skip'
  tasks: {
    browse: {
      name: '定时刷贴吧',
      enabled: false,
      mode: 'interval', // 'interval' | 'daily'
      intervalMinutes: 60,
      dailyTime: '09:00',
      count: 5,
      profile: '',
      lastRunAt: null,
      nextRunAt: null,
      lastStatus: null,
      lastError: '',
    },
    learn: {
      name: '定时语料学习',
      enabled: false,
      mode: 'interval',
      intervalMinutes: 120,
      dailyTime: '21:00',
      profile: '',
      lastRunAt: null,
      nextRunAt: null,
      lastStatus: null,
      lastError: '',
    },
    sign: {
      name: '定时签到',
      enabled: false,
      mode: 'daily',
      intervalMinutes: 1440,
      dailyTime: '08:30',
      profile: '',
      lastRunAt: null,
      nextRunAt: null,
      lastStatus: null,
      lastError: '',
    },
    post: {
      name: '定时发帖',
      enabled: false,
      mode: 'daily',
      intervalMinutes: 1440,
      dailyTime: '12:00',
      profile: '',
      lastRunAt: null,
      nextRunAt: null,
      lastStatus: null,
      lastError: '',
    },
  },
};

function cleanTime(str, fallback = '09:00') {
  const m = String(str || '').trim().match(/^([01]?\d|2[0-3]):([0-5]\d)$/);
  if (!m) return fallback;
  return `${m[1].padStart(2, '0')}:${m[2]}`;
}

export function normalizeSchedule(raw = {}) {
  const base = raw && typeof raw === 'object' ? raw : {};
  const tasks = {};
  for (const [key, def] of Object.entries(DEFAULT_SCHEDULE.tasks)) {
    const src = base.tasks?.[key] && typeof base.tasks[key] === 'object' ? base.tasks[key] : {};
    tasks[key] = {
      ...def,
      ...src,
      name: def.name,
      enabled: Boolean(src.enabled),
      mode: src.mode === 'daily' ? 'daily' : (src.mode === 'interval' ? 'interval' : def.mode),
      intervalMinutes: clamp(src.intervalMinutes ?? def.intervalMinutes, 5, 10080),
      dailyTime: cleanTime(src.dailyTime, def.dailyTime),
      ...(key === 'browse' ? { count: clamp(src.count ?? def.count ?? 5, 1, 100) } : {}),
      profile: String(src.profile || '').trim().slice(0, 48),
      lastRunAt: src.lastRunAt || null,
      nextRunAt: src.nextRunAt || null,
      lastStatus: src.lastStatus || null,
      lastError: String(src.lastError || '').slice(0, 300),
    };
  }
  return {
    enabled: Boolean(base.enabled),
    paused: Boolean(base.paused),
    missedPolicy: base.missedPolicy === 'skip' ? 'skip' : 'catchup_once',
    tasks,
  };
}

export function computeNextRunAt(task, fromMs = Date.now()) {
  if (!task) return null;
  if (task.mode === 'daily') {
    const [hh, mm] = cleanTime(task.dailyTime, '09:00').split(':').map(Number);
    const d = new Date(fromMs);
    const candidate = new Date(d.getFullYear(), d.getMonth(), d.getDate(), hh, mm, 0, 0);
    if (candidate.getTime() <= fromMs) {
      candidate.setDate(candidate.getDate() + 1);
    }
    return candidate.toISOString();
  }
  const intervalMs = clamp(task.intervalMinutes ?? 60, 5, 10080) * 60 * 1000;
  return new Date(fromMs + intervalMs).toISOString();
}

export function createTiebaScheduler({
  getState,
  saveState,
  executors,
  tickMs = 30000,
} = {}) {
  let timer = null;
  let disposed = false;
  let running = null; // { runId, taskKey, startedAt, abortController }

  function ensureStore() {
    const s = getState();
    s.config.schedule = normalizeSchedule(s.config.schedule || { enabled: s.config.scheduleEnabled });
    s.config.scheduleEnabled = s.config.schedule.enabled;
    if (!s.jobs || typeof s.jobs !== 'object') s.jobs = {};
    if (!Array.isArray(s.jobs.logs)) s.jobs.logs = [];
    return s;
  }

  function appendLog(s, entry) {
    s.jobs.logs.unshift(entry);
    s.jobs.logs = s.jobs.logs.slice(0, 100);
    s.jobs.lastRun = entry;
  }

  function getSnapshot() {
    const s = ensureStore();
    return {
      schedule: s.config.schedule,
      running: running
        ? { runId: running.runId, taskKey: running.taskKey, startedAt: running.startedAt }
        : null,
      logs: s.jobs.logs.slice(0, 40),
    };
  }

  function updateConfig(patch = {}) {
    const s = ensureStore();
    const cur = s.config.schedule;
    const next = normalizeSchedule({
      ...cur,
      ...(patch.enabled !== undefined ? { enabled: Boolean(patch.enabled) } : {}),
      ...(patch.paused !== undefined ? { paused: Boolean(patch.paused) } : {}),
      ...(patch.missedPolicy !== undefined ? { missedPolicy: patch.missedPolicy } : {}),
      tasks: {
        ...cur.tasks,
        ...(patch.tasks && typeof patch.tasks === 'object'
          ? Object.fromEntries(
              Object.entries(patch.tasks)
                .filter(([k]) => k in cur.tasks)
                .map(([k, v]) => [k, { ...cur.tasks[k], ...(v || {}) }]),
            )
          : {}),
      },
    });

    const nowMs = Date.now();
    for (const key of Object.keys(next.tasks)) {
      const t = next.tasks[key];
      if (next.enabled && t.enabled && !t.nextRunAt) {
        t.nextRunAt = computeNextRunAt(t, nowMs);
      } else if (!t.enabled) {
        t.nextRunAt = null;
      }
    }

    s.config.schedule = next;
    s.config.scheduleEnabled = next.enabled;
    saveState();
    return getSnapshot();
  }

  function pause() {
    return updateConfig({ paused: true });
  }

  function resume() {
    const s = ensureStore();
    const nowMs = Date.now();
    for (const t of Object.values(s.config.schedule.tasks)) {
      if (s.config.schedule.enabled && t.enabled && !t.nextRunAt) {
        t.nextRunAt = computeNextRunAt(t, nowMs);
      }
    }
    return updateConfig({ paused: false });
  }

  function cancelRunning(reason = '用户手动取消') {
    if (!running) {
      return { ok: false, code: 'NO_RUNNING_TASK', error: '当前没有正在执行的定时任务' };
    }
    const target = running;
    try { target.abortController.abort(reason); } catch {}
    return { ok: true, cancelled: true, runId: target.runId, taskKey: target.taskKey, reason };
  }

  async function runTask(taskKey, { trigger = 'manual', nowMs = Date.now() } = {}) {
    const s = ensureStore();
    const sched = s.config.schedule;
    const task = sched.tasks[taskKey];
    if (!task) {
      return { ok: false, code: 'UNKNOWN_TASK', error: `未知定时任务类型：${taskKey}` };
    }

    if (disposed) {
      return { ok: false, code: 'DISPOSED', error: '调度器已卸载' };
    }

    const startedAt = new Date(nowMs).toISOString();
    const runId = `job-${taskKey}-${crypto.randomBytes(3).toString('hex')}`;

    const recordAndFinish = (status, summary, error = '') => {
      const finishedAt = new Date().toISOString();
      task.lastRunAt = finishedAt;
      task.lastStatus = status;
      task.lastError = String(error || '').slice(0, 300);
      if (sched.enabled && task.enabled) {
        task.nextRunAt = computeNextRunAt(task, Date.now());
      }
      const logEntry = {
        runId,
        taskKey,
        taskName: task.name,
        trigger,
        startedAt,
        finishedAt,
        status,
        summary,
        error: task.lastError,
      };
      appendLog(s, logEntry);
      saveState();
      return logEntry;
    };

    // 自动/补跑触发时检查全局与单任务开关
    if (trigger !== 'manual') {
      if (!sched.enabled || sched.paused || !task.enabled) {
        const entry = recordAndFinish('skipped', '开关未开启或调度器已暂停');
        return { ok: true, skipped: true, entry };
      }
    }

    // 领域安全开关检查
    if (taskKey === 'learn' && !s.config.learningEnabled) {
      const entry = recordAndFinish('skipped', '语料学习开关关闭，跳过本次学习写入', 'LEARNING_DISABLED');
      return { ok: false, code: 'LEARNING_DISABLED', error: entry.summary, entry };
    }
    if (taskKey === 'post' && !s.config.postingEnabled) {
      const entry = recordAndFinish('skipped', '发帖总开关关闭，禁止执行定时发帖', 'POSTING_DISABLED');
      return { ok: false, code: 'POSTING_DISABLED', error: entry.summary, entry };
    }

    if (running) {
      const entry = recordAndFinish('skipped', `已有任务正在运行（${running.taskKey}），跳过并发执行`, 'TASK_BUSY');
      return { ok: false, code: 'TASK_BUSY', error: entry.summary, entry };
    }

    const executor = executors?.[taskKey];
    if (typeof executor !== 'function') {
      const entry = recordAndFinish('failed', '未注册任务执行器', 'EXECUTOR_MISSING');
      return { ok: false, code: 'EXECUTOR_MISSING', error: entry.summary, entry };
    }

    const abortController = new AbortController();
    running = { runId, taskKey, startedAt, abortController };
    try {
      const res = await executor({
        task,
        profile: task.profile || s.config.activeProfile || 'normal',
        signal: abortController.signal,
        trigger,
      });
      if (abortController.signal.aborted) {
        const entry = recordAndFinish('cancelled', '任务已被取消', String(abortController.signal.reason || 'CANCELLED'));
        return { ok: false, cancelled: true, code: 'CANCELLED', entry };
      }
      if (!res || res.ok === false) {
        const errText = String(res?.error || res?.code || '任务执行失败');
        const entry = recordAndFinish('failed', errText, errText);
        return { ok: false, code: res?.code || 'TASK_FAILED', error: errText, entry, result: res };
      }
      const entry = recordAndFinish('ok', String(res.summary || '执行成功'));
      return { ok: true, entry, result: res };
    } catch (e) {
      if (abortController.signal.aborted) {
        const entry = recordAndFinish('cancelled', '任务已被取消', String(abortController.signal.reason || 'CANCELLED'));
        return { ok: false, cancelled: true, code: 'CANCELLED', entry };
      }
      const errText = String(e?.message || e);
      const entry = recordAndFinish('failed', '执行异常', errText);
      return { ok: false, code: 'TASK_EXCEPTION', error: errText, entry };
    } finally {
      if (running && running.runId === runId) running = null;
    }
  }

  async function tick(nowMs = Date.now()) {
    if (disposed || running) return { ran: [] };
    const s = ensureStore();
    const sched = s.config.schedule;
    if (!sched.enabled || sched.paused) return { ran: [] };

    const ran = [];
    for (const [taskKey, task] of Object.entries(sched.tasks)) {
      if (!task.enabled) continue;
      if (!task.nextRunAt) {
        task.nextRunAt = computeNextRunAt(task, nowMs);
        saveState();
        continue;
      }
      const dueMs = Date.parse(task.nextRunAt);
      if (Number.isNaN(dueMs) || dueMs > nowMs) continue;

      const missedByMs = nowMs - dueMs;
      const isMissed = missedByMs > Math.max(tickMs * 2, 120000);
      if (isMissed && sched.missedPolicy === 'skip') {
        task.nextRunAt = computeNextRunAt(task, nowMs);
        appendLog(s, {
          runId: `skip-${taskKey}-${crypto.randomBytes(2).toString('hex')}`,
          taskKey,
          taskName: task.name,
          trigger: 'catchup',
          startedAt: new Date(nowMs).toISOString(),
          finishedAt: new Date(nowMs).toISOString(),
          status: 'skipped',
          summary: 'Soul 离线期间错过的任务已按 skip 策略跳过',
          error: '',
        });
        saveState();
        continue;
      }

      const trigger = isMissed ? 'catchup' : 'schedule';
      const r = await runTask(taskKey, { trigger, nowMs });
      ran.push({ taskKey, trigger, ok: r.ok, status: r.entry?.status });
    }
    return { ran };
  }

  function start() {
    if (timer || disposed) return;
    timer = setInterval(() => {
      tick().catch(() => {});
    }, tickMs);
    timer.unref?.();
  }

  function dispose() {
    disposed = true;
    if (timer) {
      clearInterval(timer);
      timer = null;
    }
    if (running) {
      try { running.abortController.abort('PLUGIN_DISPOSED'); } catch {}
      running = null;
    }
  }

  return {
    getSnapshot,
    updateConfig,
    pause,
    resume,
    runTask,
    cancelRunning,
    tick,
    start,
    dispose,
  };
}
