// src/harness/child-process.mjs
// Unified child process lifecycle, bounded output collection, AbortSignal
// integration, and clean Windows/POSIX process-tree termination (zero orphans).

import { spawn } from 'node:child_process';
import path from 'node:path';

export const DEFAULT_CHILD_LIMITS = Object.freeze({
  timeoutMs: 30_000,
  killGraceMs: 5_000,
  maxStdoutBytes: 256 * 1024,
  maxStderrBytes: 256 * 1024,
  taskkillTimeoutMs: 5_000,
});

const TRUNCATION_NOTICE = '\n...[output truncated: exceeded byte limit]...\n';

class BoundedStreamCollector {
  constructor(maxBytes) {
    this.maxBytes = Math.max(0, Number.isFinite(maxBytes) ? Math.floor(maxBytes) : DEFAULT_CHILD_LIMITS.maxStdoutBytes);
    this.chunks = [];
    this.keptBytes = 0;
    this.totalBytes = 0;
    this.truncated = false;
  }

  push(chunk) {
    const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk), 'utf8');
    if (buf.length === 0) return;
    this.totalBytes += buf.length;
    if (this.keptBytes >= this.maxBytes) {
      this.truncated = true;
      return;
    }
    const remaining = this.maxBytes - this.keptBytes;
    if (buf.length <= remaining) {
      this.chunks.push(buf);
      this.keptBytes += buf.length;
    } else {
      this.chunks.push(buf.subarray(0, remaining));
      this.keptBytes += remaining;
      this.truncated = true;
    }
  }

  toString() {
    const body = this.chunks.length > 0 ? Buffer.concat(this.chunks, this.keptBytes).toString('utf8') : '';
    return this.truncated ? body + TRUNCATION_NOTICE : body;
  }
}

function isProcessAlive(pid) {
  if (!Number.isInteger(pid) || pid <= 0) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch (err) {
    if (err && err.code === 'EPERM') return true;
    return false;
  }
}

function resolveTaskkillBinary() {
  const sysRoot = process.env.SystemRoot || process.env.WINDIR;
  if (sysRoot) {
    return path.join(sysRoot, 'System32', 'taskkill.exe');
  }
  return 'taskkill.exe';
}

function runTaskkill(pid, force, timeoutMs) {
  return new Promise((resolve) => {
    const args = ['/PID', String(pid), '/T'];
    if (force) args.push('/F');
    let settled = false;
    let proc;
    try {
      proc = spawn(resolveTaskkillBinary(), args, {
        stdio: 'ignore',
        windowsHide: true,
      });
    } catch {
      resolve(false);
      return;
    }

    const done = (ok) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve(ok);
    };

    const effectiveTimeout = Math.max(100, Number.isFinite(timeoutMs) ? timeoutMs : DEFAULT_CHILD_LIMITS.taskkillTimeoutMs);
    const timer = setTimeout(() => {
      try { proc.kill(); } catch { /* ignore */ }
      done(false);
    }, effectiveTimeout);
    if (typeof timer.unref === 'function') timer.unref();

    proc.once('error', () => done(false));
    proc.once('exit', (code) => {
      // Exit code 0 = terminated; 128 = process already not found.
      done(code === 0 || code === 128);
    });
  });
}

function waitForPidExit(pid, timeoutMs) {
  if (!isProcessAlive(pid)) return Promise.resolve(true);
  const deadline = Date.now() + Math.max(0, timeoutMs);
  return new Promise((resolve) => {
    const poll = () => {
      if (!isProcessAlive(pid)) {
        resolve(true);
        return;
      }
      if (Date.now() >= deadline) {
        resolve(false);
        return;
      }
      const t = setTimeout(poll, 40);
      if (typeof t.unref === 'function') t.unref();
    };
    poll();
  });
}

/**
 * Cleanly terminate a process and its entire descendant tree.
 * On Windows uses `taskkill /PID <pid> /T` followed by `/F` after graceMs.
 * On POSIX sends SIGTERM to the process group (-pid), then SIGKILL after graceMs.
 */
