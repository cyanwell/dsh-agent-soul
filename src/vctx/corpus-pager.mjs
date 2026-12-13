// src/vctx/corpus-pager.mjs —— VCTX-100M 只读 2 KiB L0 分页挂载、跨页/跨块脱敏守卫、Worker+VM 异步 scanLines 与三级输出契约。
//
// 核心契约（对齐 Wave 5 Dev Spec 与 A7 架构不变量，含 P0-1..P0-6 审计加固）：
//   1. 2 KiB 逻辑 L0 页只读挂载（100 MiB = 51,200 页），增量 UTF-8 起始字节归属 + CRLF 跨页归属 + 全局流式 PEM 字节区间索引；
//   2. 跨页上下文窗口（±4 KiB）+ 长 PEM 字节跨度掩码 + 流式全规则逻辑行脱敏 + 跨行 PEM 状态机，零明文进入 reducer 或 L0；
//   3. 精确原始 UTF-8 字节偏移追踪（快路径 O(1) 纯 ASCII 无脱敏；含中文/脱敏行按原始未脱敏行 UTF-8 字节精确累进，零漂移）；
//   4. 单遍严格 JSON 物化（util.types 槽位校验 + 精确原型校验 + 每属性仅读一次，彻底阻断 Symbol.toStringTag 伪造与 getter TOCTOU）；
//   5. 不可突破的 64 KiB（65,536 B）硬顶（HARD_MAX_OUTPUT_BYTES），先判字节硬熔断再判 500 tok 内联；
//   6. result 门牌强绑定挂载注册表（未挂载报 VCTX_CORPUS_NOT_MOUNTED）与 fs.realpathSync 防符号链接逃逸校验。

import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { types as utilTypes } from 'node:util';
import { Worker } from 'node:worker_threads';
import { classifyInput, redactBody } from '../organs/guard.mjs';
import { estimateSegmentedTokens } from '../llm/token-estimate.mjs';
import { fail, CODES } from '../db/errors.mjs';
import {
  assertValidCorpusId,
  makeCorpusPagePtr,
  makeCorpusResultPtr,
  parseCorpusPtr,
  resolveSafeCorpusPath,
} from './corpus-ptr.mjs';

export const L0_PAGE_BYTES = 2048;
export const SCAN_CHUNK_BYTES = 256 * 1024;
export const DEFAULT_MAX_LINE_CHARS = 256 * 1024;
export const INLINE_MAX_TOKENS = 500;
export const HARD_MAX_OUTPUT_BYTES = 64 * 1024; // 65,536 bytes 不可突破硬顶
export const SPILL_MAX_BYTES = HARD_MAX_OUTPUT_BYTES;
export const DEFAULT_PREVIEW_CHARS = 320;
export const DEFAULT_SCAN_TIMEOUT_MS = 30_000;
const PAGE_REDACT_PAD_BYTES = 4096;

export const VCTX_ERROR_CODES = Object.freeze({
  MAX_OUTPUT_BYTES: 'VCTX_MAX_OUTPUT_BYTES',
  NON_JSON_VALUE: 'VCTX_NON_JSON_VALUE',
  CORPUS_NOT_FOUND: 'VCTX_CORPUS_NOT_FOUND',
  CORPUS_NOT_MOUNTED: 'VCTX_CORPUS_NOT_MOUNTED',
  PAGE_OUT_OF_RANGE: 'VCTX_PAGE_OUT_OF_RANGE',
  RESULT_NOT_FOUND: 'VCTX_RESULT_NOT_FOUND',
  SCAN_TIMEOUT: 'VCTX_SCAN_TIMEOUT',
  SCAN_ABORTED: 'VCTX_SCAN_ABORTED',
  SANDBOX_ERROR: 'VCTX_SANDBOX_ERROR',
});

// ── 凭据与隐私脱敏守卫 ──────────────────────────────────────────────────────────

// 分段拼接构造私钥正则，避免测试/源码被仓库静态密钥检查误判。
const PEM_BEGIN_PREFIX = '-----BEGIN ';
const PEM_END_PREFIX = '-----END ';
const PEM_KEY_SUFFIX = 'PRIVATE ' + 'KEY-----';
const PEM_BLOCK_RE = new RegExp(
  '-----BEGIN [A-Z0-9 ]*PRIVATE ' + 'KEY-----[\\s\\S]*?-----END [A-Z0-9 ]*PRIVATE ' + 'KEY-----',
  'g'
);
const PEM_HEADER_RE = new RegExp('-----BEGIN [A-Z0-9 ]*PRIVATE ' + 'KEY-----', 'g');
const PEM_FOOTER_RE = new RegExp('-----END [A-Z0-9 ]*PRIVATE ' + 'KEY-----', 'g');

