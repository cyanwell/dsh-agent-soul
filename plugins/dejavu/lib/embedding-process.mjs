// The local ONNX runtime can block the calling thread during construction.
// Keep both model construction and execution out of the HTTP process.
// This worker has no network listener. It accepts one bounded batch at a time.
import { fork } from 'node:child_process';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { VEC_DIM } from './store.mjs';

const file = fileURLToPath(import.meta.url);
const BATCH = 32;
const LIMIT = 8;

function localEnvironment() {
  // Only the OS/runtime search paths needed to load the installed local model.
  const keep = /^(?:PATH|SystemRoot|SystemDrive|windir|COMSPEC|PATHEXT|TEMP|TMP|TMPDIR|LANG|LC_ALL|LOCALAPPDATA|USERPROFILE|HOME|LD_LIBRARY_PATH|DYLD_LIBRARY_PATH|CUDA_PATH)$/i;
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => keep.test(key)));
  env.OMP_NUM_THREADS = '1';
  env.ORT_NUM_THREADS = '1';
  return env;
}

export function createLocalInference({ modelDir, device = 'cpu', timeoutMs = 60000, idleMs = 180000 } = {}) {
  let handle = null;
  let disposed = false;
  let timer = null;
  let seq = 0;
  let backend = null;
  const pending = new Map();

  function stop(proc, why) {
    if (!proc || proc !== handle) return;
    handle = null;
    backend = null;
    clearTimeout(timer);
    for (const req of pending.values()) {
      clearTimeout(req.deadline);
      req.reject(why);
    }
    pending.clear();
    if (proc.connected) proc.disconnect();
    if (!proc.killed) proc.kill();
  }

  function start() {
    if (handle) return handle;
    if (disposed) throw new Error('DejaVu inference is closed');
    if (!modelDir) throw new Error('DejaVu local model is not configured');
    const proc = fork(file, ['--local-inference'], {
      serialization: 'advanced',
      windowsHide: true,
      env: localEnvironment(),
      stdio: ['ignore', 'ignore', 'ignore', 'ipc'],
      execArgv: [],
    });
    handle = proc;
    proc.unref();
    proc.on('error', () => stop(proc, new Error('Local model process failed')));
    proc.once('exit', () => stop(proc, new Error('Local model process exited')));
    proc.once('disconnect', () => stop(proc, new Error('Local model process disconnected')));
    proc.on('message', (reply) => {
      if (handle !== proc) return;
      const req = pending.get(reply?.id);
      if (!req) return;
      if (reply.error) return stop(proc, new Error(reply.error));
      if (!(reply.values instanceof Float32Array) || reply.values.length !== VEC_DIM * req.size ||
          !reply.values.every(Number.isFinite)) {
        return stop(proc, new Error('Invalid local embedding shape or values'));
      }
      pending.delete(reply.id);
      clearTimeout(req.deadline);
      backend = reply.device;
      req.resolve(reply.values);
      if (!pending.size) {
        proc.channel?.unref();
        timer = setTimeout(() => stop(proc, new Error('Idle local model released')), idleMs);
        timer.unref();
      }
    });
    return proc;
  }

  async function embed(texts) {
    if (!Array.isArray(texts) || texts.length < 1 || texts.length > BATCH ||
        texts.some(t => typeof t !== 'string' || t.length > 8192)) {
      throw new RangeError('Invalid local model batch');
    }
    if (pending.size >= LIMIT) throw new Error('Local model queue full');
    const proc = start();
    const id = ++seq;
    clearTimeout(timer);
    proc.channel?.ref();
    return new Promise((resolve, reject) => {
      const deadline = setTimeout(() => stop(proc, new Error('Local model timeout')), timeoutMs);
      pending.set(id, { resolve, reject, size: texts.length, deadline });
      try {
        proc.send({id, modelDir, device, texts}, err => {
          if (err) stop(proc, new Error('Cannot send local model request'));
        });
      } catch {
        stop(proc, new Error('Local model not available'));
      }
    });
  }

  function close() {
    disposed = true;
    stop(handle, new Error('DejaVu inference is closed'));
  }
  return { embed, close, backend: () => backend };
}

if (process.send && process.argv[2] === '--local-inference' && path.resolve(process.argv[1]) === file) {
  let extractor = null;
  let activeDevice;
  let work = Promise.resolve();
  process.once('disconnect', () => process.exit(0));
  process.on('message', request => {
    work = work.then(async () => {
      const { id, modelDir, device, texts } = request;
      if (!extractor) {
        const require = createRequire(path.join(modelDir, 'package.json'));
        const { pipeline, env } = require('@huggingface/transformers');
        env.allowRemoteModels = false;
        env.allowLocalModels = true;
        env.localModelPath = modelDir;
        env.useBrowserCache = false;
        const load = target => pipeline('feature-extraction', modelDir, {
          dtype: 'q8', device: target, local_files_only: true,
          session_options: { intraOpNumThreads: 1, interOpNumThreads: 1 },
        });
        try {
          activeDevice = device;
          extractor = await load(device);
        } catch (error) {
          if (device === 'cpu') throw error;
          activeDevice = 'cpu(fallback)';
          extractor = await load('cpu');
        }
      }
      const result = await extractor(texts, {pooling: 'cls', normalize: true});
      if (result.data?.length !== texts.length * VEC_DIM) {
        process.send({id, error: 'Local BGE output has the wrong dimensions'});
        return;
      }
      process.send({id, values: Float32Array.from(result.data), device: activeDevice});
    }).catch(() => {
      if (process.connected) process.send({id: request.id, error: 'Local BGE inference failed'});
    });
  });
}