export async function killProcessTree(pid, options = {}) {
  if (!Number.isInteger(pid) || pid <= 0) {
    return { killed: false, alreadyExited: true, forced: false };
  }
  if (!isProcessAlive(pid)) {
    return { killed: false, alreadyExited: true, forced: false };
  }

  const graceMs = Number.isFinite(options.graceMs)
    ? Math.max(0, options.graceMs)
    : DEFAULT_CHILD_LIMITS.killGraceMs;
  const forceImmediate = options.forceImmediate === true || graceMs === 0;
  const taskkillTimeoutMs = options.taskkillTimeoutMs || DEFAULT_CHILD_LIMITS.taskkillTimeoutMs;

  if (process.platform === 'win32') {
    if (!forceImmediate) {
      const graceStart = Date.now();
      // Bound non-forced taskkill strictly by graceMs: headless console processes
      // have no GUI message loop and can otherwise stall non-forced taskkill.
      await runTaskkill(pid, false, Math.min(graceMs, 800));
      const remainingGrace = Math.max(0, graceMs - (Date.now() - graceStart));
      const exitedGracefully = await waitForPidExit(pid, remainingGrace);
      if (exitedGracefully) {
        return { killed: true, alreadyExited: false, forced: false };
      }
    }
    await runTaskkill(pid, true, taskkillTimeoutMs);
    if (isProcessAlive(pid)) {
      try { process.kill(pid, 'SIGKILL'); } catch { /* ignore */ }
    }
    const exitedForced = await waitForPidExit(pid, Math.min(2000, taskkillTimeoutMs));
    return { killed: exitedForced || !isProcessAlive(pid), alreadyExited: false, forced: true };
  }

  // POSIX process-group termination (requires detached: true on spawn)
  const sendGroup = (sig) => {
    try {
      process.kill(-pid, sig);
      return true;
    } catch {
      try {
        process.kill(pid, sig);
        return true;
      } catch {
        return false;
      }
    }
  };

  if (!forceImmediate) {
    sendGroup('SIGTERM');
    const exitedGracefully = await waitForPidExit(pid, graceMs);
    if (exitedGracefully) {
      return { killed: true, alreadyExited: false, forced: false };
    }
  }
  sendGroup('SIGKILL');
  const exitedForced = await waitForPidExit(pid, 2000);
  return { killed: exitedForced || !isProcessAlive(pid), alreadyExited: false, forced: true };
}

/**
 * Tracks active child processes so callers or shutdown hooks can guarantee
 * zero leaked orphan processes.
 */
export class ChildProcessManager {
  constructor(defaults = {}) {
    this.defaults = { ...DEFAULT_CHILD_LIMITS, ...defaults };
    this._active = new Map(); // pid -> { child, command, startedAt, terminate }
  }

  get activeCount() {
    return this._active.size;
  }

  listActive() {
    const out = [];
    for (const [pid, entry] of this._active.entries()) {
      out.push({ pid, command: entry.command, startedAt: entry.startedAt });
    }
    return out;
  }

  async run(command, args = [], options = {}) {
    return runChildProcess(command, args, {
      ...this.defaults,
      ...options,
      _manager: this,
    });
  }

  async killAll(options = {}) {
    const entries = Array.from(this._active.values());
    const results = await Promise.all(
      entries.map((entry) => entry.terminate('manager_kill_all', options)),
    );
    return { count: entries.length, results };
  }
}

export function createChildProcessManager(defaults = {}) {
  return new ChildProcessManager(defaults);
}

/**
 * Execute a child process with bounded stdout/stderr, timeout, AbortSignal
 * propagation, and guaranteed process-tree cleanup.
 */
