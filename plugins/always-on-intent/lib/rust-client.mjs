/**
 * Managed Engine RPC Client (v2.4):
 * - Auto-discovers native Rust binary `always-on-engine(.exe)` when compiled.
 * - Falls back seamlessly to zero-dependency `js-engine-fallback.mjs` when native binary is not yet built
 *   (e.g. fresh `git clone`, CI, macOS/Linux review), reporting `backend: 'rust' | 'js_fallback'` transparently.
 */

import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import readline from 'node:readline';
import { createJsEngineFallback } from './js-engine-fallback.mjs';

export function resolveNativeEngineBin(pluginRoot, explicitBinPath = '') {
  const envBin = String(process.env.ALWAYS_ON_ENGINE_BIN || '').trim();
  if (envBin && /^(none|off|false|0|js)$/i.test(envBin)) {
    return null;
  }
  const exe = process.platform === 'win32' ? 'always-on-engine.exe' : 'always-on-engine';
  const candidates = [
    envBin,
    explicitBinPath || '',
    pluginRoot ? path.join(pluginRoot, 'bin', exe) : '',
    pluginRoot ? path.join(pluginRoot, 'engine-rs', 'target', 'release', exe) : '',
    pluginRoot ? path.join(pluginRoot, 'engine-rs', 'target', 'x86_64-pc-windows-gnu', 'release', exe) : '',
  ].filter(Boolean);

  for (const c of candidates) {
    try {
      if (fs.existsSync(c) && fs.statSync(c).isFile()) return c;
    } catch {}
  }
  return null;
}

export function createRustEngineClient({
  pluginRoot = '',
  binPath = '',
  dataDir,
  intervalHours = 12,
  log = () => {},
}) {
  const resolvedBin = resolveNativeEngineBin(pluginRoot, binPath);
  let fallback = null;
  let proc = null;
  let rl = null;
  let queue = [];
  let closed = false;
  let ready = false;

  function failAll(reason) {
    const err = new Error(reason);
    while (queue.length) {
      const item = queue.shift();
      clearTimeout(item.timer);
      if (!item.timedOut) item.reject(err);
    }
  }

  function start() {
    if (closed) return;
    fs.mkdirSync(dataDir, { recursive: true });

    if (!resolvedBin) {
      fallback = createJsEngineFallback({ dataDir, intervalHours });
      ready = true;
      log('未检测到已编译的 Rust 二进制 always-on-engine，已自动切换至纯 Node 协议兼容引擎（编译 engine-rs 后将自动切回原生 Rust 引擎）');
      return;
    }
    if (proc) return;

    try {
      proc = spawn(
        resolvedBin,
        ['--data-dir', dataDir, '--now-ms', String(Date.now()), '--interval-hours', String(intervalHours)],
        { stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true }
      );
    } catch (e) {
      proc = null;
      fallback = createJsEngineFallback({ dataDir, intervalHours });
      ready = true;
      log(`拉起 Rust 引擎失败（${String(e?.message || e)}），已自动无缝降级至纯 Node 协议兼容引擎`, 'warn');
      return;
    }
    ready = true;

    proc.on('error', (err) => {
      if (rl) { try { rl.close(); } catch {} rl = null; }
      proc = null;
      if (!closed && !fallback) {
        fallback = createJsEngineFallback({ dataDir, intervalHours });
        ready = true;
        log(`Rust 状态机进程启动异常（${String(err?.message || err)}），已自动无缝降级至纯 Node 协议兼容引擎`, 'warn');
        // 将已排队但未发出/未响应的 RPC 转交给 JS 兼容引擎，避免调用方超时或崩溃（跳过已超时槽位）
        const pending = queue.splice(0, queue.length);
        for (const item of pending) {
          clearTimeout(item.timer);
          if (item.timedOut) continue;
          if (item.cmd) {
            fallback.rpc(item.cmd).then(item.resolve, item.reject);
          } else {
            item.reject(err);
          }
        }
      } else {
        failAll(`rust engine spawn error: ${String(err?.message || err)}`);
      }
    });

    rl = readline.createInterface({ input: proc.stdout });
    rl.on('line', (line) => {
      const item = queue.shift();
      if (!item) return;
      clearTimeout(item.timer);
      // 保留 FIFO 槽位对齐：已超时请求对应的迟到响应直接静默丢弃，绝不错配给下一条请求
      if (item.timedOut) return;
      try {
        const parsed = JSON.parse(line);
        if (parsed && parsed.ok) item.resolve(parsed.result);
        else item.reject(new Error((parsed && parsed.error) || 'rust_rpc_error'));
      } catch (e) {
        item.reject(e);
      }
    });

    proc.stderr.on('data', (chunk) => {
      const s = String(chunk || '').trim();
      if (s) log(`[rust-engine] ${s.slice(0, 220)}`, 'warn');
    });

    proc.on('exit', (code, signal) => {
      if (fallback) return;
      ready = false;
      proc = null;
      if (rl) { try { rl.close(); } catch {} rl = null; }
      failAll(`rust engine exited (code=${code}, signal=${signal})`);
      if (!closed) {
        log(`Rust 状态机进程异常退出 (code=${code})，下次 RPC 时自动拉起`, 'warn');
      }
    });
  }

  function rpc(cmd, timeoutMs = 15_000) {
    if (closed) return Promise.reject(new Error('engine client disposed'));
    if (!ready) start();
    if (fallback) return fallback.rpc(cmd);

    return new Promise((resolve, reject) => {
      const entry = { resolve, reject, timer: null, cmd, timedOut: false };
      entry.timer = setTimeout(() => {
        entry.timedOut = true;
        reject(new Error(`rust rpc timeout (${cmd.cmd})`));
      }, timeoutMs);
      queue.push(entry);
      try {
        proc.stdin.write(JSON.stringify(cmd) + '\n');
      } catch (e) {
        clearTimeout(entry.timer);
        const idx = queue.indexOf(entry);
        if (idx >= 0) queue.splice(idx, 1);
        reject(e);
      }
    });
  }

  async function dispose() {
    closed = true;
    ready = false;
    if (fallback) {
      await fallback.dispose();
      fallback = null;
      return;
    }
    if (proc) {
      try {
        proc.stdin.write(JSON.stringify({ cmd: 'quit' }) + '\n');
      } catch {}
      const p = proc;
      proc = null;
      await new Promise((r) => setTimeout(r, 150));
      try { p.kill(); } catch {}
    }
    if (rl) { try { rl.close(); } catch {} rl = null; }
    failAll('disposed');
  }

  function info() {
    if (fallback) return fallback.info();
    return {
      ready: Boolean(ready && proc),
      backend: 'rust',
      pid: proc ? proc.pid : null,
      binPath: resolvedBin,
    };
  }

  return { start, rpc, dispose, info };
}
