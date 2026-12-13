// src/tools/jobs.mjs —— 后台任务（P0 的另一半）。
//
// ★ 为什么需要它：v4 的 run_shell 是**同步等**的，超时上限 300 秒。
//   而真实的活里有大量「跑起来就不管、过一会来看」的：构建、下载、批处理、长测试。
//   没有这一层，v4 只能一次做一件事，而且一件长活就把它堵死。
//
// ★ 四条判据：
//   1. **不阻塞**：job_start 立刻返回 id，输出在后台累积。
//   2. **输出有上限**：每流最多 256KB，超了从头丢并标 truncated —— 不静默截断，也不无限吃内存。
//   3. **要么自己退，要么被杀**：每个 job 有 timeoutMs（默认 10 分钟），到点强杀；
//      v4 退出时也会把活着的子进程一起收掉（见 killAll）。
//   4. **读是游标式的**：job_output 带 since 参数，只回新内容 ——
//      否则一次 10 万行的构建日志会把上下文撑爆，而它每次都重发一遍。
//
// ★ 不引依赖：node 的 spawn 就够。

import { spawn } from 'node:child_process';
import { decodeOutput } from '../util/decode.mjs';
import { killProcessTree } from '../harness/child-process.mjs';

const OUT_MAX = 256 * 1024;      // 每流上限
const DEFAULT_TIMEOUT = 10 * 60 * 1000;
const KEEP_FINISHED = 20;        // 只留最近 20 个已结束的，避免 Map 无限长

