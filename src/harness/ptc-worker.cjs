'use strict';

/**
 * AgentSoul v3.2.0 — Isolated PTC Worker (Worker Thread + node:vm dual sandbox)
 *
 * Security invariants:
 * - Runs inside a dedicated worker_threads Worker spawned with env: {}, execArgv: [],
 *   and V8 heap cap (maxOldGenerationSizeMb: 256).
 * - Executes user script inside a clean vm.createContext(sandbox, { codeGeneration: { strings: false, wasm: false } })
 *   so eval(), new Function(), WebAssembly, and constructor.constructor escapes are blocked at V8 level.
 * - ZERO host Function/Object prototypes are exposed on sandbox globals: every sandbox-visible function
 *   (tools proxy, checkpoint, abortRun, console.*, setTimeout/clearTimeout) is constructed INSIDE the vm
 *   context and closes over an unreachable host bridge, defeating `fn.constructor.constructor('return process')()`.
 * - process / require / import / fetch / Buffer / fs / child_process are strictly unreachable.
 * - Supports true Promise.all concurrency over parentPort RPC.
 */

const { parentPort, workerData } = require('node:worker_threads');
const fs = require('node:fs');
const vm = require('node:vm');
const { StringDecoder } = require('node:string_decoder');
const { types: utilTypes } = require('node:util');

if (!parentPort) {
  throw new Error('ptc-worker.cjs must be executed inside a worker_threads Worker');
}

const MAX_SERIALIZE_DEPTH = 12;
const MAX_CHECKPOINTS_DEFAULT = 32;
const MAX_CHECKPOINT_BYTES_DEFAULT = 8 * 1024;
const MAX_LOG_ENTRIES = 200;
const MAX_LOG_BYTES_DEFAULT = 32 * 1024;

function sanitizeClone(value, depth = 0, seen = new WeakSet()) {
  if (value === null || value === undefined) return value;
  const t = typeof value;
  if (t === 'boolean' || t === 'string') return value;
  if (t === 'number') return Number.isFinite(value) ? value : String(value);
  if (t === 'bigint') return value.toString();
  if (t === 'symbol' || t === 'function') return `[${t}]`;
  if (depth >= MAX_SERIALIZE_DEPTH) return '[MaxDepth]';

  if (value instanceof Error || (typeof value === 'object' && typeof value.message === 'string' && typeof value.name === 'string' && typeof value.stack === 'string')) {
    return {
      name: String(value.name || 'Error'),
      message: String(value.message || ''),
      ...(value.code ? { code: String(value.code) } : {}),
    };
  }
  if (value instanceof Date || (typeof value === 'object' && Object.prototype.toString.call(value) === '[object Date]')) {
    const ms = Number(value.getTime ? value.getTime() : NaN);
    return Number.isFinite(ms) ? new Date(ms).toISOString() : '[InvalidDate]';
  }
  if (value instanceof RegExp || (typeof value === 'object' && Object.prototype.toString.call(value) === '[object RegExp]')) {
    return String(value);
  }

  if (typeof value === 'object') {
    if (seen.has(value)) return '[Circular]';
    seen.add(value);
    if (Array.isArray(value)) {
      const arr = [];
      const len = Math.min(value.length, 2000);
      for (let i = 0; i < len; i++) {
        arr.push(sanitizeClone(value[i], depth + 1, seen));
      }
      if (value.length > len) arr.push(`[+${value.length - len} more items]`);
      seen.delete(value);
      return arr;
    }
    const tag = Object.prototype.toString.call(value);
    if (tag === '[object Map]' && typeof value.entries === 'function') {
      const obj = {};
      let count = 0;
      for (const [k, v] of value.entries()) {
        if (count++ >= 500) break;
        obj[String(k)] = sanitizeClone(v, depth + 1, seen);
      }
      seen.delete(value);
      return obj;
    }
    if (tag === '[object Set]' && typeof value.values === 'function') {
      const arr = [];
      let count = 0;
      for (const v of value.values()) {
        if (count++ >= 500) break;
        arr.push(sanitizeClone(v, depth + 1, seen));
      }
      seen.delete(value);
      return arr;
    }
    const out = {};
    const keys = Object.keys(value);
    const len = Math.min(keys.length, 500);
    for (let i = 0; i < len; i++) {
      const k = keys[i];
      if (k === '__proto__' || k === 'constructor' || k === 'prototype') continue;
      try {
        out[k] = sanitizeClone(value[k], depth + 1, seen);
      } catch {
        out[k] = '[Unreadable]';
      }
    }
    seen.delete(value);
    return out;
  }
  return String(value);
}

function formatLogArgs(args) {
  const parts = [];
  for (let i = 0; i < args.length; i++) {
    const item = args[i];
    if (typeof item === 'string') {
      parts.push(item);
    } else {
      try {
        parts.push(JSON.stringify(sanitizeClone(item)));
      } catch {
        parts.push(String(item));
      }
    }
  }
  return parts.join(' ');
}

function truncateUtf8(str, maxBytes) {
  const s = String(str || '');
  if (Buffer.byteLength(s, 'utf8') <= maxBytes) return { text: s, truncated: false };
  let lo = 0;
  let hi = s.length;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (Buffer.byteLength(s.slice(0, mid), 'utf8') <= maxBytes) lo = mid;
    else hi = mid - 1;
  }
  return { text: s.slice(0, lo) + '…[truncated]', truncated: true };
}

