/**
 * 子进程沙箱（HPA §8.2 档位 3：不可信插件 / 跨语言）
 *
 * 与 worker 的区别：真·独立进程，连堆都不共享；RPC 走 fork 的 IPC 通道。
 * 崩溃 / OOM / process.exit 都只死自己。
 */

import { fork } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { ChannelSandbox } from './channel.mjs';

const PROCESS_ENTRY = fileURLToPath(new URL('./process-entry.mjs', import.meta.url));

export function createProcessTransport(entryFile = PROCESS_ENTRY, options = {}) {
  let child = null;
  return {
    start({ onMessage, onError, onClose }) {
      child = fork(entryFile, [], {
        // 宿主自己的 stdout/stderr 不接管；只留一条 IPC
        stdio: ['ignore', 'ignore', 'ignore', 'ipc'],
        env: { ...process.env, ...(options.env || {}) },
        execArgv: options.execArgv || [],
      });
      child.on('message', onMessage);
      child.on('error', onError);
      child.on('exit', (code, signal) => onClose(code, signal));
      // 子进程同样不拖住宿主退出
      if (typeof child.unref === 'function') child.unref();
    },
    send(msg) {
      child.send(msg);
    },
    ref() {
      if (child && typeof child.ref === 'function') child.ref();
    },
    unref() {
      if (child && typeof child.unref === 'function') child.unref();
    },
    async close() {
      const c = child;
      child = null;
      if (!c) return;
      try { c.removeAllListeners(); } catch { /* ignore */ }
      try { if (c.connected) c.disconnect(); } catch { /* 已经断开 */ }
      try { if (typeof c.unref === 'function') c.unref(); } catch { /* ignore */ }
      try { c.kill(); } catch { /* 已经结束 */ }
    },
  };
}

export class ProcessSandbox extends ChannelSandbox {
  constructor(opts = {}) {
    super({ ...opts, transport: opts.transport || createProcessTransport(opts.processEntry) });
  }
}

export { PROCESS_ENTRY };