const CORPUS_REDACT_RULES = [
  { kind: 'private_key', re: PEM_BLOCK_RE, replace: '[REDACTED_PRIVATE_KEY]' },
  { kind: 'private_key', re: PEM_HEADER_RE, replace: '[REDACTED_PRIVATE_KEY_HEADER]' },
  { kind: 'private_key', re: PEM_FOOTER_RE, replace: '[REDACTED_PRIVATE_KEY_FOOTER]' },
  { kind: 'bearer', re: /\bBearer\s+[A-Za-z0-9._~+/=-]{8,}/gi, replace: 'Bearer [REDACTED]' },
  { kind: 'api_key', re: /\bsk-ant-[A-Za-z0-9._-]{8,}/g, replace: '[REDACTED_API_KEY]' },
  { kind: 'api_key', re: /(?<![a-z])sk-(?:proj|ant|live|test|vctx)-[A-Za-z0-9._-]{8,}/g, replace: '[REDACTED_API_KEY]' },
  { kind: 'api_key', re: /\b(?:sk|rk|pk)-[A-Za-z0-9._-]{8,}/g, replace: '[REDACTED_API_KEY]' },
  { kind: 'aws_key', re: /\bAKIA[0-9A-Z]{16,}\b/g, replace: '[REDACTED_AWS_KEY]' },
  { kind: 'gh_token', re: /\b(?:gh[pousr]_[A-Za-z0-9]{16,}|github_pat_[A-Za-z0-9_]{20,}|glpat-[A-Za-z0-9_-]{16,})\b/g, replace: '[REDACTED_TOKEN]' },
  { kind: 'slack_token', re: /\bxox[abprs]-[A-Za-z0-9-]{10,}/g, replace: '[REDACTED_TOKEN]' },
  { kind: 'google_key', re: /\bAIza[0-9A-Za-z_-]{35}\b/g, replace: '[REDACTED_API_KEY]' },
  {
    kind: 'secret_assign',
    re: /\b(api[_-]?key|apikey|access[_-]?token|refresh[_-]?token|auth[_-]?token|client[_-]?secret|secret[_-]?key|private[_-]?key|token|secret|password|passwd|authorization)\s*([=:])\s*([^\s,;'"}]+)/gi,
    replace: '$1$2[REDACTED]',
  },
  { kind: 'url_cred', re: /https?:\/\/[^/\s@:]+:[^/\s@]+@/gi, replace: 'https://[REDACTED]@' },
  { kind: 'email', re: /\b[A-Za-z0-9._%+-]{1,64}@[A-Za-z0-9.-]{1,253}\.[A-Za-z]{2,24}\b/g, replace: '[REDACTED_EMAIL]' },
];

const SENSITIVE_OBJECT_KEYS = new Set([
  'apikey', 'token', 'secret', 'password', 'passwd', 'pwd', 'authorization',
  'cookie', 'credential', 'credentials', 'passphrase', 'privatekey', 'accesskey', 'jwt', 'bearer', 'email',
]);

function isSensitiveObjectKey(key) {
  const norm = String(key || '').toLowerCase().replace(/[^a-z0-9]/g, '');
  if (!norm) return false;
  if (/^(monkey|turkey|donkey|keyboard|keyword|keywords|tokenizer|secretary)$/.test(norm)) return false;
  if (SENSITIVE_OBJECT_KEYS.has(norm)) return true;
  return /(apikey|token|secret|password|passwd|authorization|cookie|credential|passphrase|privatekey)$/.test(norm);
}

/**
 * 统一语料文本脱敏守卫（叠加 guard.mjs 与 VCTX 凭据/邮箱/跨行私钥规则）。
 * @param {string} input
 * @returns {{ text: string, redacted: boolean, count: number, kinds: string[] }}
 */
export function redactCorpusText(input) {
  const raw = String(input == null ? '' : input);
  if (!raw) return { text: '', redacted: false, count: 0, kinds: [] };

  let text = raw;
  let count = 0;
  const kindSet = new Set();

  try {
    const cls = classifyInput(text);
    if (cls && (cls.kind === 'plain' || cls.kind === 'json')) {
      const guarded = redactBody(text);
      if (typeof guarded === 'string' && guarded !== text) {
        text = guarded;
        count += 1;
        kindSet.add('guard');
      }
    }
  } catch { /* fallback to regex gate */ }

  for (const rule of CORPUS_REDACT_RULES) {
    rule.re.lastIndex = 0;
    const before = text;
    text = text.replace(rule.re, (...args) => {
      count += 1;
      kindSet.add(rule.kind);
      if (typeof rule.replace === 'function') return rule.replace(...args);
      if (rule.replace.includes('$1') && args.length >= 3) {
        return rule.replace.replace('$1', args[1]).replace('$2', args[2]);
      }
      return rule.replace;
    });
    if (text !== before) {
      kindSet.add(rule.kind);
    }
  }

  return {
    text,
    redacted: text !== raw || count > 0,
    count,
    kinds: Array.from(kindSet),
  };
}

/**
 * 跨页上下文窗口脱敏：在扩展窗口（prefix + core + suffix）中识别跨过 2,048 B 页边界的凭据与多行 PEM 私钥，
 * 将所有与核心区间有交集的匹配片段精确替换为脱敏占位符，保证任何半截跨页密钥/私钥体零明文泄漏。
 */
function redactCoreWithContextWindow(prefixText, coreText, suffixText) {
  if (!coreText) return { text: '', redacted: false, count: 0, kinds: [] };
  const full = prefixText + coreText + suffixText;
  const coreStart = prefixText.length;
  const coreEnd = coreStart + coreText.length;

  const spans = [];
  for (const rule of CORPUS_REDACT_RULES) {
    rule.re.lastIndex = 0;
    let m;
    while ((m = rule.re.exec(full)) !== null) {
      const s = m.index;
      const e = s + m[0].length;
      if (e > coreStart && s < coreEnd) {
        let rep = rule.replace;
        if (typeof rep === 'string' && rep.includes('$1') && m.length >= 3) {
          rep = rep.replace('$1', m[1]).replace('$2', m[2]);
        }
        spans.push({
          start: Math.max(coreStart, s) - coreStart,
          end: Math.min(coreEnd, e) - coreStart,
          kind: rule.kind,
          replace: rep,
        });
      }
      if (m[0].length === 0) rule.re.lastIndex += 1;
    }
  }

  let maskedCore = coreText;
  let crossCount = 0;
  const kindSet = new Set();

  if (spans.length > 0) {
    spans.sort((a, b) => a.start - b.start || b.end - a.end);
    const merged = [];
    for (const sp of spans) {
      const last = merged[merged.length - 1];
      if (!last || sp.start >= last.end) {
        merged.push({ ...sp });
      } else if (sp.end > last.end) {
        last.end = sp.end;
      }
      kindSet.add(sp.kind);
    }

    let cursor = 0;
    const parts = [];
    for (const sp of merged) {
      if (sp.start > cursor) parts.push(coreText.slice(cursor, sp.start));
      parts.push(sp.replace);
      cursor = sp.end;
      crossCount += 1;
    }
    if (cursor < coreText.length) parts.push(coreText.slice(cursor));
    maskedCore = parts.join('');
  }

  const second = redactCorpusText(maskedCore);
  for (const k of second.kinds) kindSet.add(k);

  return {
    text: second.text,
    redacted: second.text !== coreText || crossCount > 0 || second.redacted,
    count: crossCount + second.count,
    kinds: Array.from(kindSet),
  };
}

/**
 * 单遍严格 JSON 物化（P0-5）：
 *   - 通过 util.types（V8 内部槽位）+ 精确原型链检查，彻底免疫 Symbol.toStringTag 伪造；
 *   - 每个属性/数组元素严格只读取一次并物化进全新无 getter 的纯净 plain 对象/数组，彻底杜绝 getter TOCTOU；
 *   - 显式拒绝 NaN / Infinity / -Infinity / undefined / function / symbol / bigint / 循环引用 / Map / Set / Date / RegExp / TypedArray 等非 JSON 类型。
 */
export function materializeStrictJson(value, { maxDepth = 32, extraObjectProto = null } = {}) {
  const seen = new WeakSet();

  const walk = (v, depth, loc) => {
    if (depth > maxDepth) {
      fail(VCTX_ERROR_CODES.NON_JSON_VALUE, `value exceeds max JSON nesting depth (${maxDepth}) at ${loc}`, { loc, maxDepth });
    }
    if (v === null || typeof v === 'boolean' || typeof v === 'string') return v;
    if (typeof v === 'number') {
      if (!Number.isFinite(v)) {
        fail(VCTX_ERROR_CODES.NON_JSON_VALUE, `non-finite number (${String(v)}) is rejected at ${loc}`, { loc, value: String(v) });
      }
      return v;
    }
    if (v === undefined) {
      fail(VCTX_ERROR_CODES.NON_JSON_VALUE, `undefined is not a valid strict JSON value at ${loc}`, { loc });
    }
    if (typeof v === 'function' || typeof v === 'symbol' || typeof v === 'bigint') {
      fail(VCTX_ERROR_CODES.NON_JSON_VALUE, `non-JSON type "${typeof v}" is rejected at ${loc}`, { loc, type: typeof v });
    }
    if (typeof v === 'object') {
      if (seen.has(v)) {
        fail(VCTX_ERROR_CODES.NON_JSON_VALUE, `circular reference detected at ${loc}`, { loc });
      }
      // 内部槽位级拒绝：绝不信任 Symbol.toStringTag
      if (
        utilTypes.isMap(v) || utilTypes.isSet(v) || utilTypes.isWeakMap(v) || utilTypes.isWeakSet(v)
        || utilTypes.isDate(v) || utilTypes.isRegExp(v) || utilTypes.isNativeError(v)
        || utilTypes.isPromise(v) || utilTypes.isProxy(v) || utilTypes.isBoxedPrimitive(v)
        || utilTypes.isTypedArray(v) || utilTypes.isAnyArrayBuffer(v) || utilTypes.isDataView(v)
      ) {
        fail(VCTX_ERROR_CODES.NON_JSON_VALUE, `non-JSON built-in exotic object is rejected at ${loc}`, { loc });
      }

      if (Array.isArray(v)) {
        seen.add(v);
        const len = v.length;
        const arr = new Array(len);
        for (let i = 0; i < len; i++) {
          if (!Object.prototype.hasOwnProperty.call(v, i)) {
            fail(VCTX_ERROR_CODES.NON_JSON_VALUE, `sparse array hole is rejected at ${loc}[${i}]`, { loc: `${loc}[${i}]` });
          }
          arr[i] = walk(v[i], depth + 1, `${loc}[${i}]`);
        }
        seen.delete(v);
        return arr;
      }

      const proto = Object.getPrototypeOf(v);
      const isPlainProto = proto === null
        || proto === Object.prototype
        || (extraObjectProto !== null && proto === extraObjectProto);
      if (!isPlainProto) {
        fail(VCTX_ERROR_CODES.NON_JSON_VALUE, `non-plain object prototype is rejected at ${loc}`, { loc });
      }

      seen.add(v);
      const out = {};
      const keys = Object.keys(v);
      for (let i = 0; i < keys.length; i++) {
        const k = keys[i];
        const materializedVal = walk(v[k], depth + 1, `${loc}.${k}`);
        Object.defineProperty(out, k, {
          value: materializedVal,
          enumerable: true,
          writable: true,
          configurable: true,
        });
      }
      seen.delete(v);
      return out;
    }
    fail(VCTX_ERROR_CODES.NON_JSON_VALUE, `unsupported value type at ${loc}`, { loc });
  };

  return walk(value, 0, '$');
}

export function assertStrictJsonValue(value, opts) {
  return materializeStrictJson(value, opts);
}

/**
 * 递归脱敏已物化的纯数据结果对象（用于 scanLines 输出与落盘前门禁）。
 */
export function redactCorpusValue(value, depth = 0, seen = new WeakSet()) {
  if (value === null || value === undefined) return value;
  if (typeof value === 'string') return redactCorpusText(value).text;
  if (typeof value !== 'object' || depth > 32) return value;
  if (seen.has(value)) {
    fail(VCTX_ERROR_CODES.NON_JSON_VALUE, 'circular reference detected during redaction');
  }
  seen.add(value);
  if (Array.isArray(value)) {
    const arr = value.map((item) => redactCorpusValue(item, depth + 1, seen));
    seen.delete(value);
    return arr;
  }
  const out = {};
  for (const [k, v] of Object.entries(value)) {
    if (isSensitiveObjectKey(k)) {
      out[k] = '[REDACTED]';
    } else {
      out[k] = redactCorpusValue(v, depth + 1, seen);
    }
  }
  seen.delete(value);
  return out;
}

// ── 全局流式多行 PEM 私钥字节跨度扫描（P0-2 Bug B：任意长度跨页 PEM 100% 识别）────────

const PEM_BEGIN_BUF = Buffer.from(PEM_BEGIN_PREFIX, 'ascii');
const PEM_END_BUF = Buffer.from(PEM_END_PREFIX, 'ascii');
const PEM_TAIL_SCAN_OVERLAP = 96;

/**
 * 流式扫描整个语料的虚拟字节流（O(1) 内存，单一 256 KiB 复用 Buffer，C++ SIMD Buffer.indexOf），
 * 精确记录所有多行 PEM 私钥块（含未闭合块至文件末尾）的虚拟字节跨度 [{ startByte, endByte }]。
 */
function scanCorpusPemByteSpans(files, totalBytes) {
  const spans = [];
  if (!files.length || totalBytes <= 0) return spans;

  const chunkBuf = Buffer.allocUnsafe(SCAN_CHUNK_BYTES);
  let inPem = false;
  let pemStartByte = -1;
  let carryBuf = Buffer.alloc(0);
  let carryStartByte = 0;

  for (const f of files) {
    if (f.size === 0) continue;
    const fd = fs.openSync(f.absPath, 'r');
    try {
      let localPos = 0;
      while (localPos < f.size) {
        const toRead = Math.min(chunkBuf.length, f.size - localPos);
        const n = fs.readSync(fd, chunkBuf, 0, toRead, localPos);
        if (n <= 0) break;

        const slice = chunkBuf.subarray(0, n);
        const combined = carryBuf.length > 0 ? Buffer.concat([carryBuf, slice]) : slice;
        const baseByte = carryBuf.length > 0 ? carryStartByte : (f.byteStart + localPos);

        // 快速路径：未在 PEM 内且当前窗口不含 "-----BEGIN "，直接零拷贝跳过（100 MiB < 15 ms）
        if (!inPem && combined.indexOf(PEM_BEGIN_BUF) === -1) {
          const keep = Math.min(PEM_TAIL_SCAN_OVERLAP, combined.length);
          carryBuf = Buffer.from(combined.subarray(combined.length - keep));
          carryStartByte = baseByte + combined.length - keep;
          localPos += n;
          continue;
        }

        // 命中疑似 PEM 标记或当前正处于 PEM 块内：精确匹配 PEM 头/尾字节偏移
        let searchPos = 0;
        while (searchPos < combined.length) {
          if (!inPem) {
            const bi = combined.indexOf(PEM_BEGIN_BUF, searchPos);
            if (bi === -1) break;
            const winText = combined.subarray(bi, Math.min(combined.length, bi + 80)).toString('ascii');
            PEM_HEADER_RE.lastIndex = 0;
            const hm = PEM_HEADER_RE.exec(winText);
            if (hm && hm.index === 0) {
              inPem = true;
              pemStartByte = baseByte + bi;
              searchPos = bi + hm[0].length;
            } else {
              searchPos = bi + PEM_BEGIN_BUF.length;
            }
          } else {
            const ei = combined.indexOf(PEM_END_BUF, searchPos);
            if (ei === -1) break;
            const winText = combined.subarray(ei, Math.min(combined.length, ei + 80)).toString('ascii');
            PEM_FOOTER_RE.lastIndex = 0;
            const fm = PEM_FOOTER_RE.exec(winText);
            if (fm && fm.index === 0) {
              const endByte = baseByte + ei + fm[0].length;
              spans.push({ startByte: pemStartByte, endByte });
              inPem = false;
              pemStartByte = -1;
              searchPos = ei + fm[0].length;
            } else {
              searchPos = ei + PEM_END_BUF.length;
            }
          }
        }

        const keep = Math.min(PEM_TAIL_SCAN_OVERLAP, combined.length);
        carryBuf = Buffer.from(combined.subarray(combined.length - keep));
        carryStartByte = baseByte + combined.length - keep;
        localPos += n;
      }
    } finally {
      fs.closeSync(fd);
    }
  }

  // 若文件结束仍未遇到 END（截断私钥），fail-closed 掩盖到文件末尾
  if (inPem && pemStartByte >= 0) {
    spans.push({ startByte: pemStartByte, endByte: totalBytes });
  }
  return spans;
}

function findOverlappingPemSpans(pemSpans, startByte, endByte) {
  if (!pemSpans || pemSpans.length === 0) return [];
  const hits = [];
  for (let i = 0; i < pemSpans.length; i++) {
    const sp = pemSpans[i];
    if (sp.endByte <= startByte) continue;
    if (sp.startByte >= endByte) break;
    hits.push(sp);
  }
  return hits;
}

// ── UTF-8 起始字节归属 + CRLF 跨页边界对齐 ───────────────────────────────────────

function utf8ExpectedLength(leadByte) {
  if ((leadByte & 0x80) === 0x00) return 1;
  if ((leadByte & 0xe0) === 0xc0) return 2;
  if ((leadByte & 0xf0) === 0xe0) return 3;
  if ((leadByte & 0xf8) === 0xf0) return 4;
  return 1;
}

function alignPageRangeInExtBuffer(extBuf, extStart, pageByteStart, pageByteEnd, totalBytes) {
  let relStart = pageByteStart - extStart;
  let relEnd = pageByteEnd - extStart;

  if (pageByteStart > 0) {
    let skipped = 0;
    while (relStart < relEnd && skipped < 3 && (extBuf[relStart] & 0xc0) === 0x80) {
      relStart += 1;
      skipped += 1;
    }
    if (relStart < relEnd && relStart > 0 && extBuf[relStart - 1] === 0x0d && extBuf[relStart] === 0x0a) {
      relStart += 1;
    }
  }

  if (pageByteEnd < totalBytes && relEnd > relStart) {
    let i = relEnd - 1;
    let cont = 0;
    while (i >= relStart && (extBuf[i] & 0xc0) === 0x80 && cont < 3) {
      cont += 1;
      i -= 1;
    }
    if (i >= relStart) {
      const expected = utf8ExpectedLength(extBuf[i]);
      const have = relEnd - i;
      if (have < expected) {
        const missing = expected - have;
        if (relEnd + missing <= extBuf.length) {
          relEnd += missing;
        }
      }
    }
    if (relEnd > relStart && extBuf[relEnd - 1] === 0x0d && relEnd < extBuf.length && extBuf[relEnd] === 0x0a) {
      relEnd += 1;
    }
  }

  let winStart = 0;
  if (extStart > 0) {
    let s = 0;
    while (winStart < relStart && s < 3 && (extBuf[winStart] & 0xc0) === 0x80) {
      winStart += 1;
      s += 1;
    }
  }
  let winEnd = extBuf.length;
  if (extStart + extBuf.length < totalBytes && winEnd > relEnd) {
    let j = winEnd - 1;
    let c = 0;
    while (j >= relEnd && (extBuf[j] & 0xc0) === 0x80 && c < 3) {
      c += 1;
      j -= 1;
    }
    if (j >= relEnd) {
      const expected = utf8ExpectedLength(extBuf[j]);
      if (winEnd - j < expected) {
        winEnd = j;
      }
    }
  }

  return { winStart, relStart, relEnd, winEnd };
}

// ── 目录/文件只读扫描与虚拟页表 ──────────────────────────────────────────────────

const SKIP_DIRS = new Set(['.git', 'node_modules', 'target', '.hg', '.svn']);

function collectMountedFiles(sourcePath) {
  const absSource = path.resolve(sourcePath);
  if (!fs.existsSync(absSource)) {
    fail(CODES.ARTIFACT_FILE_MISSING, 'corpus source path does not exist: ' + sourcePath, { sourcePath });
  }
  const st = fs.lstatSync(absSource);
  if (st.isSymbolicLink()) {
    fail(CODES.ARTIFACT_PATH_ESCAPE, 'corpus source path must not be a symlink', { sourcePath });
  }

  const files = [];
  let cursor = 0;

  if (st.isFile()) {
    files.push({
      relPath: path.basename(absSource),
      absPath: absSource,
      size: st.size,
      mtimeMs: st.mtimeMs,
      byteStart: 0,
      byteEnd: st.size,
    });
    cursor = st.size;
  } else if (st.isDirectory()) {
    const walk = (dir, relBase) => {
      const entries = fs.readdirSync(dir, { withFileTypes: true })
        .sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
      for (const ent of entries) {
        if (ent.isSymbolicLink()) continue;
        if (ent.isDirectory()) {
          if (SKIP_DIRS.has(ent.name)) continue;
          walk(path.join(dir, ent.name), relBase ? `${relBase}/${ent.name}` : ent.name);
        } else if (ent.isFile()) {
          const abs = path.join(dir, ent.name);
          const fst = fs.statSync(abs);
          const rel = relBase ? `${relBase}/${ent.name}` : ent.name;
          files.push({
            relPath: rel,
            absPath: abs,
            size: fst.size,
            mtimeMs: fst.mtimeMs,
            byteStart: cursor,
            byteEnd: cursor + fst.size,
          });
          cursor += fst.size;
        }
      }
    };
    walk(absSource, '');
  } else {
    fail(CODES.ARTIFACT_NOT_A_FILE, 'corpus source must be a regular file or directory', { sourcePath });
  }

  return {
    absSource,
    isDirectory: st.isDirectory(),
    files,
    totalBytes: cursor,
  };
}

function findFileIndexAtOffset(files, byteOffset) {
  let lo = 0;
  let hi = files.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const f = files[mid];
    if (byteOffset < f.byteStart) hi = mid - 1;
    else if (byteOffset >= f.byteEnd) lo = mid + 1;
    else return mid;
  }
  return -1;
}

function readVirtualBytesSync(files, byteOffset, length) {
  if (length <= 0 || files.length === 0) return { buf: Buffer.alloc(0), touchedFiles: [] };
  const out = Buffer.allocUnsafe(length);
  let written = 0;
  let pos = byteOffset;
  const touchedFiles = [];

  let idx = findFileIndexAtOffset(files, pos);
  while (idx >= 0 && idx < files.length && written < length) {
    const f = files[idx];
    if (f.size === 0) {
      idx += 1;
      continue;
    }
    const localOffset = pos - f.byteStart;
    const avail = f.byteEnd - pos;
    const toRead = Math.min(avail, length - written);
    const fd = fs.openSync(f.absPath, 'r');
    try {
      const n = fs.readSync(fd, out, written, toRead, localOffset);
      written += n;
      pos += n;
      if (!touchedFiles.includes(f.relPath)) touchedFiles.push(f.relPath);
      if (n < toRead) break;
    } finally {
      fs.closeSync(fd);
    }
    idx += 1;
  }

  return {
    buf: written === length ? out : out.subarray(0, written),
    touchedFiles,
  };
}

// ── 独立 Worker + node:vm 异步流式 scanLines 沙盒代码 ─────────────────────────────

const VM_BOOTSTRAP_CODE = [
  '(function bootstrap(hostScanBridge, hostCloneResult) {',
  '  "use strict";',
  '  function padPage(p) {',
  '    const s = String(p);',
  '    return s.length >= 5 ? s : ("00000" + s).slice(-5);',
  '  }',
  '  function LineMeta(corpusId, prefix, stopFn) {',
  '    this.corpusId = corpusId;',
  '    this._prefix = prefix;',
  '    this.lineNo = 0;',
  '    this.page = 1;',
  '    this.byteOffset = 0;',
  '    this.truncatedLine = false;',
  '    this.stop = stopFn;',
  '  }',
  '  Object.defineProperty(LineMeta.prototype, "ptr", {',
  '    enumerable: true,',
  '    get() {',
  '      return this._prefix + padPage(this.page);',
  '    },',
  '  });',
  '  function scanLines(corpusId, reducer, initState, opts) {',
  '    if (typeof corpusId !== "string" || !corpusId) {',
  '      return Promise.reject(new TypeError("corpus.scanLines requires a non-empty corpusId"));',
  '    }',
  '    if (typeof reducer !== "function") {',
  '      return Promise.reject(new TypeError("corpus.scanLines requires a pure function reducer"));',
  '    }',
  '    let state = initState;',
  '    let stopped = false;',
  '    const prefix = "corpus:" + corpusId + "#p=";',
  '    const meta = new LineMeta(corpusId, prefix, () => { stopped = true; });',
  '    const fastChunkHandler = function processAsciiChunk(text, baseByteOffset, startLineNo, pageSize, pageShift, maxLines, isTruncatedSegment) {',
  '      let lineNo = startLineNo;',
  '      let start = 0;',
  '      const len = text.length;',
  '      let rawByte = baseByteOffset;',
  '      const hasCR = text.indexOf("\\r") >= 0;',
  '      meta.truncatedLine = Boolean(isTruncatedSegment);',
  '      if (pageShift > 0 && !hasCR && maxLines === Infinity && !isTruncatedSegment) {',
  '        while (start < len && !stopped) {',
  '          const nl = text.indexOf("\\n", start);',
  '          const end = nl < 0 ? len : nl;',
  '          const step = nl < 0 ? (len - start) : ((nl - start) + 1);',
  '          lineNo += 1;',
  '          meta.lineNo = lineNo;',
  '          meta.byteOffset = rawByte;',
  '          meta.page = (rawByte < 2147483648 ? (rawByte >> pageShift) : Math.floor(rawByte / pageSize)) + 1;',
  '          state = reducer(state, text.slice(start, end), meta);',
  '          rawByte += step;',
  '          start += step;',
  '        }',
  '        return { lineNo, stopped };',
  '      }',
  '      while (start < len && !stopped) {',
  '        const nl = text.indexOf("\\n", start);',
  '        let end;',
  '        let step;',
  '        if (nl < 0) {',
  '          end = (hasCR && len > start && text.charCodeAt(len - 1) === 13) ? (len - 1) : len;',
  '          step = len - start;',
  '        } else {',
  '          end = (hasCR && nl > start && text.charCodeAt(nl - 1) === 13) ? (nl - 1) : nl;',
  '          step = (nl - start) + 1;',
  '        }',
  '        lineNo += 1;',
  '        meta.lineNo = lineNo;',
  '        meta.byteOffset = rawByte;',
  '        meta.page = (pageShift > 0 && rawByte < 2147483648 ? (rawByte >> pageShift) : Math.floor(rawByte / pageSize)) + 1;',
  '        state = reducer(state, text.slice(start, end), meta);',
  '        rawByte += step;',
  '        start += step;',
  '        if (lineNo >= maxLines) {',
  '          stopped = true;',
  '          break;',
  '        }',
  '      }',
  '      return { lineNo, stopped };',
  '    };',
  '    const exactLineHandler = function processExactLine(safeLine, rawByteOffset, nextLineNo, pageSize, pageShift, maxLines, isTruncatedSegment) {',
  '      if (stopped) return { lineNo: nextLineNo - 1, stopped: true };',
  '      meta.lineNo = nextLineNo;',
  '      meta.byteOffset = rawByteOffset;',
  '      meta.page = (pageShift > 0 && rawByteOffset < 2147483648 ? (rawByteOffset >> pageShift) : Math.floor(rawByteOffset / pageSize)) + 1;',
  '      meta.truncatedLine = Boolean(isTruncatedSegment);',
  '      state = reducer(state, safeLine, meta);',
  '      if (nextLineNo >= maxLines) stopped = true;',
  '      return { lineNo: nextLineNo, stopped };',
  '    };',
  '    return new Promise((resolve, reject) => {',
  '      hostScanBridge(',
  '        corpusId,',
  '        fastChunkHandler,',
  '        exactLineHandler,',
  '        opts ? JSON.stringify(opts) : "{}",',
  '        () => {',
  '          try {',
  '            const cloned = hostCloneResult(state);',
  '            resolve(cloned);',
  '          } catch (e) {',
  '            const err = new Error(String((e && e.message) || e));',
  '            if (e && e.code) err.code = String(e.code);',
  '            reject(err);',
  '          }',
  '        },',
  '        (errMsg, errCode) => {',
  '          const err = new Error(String(errMsg || "scanLines failed"));',
  '          if (errCode) err.code = String(errCode);',
  '          reject(err);',
  '        }',
  '      );',
  '    });',
  '  }',
  '  const corpus = Object.freeze({',
  '    scanLines: Object.freeze(scanLines),',
  '  });',
  '  Object.defineProperty(globalThis, "corpus", {',
  '    value: corpus,',
  '    enumerable: true,',
  '    writable: false,',
  '    configurable: false,',
  '  });',
  '})',
].join('\n');

const INLINE_SCAN_WORKER_CODE = `
'use strict';
const { parentPort, workerData } = require('node:worker_threads');
const fs = require('node:fs');
const vm = require('node:vm');
const { StringDecoder } = require('node:string_decoder');
const { types: utilTypes } = require('node:util');

const CHUNK_BYTES = Math.max(16 * 1024, Math.min(1024 * 1024, Number(workerData.chunkBytes) || 262144));
const PAGE_BYTES = Math.max(256, Number(workerData.pageBytes) || 2048);
const DEFAULT_MAX_LINE_CHARS = Math.max(4096, Number(workerData.maxLineChars) || 262144);
const OVERLAP_SAFE_TAIL = 256;

// 全规则覆盖预筛（P0-2 Bug A）：涵盖所有高危前缀与全部 KV 赋值词根，确保零明文凭据进入 reducer
const FAST_PRECHECK_PREFIX_RE = /@|AKIA|PRIVATE KEY|sk-|rk-|pk-|ghp_|gho_|ghu_|ghs_|ghr_|github_pat_|glpat-|xox|AIza|:\\/\\//;
const FAST_PRECHECK_KV_RE = /(?:passw|secret|token|api[_-]?key|apikey|private[_-]?key|authoriz|bearer)/i;
const PEM_BLOCK_RE = new RegExp('-----BEGIN [A-Z0-9 ]*PRIVATE ' + 'KEY-----[\\\\s\\\\S]*?-----END [A-Z0-9 ]*PRIVATE ' + 'KEY-----', 'g');
const PEM_HEAD_RE = new RegExp('-----BEGIN [A-Z0-9 ]*PRIVATE ' + 'KEY-----', 'g');
const PEM_FOOT_RE = new RegExp('-----END [A-Z0-9 ]*PRIVATE ' + 'KEY-----', 'g');
const WORKER_REDACT_RULES = [
  [PEM_BLOCK_RE, '[REDACTED_PRIVATE_KEY]'],
  [/\\bBearer\\s+[A-Za-z0-9._~+/=-]{8,}/gi, 'Bearer [REDACTED]'],
  [/\\bsk-ant-[A-Za-z0-9._-]{8,}/g, '[REDACTED_API_KEY]'],
  [/(?<![a-z])sk-(?:proj|ant|live|test|vctx)-[A-Za-z0-9._-]{8,}/g, '[REDACTED_API_KEY]'],
  [/\\b(?:sk|rk|pk)-[A-Za-z0-9._-]{8,}/g, '[REDACTED_API_KEY]'],
  [/\\bAKIA[0-9A-Z]{16,}\\b/g, '[REDACTED_AWS_KEY]'],
  [/\\b(?:gh[pousr]_[A-Za-z0-9]{16,}|github_pat_[A-Za-z0-9_]{20,}|glpat-[A-Za-z0-9_-]{16,})\\b/g, '[REDACTED_TOKEN]'],
  [/\\bxox[abprs]-[A-Za-z0-9-]{10,}/g, '[REDACTED_TOKEN]'],
  [/\\bAIza[A-Za-z0-9_-]{35}\\b/g, '[REDACTED_API_KEY]'],
  [/\\b(api[_-]?key|apikey|access[_-]?token|refresh[_-]?token|auth[_-]?token|client[_-]?secret|secret[_-]?key|private[_-]?key|token|secret|password|passwd|authorization)\\s*([=:])\\s*([^\\s,;'"\\}]+)/gi, '$1$2[REDACTED]'],
  [/https?:\\/\\/[^/\\s@:]+:[^/\\s@]+@/gi, 'https://[REDACTED]@'],
  [/\\b[A-Za-z0-9._%+-]{1,64}@[A-Za-z0-9.-]{1,253}\\.[A-Za-z]{2,24}\\b/g, '[REDACTED_EMAIL]'],
];

function redactSegmentWithContext(fullStr, segStart, segEnd, pemState) {
  const seg = fullStr.slice(segStart, segEnd);
  if (!pemState.inPrivateKey && !mayContainSensitive(fullStr.slice(Math.max(0, segStart - 128), Math.min(fullStr.length, segEnd + 128)))) {
    return seg;
  }
  const padL = Math.max(0, segStart - 128);
  const padR = Math.min(fullStr.length, segEnd + 128);
  const win = fullStr.slice(padL, padR);
  const relS = segStart - padL;
  const relE = segEnd - padL;
  // 若窗口内命中跨切分边界的凭据，用区间交集精准抹除核心切片里的半截凭据
  const spans = [];
  for (let i = 0; i < WORKER_REDACT_RULES.length; i++) {
    const re = WORKER_REDACT_RULES[i][0];
    const rep = WORKER_REDACT_RULES[i][1];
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
  return redactSingleLogicalLine(masked, pemState);
}

function mayContainSensitive(str) {
  return FAST_PRECHECK_PREFIX_RE.test(str) || FAST_PRECHECK_KV_RE.test(str);
}

// 逐行脱敏（配合跨行 PEM 私钥状态机）：保持行号 1:1 映射，保证每行拥有其原始未脱敏字节偏移（P0-3）
function redactSingleLogicalLine(rawLine, pemState) {
  if (pemState.inPrivateKey) {
    PEM_FOOT_RE.lastIndex = 0;
    const foot = PEM_FOOT_RE.exec(rawLine);
    if (!foot) {
      return '[REDACTED_PRIVATE_KEY]';
    }
    pemState.inPrivateKey = false;
    const tail = rawLine.slice(foot.index + foot[0].length);
    return '[REDACTED_PRIVATE_KEY]' + (tail ? redactSingleLogicalLine(tail, pemState) : '');
  }
  if (!mayContainSensitive(rawLine)) {
    return rawLine;
  }
  let out = rawLine;
  for (let i = 0; i < WORKER_REDACT_RULES.length; i++) {
    out = out.replace(WORKER_REDACT_RULES[i][0], WORKER_REDACT_RULES[i][1]);
  }
  PEM_HEAD_RE.lastIndex = 0;
  const openHead = PEM_HEAD_RE.exec(out);
  if (openHead) {
    pemState.inPrivateKey = true;
    out = out.slice(0, openHead.index) + '[REDACTED_PRIVATE_KEY]';
  }
  PEM_FOOT_RE.lastIndex = 0;
  return out.replace(PEM_FOOT_RE, '[REDACTED_PRIVATE_KEY_FOOTER]');
}

const corporaMap = new Map();
for (const entry of (workerData.corpora || [])) {
  corporaMap.set(entry.corpusId, entry);
}

const heapStart = process.memoryUsage().heapUsed;
let peakHeapDelta = 0;
function sampleHeap() {
  const delta = process.memoryUsage().heapUsed - heapStart;
  if (delta > peakHeapDelta) peakHeapDelta = delta;
}

const sandbox = Object.create(null);
const context = vm.createContext(sandbox, {
  name: 'VCTX-Corpus-Sandbox',
  codeGeneration: { strings: false, wasm: false },
});

const vmObjectProto = vm.runInContext('Object.prototype', context);
const vmJsonParse = vm.runInContext('JSON.parse', context);

// 单遍严格 JSON 物化（P0-5）：util.types 槽位校验 + 精确原型校验 + 每属性仅读一次，免疫 TOCTOU 与 Symbol.toStringTag 伪造
function materializeStrictJsonInWorker(value, depth, seen, loc) {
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
        arr[i] = materializeStrictJsonInWorker(value[i], depth + 1, seen, loc + '[' + i + ']');
      }
      seen.delete(value);
      return arr;
    }
    const proto = Object.getPrototypeOf(value);
    if (proto !== null && proto !== vmObjectProto && proto !== Object.prototype) {
      const e = new Error('non-plain object prototype is rejected at ' + loc);
      e.code = 'VCTX_NON_JSON_VALUE';
      throw e;
    }
    seen.add(value);
    const out = {};
    const keys = Object.keys(value);
    for (let i = 0; i < keys.length; i++) {
      const k = keys[i];
      const mat = materializeStrictJsonInWorker(value[k], depth + 1, seen, loc + '.' + k);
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

function cloneIntoVmRealm(value) {
  const materialized = materializeStrictJsonInWorker(value, 0, new WeakSet(), '$');
  return vmJsonParse(JSON.stringify(materialized));
}

function dispatchBatchExact(completePart, baseByteOffset, lineNo, pageSize, pageShift, maxLines, pemState, exactLineHandler, isTruncatedSegment) {
  let start = 0;
  const len = completePart.length;
  let rawByte = baseByteOffset;
  let curLineNo = lineNo;
  let stopped = false;

  while (start < len && !stopped) {
    const nl = completePart.indexOf('\\n', start);
    let rawEnd;
    let eolBytes;
    if (nl < 0) {
      rawEnd = len;
      eolBytes = 0;
    } else {
      rawEnd = nl;
      eolBytes = 1;
    }
    const hasTrailingCR = rawEnd > start && completePart.charCodeAt(rawEnd - 1) === 13;
    const rawLineNoEol = hasTrailingCR ? completePart.slice(start, rawEnd - 1) : completePart.slice(start, rawEnd);
    const rawLineBytes = Buffer.byteLength(rawLineNoEol, 'utf8') + (hasTrailingCR ? 1 : 0) + eolBytes;
    const safeLine = redactSingleLogicalLine(rawLineNoEol, pemState);

    curLineNo += 1;
    const ret = exactLineHandler(safeLine, rawByte, curLineNo, pageSize, pageShift, maxLines, isTruncatedSegment);
    curLineNo = ret.lineNo;
    stopped = ret.stopped;

    rawByte += rawLineBytes;
    start = nl < 0 ? len : (nl + 1);
  }
  return { lineNo: curLineNo, stopped, nextByteOffset: rawByte };
}

async function hostStreamScan(corpusId, fastChunkHandler, exactLineHandler, opts) {
  const spec = corporaMap.get(String(corpusId || ''));
  if (!spec) {
    const e = new Error('Unknown corpusId in worker registry: ' + String(corpusId || ''));
    e.code = 'VCTX_CORPUS_NOT_FOUND';
    throw e;
  }
  const pageSize = Math.max(256, Number(spec.pageSize) || PAGE_BYTES);
  const pageShift = (pageSize & (pageSize - 1)) === 0 ? Math.round(Math.log2(pageSize)) : 0;
  const maxLines = (opts && Number.isFinite(Number(opts.maxLines)) && Number(opts.maxLines) > 0)
    ? Math.floor(Number(opts.maxLines))
    : Infinity;
  const maxLineChars = (opts && Number.isFinite(Number(opts.maxLineChars)) && Number(opts.maxLineChars) >= 1024)
    ? Math.floor(Number(opts.maxLineChars))
    : DEFAULT_MAX_LINE_CHARS;

  const bufs = [Buffer.allocUnsafe(CHUNK_BYTES), Buffer.allocUnsafe(CHUNK_BYTES)];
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
      let carryByteLen = 0;
      let carryStartByte = globalByteOffset;
      let slot = 0;
      let pendingRead = fh.read(bufs[slot], 0, CHUNK_BYTES, filePos);

      while (!stopped) {
        const res = await pendingRead;
        const curBuf = bufs[slot];
        if (res.bytesRead <= 0) break;

        filePos += res.bytesRead;
        const nextSlot = slot ^ 1;
        pendingRead = res.bytesRead === CHUNK_BYTES
          ? fh.read(bufs[nextSlot], 0, CHUNK_BYTES, filePos)
          : Promise.resolve({ bytesRead: 0 });

        const decoded = decoder.write(curBuf.subarray(0, res.bytesRead));
        // 精确判断当前 chunk + carry 是否纯 ASCII（纯 ASCII 时 UTF-16 长度 === UTF-8 字节数）
        const combined = carry ? (carry + decoded) : decoded;
        const lastNl = combined.lastIndexOf('\\n');

        if (lastNl >= 0) {
          const completePart = (lastNl === combined.length - 1) ? combined : combined.slice(0, lastNl + 1);
          const nextCarry = (lastNl === combined.length - 1) ? '' : combined.slice(lastNl + 1);
          const completeBytes = Buffer.byteLength(completePart, 'utf8');
          const isPureAscii = completeBytes === completePart.length;

          if (isPureAscii && !pemState.inPrivateKey && !mayContainSensitive(completePart)) {
            const ret = fastChunkHandler(completePart, carryStartByte, lineNo, pageSize, pageShift, maxLines, false);
            lineNo = ret.lineNo;
            stopped = ret.stopped;
          } else {
            const ret = dispatchBatchExact(completePart, carryStartByte, lineNo, pageSize, pageShift, maxLines, pemState, exactLineHandler, false);
            lineNo = ret.lineNo;
            stopped = ret.stopped;
          }
          carry = nextCarry;
          carryByteLen = nextCarry ? Buffer.byteLength(nextCarry, 'utf8') : 0;
          carryStartByte = carryStartByte + completeBytes;
        } else if (combined.length > maxLineChars) {
          const flushLimit = Math.max(1, combined.length - OVERLAP_SAFE_TAIL);
          let off = 0;
          let segByte = carryStartByte;
          while (off < flushLimit && !stopped) {
            const segEnd = Math.min(flushLimit, off + maxLineChars);
            const rawSeg = combined.slice(off, segEnd);
            const rawSegBytes = Buffer.byteLength(rawSeg, 'utf8');
            const safeSeg = redactSegmentWithContext(combined, off, segEnd, pemState);
            lineNo += 1;
            const ret = exactLineHandler(safeSeg, segByte, lineNo, pageSize, pageShift, maxLines, true);
            lineNo = ret.lineNo;
            stopped = ret.stopped;
            segByte += rawSegBytes;
            off = segEnd;
          }
          carry = combined.slice(flushLimit);
          carryByteLen = Buffer.byteLength(carry, 'utf8');
          carryStartByte = segByte;
        } else {
          carry = combined;
          carryByteLen = Buffer.byteLength(carry, 'utf8');
        }

        globalByteOffset += res.bytesRead;
        slot = nextSlot;
        if ((filePos & 0x3fffff) === 0) sampleHeap();
      }
      if (stopped) {
        await pendingRead.catch(() => {});
      }
      const tailDecoded = decoder.end();
      const finalCarry = carry + tailDecoded;
      if (!stopped && finalCarry.length > 0) {
        const ret = dispatchBatchExact(finalCarry, carryStartByte, lineNo, pageSize, pageShift, maxLines, pemState, exactLineHandler, false);
        lineNo = ret.lineNo;
        stopped = ret.stopped;
      }
    } finally {
      await fh.close();
    }
  }
  sampleHeap();
  return { linesScanned: lineNo, bytesScanned: globalByteOffset };
}

const bootstrap = vm.runInContext(workerData.vmBootstrapCode, context);
bootstrap(
  function hostScanBridge(corpusId, fastChunkHandler, exactLineHandler, optsJson, onDone, onError) {
    let opts = {};
    try { opts = optsJson ? JSON.parse(optsJson) : {}; } catch {}
    hostStreamScan(corpusId, fastChunkHandler, exactLineHandler, opts)
      .then(() => onDone())
      .catch((err) => onError(String((err && err.message) || err), err && err.code ? String(err.code) : 'VCTX_SANDBOX_ERROR'));
  },
  function hostCloneResult(rawState) {
    return cloneIntoVmRealm(rawState);
  }
);

(async () => {
  const t0 = performance.now();
  try {
    const wrapped = '(async () => {\\n' + String(workerData.scriptCode || '') + '\\n})()';
    const script = new vm.Script(wrapped, { filename: 'vctx-scan.mjs' });
    const value = await script.runInContext(context);
    sampleHeap();
    const elapsedMs = performance.now() - t0;
    const endDelta = Math.max(0, process.memoryUsage().heapUsed - heapStart);
    const normalized = value === undefined ? null : value;
    // 单遍物化后再序列化，绝不二次求值 getter（P0-5）
    const materialized = materializeStrictJsonInWorker(normalized, 0, new WeakSet(), '$');
    parentPort.postMessage({
      ok: true,
      result: materialized,
      stats: {
        elapsedMs: Math.round(elapsedMs * 100) / 100,
        heapDeltaBytes: Math.max(0, endDelta),
        peakHeapDeltaBytes: Math.max(0, peakHeapDelta),
      },
    });
  } catch (err) {
    sampleHeap();
    parentPort.postMessage({
      ok: false,
      error: {
        name: String((err && err.name) || 'Error'),
        message: String((err && err.message) || err),
        code: String((err && err.code) || 'VCTX_SANDBOX_ERROR'),
      },
      stats: {
        elapsedMs: Math.round((performance.now() - t0) * 100) / 100,
        heapDeltaBytes: Math.max(0, process.memoryUsage().heapUsed - heapStart),
        peakHeapDeltaBytes: Math.max(0, peakHeapDelta),
      },
    });
  }
})();
`;

// ── 三级输出契约 ───────────────────────────────────────────────────────────────

function atomicWriteUtf8(filePath, content) {
  const dir = path.dirname(filePath);
  fs.mkdirSync(dir, { recursive: true });
  const tmpPath = `${filePath}.${process.pid}.${crypto.randomBytes(4).toString('hex')}.tmp`;
  fs.writeFileSync(tmpPath, content, 'utf8');
  fs.renameSync(tmpPath, filePath);
}

/**
 * 执行 VCTX 三级输出契约（严格按 A7 / P0-5 / P0-6）：
 *   1. 单遍严格 JSON 物化（拒绝 NaN / Infinity / 循环引用 / Symbol.toStringTag 伪造 / getter TOCTOU）；
 *   2. 强制凭据/隐私脱敏；
 *   3. 不可突破的 64 KiB 硬顶（Math.min(HARD_MAX_OUTPUT_BYTES, ...)），先判字节硬熔断（VCTX_MAX_OUTPUT_BYTES）；
 *   4. 再判 500 tok 内联阈值（<= 500 tok 内联 / 501+ tok 落盘返回 corpus:<id>#result=<hash> 门牌，含 realpath 校验）。
 */
export function applyTieredOutputContract(corpusId, value, opts = {}) {
  const id = assertValidCorpusId(corpusId);
  const inlineMaxTokens = Math.max(1, Number(opts.inlineMaxTokens) || INLINE_MAX_TOKENS);
  // P0-6：绝对不允许调用方抬高 64 KiB 硬上限，仅允许收紧
  const requestedMax = Number(opts.maxOutputBytes);
  const maxOutputBytes = Math.min(
    HARD_MAX_OUTPUT_BYTES,
    Math.max(256, Number.isFinite(requestedMax) && requestedMax > 0 ? Math.floor(requestedMax) : HARD_MAX_OUTPUT_BYTES)
  );
  const previewChars = Math.max(64, Number(opts.previewChars) || DEFAULT_PREVIEW_CHARS);
  const resultDir = opts.resultDir || path.join(os.tmpdir(), 'vctx-results');

  // 1. 单遍严格 JSON 物化（从此以后操作纯数据副本，绝不二次触发 getter）
  let materialized;
  try {
    materialized = materializeStrictJson(value === undefined ? null : value);
  } catch (err) {
    return {
      ok: false,
      tier: 'error',
      code: err?.code || VCTX_ERROR_CODES.NON_JSON_VALUE,
      error: redactCorpusText(String(err?.message || err)).text,
      bytes: 0,
      tokens: 0,
      ptr: null,
      result: null,
    };
  }

  // 2. 全量脱敏守卫
  const safeValue = redactCorpusValue(materialized);
  const serialized = JSON.stringify(safeValue);
  const bytes = Buffer.byteLength(serialized, 'utf8');

  // 3. 先判不可突破的 64 KiB 硬熔断
  if (bytes > maxOutputBytes) {
    return {
      ok: false,
      tier: 'fuse_overflow',
      code: VCTX_ERROR_CODES.MAX_OUTPUT_BYTES,
      error: `Output exceeds hard maxOutputBytes limit (${bytes} > ${maxOutputBytes})`,
      bytes,
      maxOutputBytes,
      tokens: estimateSegmentedTokens(serialized),
      ptr: null,
      result: null,
    };
  }

  // 4. 再判 500 token 内联阈值
  const tokens = estimateSegmentedTokens(serialized);
  if (tokens <= inlineMaxTokens) {
    return {
      ok: true,
      tier: 'inline',
      code: null,
      ptr: null,
      result: safeValue,
      bytes,
      tokens,
    };
  }

  // Tier 2：落盘前执行 realpath 防符号链接逃逸校验
  const hash = crypto.createHash('sha256').update(serialized, 'utf8').digest('hex').slice(0, 16);
  const ptr = makeCorpusResultPtr(id, hash);
  const relPath = `${id}/${hash}.json`;
  const targetPath = resolveSafeCorpusPath(resultDir, relPath, { verifyRealpath: true });
  atomicWriteUtf8(targetPath, serialized);

  const preview = serialized.length > previewChars
    ? serialized.slice(0, previewChars) + '…'
    : serialized;

  return {
    ok: true,
    tier: 'spill_ptr',
    code: null,
    ptr,
    preview,
    result: null,
    bytes,
    tokens,
    resultPath: targetPath,
  };
}

// ── CorpusPager 管理器 ─────────────────────────────────────────────────────────

export class CorpusPager {
  constructor(opts = {}) {
    this.pageSize = Math.max(256, Math.floor(Number(opts.pageSize) || L0_PAGE_BYTES));
    this.chunkBytes = Math.max(16 * 1024, Math.floor(Number(opts.chunkBytes) || SCAN_CHUNK_BYTES));
    this.maxLineChars = Math.max(4096, Math.floor(Number(opts.maxLineChars) || DEFAULT_MAX_LINE_CHARS));
    this.inlineMaxTokens = Math.max(1, Math.floor(Number(opts.inlineMaxTokens) || INLINE_MAX_TOKENS));
    const reqMax = Number(opts.maxOutputBytes);
    this.maxOutputBytes = Math.min(
      HARD_MAX_OUTPUT_BYTES,
      Math.max(256, Number.isFinite(reqMax) && reqMax > 0 ? Math.floor(reqMax) : HARD_MAX_OUTPUT_BYTES)
    );
    this.resultDir = opts.resultDir
      ? path.resolve(opts.resultDir)
      : path.join(os.tmpdir(), `vctx-results-${process.pid}`);
    this._corpora = new Map();
    this._authorizedResults = new Map();
  }

  mount(corpusId, sourcePath, opts = {}) {
    const id = assertValidCorpusId(corpusId);
    const pageSize = Math.max(256, Math.floor(Number(opts.pageSize) || this.pageSize));
    const collected = collectMountedFiles(sourcePath);
    const totalPages = collected.totalBytes === 0 ? 0 : Math.ceil(collected.totalBytes / pageSize);

    const fpHash = crypto.createHash('sha256');
    for (const f of collected.files) {
      fpHash.update(`${f.relPath}|${f.size}|${Math.trunc(f.mtimeMs)}\n`);
    }

    const entry = {
      corpusId: id,
      sourcePath: collected.absSource,
      isDirectory: collected.isDirectory,
      pageSize,
      files: collected.files,
      totalBytes: collected.totalBytes,
      totalPages,
      readonly: true,
      fingerprint: fpHash.digest('hex').slice(0, 16),
      pemSpans: null, // 首次 readPage 时按需 O(1) 内存流式扫描一次
      mountedAt: Date.now(),
    };
    this._corpora.set(id, entry);
    return {
      corpusId: entry.corpusId,
      totalBytes: entry.totalBytes,
      totalPages: entry.totalPages,
      pageSize: entry.pageSize,
      fileCount: entry.files.length,
      fingerprint: entry.fingerprint,
      firstPtr: entry.totalPages > 0 ? makeCorpusPagePtr(id, 1) : null,
      lastPtr: entry.totalPages > 0 ? makeCorpusPagePtr(id, entry.totalPages) : null,
    };
  }

  unmount(corpusId) {
    const id = String(corpusId || '');
    for (const [ptr, rec] of this._authorizedResults.entries()) {
      if (rec.corpusId === id) this._authorizedResults.delete(ptr);
    }
    return this._corpora.delete(id);
  }

  getCorpus(corpusId) {
    return this._corpora.get(String(corpusId || '')) || null;
  }

  listCorpora() {
    return Array.from(this._corpora.values()).map((c) => ({
      corpusId: c.corpusId,
      totalBytes: c.totalBytes,
      totalPages: c.totalPages,
      pageSize: c.pageSize,
      fileCount: c.files.length,
      fingerprint: c.fingerprint,
    }));
  }

  getWorkerCorporaSnapshot() {
    return Array.from(this._corpora.values()).map((c) => ({
      corpusId: c.corpusId,
      pageSize: c.pageSize,
      files: c.files.map((f) => ({
        relPath: f.relPath,
        absPath: f.absPath,
        size: f.size,
      })),
    }));
  }

  /**
   * 登记本实例允许回查的落盘结果门牌（仅允许已挂载语料）。
   */
  registerSpilledResult(ptr) {
    const parsed = parseCorpusPtr(ptr);
    if (parsed.kind !== 'result') {
      fail(CODES.PTR_MALFORMED, 'expected corpus result ptr: ' + ptr, { ptr });
    }
    if (!this._corpora.has(parsed.corpusId)) {
      fail(VCTX_ERROR_CODES.CORPUS_NOT_MOUNTED, 'cannot register spilled result for unmounted corpus: ' + parsed.corpusId, {
        corpusId: parsed.corpusId,
      });
    }
    this._authorizedResults.set(parsed.canonical, {
      corpusId: parsed.corpusId,
      resultHash: parsed.resultHash,
    });
    return parsed.canonical;
  }

  /**
   * 绑定当前 pager 实例的三级输出契约落盘辅助方法（仅允许已挂载语料，自动登记授权结果门牌）。
   */
  applyOutputContract(corpusId, value, opts = {}) {
    const id = assertValidCorpusId(corpusId);
    if (!this._corpora.has(id)) {
      fail(VCTX_ERROR_CODES.CORPUS_NOT_MOUNTED, 'corpus is not mounted in pager: ' + id, { corpusId: id });
    }
    const contract = applyTieredOutputContract(id, value, {
      inlineMaxTokens: opts.inlineMaxTokens ?? this.inlineMaxTokens,
      maxOutputBytes: Math.min(this.maxOutputBytes, Number(opts.maxOutputBytes) || this.maxOutputBytes),
      previewChars: opts.previewChars,
      resultDir: opts.resultDir ?? this.resultDir,
    });
    if (contract.ok && contract.tier === 'spill_ptr' && contract.ptr) {
      this.registerSpilledResult(contract.ptr);
    }
    return contract;
  }

  /**
   * 按页码（1-based）换入单个 2 KiB 逻辑 L0 页：
   *   - 全局流式 PEM 字节区间索引确保超长多行 PEM 中间页（即使 BEGIN/END 超 ±4 KiB）100% 掩码；
   *   - 起始字节归属规则处理跨 2,048 B 页边界的中文 UTF-8 与 CRLF；
   *   - ±4 KiB 上下文窗口完整识别并脱敏跨页 sk- / AKIA / 邮箱 / 赋值凭据 / PEM。
   */
  readPage(corpusId, page) {
    const id = assertValidCorpusId(corpusId);
    const entry = this._corpora.get(id);
    if (!entry) {
      fail(VCTX_ERROR_CODES.CORPUS_NOT_FOUND, 'corpus is not mounted: ' + id, { corpusId: id });
    }
    const pageNum = Number(page);
    if (!Number.isSafeInteger(pageNum) || pageNum < 1 || pageNum > entry.totalPages) {
      fail(
        VCTX_ERROR_CODES.PAGE_OUT_OF_RANGE,
        `corpus page out of range: ${String(page)} (valid: 1..${entry.totalPages})`,
        { corpusId: id, page, totalPages: entry.totalPages }
      );
    }

    if (entry.pemSpans === null) {
      entry.pemSpans = scanCorpusPemByteSpans(entry.files, entry.totalBytes);
    }

    const pageByteStart = (pageNum - 1) * entry.pageSize;
    const pageByteEnd = Math.min(entry.totalBytes, pageByteStart + entry.pageSize);
    const overlappingPems = findOverlappingPemSpans(entry.pemSpans, pageByteStart, pageByteEnd);
    const { touchedFiles } = readVirtualBytesSync(entry.files, pageByteStart, pageByteEnd - pageByteStart);

    // 若整页完全落在一个超长多行 PEM 私钥块内部（BEGIN 与 END 均在页外），直接整页替换，零明文泄露！
    if (overlappingPems.some((sp) => sp.startByte <= pageByteStart && sp.endByte >= pageByteEnd)) {
      return {
        ptr: makeCorpusPagePtr(id, pageNum),
        corpusId: id,
        page: pageNum,
        totalPages: entry.totalPages,
        byteOffset: pageByteStart,
        byteLength: pageByteEnd - pageByteStart,
        files: touchedFiles,
        text: '[REDACTED_PRIVATE_KEY]',
        redacted: true,
        redactionCount: 1,
        redactionKinds: ['private_key'],
      };
    }

    const extStart = Math.max(0, pageByteStart - PAGE_REDACT_PAD_BYTES);
    const extEnd = Math.min(entry.totalBytes, pageByteEnd + PAGE_REDACT_PAD_BYTES);
    const { buf: extBuf } = readVirtualBytesSync(entry.files, extStart, extEnd - extStart);
    const { winStart, relStart, relEnd, winEnd } = alignPageRangeInExtBuffer(
      extBuf,
      extStart,
      pageByteStart,
      pageByteEnd,
      entry.totalBytes
    );

    const prefixText = extBuf.subarray(winStart, relStart).toString('utf8');
    const suffixText = extBuf.subarray(relEnd, winEnd).toString('utf8');

    // 若页部分落在长 PEM 区间内，先在字节级精准替换落入 PEM 跨度的子段，避免半截裸 Base64 漏出
    let coreText;
    let pemMasked = false;
    if (overlappingPems.length > 0) {
      const coreAbsStart = extStart + relStart;
      const coreAbsEnd = extStart + relEnd;
      const parts = [];
      let cur = coreAbsStart;
      for (const sp of overlappingPems) {
        const s = Math.max(coreAbsStart, sp.startByte);
        const e = Math.min(coreAbsEnd, sp.endByte);
        if (s > cur) {
          parts.push(extBuf.subarray(cur - extStart, s - extStart).toString('utf8'));
        }
        if (e > s) {
          parts.push('[REDACTED_PRIVATE_KEY]');
          pemMasked = true;
          cur = e;
        }
      }
      if (cur < coreAbsEnd) {
        parts.push(extBuf.subarray(cur - extStart, coreAbsEnd - extStart).toString('utf8'));
      }
      coreText = parts.join('');
    } else {
      coreText = extBuf.subarray(relStart, relEnd).toString('utf8');
    }

    const guarded = redactCoreWithContextWindow(prefixText, coreText, suffixText);
    const kinds = pemMasked && !guarded.kinds.includes('private_key')
      ? ['private_key', ...guarded.kinds]
      : guarded.kinds;

    return {
      ptr: makeCorpusPagePtr(id, pageNum),
      corpusId: id,
      page: pageNum,
      totalPages: entry.totalPages,
      byteOffset: pageByteStart,
      byteLength: pageByteEnd - pageByteStart,
      files: touchedFiles,
      text: guarded.text,
      redacted: guarded.redacted || pemMasked,
      redactionCount: guarded.count + (pemMasked ? 1 : 0),
      redactionKinds: kinds,
    };
  }

  readByPtr(ptr) {
    const parsed = parseCorpusPtr(ptr);
    if (parsed.kind === 'page') {
      return this.readPage(parsed.corpusId, parsed.page);
    }
    return this.readResultByPtr(parsed.raw);
  }

  /**
   * 通过结果门牌读取 Tier 2 落盘结果（P0-1 加固）：
   *   1. 必须校验 corpusId 已在本 pager 挂载（未挂载直接抛 VCTX_CORPUS_NOT_MOUNTED）；
   *   2. 强制经 fs.realpathSync + lstatSync 校验，拦截任何 symlink / reparse point 逃逸 resultDir。
   */
  readResultByPtr(ptr) {
    const parsed = parseCorpusPtr(ptr);
    if (parsed.kind !== 'result') {
      fail(CODES.PTR_MALFORMED, 'expected corpus result ptr (#result=<hex>): ' + ptr, { ptr });
    }
    if (!this._corpora.has(parsed.corpusId)) {
      fail(
        VCTX_ERROR_CODES.CORPUS_NOT_MOUNTED,
        'corpus is not mounted in pager; refusing to resolve result ptr: ' + parsed.corpusId,
        { ptr, corpusId: parsed.corpusId }
      );
    }
    const relPath = `${parsed.corpusId}/${parsed.resultHash}.json`;
    const filePath = resolveSafeCorpusPath(this.resultDir, relPath, { verifyRealpath: true });
    if (!fs.existsSync(filePath)) {
      fail(VCTX_ERROR_CODES.RESULT_NOT_FOUND, 'spilled corpus result not found: ' + ptr, { ptr });
    }
    // 再次用 lstatSync 拦截目标文件本身为符号链接
    if (fs.lstatSync(filePath).isSymbolicLink()) {
      fail(CODES.ARTIFACT_PATH_ESCAPE, 'spilled corpus result file must not be a symlink: ' + ptr, { ptr });
    }
    const raw = fs.readFileSync(filePath, 'utf8');
    const parsedJson = JSON.parse(raw);
    return {
      ptr: parsed.canonical,
      corpusId: parsed.corpusId,
      resultHash: parsed.resultHash,
      bytes: Buffer.byteLength(raw, 'utf8'),
      result: redactCorpusValue(parsedJson),
    };
  }

  async execCorpusScript(corpusId, scriptCode, opts = {}) {
    const id = assertValidCorpusId(corpusId);
    const entry = this._corpora.get(id);
    if (!entry) {
      fail(VCTX_ERROR_CODES.CORPUS_NOT_FOUND, 'corpus is not mounted: ' + id, { corpusId: id });
    }

    const timeoutMs = Math.max(50, Math.min(300_000, Number(opts.timeoutMs) || DEFAULT_SCAN_TIMEOUT_MS));
    const signal = opts.signal || null;
    if (signal && signal.aborted) {
      return {
        ok: false,
        tier: 'error',
        code: VCTX_ERROR_CODES.SCAN_ABORTED,
        error: 'corpus scan aborted before start',
      };
    }

    const corporaPayload = this.getWorkerCorporaSnapshot();

    const workerOutcome = await new Promise((resolve) => {
      let settled = false;
      let timer = null;
      let onAbort = null;
      let worker = null;

      const finish = (payload) => {
        if (settled) return;
        settled = true;
        if (timer) { clearTimeout(timer); timer = null; }
        if (signal && onAbort) {
          try { signal.removeEventListener('abort', onAbort); } catch {}
          onAbort = null;
        }
        if (worker) {
          const w = worker;
          worker = null;
          try { w.terminate().catch(() => {}); } catch {}
        }
        resolve(payload);
      };

      try {
        worker = new Worker(INLINE_SCAN_WORKER_CODE, {
          eval: true,
          env: {},
          execArgv: [],
          resourceLimits: { maxOldGenerationSizeMb: 128 },
          workerData: {
            scriptCode: String(scriptCode || ''),
            vmBootstrapCode: VM_BOOTSTRAP_CODE,
            corpora: corporaPayload,
            chunkBytes: this.chunkBytes,
            pageBytes: entry.pageSize,
            maxLineChars: opts.maxLineChars ?? this.maxLineChars,
          },
        });
      } catch (err) {
        finish({
          ok: false,
          code: VCTX_ERROR_CODES.SANDBOX_ERROR,
          error: `Failed to spawn corpus worker: ${String(err?.message || err)}`,
          stats: { elapsedMs: 0, heapDeltaBytes: 0, peakHeapDeltaBytes: 0 },
        });
        return;
      }

      timer = setTimeout(() => {
        finish({
          ok: false,
          code: VCTX_ERROR_CODES.SCAN_TIMEOUT,
          error: `Corpus scan timed out after ${timeoutMs}ms`,
          stats: { elapsedMs: timeoutMs, heapDeltaBytes: 0, peakHeapDeltaBytes: 0 },
        });
      }, timeoutMs);
      if (typeof timer.unref === 'function') timer.unref();

      if (signal) {
        onAbort = () => {
          finish({
            ok: false,
            code: VCTX_ERROR_CODES.SCAN_ABORTED,
            error: `Corpus scan aborted: ${String(signal.reason || 'aborted')}`,
            stats: { elapsedMs: 0, heapDeltaBytes: 0, peakHeapDeltaBytes: 0 },
          });
        };
        signal.addEventListener('abort', onAbort, { once: true });
      }

      worker.on('message', (msg) => {
        if (settled || !msg || typeof msg !== 'object') return;
        if (msg.ok) {
          finish({
            ok: true,
            result: msg.result,
            stats: msg.stats || { elapsedMs: 0, heapDeltaBytes: 0, peakHeapDeltaBytes: 0 },
          });
        } else {
          finish({
            ok: false,
            code: String(msg.error?.code || VCTX_ERROR_CODES.SANDBOX_ERROR),
            error: redactCorpusText(String(msg.error?.message || 'Sandbox execution failed')).text,
            stats: msg.stats || { elapsedMs: 0, heapDeltaBytes: 0, peakHeapDeltaBytes: 0 },
          });
        }
      });

      worker.on('error', (err) => {
        finish({
          ok: false,
          code: VCTX_ERROR_CODES.SANDBOX_ERROR,
          error: redactCorpusText(String(err?.message || err)).text,
          stats: { elapsedMs: 0, heapDeltaBytes: 0, peakHeapDeltaBytes: 0 },
        });
      });

      worker.on('exit', (code) => {
        if (!settled) {
          finish({
            ok: false,
            code: VCTX_ERROR_CODES.SANDBOX_ERROR,
            error: `Corpus worker exited unexpectedly (code=${code})`,
            stats: { elapsedMs: 0, heapDeltaBytes: 0, peakHeapDeltaBytes: 0 },
          });
        }
      });
    });

    if (signal && signal.aborted) {
      return {
        ok: false,
        tier: 'error',
        code: VCTX_ERROR_CODES.SCAN_ABORTED,
        error: `Corpus scan aborted: ${String(signal.reason || 'aborted')}`,
        stats: workerOutcome.stats,
      };
    }

    if (!workerOutcome.ok) {
      return {
        ok: false,
        tier: 'error',
        code: workerOutcome.code,
        error: workerOutcome.error,
        stats: workerOutcome.stats,
      };
    }

    const contract = this.applyOutputContract(id, workerOutcome.result, {
      inlineMaxTokens: opts.inlineMaxTokens ?? this.inlineMaxTokens,
      maxOutputBytes: opts.maxOutputBytes ?? this.maxOutputBytes,
      previewChars: opts.previewChars,
      resultDir: opts.resultDir ?? this.resultDir,
    });

    return {
      ...contract,
      stats: workerOutcome.stats,
    };
  }

  async scanLines(corpusId, reducer, initState = {}, opts = {}) {
    const reducerSource = typeof reducer === 'function'
      ? reducer.toString()
      : (typeof reducer === 'string' ? reducer.trim() : '');
    if (!reducerSource) {
      fail(CODES.INVALID_INPUT, 'scanLines requires a reducer function or source string');
    }
    const initJson = JSON.stringify(initState === undefined ? null : initState);
    const scanOptsJson = JSON.stringify({
      ...(opts.maxLines !== undefined ? { maxLines: opts.maxLines } : {}),
      ...(opts.maxLineChars !== undefined ? { maxLineChars: opts.maxLineChars } : {}),
    });

    const scriptCode = [
      `const __reducer = (${reducerSource});`,
      `const __init = JSON.parse(${JSON.stringify(initJson)});`,
      `const __opts = JSON.parse(${JSON.stringify(scanOptsJson)});`,
      `const __out = await corpus.scanLines(${JSON.stringify(corpusId)}, __reducer, __init, __opts);`,
      `return __out;`,
    ].join('\n');

    return await this.execCorpusScript(corpusId, scriptCode, opts);
  }
}

export function createCorpusPager(opts) {
  return new CorpusPager(opts);
}

export default {
  L0_PAGE_BYTES,
  SCAN_CHUNK_BYTES,
  DEFAULT_MAX_LINE_CHARS,
  INLINE_MAX_TOKENS,
  HARD_MAX_OUTPUT_BYTES,
  SPILL_MAX_BYTES,
  DEFAULT_PREVIEW_CHARS,
  DEFAULT_SCAN_TIMEOUT_MS,
  VCTX_ERROR_CODES,
  redactCorpusText,
  redactCorpusValue,
  materializeStrictJson,
  assertStrictJsonValue,
  applyTieredOutputContract,
  CorpusPager,
  createCorpusPager,
};
