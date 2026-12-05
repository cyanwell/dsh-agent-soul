// src/kernel/wasm-sandbox.mjs —— Zero-dependency WebAssembly pure-compute sandbox
// Runs untrusted WASM modules inside an isolated worker_threads Worker with:
//   - empty env ({}) & zero host I/O imports (no fs, net, process, env, WASI);
//   - static + runtime WebAssembly.Memory page ceiling enforcement;
//   - hard wall-clock timeout with forced worker.terminate() on overrun.

import { Worker } from 'node:worker_threads';

export const DEFAULT_WASM_TIMEOUT_MS = 2000;
export const MAX_WASM_TIMEOUT_MS = 30000;
export const DEFAULT_WASM_MAX_MEMORY_PAGES = 64; // 64 * 64KiB = 4MiB
export const MAX_WASM_MODULE_BYTES = 8 * 1024 * 1024;
const WASM_PAGE_BYTES = 65536;
const WASM_MAGIC = [0x00, 0x61, 0x73, 0x6d];

function makeSandboxError(code, message, details = null) {
  const err = new Error(message);
  err.code = code;
  if (details !== null) err.details = details;
  return err;
}

function toUint8Array(input) {
  if (input instanceof Uint8Array) return input;
  if (input instanceof ArrayBuffer) return new Uint8Array(input);
  if (ArrayBuffer.isView(input)) {
    return new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
  }
  throw makeSandboxError('WASM_INVALID_BYTES', 'wasmBytes must be a Uint8Array, Buffer, or ArrayBuffer');
}

function readUleb128(bytes, offset) {
  let result = 0;
  let shift = 0;
  let pos = offset;
  while (pos < bytes.length) {
    const byte = bytes[pos++];
    result += (byte & 0x7f) * (2 ** shift);
    if ((byte & 0x80) === 0) return { value: result, next: pos };
    shift += 7;
    if (shift > 35) throw makeSandboxError('WASM_MALFORMED', 'LEB128 integer overflow while parsing WASM header');
  }
  throw makeSandboxError('WASM_MALFORMED', 'Unexpected EOF while reading LEB128');
}

function readLimits(bytes, cursor, sectionEnd) {
  if (cursor >= sectionEnd) throw makeSandboxError('WASM_MALFORMED', 'Truncated WASM limits entry');
  const flags = bytes[cursor++];
  // Reject unknown/unsupported memory64 or shared flags that could bypass 32-bit page checks
  if ((flags & ~0x01) !== 0) {
    throw makeSandboxError('WASM_MEMORY_LIMIT_EXCEEDED', 'Unsupported WASM memory flags: 0x' + flags.toString(16));
  }
  const initInfo = readUleb128(bytes, cursor);
  cursor = initInfo.next;
  const hasMaximum = (flags & 0x01) !== 0;
  let maximum = null;
  if (hasMaximum) {
    const maxInfo = readUleb128(bytes, cursor);
    cursor = maxInfo.next;
    maximum = maxInfo.value;
    if (initInfo.value > maximum) {
      throw makeSandboxError('WASM_MALFORMED', 'WASM memory initial pages exceed maximum pages');
    }
  }
  return { initial: initInfo.value, maximum, hasMaximum, flags, next: cursor };
}

function skipWasmName(bytes, cursor, sectionEnd) {
  const lenInfo = readUleb128(bytes, cursor);
  const end = lenInfo.next + lenInfo.value;
  if (end > sectionEnd) throw makeSandboxError('WASM_MALFORMED', 'Truncated WASM name in import section');
  return end;
}

/**
 * Statically inspect declared memory sections (section id = 5) and memory imports
 * (section id = 2) in a WASM binary BEFORE WebAssembly.instantiate allocates any linear memory.
 */