export function runChildProcess(command, args = [], options = {}) {
  if (typeof command !== 'string' || command.trim().length === 0) {
    return Promise.resolve({
      ok: false,
      exitCode: null,
      signal: null,
      stdout: '',
      stderr: '',
      stdoutTruncated: false,
      stderrTruncated: false,
      totalStdoutBytes: 0,
      totalStderrBytes: 0,
      timedOut: false,
      aborted: false,
      cancelReason: null,
      killedTree: false,
      durationMs: 0,
      pid: null,
      error: 'command must be a non-empty string',
      errorCode: 'INVALID_COMMAND',
    });
  }

  const timeoutMs = options.timeoutMs === undefined
    ? DEFAULT_CHILD_LIMITS.timeoutMs
    : options.timeoutMs;
  const killGraceMs = options.killGraceMs === undefined
    ? DEFAULT_CHILD_LIMITS.killGraceMs
    : options.killGraceMs;
  const maxStdoutBytes = options.maxStdoutBytes ?? options.maxOutputBytes ?? DEFAULT_CHILD_LIMITS.maxStdoutBytes;
  const maxStderrBytes = options.maxStderrBytes ?? options.maxOutputBytes ?? DEFAULT_CHILD_LIMITS.maxStderrBytes;
  const externalSignal = options.signal || null;
  const manager = options._manager || null;
  const killOnOutputOverflow = options.killOnOutputOverflow === true;

  const t0 = Date.now();

  if (externalSignal && externalSignal.aborted) {
    return Promise.resolve({
      ok: false,
      exitCode: null,
      signal: null,
      stdout: '',
      stderr: '',
      stdoutTruncated: false,
      stderrTruncated: false,
      totalStdoutBytes: 0,
      totalStderrBytes: 0,
      timedOut: false,
      aborted: true,
      cancelReason: String(externalSignal.reason || 'aborted_before_spawn'),
      killedTree: false,
      durationMs: 0,
      pid: null,
      error: 'aborted before process spawn',
      errorCode: 'ABORTED',
    });
  }

  return new Promise((resolve) => {
    const stdoutCollector = new BoundedStreamCollector(maxStdoutBytes);
    const stderrCollector = new BoundedStreamCollector(maxStderrBytes);

    let timedOut = false;
    let aborted = false;
    let overflowKilled = false;
    let cancelReason = null;
    let killedTree = false;
    let spawnError = null;
    let settled = false;
    let terminatingPromise = null;
    let timeoutTimer = null;
    let postKillFailsafeTimer = null;

    const spawnOpts = {
      cwd: options.cwd,
      env: options.env || process.env,
      shell: options.shell === true,
      windowsHide: options.windowsHide !== false,
      detached: process.platform !== 'win32',
      stdio: ['pipe', 'pipe', 'pipe'],
    };

    let child;
    try {
      child = spawn(command, Array.isArray(args) ? args : [], spawnOpts);
    } catch (err) {
      resolve({
        ok: false,
        exitCode: null,
        signal: null,
        stdout: '',
        stderr: '',
        stdoutTruncated: false,
        stderrTruncated: false,
        totalStdoutBytes: 0,
        totalStderrBytes: 0,
        timedOut: false,
        aborted: false,
        cancelReason: null,
        killedTree: false,
        durationMs: Math.max(0, Date.now() - t0),
        pid: null,
        error: String((err && err.message) || err),
        errorCode: (err && err.code) || 'SPAWN_ERROR',
      });
      return;
    }

    const pid = child.pid || null;

    const cleanup = () => {
      if (timeoutTimer) {
        clearTimeout(timeoutTimer);
        timeoutTimer = null;
      }
      if (postKillFailsafeTimer) {
        clearTimeout(postKillFailsafeTimer);
        postKillFailsafeTimer = null;
      }
      if (externalSignal && onAbort) {
        externalSignal.removeEventListener('abort', onAbort);
      }
      if (manager && pid !== null) {
        manager._active.delete(pid);
      }
    };

    const finalize = (exitCode, exitSignal) => {
      if (settled) return;
      settled = true;
      cleanup();
      const durationMs = Math.max(0, Date.now() - t0);
      const ok = !spawnError && !timedOut && !aborted && !overflowKilled && exitCode === 0 && !exitSignal;
      let error = null;
      let errorCode = null;
      if (spawnError) {
        error = String((spawnError && spawnError.message) || spawnError);
        errorCode = (spawnError && spawnError.code) || 'SPAWN_ERROR';
      } else if (timedOut) {
        error = `child process timed out after ${timeoutMs}ms`;
        errorCode = 'TIMEOUT';
      } else if (aborted) {
        error = `child process aborted: ${cancelReason || 'cancelled'}`;
        errorCode = 'ABORTED';
      } else if (overflowKilled) {
        error = 'child process killed due to output byte overflow';
        errorCode = 'OUTPUT_OVERFLOW';
      } else if (exitSignal) {
        error = `child process terminated by signal ${exitSignal}`;
        errorCode = 'SIGNAL_TERMINATED';
      } else if (exitCode !== 0) {
        error = `child process exited with non-zero code ${exitCode}`;
        errorCode = 'NON_ZERO_EXIT';
      }

      resolve({
        ok,
        exitCode: exitCode === undefined ? null : exitCode,
        signal: exitSignal || null,
        stdout: stdoutCollector.toString(),
        stderr: stderrCollector.toString(),
        stdoutTruncated: stdoutCollector.truncated,
        stderrTruncated: stderrCollector.truncated,
        totalStdoutBytes: stdoutCollector.totalBytes,
        totalStderrBytes: stderrCollector.totalBytes,
        timedOut,
        aborted,
        cancelReason,
        killedTree,
        durationMs,
        pid,
        error,
        errorCode,
      });
    };

    const terminateTree = (reason, overrideOpts = {}) => {
      if (terminatingPromise) return terminatingPromise;
      cancelReason = cancelReason || reason;
      if (typeof options.onCancelRequested === 'function') {
        try { options.onCancelRequested({ pid, reason: cancelReason }); } catch { /* ignore */ }
      }
      terminatingPromise = (async () => {
        try {
          if (pid !== null) {
            const res = await killProcessTree(pid, {
              graceMs: overrideOpts.graceMs !== undefined ? overrideOpts.graceMs : killGraceMs,
              forceImmediate: overrideOpts.forceImmediate === true,
            });
            killedTree = Boolean(res.killed);
            return res;
          }
          try { child.kill(); } catch { /* ignore */ }
          return { killed: false, alreadyExited: true, forced: false };
        } finally {
          // Only start the post-kill stdio close failsafe AFTER process-tree kill has finished.
          if (!settled) {
            postKillFailsafeTimer = setTimeout(() => {
              if (!settled) {
                try { child.stdout?.destroy(); } catch { /* ignore */ }
                try { child.stderr?.destroy(); } catch { /* ignore */ }
                finalize(null, 'SIGKILL');
              }
            }, 1000);
            if (typeof postKillFailsafeTimer.unref === 'function') postKillFailsafeTimer.unref();
          }
        }
      })();

      return terminatingPromise;
    };

    if (manager && pid !== null) {
      manager._active.set(pid, {
        child,
        command,
        startedAt: t0,
        terminate: (reason, opts) => {
          aborted = true;
          return terminateTree(reason, opts);
        },
      });
    }

    if (child.stdin) {
      if (options.input !== undefined && options.input !== null) {
        try {
          child.stdin.write(options.input);
        } catch { /* ignore */ }
      }
      try { child.stdin.end(); } catch { /* ignore */ }
    }

    if (child.stdout) {
      child.stdout.on('data', (chunk) => {
        stdoutCollector.push(chunk);
        if (typeof options.onStdout === 'function') {
          try { options.onStdout(chunk); } catch { /* ignore */ }
        }
        if (killOnOutputOverflow && stdoutCollector.truncated && !overflowKilled) {
          overflowKilled = true;
          terminateTree('output_overflow', { forceImmediate: true });
        }
      });
    }

    if (child.stderr) {
      child.stderr.on('data', (chunk) => {
        stderrCollector.push(chunk);
        if (typeof options.onStderr === 'function') {
          try { options.onStderr(chunk); } catch { /* ignore */ }
        }
        if (killOnOutputOverflow && stderrCollector.truncated && !overflowKilled) {
          overflowKilled = true;
          terminateTree('output_overflow', { forceImmediate: true });
        }
      });
    }

    const onAbort = () => {
      aborted = true;
      const reason = externalSignal && externalSignal.reason
        ? String(externalSignal.reason)
        : 'abort_signal';
      terminateTree(reason);
    };

    if (externalSignal) {
      externalSignal.addEventListener('abort', onAbort, { once: true });
    }

    if (Number.isFinite(timeoutMs) && timeoutMs > 0) {
      timeoutTimer = setTimeout(() => {
        timedOut = true;
        terminateTree('timeout');
      }, timeoutMs);
      if (typeof timeoutTimer.unref === 'function') timeoutTimer.unref();
    }

    child.once('error', (err) => {
      spawnError = err;
      finalize(null, null);
    });

    child.once('close', (code, sig) => {
      finalize(code, sig);
    });
  });
}
