// src/db/ptr.mjs —— 门牌（ptr）的编码与解码。
//
// 门牌形状：<namespace>:<sessionId>#seq=<n>
//   log:session-abc#seq=12      → DSH 原文（一手）
//   v4log:session-abc#seq=12    → V4 镜像（另一命名空间，与 log 不互通）
//
// 铁律：
//   1. namespace 唯一确定 source_id，所以 ptr 不会跨 source 歧义。
//   2. 同 session 在两个 source 里出现同一个 seq 是合法的两条记录，ptr 也必须是两条。
//   3. 跨 source 不做 seq 等价 —— 不要在解析时拿 namespace 之外的字段去"猜"归属。
//   4. ptr 只定位，不表意；读取位置由「当前 sources.raw_path + frame_index.raw_rel_path + frame_ordinal」给出。
//      frame_index.raw_path 只是入库时的原始证据（见 store.resolvePtr）。
//   5. seq 只认规范十进制形状：#seq=0、#seq=1…… 前导零（#seq=01）不是同一个门牌，一律拒绝。
//      写入侧（makePtr）与校验侧（assertSeq）共用 MAX_PTR_SEQ，不存在"能入库却拼不出 ptr"的区间。

import { fail, CODES } from './errors.mjs';
import {
  CORPUS_NAMESPACE,
  MAX_CORPUS_PAGE,
  formatCorpusPtr,
  makeCorpusPtr,
  makeCorpusPagePtr,
  makeCorpusResultPtr,
  parseCorpusPtr,
  tryParseCorpusPtr,
  isCorpusPtr,
  isCorpusPagePtr,
  isCorpusResultPtr,
} from '../vctx/corpus-ptr.mjs';

export const DSH_NAMESPACE = 'log';
export const V4_NAMESPACE = 'v4log';
export const TOOL_NAMESPACE = 'tool';
export {
  CORPUS_NAMESPACE,
  MAX_CORPUS_PAGE,
  formatCorpusPtr,
  makeCorpusPtr,
  makeCorpusPagePtr,
  makeCorpusResultPtr,
  parseCorpusPtr,
  tryParseCorpusPtr,
  isCorpusPtr,
  isCorpusPagePtr,
  isCorpusResultPtr,
};

// ptr 的 seq 段是 1..15 位十进制；上界与 PTR_RE 的 \d{1,15} 严丝合缝。
export const MAX_PTR_SEQ = 999999999999999;

const PTR_RE = /^([a-z][a-z0-9_-]{0,31}):([A-Za-z0-9._~-]{1,128})#seq=(\d{1,15})$/;
// Domain 5 工具分卷门牌：tool:<shardId>:<sessionId>#call=<callId>[:args.<key>|#child=<n>]
const TOOL_SHARD_RE = /^\d{6}p[1-9]\d*$/;
const TOOL_SESSION_RE = /^[A-Za-z0-9._~-]{1,128}$/;
const TOOL_CALL_RE = /^[A-Za-z0-9._~:-]{1,128}$/;
const TOOL_ARG_KEY_RE = /^[A-Za-z0-9._-]{1,128}$/;