export function inspectWasmMemoryLimits(wasmBytes) {
  const bytes = toUint8Array(wasmBytes);
  if (bytes.length < 8) {
    throw makeSandboxError('WASM_MALFORMED', 'WASM binary too short (< 8 bytes)');
  }
  for (let i = 0; i < 4; i++) {
    if (bytes[i] !== WASM_MAGIC[i]) {
      throw makeSandboxError('WASM_MALFORMED', 'Invalid WASM magic header');
    }
  }
  const memories = [];
  const importedMemories = [];
  let pos = 8;
  while (pos < bytes.length) {
    const sectionId = bytes[pos++];
    const sizeInfo = readUleb128(bytes, pos);
    pos = sizeInfo.next;
    const sectionEnd = pos + sizeInfo.value;
    if (sectionEnd > bytes.length) {
      throw makeSandboxError('WASM_MALFORMED', 'WASM section length exceeds binary size');
    }
    if (sectionId === 2) {
      const countInfo = readUleb128(bytes, pos);
      let cursor = countInfo.next;
      for (let i = 0; i < countInfo.value; i++) {
        cursor = skipWasmName(bytes, cursor, sectionEnd);
        cursor = skipWasmName(bytes, cursor, sectionEnd);
        if (cursor >= sectionEnd) throw makeSandboxError('WASM_MALFORMED', 'Truncated WASM import descriptor');
        const kind = bytes[cursor++];
        if (kind === 0x00) {
          cursor = readUleb128(bytes, cursor).next;
        } else if (kind === 0x01) {
          if (cursor >= sectionEnd) throw makeSandboxError('WASM_MALFORMED', 'Truncated WASM table import');
          cursor += 1; // elemType
          const tFlags = bytes[cursor++];
          cursor = readUleb128(bytes, cursor).next;
          if (tFlags & 0x01) cursor = readUleb128(bytes, cursor).next;
        } else if (kind === 0x02) {
          const lim = readLimits(bytes, cursor, sectionEnd);
          cursor = lim.next;
          importedMemories.push({
            initial: lim.initial,
            maximum: lim.maximum,
            hasMaximum: lim.hasMaximum,
            flags: lim.flags,
          });
        } else if (kind === 0x03) {
          cursor += 2; // valType + mutability
          if (cursor > sectionEnd) throw makeSandboxError('WASM_MALFORMED', 'Truncated WASM global import');
        } else {
          throw makeSandboxError('WASM_MALFORMED', 'Unknown WASM import kind: ' + kind);
        }
      }
    } else if (sectionId === 5) {
      const countInfo = readUleb128(bytes, pos);
      let cursor = countInfo.next;
      for (let i = 0; i < countInfo.value; i++) {
        const lim = readLimits(bytes, cursor, sectionEnd);
        cursor = lim.next;
        memories.push({
          initial: lim.initial,
          maximum: lim.maximum,
          hasMaximum: lim.hasMaximum,
          flags: lim.flags,
        });
      }
    }
    pos = sectionEnd;
  }
  const maxDeclaredInitial = memories.reduce((acc, m) => Math.max(acc, m.initial), 0);
  const maxDeclaredMaximum = memories.reduce((acc, m) => (m.maximum !== null ? Math.max(acc, m.maximum) : acc), 0);
  const hasUnboundedMemory = memories.some((m) => !m.hasMaximum || m.maximum === null);
  return {
    memories,
    importedMemories,
    maxDeclaredInitial,
    maxDeclaredMaximum,
    hasUnboundedMemory,
  };
}

