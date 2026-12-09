/**
 * worker 线程沙箱（HPA §8.2 档位 2：默认给第三方插件）
 *
 * 崩溃不会带走宿主：worker 挂掉只表现为"这个插件 failed"。
 * 代价是序列化：进出边界的都是 plain DTO。
 */

import { Worker } from 'node:worker_threads';
import { fileURLToPath } from 'node:url';
import { ChannelSandbox } from './channel.mjs';

const WORKER_ENTRY = fileURLToPath(new URL('./worker-entry.mjs', import.meta.url));

/** 把 worker_threads 包成 channel 需要的那条传输线 */
export function createWorkerTransport(entryFile = WORKER_ENTRY) {
  let worker = null;
  return {
    start({ onMessage, onError, onClose }) {
      worker = new Worker(entryFile);
      // 沙箱不该拖住宿主退出：宿主结束时它跟着走
      worker.unref();
      worker.on('message', onMessage);
      worker.on('error', onError);
      worker.on('exit', (code) => onClose(code));
    },
    send(msg) {
      worker.postMessage(msg);
    },
    async close() {
      try { await worker.terminate(); } catch { /* 已经结束 */ }
    },
  };
}

export class WorkerSandbox extends ChannelSandbox {
  constructor(opts = {}) {
    super({ ...opts, transport: opts.transport || createWorkerTransport(opts.workerEntry) });
  }
}

export { WORKER_ENTRY };
