/** worker 线程入口：把 runtime 接到 parentPort 上 */
import { parentPort } from 'node:worker_threads';
import { createRuntime } from './runtime.mjs';

if (!parentPort) throw new Error('worker-entry.mjs 只能在 worker_threads 里运行');

const runtime = createRuntime({ post: (m) => parentPort.postMessage(m) });

// 沙箱里未捕获的异常不能带走宿主，报一条日志就够
process.on('uncaughtException', (e) => runtime.reportFatal(e));
process.on('unhandledRejection', (e) => runtime.reportFatal(e));

parentPort.on('message', (m) => { void runtime.handle(m); });
runtime.ready();