const WORKER_BOOTSTRAP_SOURCE = `
'use strict';
const { parentPort, workerData } = require('node:worker_threads');

const PURE_MATH_NS = Object.freeze(Object.assign(Object.create(null), {
  abs: Math.abs,
  ceil: Math.ceil,
  floor: Math.floor,
  sqrt: Math.sqrt,
  sin: Math.sin,
  cos: Math.cos,
  pow: Math.pow,
  min: Math.min,
  max: Math.max,
}));
const PURE_MATH_IMPORTS = Object.freeze(Object.assign(Object.create(null), {
  math: PURE_MATH_NS,
}));

function checkMemoryPages(instance, maxMemoryPages) {
  const exportsObj = instance && instance.exports;
  if (!exportsObj || typeof exportsObj !== 'object') return 0;
  let totalPages = 0;
  const seen = new Set();
  for (const val of Object.values(exportsObj)) {
    if (val instanceof WebAssembly.Memory && !seen.has(val)) {
      seen.add(val);
      const pages = Math.ceil(val.buffer.byteLength / 65536);
      if (pages > maxMemoryPages) {
        const err = new Error('WASM memory pages (' + pages + ') exceed limit (' + maxMemoryPages + ')');
        err.code = 'WASM_MEMORY_LIMIT_EXCEEDED';
        throw err;
      }
      totalPages += pages;
      if (totalPages > maxMemoryPages) {
        const err = new Error('WASM combined memory pages (' + totalPages + ') exceed limit (' + maxMemoryPages + ')');
        err.code = 'WASM_MEMORY_LIMIT_EXCEEDED';
        throw err;
      }
    }
  }
  return totalPages;
}

(function run() {
  try {
    const { bytes, exportName, args, maxMemoryPages, allowPureMathImports } = workerData;
    const u8 = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
    const mod = new WebAssembly.Module(u8);
    const imports = WebAssembly.Module.imports(mod);
    const importObj = allowPureMathImports ? PURE_MATH_IMPORTS : Object.create(null);

    for (const imp of imports) {
      if (imp.kind !== 'function') {
        const err = new Error('Forbidden non-function WASM import (' + imp.kind + '): ' + imp.module + '.' + imp.name);
        err.code = 'WASM_IMPORT_DENIED';
        throw err;
      }
      const ns = Object.prototype.hasOwnProperty.call(importObj, imp.module) ? importObj[imp.module] : null;
      if (!ns || !Object.prototype.hasOwnProperty.call(ns, imp.name) || typeof ns[imp.name] !== 'function') {
        const err = new Error('Forbidden WASM import: ' + imp.module + '.' + imp.name);
        err.code = 'WASM_IMPORT_DENIED';
        throw err;
      }
    }

    const instance = new WebAssembly.Instance(mod, importObj);
    checkMemoryPages(instance, maxMemoryPages);

    const fn = instance.exports && instance.exports[exportName];
    if (typeof fn !== 'function') {
      const err = new Error('WASM export is not a callable function: ' + exportName);
      err.code = 'WASM_EXPORT_NOT_FOUND';
      throw err;
    }

    const value = fn(...args);
    const memoryPages = checkMemoryPages(instance, maxMemoryPages);
    parentPort.postMessage({ ok: true, value, memoryPages });
  } catch (err) {
    parentPort.postMessage({
      ok: false,
      code: (err && err.code) || 'WASM_RUNTIME_ERROR',
      message: String((err && err.message) || err),
    });
  }
})();
`;

/**
 * Execute a pure-compute WebAssembly exported function inside an isolated Worker.
 *
 * @param {object} spec
 * @param {Uint8Array|Buffer|ArrayBuffer} spec.wasmBytes
 * @param {string} spec.exportName
 * @param {Array<number|bigint>} [spec.args=[]]
 * @param {number} [spec.timeoutMs=2000]
 * @param {number} [spec.maxMemoryPages=64]
 * @param {boolean} [spec.allowPureMathImports=false]
 * @returns {Promise<{ ok: true, value: number|bigint|undefined, memoryPages: number, durationMs: number }>}
 */