export function createJobManager({ workspace, log = () => {} } = {}) {
  const jobs = new Map();
  let seq = 0;

  function pushStream(arr, chunk, state) {
    const buf = Buffer.from(chunk);
    state.total += buf.length;
    arr.push(buf);
    while (state.total > OUT_MAX && arr.length > 1) {
      const dropped = arr.shift();
      state.total -= dropped.length;
      state.truncated = true;
    }
  }

  function reap() {
    const done = [...jobs.values()].filter((j) => j.status !== 'running');
    if (done.length <= KEEP_FINISHED) return;
    done.sort((a, b) => a.endedAt - b.endedAt);
    for (const j of done.slice(0, done.length - KEEP_FINISHED)) jobs.delete(j.id);
  }

  function cleanupJobHooks(job) {
    if (job.timer) {
      clearTimeout(job.timer);
      job.timer = null;
    }
    if (job.abortSignal && job.onAbort) {
      try { job.abortSignal.removeEventListener('abort', job.onAbort); } catch { /* ignore */ }
      job.abortSignal = null;
      job.onAbort = null;
    }
  }

  function terminateJobTree(job, nextStatus, { forceImmediate = false, graceMs = 1000, note = '' } = {}) {
    if (job.status === 'running') {
      job.status = nextStatus;
    }
    if (note) pushStream(job.err, note, job.errState);
    cleanupJobHooks(job);
    if (!job.killPromise) {
      job.killPromise = killProcessTree(job.pid, { forceImmediate, graceMs })
        .catch(() => ({ killed: false, alreadyExited: true, forced: forceImmediate }));
    }
    return job.killPromise;
  }

  function start({ command, timeoutMs, cwd, runId, sessionId, signal } = {}, ctx = {}) {
    const cmd = String(command || '').trim();
    if (!cmd) throw new Error('command 是空的');
    const id = 'job-' + (++seq);
    const tmo = Math.min(Math.max(Number(timeoutMs) || DEFAULT_TIMEOUT, 1000), 60 * 60 * 1000);
    const effectiveCwd = cwd || (ctx && ctx.workspace) || workspace;
    const effectiveSignal = signal || (ctx && ctx.signal) || null;
    const child = spawn('cmd.exe', ['/c', cmd], {
      cwd: effectiveCwd,
      windowsHide: true,
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    const job = {
      id,
      command: cmd,
      cwd: effectiveCwd || null,
      runId: runId || (ctx && ctx.runId) || null,
      sessionId: sessionId || (ctx && ctx.sessionId) || null,
      pid: child.pid,
      startedAt: Date.now(),
      endedAt: 0,
      status: 'running',
      exitCode: null,
      signal: null,
      truncated: false,
      out: [],
      err: [],
      outState: { total: 0, truncated: false },
      errState: { total: 0, truncated: false },
      timer: null,
      abortSignal: null,
      onAbort: null,
      killPromise: null,
    };
    jobs.set(id, job);
    child.stdout.on('data', (c) => pushStream(job.out, c, job.outState));
    child.stderr.on('data', (c) => pushStream(job.err, c, job.errState));
    child.on('error', (e) => {
      pushStream(job.err, String((e && e.message) || e) + '\n', job.errState);
      job.status = 'error';
      job.endedAt = Date.now();
      cleanupJobHooks(job);
    });
    child.on('exit', (code, exitSignal) => {
      job.exitCode = code;
      job.signal = exitSignal;
      if (job.status === 'running') job.status = 'done';
      cleanupJobHooks(job);
      job.endedAt = Date.now();
      if (job.endedAt - job.startedAt > 5000) log('后台任务结束 ' + id + ' exit=' + code + ' ' + (job.endedAt - job.startedAt) + 'ms');
      reap();
    });
    job.timer = setTimeout(() => {
      if (job.status !== 'running') return;
      terminateJobTree(job, 'timeout', {
        forceImmediate: false,
        graceMs: 1000,
        note: '\n[超时 ' + Math.round(tmo / 1000) + 's，已终止进程树]\n',
      });
    }, tmo);
    job.timer.unref?.();

    if (effectiveSignal) {
      const onAbort = () => {
        if (job.status !== 'running') return;
        terminateJobTree(job, 'cancelled', {
          forceImmediate: true,
          graceMs: 0,
          note: '\n[收到取消信号，已终止进程树]\n',
        });
      };
      if (effectiveSignal.aborted) {
        onAbort();
      } else {
        job.abortSignal = effectiveSignal;
        job.onAbort = onAbort;
        effectiveSignal.addEventListener('abort', onAbort, { once: true });
      }
    }

    return {
      jobId: id,
      pid: child.pid,
      command: cmd,
      timeoutMs: tmo,
      ...(job.runId ? { runId: job.runId } : {}),
    };
  }

  function snapshot(job, since) {
    const off = Math.max(0, Number(since) || 0);
    // ★ 2026-11-11：不能直接 toString('utf8') —— 中文 Windows 的命令输出是 GBK。
    //   判据在 util/decode.mjs；实测 ping 的输出曾整段变成替换字符。
    const outText = decodeOutput(Buffer.concat(job.out));
    const errText = decodeOutput(Buffer.concat(job.err));
    // ★ since 按「已读字符数」算，不是字节 —— 调用方拿的是文本长度。
    const cut = (s) => (off > 0 && off < s.length ? s.slice(off) : (off >= s.length ? '' : s));
    return {
      jobId: job.id,
      status: job.status,
      exitCode: job.exitCode,
      signal: job.signal,
      command: job.command,
      pid: job.pid,
      ...(job.runId ? { runId: job.runId } : {}),
      elapsedMs: (job.endedAt || Date.now()) - job.startedAt,
      stdout: cut(outText),
      stderr: cut(errText),
      stdoutChars: outText.length,
      stderrChars: errText.length,
      truncated: job.outState.truncated || job.errState.truncated,
    };
  }

  function output({ jobId, wait = false, timeoutMs = 5000, since = 0 } = {}, ctx = {}) {
    const job = jobs.get(String(jobId || ''));
    if (!job) return { ok: false, error: '没有这个任务：' + String(jobId || '') };
    if (job.status !== 'running' || !wait) return { ok: true, ...snapshot(job, since) };
    const budget = Math.min(Math.max(Number(timeoutMs) || 5000, 200), 120000);
    const sig = (ctx && ctx.signal) || null;
    return new Promise((resolve) => {
      const t0 = Date.now();
      let done = false;
      let timer = null;
      const finish = (extra = {}) => {
        if (done) return;
        done = true;
        if (timer) { clearTimeout(timer); timer = null; }
        if (sig) { try { sig.removeEventListener('abort', onAbort); } catch { /* ignore */ } }
        resolve({ ok: true, ...extra, ...snapshot(job, since) });
      };
      const onAbort = () => finish({ aborted: true });
      if (sig) {
        if (sig.aborted) { finish({ aborted: true }); return; }
        sig.addEventListener('abort', onAbort, { once: true });
      }
      const tick = () => {
        if (done) return;
        if (job.status !== 'running') { finish(); return; }
        if (Date.now() - t0 >= budget) { finish({ waitedOut: true }); return; }
        timer = setTimeout(tick, 100);
      };
      tick();
    });
  }

  function kill({ jobId, force = true } = {}) {
    const job = jobs.get(String(jobId || ''));
    if (!job) return { ok: false, error: '没有这个任务：' + String(jobId || '') };
    if (job.status !== 'running') return { ok: true, already: true, ...snapshot(job, 0) };
    terminateJobTree(job, 'killed', { forceImmediate: force !== false, graceMs: force === false ? 1000 : 0 });
    return { ok: true, killed: true, jobId: job.id, pid: job.pid };
  }

  async function killAsync({ jobId, force = true } = {}) {
    const job = jobs.get(String(jobId || ''));
    if (!job) return { ok: false, error: '没有这个任务：' + String(jobId || '') };
    if (job.status !== 'running') return { ok: true, already: true, ...snapshot(job, 0) };
    const treeResult = await terminateJobTree(job, 'killed', {
      forceImmediate: force !== false,
      graceMs: force === false ? 1000 : 0,
    });
    return { ok: true, killed: true, jobId: job.id, pid: job.pid, treeResult };
  }

  function list() {
    return [...jobs.values()].map((j) => ({
      jobId: j.id,
      command: j.command,
      status: j.status,
      pid: j.pid,
      ...(j.runId ? { runId: j.runId } : {}),
      elapsedMs: (j.endedAt || Date.now()) - j.startedAt,
      exitCode: j.exitCode,
    }));
  }

  /** v4 退出时把所有活着的子进程树收掉 —— 否则会留下一串孤儿 cmd.exe 及孙进程。 */
  function killAll(reason = 'shutdown') {
    const alive = [...jobs.values()].filter((j) => j.status === 'running');
    for (const j of alive) {
      terminateJobTree(j, 'killed', { forceImmediate: true, graceMs: 0 });
    }
    if (alive.length) log('退出时收了 ' + alive.length + ' 个后台任务（' + reason + '）');
    return alive.length;
  }

  async function killAllAsync(reason = 'shutdown') {
    const alive = [...jobs.values()].filter((j) => j.status === 'running');
    await Promise.all(
      alive.map((j) => terminateJobTree(j, 'killed', { forceImmediate: true, graceMs: 0 }))
    );
    if (alive.length) log('退出时收了 ' + alive.length + ' 个后台任务（' + reason + '）');
    return alive.length;
  }

  return { start, output, kill, killAsync, list, killAll, killAllAsync };
}

export function registerJobTools(registry, { workspace, log = () => {} } = {}) {
  const mgr = createJobManager({ workspace, log });
  registry.register({
    name: 'job_start',
    effect: 'exec',
    concurrentSafe: false,
    replaySafe: false,
    description: '起一个后台命令，立刻返回 jobId（不阻塞）。之后用 job_output 取输出，job_kill 终止。默认 10 分钟超时。',
    parameters: {
      type: 'object',
      properties: {
        command: { type: 'string', description: '要跑的 cmd 命令' },
        timeoutMs: { type: 'integer', description: '超时后强杀，默认 600000' },
        cwd: { type: 'string', description: '工作目录，默认工作区' },
      },
      required: ['command'],
    },
    digest: {
      kind: 'json',
      targetArgs: ['command'],
      foldPolicy: 'lifecycle',
      lifecycle: {
        scope: 'both',
        key: (_args, raw) => (raw && raw.jobId ? `job:${raw.jobId}` : ''),
        lockedArgKeys: ['command'],
      },
    },
    handler: (a, ctx) => mgr.start(a, ctx),
  });
  registry.register({
    name: 'job_output',
    effect: 'read',
    concurrentSafe: true,
    replaySafe: true,
    description: '取后台任务的输出。wait=true 时最多等 timeoutMs；since 传上次读到的字符数，只回新增内容。',
    parameters: {
      type: 'object',
      properties: {
        jobId: { type: 'string' },
        wait: { type: 'boolean' },
        timeoutMs: { type: 'integer', description: 'wait 时的等待上限，默认 5000' },
        since: { type: 'integer', description: '已读字符数（默认 0 = 从头）' },
      },
      required: ['jobId'],
    },
    digest: {
      kind: 'command',
      targetArgs: ['jobId'],
      foldPolicy: 'turn-end',
      supersedeKey: (args) => `job_output:${(args && args.jobId) || ''}`,
    },
    handler: (a, ctx) => mgr.output(a, ctx),
  });
  registry.register({
    name: 'job_kill',
    effect: 'exec',
    concurrentSafe: false,
    replaySafe: false,
    description: '终止一个后台任务（清理整棵进程树）。',
    parameters: {
      type: 'object',
      properties: { jobId: { type: 'string' } },
      required: ['jobId'],
    },
    digest: {
      kind: 'json',
      targetArgs: ['jobId'],
      foldPolicy: 'turn-end',
    },
    handler: (a) => mgr.killAsync(a),
  });
  registry.register({
    name: 'job_list',
    effect: 'read',
    concurrentSafe: true,
    replaySafe: true,
    description: '列出所有后台任务（含已结束的最近 20 个）。',
    parameters: { type: 'object', properties: {} },
    digest: {
      kind: 'json',
      targetArgs: [],
      foldPolicy: 'turn-end',
      supersedeKey: 'job_list',
    },
    handler: () => ({ jobs: mgr.list() }),
  });
  return mgr;
}