function runExecution(cfg) {
  const maxCheckpoints = Math.max(1, Math.min(32, Number(cfg.maxCheckpoints) || MAX_CHECKPOINTS_DEFAULT));
  const maxCheckpointBytes = Math.max(256, Math.min(8 * 1024, Number(cfg.maxCheckpointBytes) || MAX_CHECKPOINT_BYTES_DEFAULT));
  const maxLogBytes = Math.max(1024, Number(cfg.maxLogBytes) || MAX_LOG_BYTES_DEFAULT);
  const allowedNames = Array.isArray(cfg.toolNames) ? cfg.toolNames.map(String) : [];

  // VCTX-100M 可选只读语料注册表（仅查注册表，绝不将 corpusId 解释为文件路径）
  const vctxCorporaList = Array.isArray(cfg.vctxCorpora) ? cfg.vctxCorpora : [];
  const vctxCorporaMap = new Map();
  for (const c of vctxCorporaList) {
    if (c && typeof c.corpusId === 'string' && Array.isArray(c.files)) {
      vctxCorporaMap.set(c.corpusId, c);
    }
  }
  const hasVctx = vctxCorporaMap.size > 0;
  const vctxStrictOutput = Boolean(cfg.vctxStrictOutput);
  const vctxChunkBytes = Math.max(16 * 1024, Math.min(1024 * 1024, Number(cfg.vctxChunkBytes) || 262144));
  const vctxMaxLineChars = Math.max(4096, Number(cfg.vctxMaxLineChars) || 262144);
  let vctxUsedCorpusId = null;

  const VCTX_FAST_PRECHECK_PREFIX_RE = /@|AKIA|PRIVATE KEY|sk-|rk-|pk-|ghp_|gho_|ghu_|ghs_|ghr_|github_pat_|glpat-|xox|AIza|:\/\//;
  const VCTX_FAST_PRECHECK_KV_RE = /(?:passw|secret|token|api[_-]?key|apikey|private[_-]?key|authoriz|bearer)/i;
  const VCTX_PEM_BLOCK_RE = new RegExp('-----BEGIN [A-Z0-9 ]*PRIVATE ' + 'KEY-----[\\s\\S]*?-----END [A-Z0-9 ]*PRIVATE ' + 'KEY-----', 'g');
  const VCTX_PEM_HEAD_RE = new RegExp('-----BEGIN [A-Z0-9 ]*PRIVATE ' + 'KEY-----', 'g');
  const VCTX_PEM_FOOT_RE = new RegExp('-----END [A-Z0-9 ]*PRIVATE ' + 'KEY-----', 'g');
  const VCTX_REDACT_RULES = [
    [VCTX_PEM_BLOCK_RE, '[REDACTED_PRIVATE_KEY]'],
    [/\bBearer\s+[A-Za-z0-9._~+/=-]{8,}/gi, 'Bearer [REDACTED]'],
    [/\bsk-ant-[A-Za-z0-9._-]{8,}/g, '[REDACTED_API_KEY]'],
    [/(?<![a-z])sk-(?:proj|ant|live|test|vctx)-[A-Za-z0-9._-]{8,}/g, '[REDACTED_API_KEY]'],
    [/\b(?:sk|rk|pk)-[A-Za-z0-9._-]{8,}/g, '[REDACTED_API_KEY]'],
    [/\bAKIA[0-9A-Z]{16,}\b/g, '[REDACTED_AWS_KEY]'],
    [/\b(?:gh[pousr]_[A-Za-z0-9]{16,}|github_pat_[A-Za-z0-9_]{20,}|glpat-[A-Za-z0-9_-]{16,})\b/g, '[REDACTED_TOKEN]'],
    [/\bxox[abprs]-[A-Za-z0-9-]{10,}/g, '[REDACTED_TOKEN]'],
    [/\bAIza[A-Za-z0-9_-]{35}\b/g, '[REDACTED_API_KEY]'],
    [/\b(api[_-]?key|apikey|access[_-]?token|refresh[_-]?token|auth[_-]?token|client[_-]?secret|secret[_-]?key|private[_-]?key|token|secret|password|passwd|authorization)\s*([=:])\s*([^\s,;'"}]+)/gi, '$1$2[REDACTED]'],
    [/https?:\/\/[^/\s@:]+:[^/\s@]+@/gi, 'https://[REDACTED]@'],
    [/\b[A-Za-z0-9._%+-]{1,64}@[A-Za-z0-9.-]{1,253}\.[A-Za-z]{2,24}\b/g, '[REDACTED_EMAIL]'],
  ];

  function vctxMayContainSensitive(str) {
    return VCTX_FAST_PRECHECK_PREFIX_RE.test(str) || VCTX_FAST_PRECHECK_KV_RE.test(str);
  }

  function vctxRedactSingleLine(rawLine, pemState) {
    if (pemState.inPrivateKey) {
      VCTX_PEM_FOOT_RE.lastIndex = 0;
      const foot = VCTX_PEM_FOOT_RE.exec(rawLine);
      if (!foot) return '[REDACTED_PRIVATE_KEY]';
      pemState.inPrivateKey = false;
      const tail = rawLine.slice(foot.index + foot[0].length);
      return '[REDACTED_PRIVATE_KEY]' + (tail ? vctxRedactSingleLine(tail, pemState) : '');
    }
    if (!vctxMayContainSensitive(rawLine)) return rawLine;
    let out = rawLine;
    for (let i = 0; i < VCTX_REDACT_RULES.length; i++) {
      out = out.replace(VCTX_REDACT_RULES[i][0], VCTX_REDACT_RULES[i][1]);
    }
    VCTX_PEM_HEAD_RE.lastIndex = 0;
    const head = VCTX_PEM_HEAD_RE.exec(out);
    if (head) {
      pemState.inPrivateKey = true;
      out = out.slice(0, head.index) + '[REDACTED_PRIVATE_KEY]';
    }
    VCTX_PEM_FOOT_RE.lastIndex = 0;
    return out.replace(VCTX_PEM_FOOT_RE, '[REDACTED_PRIVATE_KEY_FOOTER]');
  }

  function vctxRedactSegmentWithContext(fullStr, segStart, segEnd, pemState) {
    const seg = fullStr.slice(segStart, segEnd);
    const padL = Math.max(0, segStart - 128);
    const padR = Math.min(fullStr.length, segEnd + 128);
    const win = fullStr.slice(padL, padR);
    if (!pemState.inPrivateKey && !vctxMayContainSensitive(win)) return seg;
    const relS = segStart - padL;
    const relE = segEnd - padL;
    const spans = [];
    for (let i = 0; i < VCTX_REDACT_RULES.length; i++) {
      const re = VCTX_REDACT_RULES[i][0];
      const rep = VCTX_REDACT_RULES[i][1];
      re.lastIndex = 0;
      let m;
      while ((m = re.exec(win)) !== null) {
        const s = m.index;
        const e = s + m[0].length;
        if (e > relS && s < relE) {
          let repStr = rep;
          if (repStr.includes('$1') && m.length >= 3) {
            repStr = repStr.replace('$1', m[1]).replace('$2', m[2]);
          }
          spans.push({ start: Math.max(relS, s) - relS, end: Math.min(relE, e) - relS, replace: repStr });
        }
        if (m[0].length === 0) re.lastIndex += 1;
      }
    }
    let masked = seg;
    if (spans.length > 0) {
      spans.sort((a, b) => a.start - b.start || b.end - a.end);
      const merged = [];
      for (const sp of spans) {
        const last = merged[merged.length - 1];
        if (!last || sp.start >= last.end) merged.push({ ...sp });
        else if (sp.end > last.end) last.end = sp.end;
      }
      let cur = 0;
      const parts = [];
      for (const sp of merged) {
        if (sp.start > cur) parts.push(seg.slice(cur, sp.start));
        parts.push(sp.replace);
        cur = sp.end;
      }
      if (cur < seg.length) parts.push(seg.slice(cur));
      masked = parts.join('');
    }
    return vctxRedactSingleLine(masked, pemState);
  }

  let vmObjectProtoRef = null;

  // 单遍严格 JSON 物化（P0-5）：util.types 槽位检查 + 精确原型检查 + 单次属性读取，彻底阻断 TOCTOU 与 Symbol.toStringTag 伪造
  function materializeStrictJsonValue(value, depth, seen, loc) {
    if (depth > 32) {
      const e = new Error('value exceeds max JSON nesting depth at ' + loc);
      e.code = 'VCTX_NON_JSON_VALUE';
      throw e;
    }
    if (value === null || typeof value === 'boolean' || typeof value === 'string') return value;
    if (typeof value === 'number') {
      if (!Number.isFinite(value)) {
        const e = new Error('non-finite number (' + String(value) + ') is rejected at ' + loc);
        e.code = 'VCTX_NON_JSON_VALUE';
        throw e;
      }
      return value;
    }
    if (value === undefined || typeof value === 'function' || typeof value === 'symbol' || typeof value === 'bigint') {
      const e = new Error('non-JSON type "' + typeof value + '" is rejected at ' + loc);
      e.code = 'VCTX_NON_JSON_VALUE';
      throw e;
    }
    if (typeof value === 'object') {
      if (seen.has(value)) {
        const e = new Error('circular reference detected at ' + loc);
        e.code = 'VCTX_NON_JSON_VALUE';
        throw e;
      }
      if (
        utilTypes.isMap(value) || utilTypes.isSet(value) || utilTypes.isWeakMap(value) || utilTypes.isWeakSet(value)
        || utilTypes.isDate(value) || utilTypes.isRegExp(value) || utilTypes.isNativeError(value)
        || utilTypes.isPromise(value) || utilTypes.isProxy(value) || utilTypes.isBoxedPrimitive(value)
        || utilTypes.isTypedArray(value) || utilTypes.isAnyArrayBuffer(value) || utilTypes.isDataView(value)
      ) {
        const e = new Error('non-JSON exotic object is rejected at ' + loc);
        e.code = 'VCTX_NON_JSON_VALUE';
        throw e;
      }
      if (Array.isArray(value)) {
        seen.add(value);
        const len = value.length;
        const arr = new Array(len);
        for (let i = 0; i < len; i++) {
          if (!Object.prototype.hasOwnProperty.call(value, i)) {
            const e = new Error('sparse array hole is rejected at ' + loc + '[' + i + ']');
            e.code = 'VCTX_NON_JSON_VALUE';
            throw e;
          }
          arr[i] = materializeStrictJsonValue(value[i], depth + 1, seen, loc + '[' + i + ']');
        }
        seen.delete(value);
        return arr;
      }
      const proto = Object.getPrototypeOf(value);
      if (proto !== null && proto !== Object.prototype && (vmObjectProtoRef === null || proto !== vmObjectProtoRef)) {
        const e = new Error('non-plain object prototype is rejected at ' + loc);
        e.code = 'VCTX_NON_JSON_VALUE';
        throw e;
      }
      seen.add(value);
      const out = {};
      const keys = Object.keys(value);
      for (let i = 0; i < keys.length; i++) {
        const k = keys[i];
        const mat = materializeStrictJsonValue(value[k], depth + 1, seen, loc + '.' + k);
        Object.defineProperty(out, k, {
          value: mat,
          enumerable: true,
          writable: true,
          configurable: true,
        });
      }
      seen.delete(value);
      return out;
    }
    const e = new Error('unsupported value type at ' + loc);
    e.code = 'VCTX_NON_JSON_VALUE';
    throw e;
  }

  function dispatchVctxBatchExact(completePart, baseByteOffset, lineNo, pageSize, pageShift, maxLines, pemState, exactLineHandler, isTruncatedSegment) {
    let start = 0;
    const len = completePart.length;
    let rawByte = baseByteOffset;
    let curLineNo = lineNo;
    let stopped = false;

    while (start < len && !stopped) {
      const nl = completePart.indexOf('\n', start);
      const rawEnd = nl < 0 ? len : nl;
      const eolBytes = nl < 0 ? 0 : 1;
      const hasTrailingCR = rawEnd > start && completePart.charCodeAt(rawEnd - 1) === 13;
      const rawLineNoEol = hasTrailingCR ? completePart.slice(start, rawEnd - 1) : completePart.slice(start, rawEnd);
      const rawLineBytes = Buffer.byteLength(rawLineNoEol, 'utf8') + (hasTrailingCR ? 1 : 0) + eolBytes;
      const safeLine = vctxRedactSingleLine(rawLineNoEol, pemState);

      curLineNo += 1;
      const ret = exactLineHandler(safeLine, rawByte, curLineNo, pageSize, pageShift, maxLines, isTruncatedSegment);
      curLineNo = ret.lineNo;
      stopped = ret.stopped;

      rawByte += rawLineBytes;
      start = nl < 0 ? len : (nl + 1);
    }
    return { lineNo: curLineNo, stopped };
  }

  async function hostVctxStreamScan(corpusId, fastChunkHandler, exactLineHandler, opts) {
    const id = String(corpusId || '');
    const spec = vctxCorporaMap.get(id);
    if (!spec) {
      const e = new Error('Unknown corpusId in PTC registry: ' + id);
      e.code = 'VCTX_CORPUS_NOT_FOUND';
      throw e;
    }
    vctxUsedCorpusId = id;
    const pageSize = Math.max(256, Number(spec.pageSize) || 2048);
    const pageShift = (pageSize & (pageSize - 1)) === 0 ? Math.round(Math.log2(pageSize)) : 0;
    const maxLines = (opts && Number.isFinite(Number(opts.maxLines)) && Number(opts.maxLines) > 0)
      ? Math.floor(Number(opts.maxLines))
      : Infinity;
    const maxLineChars = (opts && Number.isFinite(Number(opts.maxLineChars)) && Number(opts.maxLineChars) >= 1024)
      ? Math.floor(Number(opts.maxLineChars))
      : vctxMaxLineChars;

    const bufs = [Buffer.allocUnsafe(vctxChunkBytes), Buffer.allocUnsafe(vctxChunkBytes)];
    let globalByteOffset = 0;
    let lineNo = 0;
    let stopped = false;

    for (let fi = 0; fi < spec.files.length && !stopped; fi++) {
      const fileInfo = spec.files[fi];
      const fh = await fs.promises.open(fileInfo.absPath, 'r');
      const decoder = new StringDecoder('utf8');
      const pemState = { inPrivateKey: false };
      try {
        let filePos = 0;
        let carry = '';
        let carryStartByte = globalByteOffset;
        let slot = 0;
        let pendingRead = fh.read(bufs[slot], 0, vctxChunkBytes, filePos);

        while (!stopped) {
          const res = await pendingRead;
          const curBuf = bufs[slot];
          if (res.bytesRead <= 0) break;

          filePos += res.bytesRead;
          const nextSlot = slot ^ 1;
          pendingRead = res.bytesRead === vctxChunkBytes
            ? fh.read(bufs[nextSlot], 0, vctxChunkBytes, filePos)
            : Promise.resolve({ bytesRead: 0 });

          const decoded = decoder.write(curBuf.subarray(0, res.bytesRead));
          const combined = carry ? (carry + decoded) : decoded;
          const lastNl = combined.lastIndexOf('\n');

          if (lastNl >= 0) {
            const completePart = (lastNl === combined.length - 1) ? combined : combined.slice(0, lastNl + 1);
            const nextCarry = (lastNl === combined.length - 1) ? '' : combined.slice(lastNl + 1);
            const completeBytes = Buffer.byteLength(completePart, 'utf8');
            const isPureAscii = completeBytes === completePart.length;

            if (isPureAscii && !pemState.inPrivateKey && !vctxMayContainSensitive(completePart)) {
              const ret = fastChunkHandler(completePart, carryStartByte, lineNo, pageSize, pageShift, maxLines, false);
              lineNo = ret.lineNo;
              stopped = ret.stopped;
            } else {
              const ret = dispatchVctxBatchExact(completePart, carryStartByte, lineNo, pageSize, pageShift, maxLines, pemState, exactLineHandler, false);
              lineNo = ret.lineNo;
              stopped = ret.stopped;
            }
            carry = nextCarry;
            carryStartByte = carryStartByte + completeBytes;
          } else if (combined.length > maxLineChars) {
            const flushLimit = Math.max(1, combined.length - 256);
            let off = 0;
            let segByte = carryStartByte;
            while (off < flushLimit && !stopped) {
              const segEnd = Math.min(flushLimit, off + maxLineChars);
              const rawSeg = combined.slice(off, segEnd);
              const rawSegBytes = Buffer.byteLength(rawSeg, 'utf8');
              const safeSeg = vctxRedactSegmentWithContext(combined, off, segEnd, pemState);
              lineNo += 1;
              const ret = exactLineHandler(safeSeg, segByte, lineNo, pageSize, pageShift, maxLines, true);
              lineNo = ret.lineNo;
              stopped = ret.stopped;
              segByte += rawSegBytes;
              off = segEnd;
            }
            carry = combined.slice(flushLimit);
            carryStartByte = segByte;
          } else {
            carry = combined;
          }

          globalByteOffset += res.bytesRead;
          slot = nextSlot;
        }
        if (stopped) await pendingRead.catch(() => {});
        const finalCarry = carry + decoder.end();
        if (!stopped && finalCarry.length > 0) {
          const ret = dispatchVctxBatchExact(finalCarry, carryStartByte, lineNo, pageSize, pageShift, maxLines, pemState, exactLineHandler, false);
          lineNo = ret.lineNo;
          stopped = ret.stopped;
        }
      } finally {
        await fh.close();
      }
    }
  }

  const logs = [];
  let logBytesUsed = 0;
  let logsTruncated = false;

  const checkpoints = [];
  let checkpointsTruncated = false;

  let nextReqId = 1;
  const pendingCalls = new Map();
  let nextTimerId = 1;
  const activeTimers = new Map();

  function cleanupTimers() {
    for (const t of activeTimers.values()) {
      try { clearTimeout(t); } catch {}
    }
    activeTimers.clear();
  }

  function pushLog(level, messageStr) {
    try {
      if (logs.length >= MAX_LOG_ENTRIES || logBytesUsed >= maxLogBytes) {
        logsTruncated = true;
        return;
      }
      const line = typeof messageStr === 'string' ? messageStr : String(messageStr ?? '');
      const remaining = Math.max(128, maxLogBytes - logBytesUsed);
      const clipped = truncateUtf8(line, Math.min(4096, remaining));
      if (clipped.truncated) logsTruncated = true;
      const entry = {
        level: typeof level === 'string' ? level : 'log',
        message: clipped.text,
        at: new Date().toISOString(),
      };
      logBytesUsed += Buffer.byteLength(entry.message, 'utf8') + 32;
      logs.push(entry);
    } catch {
      // Never throw host-realm errors back into VM sandbox
    }
  }

  function hostCheckpoint(labelStr, dataJson) {
    try {
      if (checkpoints.length >= maxCheckpoints) {
        checkpointsTruncated = true;
        return false;
      }
      const cleanLabel = (typeof labelStr === 'string' ? labelStr : '').trim().slice(0, 120) || `checkpoint_${checkpoints.length + 1}`;
      let parsedData = null;
      if (typeof dataJson === 'string' && dataJson.length > 0) {
        try { parsedData = JSON.parse(dataJson); } catch { parsedData = dataJson; }
      }
      let cleanData = sanitizeClone(parsedData);
      let truncated = false;
      let serialized = '';
      try {
        serialized = JSON.stringify(cleanData);
      } catch {
        cleanData = '[Unserializable]';
        serialized = JSON.stringify(cleanData);
      }
      if (Buffer.byteLength(serialized || '', 'utf8') > maxCheckpointBytes) {
        const clipped = truncateUtf8(serialized, maxCheckpointBytes - 64);
        cleanData = { _truncatedPreview: clipped.text, _originalBytes: Buffer.byteLength(serialized, 'utf8') };
        truncated = true;
      }
      const cp = {
        index: checkpoints.length + 1,
        label: cleanLabel,
        data: cleanData,
        truncated,
        at: new Date().toISOString(),
      };
      checkpoints.push(cp);
      parentPort.postMessage({ type: 'checkpoint', checkpoint: cp });
      return true;
    } catch {
      return false;
    }
  }

  function hostDispatchTool(toolName, argsJson, onResolve, onReject) {
    try {
      const id = nextReqId++;
      const safeName = typeof toolName === 'string' ? toolName : String(toolName ?? '');
      let safeArgs = {};
      if (typeof argsJson === 'string' && argsJson.length > 0) {
        try {
          const parsed = JSON.parse(argsJson);
          safeArgs = parsed && typeof parsed === 'object' ? sanitizeClone(parsed) : {};
        } catch (e) {
          try { onReject('Invalid tool arguments: ' + String(e?.message || e), 'INVALID_ARGS', safeName, null); } catch {}
          return;
        }
      }
      pendingCalls.set(id, { onResolve, onReject, toolName: safeName });
      parentPort.postMessage({
        type: 'tool_call',
        id,
        name: safeName,
        args: safeArgs,
      });
    } catch (e) {
      try { onReject('Tool dispatch failed: ' + String(e?.message || e), 'DISPATCH_ERROR', String(toolName || ''), null); } catch {}
    }
  }

  function hostSetTimeout(cb, safeMs) {
    try {
      const ms = (typeof safeMs === 'number' && Number.isFinite(safeMs))
        ? Math.max(0, Math.min(60_000, Math.floor(safeMs)))
        : 0;
      const id = nextTimerId++;
      const handle = setTimeout(() => {
        activeTimers.delete(id);
        try { cb(); } catch {}
      }, ms);
      activeTimers.set(id, handle);
      return id;
    } catch {
      return 0;
    }
  }

  function hostClearTimeout(safeId) {
    try {
      if (typeof safeId !== 'number' || !Number.isFinite(safeId)) return;
      const handle = activeTimers.get(safeId);
      if (handle !== undefined) {
        activeTimers.delete(safeId);
        try { clearTimeout(handle); } catch {}
      }
    } catch {
      // Never throw host-realm errors back into VM sandbox
    }
  }

  // Create clean vm context with codeGeneration strictly disabled
  const sandbox = Object.create(null);
  const context = vm.createContext(sandbox, {
    name: 'AgentSoul-PTC-Sandbox',
    codeGeneration: {
      strings: false,
      wasm: false,
    },
  });

  // Bootstrap all sandbox-visible globals INSIDE the vm context so every function's
  // .constructor is the vm's own locked Function (codeGeneration.strings = false).
  const bootstrapper = vm.runInContext(
    `(function bootstrap(hostBridge, allowedNamesJson) {
      'use strict';
      const allowedNames = JSON.parse(allowedNamesJson);

      class ToolCallError extends Error {
        constructor(message, code, toolName, details) {
          super(String(message || 'Tool call failed'));
          this.name = 'ToolCallError';
          this.code = String(code || 'TOOL_CALL_ERROR');
          this.toolName = toolName ? String(toolName) : '';
          this.details = details !== undefined ? details : null;
        }
      }

      class PtcAbortError extends Error {
        constructor(reason, partial) {
          super(String(reason || 'aborted'));
          this.name = 'PtcAbortError';
          this.__ptcAbort = true;
          this.reason = String(reason || 'aborted');
          this.partial = partial !== undefined ? partial : null;
        }
      }

      function vmToPlain(value, depth, seen) {
        if (value === null || value === undefined) return value;
        const t = typeof value;
        if (t === 'boolean' || t === 'string') return value;
        if (t === 'number') return Number.isFinite(value) ? value : String(value);
        if (t === 'bigint') return value.toString();
        if (t === 'symbol' || t === 'function') return '[' + t + ']';
        if (depth >= 12) return '[MaxDepth]';
        try {
          if (value instanceof Error) {
            return { name: String(value.name || 'Error'), message: String(value.message || '') };
          }
          if (value instanceof Date) {
            const ms = value.getTime();
            return Number.isFinite(ms) ? value.toISOString() : '[InvalidDate]';
          }
          if (value instanceof RegExp) return String(value);
          if (seen.has(value)) return '[Circular]';
          seen.add(value);
          if (Array.isArray(value)) {
            const arr = [];
            const len = Math.min(value.length, 2000);
            for (let i = 0; i < len; i++) {
              try { arr.push(vmToPlain(value[i], depth + 1, seen)); } catch { arr.push('[Unreadable]'); }
            }
            seen.delete(value);
            return arr;
          }
          const out = Object.create(null);
          let keys;
          try { keys = Object.keys(value); } catch { seen.delete(value); return '[Unreadable]'; }
          const len = Math.min(keys.length, 500);
          for (let i = 0; i < len; i++) {
            const k = keys[i];
            if (k === '__proto__' || k === 'constructor' || k === 'prototype') continue;
            try { out[k] = vmToPlain(value[k], depth + 1, seen); } catch { out[k] = '[Unreadable]'; }
          }
          seen.delete(value);
          return out;
        } catch {
          return '[Unreadable]';
        }
      }

      function vmSafeJson(value) {
        try {
          const s = JSON.stringify(vmToPlain(value, 0, new WeakSet()));
          return typeof s === 'string' ? s : 'null';
        } catch {
          return 'null';
        }
      }

      function vmSafeStr(value) {
        if (value === null || value === undefined) return '';
        const t = typeof value;
        if (t === 'string') return value;
        if (t === 'symbol') return '[symbol]';
        try { return String(value); } catch { return '[Unreadable]'; }
      }

      function makeToolInvoker(prop) {
        return Object.freeze(function invokeTool(args) {
          return new Promise((resolve, reject) => {
            const argsJson = args === undefined ? '{}' : vmSafeJson(args);
            hostBridge.callTool(
              prop,
              argsJson,
              (valueJson) => {
                try {
                  resolve(valueJson === undefined ? undefined : JSON.parse(valueJson));
                } catch (e) {
                  reject(new ToolCallError('Failed to decode tool response: ' + vmSafeStr(e && e.message || e), 'DECODE_ERROR', prop));
                }
              },
              (errMsg, errCode, toolName, detailsJson) => {
                let details = null;
                try { if (detailsJson) details = JSON.parse(detailsJson); } catch {}
                reject(new ToolCallError(errMsg, errCode, toolName || prop, details));
              }
            );
          });
        });
      }

      const rawTarget = Object.create(null);
      for (const n of allowedNames) {
        Object.defineProperty(rawTarget, n, {
          value: makeToolInvoker(n),
          enumerable: true,
          writable: false,
          configurable: false,
        });
      }
      Object.freeze(rawTarget);

      const tools = new Proxy(rawTarget, {
        get(target, prop) {
          if (typeof prop !== 'string') return undefined;
          if (prop === 'then' || prop === 'toJSON' || prop === 'constructor' || prop === '__proto__' || prop === 'prototype') {
            return undefined;
          }
          if (Object.prototype.hasOwnProperty.call(target, prop)) {
            return target[prop];
          }
          return makeToolInvoker(prop);
        },
        set() { throw new TypeError('tools is read-only'); },
        deleteProperty() { throw new TypeError('tools is read-only'); },
        defineProperty() { throw new TypeError('tools is read-only'); },
        setPrototypeOf() { throw new TypeError('tools is read-only'); },
      });

      function checkpoint(label, data) {
        const safeLabel = vmSafeStr(label);
        const dataJson = vmSafeJson(data === undefined ? null : data);
        return hostBridge.checkpoint(safeLabel, dataJson);
      }

      function abortRun(reason, partial) {
        throw new PtcAbortError(reason === undefined ? 'aborted' : vmSafeStr(reason), partial === undefined ? null : partial);
      }

      function vmFormatLogLine(args) {
        const parts = [];
        for (let i = 0; i < args.length; i++) {
          const item = args[i];
          if (typeof item === 'string') parts.push(item);
          else parts.push(vmSafeJson(item));
        }
        return parts.join(' ');
      }

      const safeConsole = Object.freeze({
        log: function(...a) { hostBridge.log('log', vmFormatLogLine(a)); },
        info: function(...a) { hostBridge.log('info', vmFormatLogLine(a)); },
        warn: function(...a) { hostBridge.log('warn', vmFormatLogLine(a)); },
        error: function(...a) { hostBridge.log('error', vmFormatLogLine(a)); },
        debug: function(...a) { hostBridge.log('debug', vmFormatLogLine(a)); },
      });

      function safeSetTimeout(fn, ms) {
        if (typeof fn !== 'function') {
          throw new TypeError('setTimeout requires a function callback');
        }
        // Coerce inside VM realm so Symbol/malicious valueOf throws VM-realm TypeError (never host realm)
        const numMs = ms === undefined ? 0 : Number(ms);
        const clampedMs = Number.isFinite(numMs) ? Math.max(0, Math.min(60000, Math.floor(numMs))) : 0;
        return hostBridge.setTimeout(fn, clampedMs);
      }

      function safeClearTimeout(id) {
        const numId = id === undefined ? NaN : Number(id);
        if (Number.isFinite(numId)) {
          hostBridge.clearTimeout(numId);
        }
      }

      if (hostBridge.vctxEnabled) {
        const padCorpusPage = (p) => {
          const s = String(p);
          return s.length >= 5 ? s : ('00000' + s).slice(-5);
        };
        function VctxLineMeta(corpusId, prefix, stopFn) {
          this.corpusId = corpusId;
          this._prefix = prefix;
          this.lineNo = 0;
          this.page = 1;
          this.byteOffset = 0;
          this.truncatedLine = false;
          this.stop = stopFn;
        }
        Object.defineProperty(VctxLineMeta.prototype, 'ptr', {
          enumerable: true,
          get() { return this._prefix + padCorpusPage(this.page); },
        });
        function scanLines(corpusId, reducer, initState, opts) {
          if (typeof corpusId !== 'string' || !corpusId) {
            return Promise.reject(new TypeError('corpus.scanLines requires a non-empty corpusId'));
          }
          if (typeof reducer !== 'function') {
            return Promise.reject(new TypeError('corpus.scanLines requires a pure function reducer'));
          }
          let state = initState;
          let stopped = false;
          const prefix = 'corpus:' + corpusId + '#p=';
          const meta = new VctxLineMeta(corpusId, prefix, () => { stopped = true; });
          const fastChunkHandler = function processAsciiChunk(text, baseByteOffset, startLineNo, pageSize, pageShift, maxLines, isTruncatedSegment) {
            let lineNo = startLineNo;
            let start = 0;
            const len = text.length;
            let rawByte = baseByteOffset;
            const hasCR = text.indexOf('\\r') >= 0;
            meta.truncatedLine = Boolean(isTruncatedSegment);
            while (start < len && !stopped) {
              const nl = text.indexOf('\\n', start);
              let end;
              let step;
              if (nl < 0) {
                end = (hasCR && len > start && text.charCodeAt(len - 1) === 13) ? (len - 1) : len;
                step = len - start;
              } else {
                end = (hasCR && nl > start && text.charCodeAt(nl - 1) === 13) ? (nl - 1) : nl;
                step = (nl - start) + 1;
              }
              lineNo += 1;
              meta.lineNo = lineNo;
              meta.byteOffset = rawByte;
              meta.page = (pageShift > 0 && rawByte < 2147483648 ? (rawByte >> pageShift) : Math.floor(rawByte / pageSize)) + 1;
              state = reducer(state, text.slice(start, end), meta);
              rawByte += step;
              start += step;
              if (lineNo >= maxLines) {
                stopped = true;
                break;
              }
            }
            return { lineNo, stopped };
          };
          const exactLineHandler = function processExactLine(safeLine, rawByteOffset, nextLineNo, pageSize, pageShift, maxLines, isTruncatedSegment) {
            if (stopped) return { lineNo: nextLineNo - 1, stopped: true };
            meta.lineNo = nextLineNo;
            meta.byteOffset = rawByteOffset;
            meta.page = (pageShift > 0 && rawByteOffset < 2147483648 ? (rawByteOffset >> pageShift) : Math.floor(rawByteOffset / pageSize)) + 1;
            meta.truncatedLine = Boolean(isTruncatedSegment);
            state = reducer(state, safeLine, meta);
            if (nextLineNo >= maxLines) stopped = true;
            return { lineNo: nextLineNo, stopped };
          };
          return new Promise((resolve, reject) => {
            hostBridge.vctxScan(
              corpusId,
              fastChunkHandler,
              exactLineHandler,
              opts ? vmSafeJson(opts) : '{}',
              () => {
                try {
                  resolve(hostBridge.vctxClone(state));
                } catch (e) {
                  const err = new Error(vmSafeStr(e && e.message || e));
                  if (e && e.code) err.code = vmSafeStr(e.code);
                  reject(err);
                }
              },
              (errMsg, errCode) => {
                const err = new Error(vmSafeStr(errMsg || 'corpus.scanLines failed'));
                if (errCode) err.code = vmSafeStr(errCode);
                reject(err);
              }
            );
          });
        }
        Object.defineProperty(globalThis, 'corpus', {
          value: Object.freeze({ scanLines: Object.freeze(scanLines) }),
          enumerable: true,
          writable: false,
          configurable: false,
        });
      }

      Object.defineProperties(globalThis, {
        tools: { value: tools, enumerable: true, writable: false, configurable: false },
        checkpoint: { value: Object.freeze(checkpoint), enumerable: true, writable: false, configurable: false },
        abortRun: { value: Object.freeze(abortRun), enumerable: true, writable: false, configurable: false },
        ToolCallError: { value: ToolCallError, enumerable: true, writable: false, configurable: false },
        console: { value: safeConsole, enumerable: true, writable: false, configurable: false },
        setTimeout: { value: Object.freeze(safeSetTimeout), enumerable: true, writable: false, configurable: false },
        clearTimeout: { value: Object.freeze(safeClearTimeout), enumerable: true, writable: false, configurable: false },
      });
    })`,
    context
  );

  vmObjectProtoRef = vm.runInContext('Object.prototype', context);
  const vmJsonParse = hasVctx ? vm.runInContext('JSON.parse', context) : null;
  bootstrapper(
    {
      callTool: hostDispatchTool,
      checkpoint: hostCheckpoint,
      log: pushLog,
      setTimeout: hostSetTimeout,
      clearTimeout: hostClearTimeout,
      vctxEnabled: hasVctx,
      vctxScan: hasVctx
        ? function vctxScanBridge(corpusId, fastChunkHandler, exactLineHandler, optsJson, onDone, onError) {
            let opts = {};
            try { opts = optsJson ? JSON.parse(optsJson) : {}; } catch {}
            hostVctxStreamScan(corpusId, fastChunkHandler, exactLineHandler, opts)
              .then(() => onDone())
              .catch((err) => onError(String((err && err.message) || err), err && err.code ? String(err.code) : 'VCTX_SANDBOX_ERROR'));
          }
        : null,
      vctxClone: hasVctx
        ? function vctxCloneBridge(rawState) {
            const materialized = materializeStrictJsonValue(rawState, 0, new WeakSet(), '$');
            return vmJsonParse(JSON.stringify(materialized));
          }
        : null,
    },
    JSON.stringify(allowedNames)
  );

  // Handle RPC tool responses from host
  parentPort.on('message', (msg) => {
    if (!msg || typeof msg !== 'object') return;
    if (msg.type === 'tool_result') {
      const pending = pendingCalls.get(msg.id);
      if (!pending) return;
      pendingCalls.delete(msg.id);
      if (msg.ok) {
        try {
          const valueJson = msg.value === undefined ? undefined : JSON.stringify(msg.value);
          pending.onResolve(valueJson);
        } catch (e) {
          pending.onReject('Failed to serialize tool response: ' + String(e?.message || e), 'ENCODE_ERROR', pending.toolName, null);
        }
      } else {
        let detailsJson = null;
        try { if (msg.details !== undefined) detailsJson = JSON.stringify(msg.details); } catch {}
        pending.onReject(msg.error || 'Tool call failed', msg.code || 'TOOL_ERROR', pending.toolName, detailsJson);
      }
    }
  });

  // Compile & execute wrapped async function
  const wrappedSource = String(cfg.wrappedCode || '') + '\n;__soul_ptc__();';
  let execPromise;
  try {
    const script = new vm.Script(wrappedSource, {
      filename: 'ptc-script.ts',
      lineOffset: -1,
    });
    execPromise = Promise.resolve(script.runInContext(context));
  } catch (compileErr) {
    cleanupTimers();
    parentPort.postMessage({
      type: 'done',
      status: 'error',
      error: {
        name: String(compileErr?.name || 'SyntaxError'),
        message: String(compileErr?.message || compileErr),
        code: 'PTC_COMPILE_ERROR',
      },
      result: null,
      checkpoints,
      checkpointsTruncated,
      logs,
      logsTruncated,
    });
    return;
  }

  execPromise.then(
    (rawResult) => {
      cleanupTimers();
      if (vctxUsedCorpusId || vctxStrictOutput) {
        try {
          const normalized = rawResult === undefined ? null : rawResult;
          const materialized = materializeStrictJsonValue(normalized, 0, new WeakSet(), '$');
          parentPort.postMessage({
            type: 'done',
            status: 'ok',
            result: materialized,
            vctxUsedCorpusId,
            checkpoints,
            checkpointsTruncated,
            logs,
            logsTruncated,
          });
        } catch (strictErr) {
          parentPort.postMessage({
            type: 'done',
            status: 'error',
            vctxUsedCorpusId,
            error: {
              name: String((strictErr && strictErr.name) || 'Error'),
              message: String((strictErr && strictErr.message) || strictErr),
              code: String((strictErr && strictErr.code) || 'VCTX_NON_JSON_VALUE'),
            },
            result: null,
            checkpoints,
            checkpointsTruncated,
            logs,
            logsTruncated,
          });
        }
        return;
      }
      parentPort.postMessage({
        type: 'done',
        status: 'ok',
        result: sanitizeClone(rawResult === undefined ? null : rawResult),
        checkpoints,
        checkpointsTruncated,
        logs,
        logsTruncated,
      });
    },
    (err) => {
      cleanupTimers();
      if (err && err.__ptcAbort === true) {
        parentPort.postMessage({
          type: 'done',
          status: 'aborted',
          reason: String(err.reason || 'aborted'),
          result: sanitizeClone(err.partial === undefined ? null : err.partial),
          checkpoints,
          checkpointsTruncated,
          logs,
          logsTruncated,
        });
        return;
      }
      parentPort.postMessage({
        type: 'done',
        status: 'error',
        error: {
          name: String(err?.name || 'Error'),
          message: String(err?.message || err),
          code: String(err?.code || 'PTC_RUNTIME_ERROR'),
          ...(err?.toolName ? { toolName: String(err.toolName) } : {}),
        },
        result: null,
        checkpoints,
        checkpointsTruncated,
        logs,
        logsTruncated,
      });
    }
  );
}

runExecution(workerData || {});