export async function runWasmPureCompute({
  wasmBytes,
  exportName,
  args = [],
  timeoutMs = DEFAULT_WASM_TIMEOUT_MS,
  maxMemoryPages = DEFAULT_WASM_MAX_MEMORY_PAGES,
  allowPureMathImports = false,
} = {}) {
  const bytes = toUint8Array(wasmBytes);
  if (bytes.byteLength === 0 || bytes.byteLength > MAX_WASM_MODULE_BYTES) {
    throw makeSandboxError('WASM_INVALID_BYTES', 'WASM module size out of bounds (1..' + MAX_WASM_MODULE_BYTES + ')');
  }
  const fnName = String(exportName || '').trim();
  if (!fnName) {
    throw makeSandboxError('WASM_INVALID_EXPORT', 'exportName must be a non-empty string');
  }
  if (!Array.isArray(args)) {
    throw makeSandboxError('WASM_INVALID_ARGS', 'args must be an array of finite numbers or bigints');
  }
  const cleanArgs = args.map((v, idx) => {
    if (typeof v === 'bigint') return v;
    if (typeof v === 'number' && Number.isFinite(v)) return v;
    throw makeSandboxError('WASM_INVALID_ARGS', `args[${idx}] must be a finite number or bigint`);
  });

  const safeTimeoutMs = Number.isFinite(Number(timeoutMs))
    ? Math.max(10, Math.min(MAX_WASM_TIMEOUT_MS, Math.floor(Number(timeoutMs))))
    : DEFAULT_WASM_TIMEOUT_MS;
  const safeMaxPages = Number.isFinite(Number(maxMemoryPages))
    ? Math.max(0, Math.min(4096, Math.floor(Number(maxMemoryPages))))
    : DEFAULT_WASM_MAX_MEMORY_PAGES;

  // Static pre-check: reject memory imports, unbounded memory sections (missing maximum flag),
  // and any initial/maximum page limit exceeding safeMaxPages BEFORE instantiating in Worker.
  const memInfo = inspectWasmMemoryLimits(bytes);
  if (memInfo.importedMemories.length > 0) {
    throw makeSandboxError(
      'WASM_IMPORT_DENIED',
      'WASM memory imports are forbidden in pure-compute sandbox',
      { importedMemories: memInfo.importedMemories },
    );
  }
  let combinedMaxPages = 0;
  for (let i = 0; i < memInfo.memories.length; i++) {
    const m = memInfo.memories[i];
    if (!m.hasMaximum || m.maximum === null) {
      throw makeSandboxError(
        'WASM_MEMORY_LIMIT_EXCEEDED',
        `WASM memory[${i}] must declare an explicit maximum page bound (<= ${safeMaxPages}) to prevent memory.grow OOM`,
        { reason: 'unbounded-memory', memoryIndex: i, initial: m.initial, maxMemoryPages: safeMaxPages },
      );
    }
    if (m.initial > safeMaxPages || m.maximum > safeMaxPages) {
      throw makeSandboxError(
        'WASM_MEMORY_LIMIT_EXCEEDED',
        `WASM memory[${i}] limits (initial=${m.initial}, maximum=${m.maximum}) exceed maxMemoryPages (${safeMaxPages})`,
        { reason: 'limit-exceeded', memoryIndex: i, initial: m.initial, maximum: m.maximum, maxMemoryPages: safeMaxPages },
      );
    }
    combinedMaxPages += m.maximum;
  }
  if (combinedMaxPages > safeMaxPages) {
    throw makeSandboxError(
      'WASM_MEMORY_LIMIT_EXCEEDED',
      `WASM combined maximum memory (${combinedMaxPages} pages) exceeds maxMemoryPages (${safeMaxPages})`,
      { reason: 'combined-limit-exceeded', combinedMaxPages, maxMemoryPages: safeMaxPages },
    );
  }

  const startedAt = Date.now();
  const payloadCopy = new Uint8Array(bytes.byteLength);
  payloadCopy.set(bytes);

  return await new Promise((resolve, reject) => {
    let settled = false;
    let timer = null;
    const maxHeapMb = Math.max(32, Math.ceil((safeMaxPages * WASM_PAGE_BYTES) / (1024 * 1024)) + 32);

    const worker = new Worker(WORKER_BOOTSTRAP_SOURCE, {
      eval: true,
      env: {},
      workerData: {
        bytes: payloadCopy,
        exportName: fnName,
        args: cleanArgs,
        maxMemoryPages: safeMaxPages,
        allowPureMathImports: allowPureMathImports === true,
      },
      resourceLimits: {
        maxOldGenerationSizeMb: maxHeapMb,
        maxYoungGenerationSizeMb: 16,
      },
    });

    const finalize = (fn, payload) => {
      if (settled) return;
      settled = true;
      if (timer) {
        clearTimeout(timer);
        timer = null;
      }
      worker.terminate().catch(() => {}).finally(() => fn(payload));
    };

    timer = setTimeout(() => {
      finalize(
        reject,
        makeSandboxError(
          'WASM_TIMEOUT',
          `WASM pure-compute timed out after ${safeTimeoutMs}ms and worker was terminated`,
          { timeoutMs: safeTimeoutMs, exportName: fnName },
        ),
      );
    }, safeTimeoutMs);
    if (typeof timer.unref === 'function') timer.unref();

    worker.once('message', (msg) => {
      if (msg && msg.ok === true) {
        finalize(resolve, {
          ok: true,
          value: msg.value,
          memoryPages: Number(msg.memoryPages) || 0,
          durationMs: Date.now() - startedAt,
        });
      } else {
        finalize(
          reject,
          makeSandboxError(
            (msg && msg.code) || 'WASM_RUNTIME_ERROR',
            (msg && msg.message) || 'WASM execution failed',
          ),
        );
      }
    });

    worker.once('error', (err) => {
      finalize(reject, makeSandboxError('WASM_WORKER_ERROR', String((err && err.message) || err)));
    });

    worker.once('exit', (code) => {
      if (!settled) {
        finalize(reject, makeSandboxError('WASM_WORKER_EXITED', `WASM worker exited unexpectedly (code=${code})`));
      }
    });
  });
}

export default {
  runWasmPureCompute,
  inspectWasmMemoryLimits,
  DEFAULT_WASM_TIMEOUT_MS,
  DEFAULT_WASM_MAX_MEMORY_PAGES,
};