function splitToolPtrRaw(ptr) {
  if (typeof ptr !== 'string' || !ptr.startsWith('tool:')) return null;
  const rest = ptr.slice(5);
  const colonIdx = rest.indexOf(':');
  if (colonIdx < 0) return null;
  const shardId = rest.slice(0, colonIdx);
  if (!TOOL_SHARD_RE.test(shardId)) return null;
  const afterShard = rest.slice(colonIdx + 1);
  const callMarker = afterShard.indexOf('#call=');
  if (callMarker < 0) return null;
  const sessionId = afterShard.slice(0, callMarker);
  if (!TOOL_SESSION_RE.test(sessionId) || sessionId.includes('..')) return null;
  const afterCall = afterShard.slice(callMarker + 6);

  let callId = afterCall;
  let argKey = null;
  let childSeq = null;
  const argsIdx = afterCall.indexOf(':args.');
  const childIdx = afterCall.indexOf('#child=');
  if (argsIdx >= 0 && childIdx >= 0) return null;
  if (argsIdx >= 0) {
    callId = afterCall.slice(0, argsIdx);
    argKey = afterCall.slice(argsIdx + 6);
    if (!TOOL_ARG_KEY_RE.test(argKey) || argKey.includes('..')) return null;
  } else if (childIdx >= 0) {
    callId = afterCall.slice(0, childIdx);
    const nStr = afterCall.slice(childIdx + 7);
    if (!/^(0|[1-9]\d{0,9})$/.test(nStr)) return null;
    childSeq = Number(nStr);
  }
  if (!TOOL_CALL_RE.test(callId) || callId.includes('..')) return null;
  return { shardId, sessionId, callId, argKey, childSeq };
}

function assertCanonicalSeqText(text, ptr) {
  if (!/^(0|[1-9][0-9]*)$/.test(text)) {
    fail(CODES.PTR_MALFORMED, 'ptr seq must be canonical decimal without leading zeros: ' + ptr, { ptr, seqText: text });
  }
}

export function makePtr(namespace, sessionId, seq) {
  if (typeof namespace !== 'string' || namespace.length === 0) {
    fail(CODES.PTR_MALFORMED, 'ptr requires a non-empty namespace', { namespace });
  }
  if (typeof sessionId !== 'string' || sessionId.length === 0) {
    fail(CODES.PTR_MALFORMED, 'ptr requires a non-empty sessionId', { sessionId });
  }
  if (typeof seq !== 'number' || !Number.isSafeInteger(seq) || seq < 0) {
    fail(CODES.PTR_MALFORMED, 'ptr requires a non-negative safe integer seq', { seq });
  }
  if (seq > MAX_PTR_SEQ) {
    fail(CODES.PTR_MALFORMED, 'ptr seq exceeds the representable range ' + MAX_PTR_SEQ, { seq, max: MAX_PTR_SEQ });
  }
  const ptr = namespace + ':' + sessionId + '#seq=' + String(seq);
  if (!PTR_RE.test(ptr)) {
    fail(CODES.PTR_MALFORMED, 'ptr does not match canonical shape: ' + ptr, { ptr });
  }
  return ptr;
}

export function parsePtr(ptr) {
  if (typeof ptr !== 'string') {
    fail(CODES.PTR_MALFORMED, 'ptr must be a string', { ptr });
  }
  // VCTX-100M 语料门牌：corpus:<id>#p=00001 或 corpus:<id>#result=<hex>（语料 ID 仅查注册表，绝不解释为路径）
  if (ptr.startsWith(`${CORPUS_NAMESPACE}:`)) {
    return parseCorpusPtr(ptr);
  }
  const m = PTR_RE.exec(ptr);
  if (!m) {
    fail(CODES.PTR_MALFORMED, 'ptr must look like <namespace>:<sessionId>#seq=<n>', { ptr });
  }
  assertCanonicalSeqText(m[3], ptr);
  const seq = Number(m[3]);
  if (!Number.isSafeInteger(seq) || seq > MAX_PTR_SEQ) {
    fail(CODES.PTR_MALFORMED, 'ptr seq out of representable range', { ptr, max: MAX_PTR_SEQ });
  }
  return { raw: ptr, namespace: m[1], sessionId: m[2], seq };
}

