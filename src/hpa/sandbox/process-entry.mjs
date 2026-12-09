/** 子进程入口：把 runtime 接到 fork 的 IPC 通道上 */
import { createRuntime } from './runtime.mjs';

if (typeof process.send !== 'function') {
  throw new Error('process-entry.mjs 必须由 fork() 带 IPC 通道启动');
}

const runtime = createRuntime({ post: (m) => process.send(m) });

process.on('uncaughtException', (e) => runtime.reportFatal(e));
process.on('unhandledRejection', (e) => runtime.reportFatal(e));

process.on('message', (m) => { void runtime.handle(m); });
runtime.ready();