/** Canonical log address with an optional inclusive sequence range. */
export function tryParseLogRange(value) {
  if (typeof value !== 'string' || !/^(?:v4log|log):[A-Za-z0-9_.-]+#seq=/.test(value)) return null;
  const end = /-(\d{1,15})$/.exec(value);
  try {
    const first = parsePtr(end ? value.slice(0,end.index) : value);
    if (!end) return { ...first, seqEnd:first.seq };
    assertCanonicalSeqText(end[1], value);
    const seqEnd=Number(end[1]);
    if (seqEnd<first.seq || seqEnd>MAX_PTR_SEQ) return null;
    return {...first,raw:value,seqEnd};
  } catch {return null;}
}

export function isPtr(value) {
  if (typeof value !== 'string') return false;
  if (value.startsWith(`${CORPUS_NAMESPACE}:`)) return isCorpusPtr(value);
  const m = PTR_RE.exec(value);
  return m !== null && /^(0|[1-9][0-9]*)$/.test(m[3]);
}

export function makeToolPtr(shardId, sessionId, callId, suffix = null) {
  if (typeof shardId !== 'string' || !TOOL_SHARD_RE.test(shardId)) {
    fail(CODES.PTR_MALFORMED, 'tool ptr requires shardId matching YYYYMMpN: ' + String(shardId), { shardId });
  }
  if (typeof sessionId !== 'string' || !TOOL_SESSION_RE.test(sessionId) || sessionId.includes('..')) {
    fail(CODES.PTR_MALFORMED, 'tool ptr requires a valid sessionId: ' + String(sessionId), { sessionId });
  }
  if (typeof callId !== 'string' || !TOOL_CALL_RE.test(callId) || callId.includes('..')) {
    fail(CODES.PTR_MALFORMED, 'tool ptr requires a valid callId: ' + String(callId), { callId });
  }
  let ptr = `${TOOL_NAMESPACE}:${shardId}:${sessionId}#call=${callId}`;
  if (suffix && typeof suffix === 'object') {
    const hasArg = suffix.argKey !== undefined && suffix.argKey !== null && suffix.argKey !== '';
    const hasChild = suffix.childSeq !== undefined && suffix.childSeq !== null;
    if (hasArg && hasChild) {
      fail(CODES.PTR_MALFORMED, 'tool ptr suffix cannot specify both argKey and childSeq', { suffix });
    }
    if (hasArg) {
      const k = String(suffix.argKey);
      if (!TOOL_ARG_KEY_RE.test(k) || k.includes('..')) {
        fail(CODES.PTR_MALFORMED, 'tool ptr argKey is malformed: ' + k, { argKey: k });
      }
      ptr += `:args.${k}`;
    } else if (hasChild) {
      const n = Number(suffix.childSeq);
      if (!Number.isSafeInteger(n) || n < 0 || n > 9999999999) {
        fail(CODES.PTR_MALFORMED, 'tool ptr childSeq must be a non-negative integer', { childSeq: suffix.childSeq });
      }
      ptr += `#child=${n}`;
    }
  }
  if (!splitToolPtrRaw(ptr)) {
    fail(CODES.PTR_MALFORMED, 'tool ptr does not match canonical shape: ' + ptr, { ptr });
  }
  return ptr;
}

export function tryParseToolPtr(ptr) {
  const parts = splitToolPtrRaw(ptr);
  if (!parts) return null;
  return {
    raw: ptr,
    basePtr: `${TOOL_NAMESPACE}:${parts.shardId}:${parts.sessionId}#call=${parts.callId}`,
    namespace: TOOL_NAMESPACE,
    shardId: parts.shardId,
    sessionId: parts.sessionId,
    callId: parts.callId,
    argKey: parts.argKey,
    childSeq: parts.childSeq,
  };
}

export function parseToolPtr(ptr) {
  if (typeof ptr !== 'string') {
    fail(CODES.PTR_MALFORMED, 'tool ptr must be a string', { ptr });
  }
  const parsed = tryParseToolPtr(ptr);
  if (!parsed) {
    fail(CODES.PTR_MALFORMED, 'tool ptr must look like tool:<shardId>:<sessionId>#call=<callId>', { ptr });
  }
  return parsed;
}

export function isToolPtr(value) {
  return splitToolPtrRaw(value) !== null;
}
