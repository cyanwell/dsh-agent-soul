// 专用工具日志回查工具：tool_log_read（Design §7.6 / v4.2.9 防落空加固 / v4.0 动态自适应折叠扩展）
//
// 只读、并行安全，自身声明 foldPolicy: 'never'（禁止二次套娃折叠成新 [TOOL_REF]）。
// v4.0 扩展：
//   - mode="pin" / mode="unpin"（5 槽位 LRU + 跨 3 回合 TTL，已折老帧走尾部 append-only 带出不改历史前缀）
//   - mode="slice" / mode="grep" 支持可选 pin: true 一步到位回读并钉住
//   - 单行超大 JSON 自动按字节游标 offsetBytes/nextOffsetBytes 无损续读（也支持 prettyPrint: true）
//   - grep 取消行首硬切 512B，改为以命中位置为中心的上下文窗口（前 240B + 命中 + 后 240B）

import fs from 'node:fs';
import path from 'node:path';
import { getActiveToolLogClient, tryParseToolPtr, FOLDED_ARG_SENTINEL_RE } from './digest-protocol.mjs';
import { getActiveKernel, BATCH_OPEN_MAX_ITEMS, BATCH_OPEN_DEFAULT_MAX_BYTES } from '../native/kernel-client.mjs';
import { FRAME } from '../session/frame.mjs';
import {
  createSessionPinRegistry,
  MAX_PIN_BYTES,
  recordRereadOfMaskedPtr,
} from '../memory/huanqi/step-masker.mjs';

export const TOOL_LOG_READ_MANUAL_NOTE =
  '【折叠工具回查协议】历史上下文中的 `[TOOL_REF tool:...]`、`[TOOL_REF v4log:...]` 或 `[FOLDED_ARG:... ref=...]` 为确定性折叠指针。' +
  '需查看原文、检索细节、回看大入参、钻取 PTC 子调用或钉住关键材料时，调用 `tool_log_read(ptr, mode="slice"|"grep"|"args"|"children"|"search"|"pin"|"unpin")`；' +
  '严禁把 `[FOLDED_ARG:...]` 占位符直接当真实参数传给任何写入工具。';

const MAX_SLICE_LIMIT = 200;
const MAX_SLICE_BYTES = 16 * 1024;
const MAX_ARGS_CHARS = 16 * 1024;
const V4LOG_PTR_RE = /^v4log:([A-Za-z0-9._~-]{1,128})#seq=(\d{1,12})(?::args\.([A-Za-z0-9_.-]{1,128}))?$/;

export { createSessionPinRegistry };

function getFallbackPinRegistry(sessionId = 'default') {
  const sid = String(sessionId || 'default').trim() || 'default';
  if (!(globalThis.__agentSoulPinRegistries instanceof Map)) {
    globalThis.__agentSoulPinRegistries = new Map();
  }
  let reg = globalThis.__agentSoulPinRegistries.get(sid);
  if (!reg) {
    reg = createSessionPinRegistry();
    globalThis.__agentSoulPinRegistries.set(sid, reg);
  }
  return reg;
}

/**
 * 严格解析老帧只读门牌 v4log:<sessionId>#seq=<seq>[:args.<key>]（防路径穿越）。
 */
export function tryParseV4LogPtr(raw) {
  const s = String(raw || '').trim();
  const m = V4LOG_PTR_RE.exec(s);
  if (!m) return null;
  const sessionId = m[1];
  const seq = Number(m[2]);
  const argKey = m[3] || null;
  if (!sessionId || sessionId.includes('..') || !Number.isInteger(seq) || seq < 0) return null;
  return {
    scheme: 'v4log',
    sessionId,
    seq,
    argKey,
    basePtr: `v4log:${sessionId}#seq=${seq}`,
    ptr: s,
  };
}

function truncateUtf8Safe(str, maxBytes) {
  const s = String(str ?? '');
  if (Buffer.byteLength(s, 'utf8') <= maxBytes) return s;
  let bytes = 0;
  const out = [];
  for (const ch of s) {
    const b = Buffer.byteLength(ch, 'utf8');
    if (bytes + b > maxBytes) break;
    out.push(ch);
    bytes += b;
  }
  return out.join('');
}

/**
 * 从 UTF-8 Buffer 中按字符边界安全切出 [startByte, startByte + maxBytes) 窗口，确保 100% 字节无损续读不劈开多字节字符。
 */
export function sliceUtf8ByBytes(text, { offsetBytes = null, offsetChars = null, maxBytes = MAX_SLICE_BYTES } = {}) {
  const raw = String(text ?? '');
  const buf = Buffer.from(raw, 'utf8');
  const totalBytes = buf.length;
  const cap = Math.max(256, Math.min(MAX_SLICE_BYTES, Math.floor(Number(maxBytes) || MAX_SLICE_BYTES)));

  let start = 0;
  if (offsetBytes !== null && offsetBytes !== undefined && Number.isFinite(Number(offsetBytes))) {
    start = Math.max(0, Math.floor(Number(offsetBytes)));
  } else if (offsetChars !== null && offsetChars !== undefined && Number(offsetChars) > 0) {
    const prefix = raw.slice(0, Math.floor(Number(offsetChars)));
    start = Buffer.byteLength(prefix, 'utf8');
  }
  // 退回到 UTF-8 字符起始边界
  while (start > 0 && start < totalBytes && (buf[start] & 0xc0) === 0x80) {
    start -= 1;
  }
  if (start >= totalBytes) {
    return {
      text: '',
      offsetBytes: totalBytes,
      endOffsetBytes: totalBytes,
      nextOffsetBytes: null,
      totalBytes,
      totalLines: raw ? raw.split(/\r?\n/).length : 0,
      truncated: false,
      singleLineBytePaged: true,
    };
  }

  let end = Math.min(totalBytes, start + cap);
  // 避免劈开末尾多字节 UTF-8 字符
  if (end < totalBytes) {
    while (end > start && (buf[end] & 0xc0) === 0x80) {
      end -= 1;
    }
    // 防极端单字符 > cap
    if (end === start) {
      end = Math.min(totalBytes, start + cap);
    }
  }
  const chunk = buf.subarray(start, end).toString('utf8');
  const hasMore = end < totalBytes;
  return {
    text: chunk,
    offsetBytes: start,
    endOffsetBytes: end,
    nextOffsetBytes: hasMore ? end : null,
    totalBytes,
    totalLines: raw ? raw.split(/\r?\n/).length : 0,
    truncated: hasMore,
    singleLineBytePaged: true,
  };
}

/**
 * 尝试将单行超大 JSON 漂亮格式化。
 */
function tryPrettyPrintJson(raw) {
  const trimmed = String(raw ?? '').trim();
  if (!trimmed || (trimmed[0] !== '{' && trimmed[0] !== '[')) return null;
  try {
    return JSON.stringify(JSON.parse(trimmed), null, 2);
  } catch {
    return null;
  }
}

/**
 * 以命中位置为中心的 UTF-8 安全上下文窗口（前 240B + 命中 + 后 240B）。
 */
export function extractCenteredMatchSnippet(line, matchIndex, matchLength = 1, { beforeBytes = 240, afterBytes = 240 } = {}) {
  const s = String(line ?? '');
  const totalBytes = Buffer.byteLength(s, 'utf8');
  if (totalBytes <= beforeBytes + afterBytes + 32) return s;

  const idx = Math.max(0, Math.min(s.length, Math.floor(Number(matchIndex) || 0)));
  const mLen = Math.max(0, Math.floor(Number(matchLength) || 0));
  const matchEnd = Math.min(s.length, idx + mLen);

  // 向左取 beforeBytes 字节
  let leftBytes = 0;
  let leftStart = idx;
  while (leftStart > 0) {
    const cp = s.codePointAt(leftStart - 1);
    const chLen = (leftStart >= 2 && (s.charCodeAt(leftStart - 1) & 0xfc00) === 0xdc00 && (s.charCodeAt(leftStart - 2) & 0xfc00) === 0xd800) ? 2 : 1;
    const ch = s.slice(leftStart - chLen, leftStart);
    const b = Buffer.byteLength(ch, 'utf8');
    if (leftBytes + b > beforeBytes) break;
    leftBytes += b;
    leftStart -= chLen;
    if (cp === undefined) break;
  }

  // 向右取 afterBytes 字节
  let rightBytes = 0;
  let rightEnd = matchEnd;
  while (rightEnd < s.length) {
    const cp = s.codePointAt(rightEnd);
    const ch = String.fromCodePoint(cp);
    const b = Buffer.byteLength(ch, 'utf8');
    if (rightBytes + b > afterBytes) break;
    rightBytes += b;
    rightEnd += ch.length;
  }

  const prefix = leftStart > 0 ? '…' : '';
  const suffix = rightEnd < s.length ? '…' : '';
  return `${prefix}${s.slice(leftStart, rightEnd)}${suffix}`;
}

function sliceTextUtf8ByLines(text, {
  startLine = 1,
  limit = 100,
  maxBytes = MAX_SLICE_BYTES,
  offsetBytes = null,
  offsetChars = null,
  prettyPrint = false,
} = {}) {
  let raw = String(text ?? '');
  const origLines = raw ? raw.split(/\r?\n/) : [];
  const origTotalBytes = Buffer.byteLength(raw, 'utf8');
  const cap = Math.max(256, Math.min(MAX_SLICE_BYTES, Math.floor(Number(maxBytes) || MAX_SLICE_BYTES)));

  // 显式字节/字符续读游标：无损字节分页（不加行号前缀）
  const hasByteOffset = (offsetBytes !== null && offsetBytes !== undefined && Number(offsetBytes) >= 0)
    || (offsetChars !== null && offsetChars !== undefined && Number(offsetChars) > 0);
  if (hasByteOffset && !prettyPrint) {
    return sliceUtf8ByBytes(raw, { offsetBytes, offsetChars, maxBytes: cap });
  }

  // 单行超大 JSON 自动处理：
  //   - 若请求 prettyPrint: true 或 startLine > 1：自动漂亮展开后按行分页；
  //   - 默认（startLine <= 1）：走字节无损续读并返回 nextOffsetBytes，确保循环翻页 100% 拼回完整字节！
  const isSingleLineLarge = origLines.length <= 3 && origTotalBytes > cap;
  if (isSingleLineLarge) {
    const pretty = tryPrettyPrintJson(raw);
    if (prettyPrint && pretty) {
      raw = pretty;
    } else if (!prettyPrint && (Number(startLine) || 1) <= 1) {
      const byteSlice = sliceUtf8ByBytes(raw, { offsetBytes: 0, maxBytes: cap });
      return {
        ...byteSlice,
        ...(pretty ? { singleLineLargeJson: true, prettyPrintAvailable: true } : { singleLineLarge: true }),
      };
    } else if (pretty) {
      raw = pretty;
    }
  }

  const lines = raw ? raw.split(/\r?\n/) : [];
  const totalLines = lines.length;
  const st = Math.max(1, Math.floor(Number(startLine) || 1));
  const lim = Math.max(1, Math.min(MAX_SLICE_LIMIT, Math.floor(Number(limit) || 100)));

  const out = [];
  let bytes = 0;
  let truncated = false;

  for (let ln = st; ln <= totalLines && out.length < lim; ln++) {
    const row = `${ln}: ${lines[ln - 1]}`;
    const rowBytes = Buffer.byteLength(row, 'utf8') + (out.length ? 1 : 0);
    if (bytes + rowBytes > cap) {
      if (out.length === 0) {
        out.push(truncateUtf8Safe(row, cap));
      }
      truncated = true;
      break;
    }
    out.push(row);
    bytes += rowBytes;
  }

  const endLine = out.length ? st + out.length - 1 : st - 1;
  if (endLine < totalLines) truncated = true;

  return {
    text: out.join('\n'),
    startLine: st,
    endLine,
    ...(truncated && endLine < totalLines ? { nextStartLine: endLine + 1 } : {}),
    totalLines,
    totalBytes: Buffer.byteLength(raw, 'utf8'),
    truncated,
    ...(isSingleLineLarge && prettyPrint ? { prettyPrinted: true } : {}),
  };
}

function grepTextByLines(text, { pattern, contextLines = 2, maxHits = 50 } = {}) {
  const raw = String(text ?? '');
  const lines = raw ? raw.split(/\r?\n/) : [];
  const ctx = Math.max(0, Math.min(10, Math.floor(Number(contextLines ?? 2))));
  const lim = Math.max(1, Math.min(100, Math.floor(Number(maxHits) || 50)));

  let findMatch;
  try {
    const re = new RegExp(pattern, 'i');
    findMatch = (line) => {
      const m = re.exec(line);
      return m ? { index: m.index, length: Math.max(1, m[0].length) } : null;
    };
  } catch {
    const needle = String(pattern).toLowerCase();
    findMatch = (line) => {
      const idx = line.toLowerCase().indexOf(needle);
      return idx >= 0 ? { index: idx, length: Math.max(1, needle.length) } : null;
    };
  }

  const matches = [];
  let totalHits = 0;
  for (let i = 0; i < lines.length; i++) {
    const hit = findMatch(lines[i]);
    if (!hit) continue;
    totalHits += 1;
    if (matches.length < lim) {
      const beforeStart = Math.max(0, i - ctx);
      const afterEnd = Math.min(lines.length, i + 1 + ctx);
      matches.push({
        line: i + 1,
        matchIndex: hit.index,
        text: extractCenteredMatchSnippet(lines[i], hit.index, hit.length, { beforeBytes: 240, afterBytes: 240 }),
        before: lines.slice(beforeStart, i).map((l, idx) => `${beforeStart + idx + 1}: ${truncateUtf8Safe(l, 256)}`),
        after: lines.slice(i + 1, afterEnd).map((l, idx) => `${i + 2 + idx}: ${truncateUtf8Safe(l, 256)}`),
      });
    }
  }

  return {
    totalHits,
    truncated: totalHits > matches.length,
    matches,
  };
}

async function loadSessionFramesReadonlyAsync(store, sessionId, dataDir = null) {
  const sid = String(sessionId || '').trim();
  if (!sid || sid.includes('..') || /[\\/\0]/.test(sid)) return null;
  const rootDir = (store && store.root)
    || (dataDir ? path.join(dataDir, 'sessions') : null)
    || (process.env.AGENT_SOUL_DATA ? path.join(process.env.AGENT_SOUL_DATA, 'sessions') : null);
  if (rootDir) {
    const fp = path.join(rootDir, sid, 'frames.jsonl');
    try {
      const raw = await fs.promises.readFile(fp, 'utf8');
      const frames = [];
      for (const line of raw.split('\n')) {
        const s = line.trim();
        if (!s) continue;
        try { frames.push(JSON.parse(s)); } catch { /* ignore */ }
      }
      return frames;
    } catch { /* fall through to store.load if file missing or store is in-memory */ }
  }
  if (store && typeof store.load === 'function') {
    try {
      const s = store.load(sid);
      if (s && Array.isArray(s.frames)) return s.frames;
    } catch { /* fall through */ }
  }
  return null;
}

/**
 * 批量回页多门牌 v4log 帧（优先走 Rust kernel POST /kernel/batch_open 快路径，
 * kernel 离线、超时或报错时无感回落现有 JSONL 读盘路径）。
 * 严格遵守 <= 128 项与 maxBytes 字节上限截断。
 */
export async function batchReadV4LogFrames(ptrs, {
  kernel = null,
  store = null,
  dataDir = null,
  maxBytes = BATCH_OPEN_DEFAULT_MAX_BYTES,
  timeoutMs = 4000,
} = {}) {
  if (!Array.isArray(ptrs) || ptrs.length === 0) {
    return { ok: true, engine: 'empty', requested: 0, found: 0, missing: 0, truncated: false, totalBytes: 0, results: [] };
  }
  const clientTruncated = ptrs.length > BATCH_OPEN_MAX_ITEMS;
  const capped = ptrs.slice(0, BATCH_OPEN_MAX_ITEMS);
  const effMaxBytes = Number.isFinite(Number(maxBytes)) && Number(maxBytes) > 0
    ? Math.max(1, Math.floor(Number(maxBytes)))
    : BATCH_OPEN_DEFAULT_MAX_BYTES;

  const parsedEntries = [];
  for (let i = 0; i < capped.length; i += 1) {
    const raw = capped[i];
    if (typeof raw === 'string') {
      const p = tryParseV4LogPtr(raw);
      if (p) parsedEntries.push({ index: i, sessionId: p.sessionId, seq: p.seq, ptr: p.basePtr });
      else parsedEntries.push({ index: i, sessionId: null, seq: null, ptr: raw, error: 'INVALID_PTR' });
    } else if (raw && typeof raw === 'object') {
      const sid = String(raw.sessionId || raw.session_id || '').trim();
      const seq = Number(raw.seq);
      if (sid && !sid.includes('..') && !/[\\/\0:]/.test(sid) && Number.isInteger(seq) && seq >= 0) {
        parsedEntries.push({ index: i, sessionId: sid, seq, ptr: raw.ptr || `v4log:${sid}#seq=${seq}` });
      } else if (typeof raw.ptr === 'string') {
        const p = tryParseV4LogPtr(raw.ptr);
        if (p) parsedEntries.push({ index: i, sessionId: p.sessionId, seq: p.seq, ptr: p.basePtr });
        else parsedEntries.push({ index: i, sessionId: null, seq: null, ptr: raw.ptr, error: 'INVALID_PTR' });
      } else {
        parsedEntries.push({ index: i, sessionId: null, seq: null, ptr: null, error: 'INVALID_PTR' });
      }
    } else {
      parsedEntries.push({ index: i, sessionId: null, seq: null, ptr: null, error: 'INVALID_PTR' });
    }
  }

  const validEntries = parsedEntries.filter((e) => e.sessionId && Number.isInteger(e.seq));
  const activeKernel = kernel || getActiveKernel();

  // Fast path: Rust kernel POST /kernel/batch_open
  if (validEntries.length > 0 && activeKernel && typeof activeKernel.batchOpenFrames === 'function') {
    const kernelReady = typeof activeKernel.isReady === 'function' ? activeKernel.isReady() : true;
    if (kernelReady) {
      try {
        const kRes = await activeKernel.batchOpenFrames(
          validEntries.map((e) => ({ sessionId: e.sessionId, seq: e.seq })),
          { maxBytes: effMaxBytes, timeoutMs },
        );
        if (kRes && kRes.ok && Array.isArray(kRes.results)) {
          const byValidIdx = new Map();
          for (const item of kRes.results) {
            if (item && Number.isInteger(item.index)) {
              byValidIdx.set(item.index, item);
            }
          }
          const results = [];
          let found = 0;
          let missing = 0;
          let vIdx = 0;
          for (const entry of parsedEntries) {
            if (!entry.sessionId) {
              missing += 1;
              results.push({ index: entry.index, ptr: entry.ptr, ok: false, found: false, error: entry.error || 'INVALID_PTR' });
              continue;
            }
            const kItem = byValidIdx.get(vIdx++);
            if (kItem && kItem.found && kItem.frame) {
              found += 1;
              results.push({
                index: entry.index,
                ptr: entry.ptr,
                sessionId: entry.sessionId,
                seq: entry.seq,
                ok: true,
                found: true,
                frame: kItem.frame,
                bytes: kItem.bytes ?? null,
              });
            } else {
              missing += 1;
              results.push({
                index: entry.index,
                ptr: entry.ptr,
                sessionId: entry.sessionId,
                seq: entry.seq,
                ok: Boolean(kItem?.ok),
                found: false,
                ...(kItem?.error ? { error: kItem.error } : {}),
              });
            }
          }
          return {
            ok: true,
            engine: 'rust-kernel-batch-open',
            requested: capped.length,
            ...(clientTruncated ? { requestedTotal: ptrs.length, clientTruncated: true } : {}),
            found,
            missing,
            truncated: Boolean(kRes.truncated || clientTruncated),
            totalBytes: Number(kRes.totalBytes) || 0,
            results,
          };
        }
      } catch {
        // Silent fallback to local JSONL read path
      }
    }
  }

  // Fallback path: local JSONL read grouped by sessionId
  const sessionFrameCache = new Map();
  const uniqueSids = [...new Set(validEntries.map((e) => e.sessionId))];
  for (const sid of uniqueSids) {
    const frames = await loadSessionFramesReadonlyAsync(store, sid, dataDir);
    const bySeq = new Map();
    if (Array.isArray(frames)) {
      for (const f of frames) {
        if (f && Number.isInteger(Number(f.seq))) {
          bySeq.set(Number(f.seq), f);
        }
      }
    }
    sessionFrameCache.set(sid, bySeq);
  }

  const results = [];
  let found = 0;
  let missing = 0;
  let totalBytes = 0;
  let byteTruncated = false;

  for (const entry of parsedEntries) {
    if (!entry.sessionId) {
      missing += 1;
      results.push({ index: entry.index, ptr: entry.ptr, ok: false, found: false, error: entry.error || 'INVALID_PTR' });
      continue;
    }
    const bySeq = sessionFrameCache.get(entry.sessionId);
    const frame = bySeq ? bySeq.get(entry.seq) : null;
    if (!frame) {
      missing += 1;
      results.push({ index: entry.index, ptr: entry.ptr, sessionId: entry.sessionId, seq: entry.seq, ok: true, found: false, error: 'FRAME_NOT_FOUND' });
      continue;
    }
    const bytes = Buffer.byteLength(JSON.stringify(frame), 'utf8');
    if (totalBytes + bytes > effMaxBytes) {
      byteTruncated = true;
      missing += 1;
      results.push({ index: entry.index, ptr: entry.ptr, sessionId: entry.sessionId, seq: entry.seq, ok: false, found: false, error: 'MAX_BYTES_EXCEEDED' });
      continue;
    }
    totalBytes += bytes;
    found += 1;
    results.push({ index: entry.index, ptr: entry.ptr, sessionId: entry.sessionId, seq: entry.seq, ok: true, found: true, frame, bytes });
  }

  return {
    ok: true,
    engine: 'jsonl-fallback',
    requested: capped.length,
    ...(clientTruncated ? { requestedTotal: ptrs.length, clientTruncated: true } : {}),
    found,
    missing,
    truncated: Boolean(clientTruncated || byteTruncated),
    totalBytes,
    results,
  };
}

function isAmbiguousResponse(res) {
  if (!res || typeof res !== 'object') return false;
  const code = String(res.code || '').toUpperCase();
  return res.ambiguous === true || code === 'AMBIGUOUS' || code === 'TOOL_PTR_AMBIGUOUS' || code === 'AMBIGUOUS_CALL_ID';
}

function isPrunedOrArchivedResponse(res) {
  if (!res || typeof res !== 'object') return false;
  const code = String(res.code || '');
  return code === 'TOOL_SHARD_PRUNED' || code === 'TOOL_SHARD_ARCHIVED';
}

function isVerifiableInlineResult(text) {
  if (typeof text !== 'string' || !text.length) return false;
  const trimmed = text.trim();
  if (!trimmed) return false;
  if (trimmed.startsWith('[TOOL_REF ') || trimmed.startsWith('[TOOL_SUPERSEDED ')) return false;
  return true;
}

function formatUnavailable(res, ptr) {
  if (isAmbiguousResponse(res)) {
    return {
      ok: false,
      code: res.code || 'AMBIGUOUS',
      ambiguous: true,
      ptr: ptr || null,
      error: res.error || '工具门牌存在多个候选记录，请使用完整带后缀的 ptr 重新查询',
      ...(Array.isArray(res.candidates) ? { candidates: res.candidates } : {}),
      ...(Array.isArray(res.matches) ? { matches: res.matches } : {}),
      ...(res.note ? { note: res.note } : {}),
    };
  }
  const code = (res && res.code) || 'TOOL_LOG_UNAVAILABLE';
  if (code === 'TOOL_SHARD_PRUNED' || code === 'TOOL_SHARD_ARCHIVED') {
    return {
      ok: false,
      code,
      ptr: ptr || null,
      shardId: res.shardId || null,
      ...(res.archivePath ? { archivePath: res.archivePath } : {}),
      note: res.note || (code === 'TOOL_SHARD_ARCHIVED'
        ? '该分卷已归档至冷备目录，请以对话内折叠摘要为准'
        : '该分卷已超期清理，请以对话内折叠摘要为准'),
    };
  }
  return {
    ok: false,
    code: 'TOOL_LOG_UNAVAILABLE',
    ptr: ptr || null,
    ...(res && res.code && res.code !== 'TOOL_LOG_UNAVAILABLE' ? { causeCode: res.code } : {}),
    error: (res && res.error) || '未找到对应的工具原始日志（Domain 5 与会话帧均不可用）',
  };
}

/**
 * 尽可能取回某个 ptr 的原始全文（供单行大 JSON 续读/match-centered grep/pin 已折老帧 append-only 带出复用）。
 */
async function fetchRawOutputForPtr(ptr, { client, store, dataDir }) {
  const v4Parsed = tryParseV4LogPtr(ptr);
  if (v4Parsed) {
    const frames = await loadSessionFramesReadonlyAsync(store, v4Parsed.sessionId, dataDir);
    if (!frames) return null;
    const target = frames.find((f) => f && Number(f.seq) === v4Parsed.seq);
    if (!target) return null;
    return {
      text: String(target.content ?? target.text ?? ''),
      toolName: target.name || target.type || 'frame',
      source: 'v4log',
      basePtr: v4Parsed.basePtr,
    };
  }
  const parsed = tryParseToolPtr(ptr);
  if (!parsed) return null;
  if (client && typeof client.get === 'function') {
    try {
      const g = await client.get({ ptr: parsed.basePtr });
      if (g && g.ok && g.record && typeof g.record.rawOutput === 'string') {
        return {
          text: g.record.rawOutput,
          toolName: g.record.toolName || 'tool',
          source: 'tool-log',
          basePtr: parsed.basePtr,
        };
      }
    } catch { /* fall through */ }
  }
  const frames = await loadSessionFramesReadonlyAsync(store, parsed.sessionId, dataDir);
  if (Array.isArray(frames)) {
    const resFrame = frames.find((f) => f && f.type === FRAME.TOOL_RESULT && (f.toolPtr === parsed.basePtr || f.toolPtr === ptr));
    if (resFrame) {
      const txt = typeof resFrame.inlineContent === 'string' && isVerifiableInlineResult(resFrame.inlineContent)
        ? resFrame.inlineContent
        : (typeof resFrame.content === 'string' && isVerifiableInlineResult(resFrame.content) ? resFrame.content : null);
      if (txt !== null) {
        return { text: txt, toolName: resFrame.name || 'tool', source: 'frames-fallback', basePtr: parsed.basePtr };
      }
    }
  }
  return null;
}

/**
 * 当 tool: 主查询未命中时，检查同一会话 frames.jsonl 中是否存在 toolPtr === ptr
 * 且含可验证原始结果的帧作为安全回退。
 */
async function tryFallbackToolPtrFromFrames(parsed, rawPtr, mode, args, { store, dataDir }) {
  const frames = await loadSessionFramesReadonlyAsync(store, parsed.sessionId, dataDir);
  if (!Array.isArray(frames) || frames.length === 0) return null;

  const matchesPtr = (f) => Boolean(f && (f.toolPtr === parsed.basePtr || f.toolPtr === rawPtr));

  if (mode === 'args') {
    const callFrame = frames.find((f) => matchesPtr(f) && f.type === FRAME.TOOL_CALL);
    if (!callFrame || callFrame.args === undefined) return null;
    const rawArgs = callFrame.args;
    const targetKey = String(args.argKey || parsed.argKey || '').trim();
    if (targetKey && rawArgs && typeof rawArgs === 'object' && !Array.isArray(rawArgs)) {
      if (!(targetKey in rawArgs)) return null;
      const val = rawArgs[targetKey];
      if (typeof val === 'string' && FOLDED_ARG_SENTINEL_RE.test(val)) return null;
      const valText = typeof val === 'string' ? val : JSON.stringify(val, null, 2);
      const sliced = sliceLargeString(valText, args.startLine, args.limit, MAX_ARGS_CHARS);
      return {
        ok: true,
        ptr: parsed.basePtr,
        source: 'frames-fallback',
        toolName: callFrame.name || 'tool',
        argKey: targetKey,
        ...sliced,
      };
    }
    if (rawArgs && typeof rawArgs === 'object' && !Array.isArray(rawArgs)) {
      const vals = Object.values(rawArgs);
      if (vals.length > 0 && vals.some((v) => typeof v === 'string' && FOLDED_ARG_SENTINEL_RE.test(v))) {
        return null;
      }
    }
    const fullText = typeof rawArgs === 'string' ? rawArgs : JSON.stringify(rawArgs ?? {}, null, 2);
    const sliced = sliceLargeString(fullText, args.startLine, args.limit, MAX_ARGS_CHARS);
    return {
      ok: true,
      ptr: parsed.basePtr,
      source: 'frames-fallback',
      toolName: callFrame.name || 'tool',
      ...sliced,
    };
  }

  const resFrame = frames.find((f) => matchesPtr(f) && f.type === FRAME.TOOL_RESULT);
  if (!resFrame) return null;
  const candidateText = typeof resFrame.inlineContent === 'string' && isVerifiableInlineResult(resFrame.inlineContent)
    ? resFrame.inlineContent
    : (typeof resFrame.content === 'string' && isVerifiableInlineResult(resFrame.content) ? resFrame.content : null);
  if (candidateText === null) return null;

  if (mode === 'slice') {
    const sliced = sliceTextUtf8ByLines(candidateText, {
      startLine: args.startLine,
      limit: args.limit,
      maxBytes: args.maxBytes,
      offsetBytes: args.offsetBytes,
      offsetChars: args.offsetChars,
      prettyPrint: args.prettyPrint === true,
    });
    return {
      ok: true,
      ptr: parsed.basePtr,
      source: 'frames-fallback',
      toolName: resFrame.name || 'tool',
      ...sliced,
    };
  }

  if (mode === 'grep') {
    const pattern = String(args.pattern || '').trim();
    if (!pattern) return { ok: false, code: 'INVALID_ARGS', error: 'mode="grep" 需要非空 pattern' };
    const gr = grepTextByLines(candidateText, {
      pattern,
      contextLines: args.contextLines,
      maxHits: args.limit || 50,
    });
    return {
      ok: true,
      ptr: parsed.basePtr,
      source: 'frames-fallback',
      toolName: resFrame.name || 'tool',
      ...gr,
    };
  }

  return null;
}

function sliceLargeString(text, startLine = 1, limit = 200, maxChars = MAX_ARGS_CHARS) {
  const s = String(text ?? '');
  if (s.length <= maxChars && startLine <= 1) {
    return { text: s, truncated: false, totalChars: s.length };
  }
  const lines = s.split(/\r?\n/);
  const st = Math.max(1, Math.floor(Number(startLine) || 1));
  const lim = Math.max(1, Math.min(MAX_SLICE_LIMIT, Math.floor(Number(limit) || MAX_SLICE_LIMIT)));
  const out = [];
  let chars = 0;
  let truncated = false;
  for (let ln = st; ln <= lines.length && out.length < lim; ln++) {
    const row = `${ln}: ${lines[ln - 1]}`;
    if (out.length > 0 && chars + row.length + 1 > maxChars) {
      truncated = true;
      break;
    }
    out.push(row);
    chars += row.length + 1;
  }
  const endLine = out.length ? st + out.length - 1 : st - 1;
  if (endLine < lines.length) truncated = true;
  return {
    text: out.join('\n'),
    startLine: st,
    endLine,
    totalLines: lines.length,
    totalChars: s.length,
    truncated,
  };
}

async function handleV4LogRead(v4Ptr, mode, args, { store, dataDir }) {
  const frames = await loadSessionFramesReadonlyAsync(store, v4Ptr.sessionId, dataDir);
  if (!frames) {
    return { ok: false, code: 'NOT_FOUND', ptr: v4Ptr.ptr, error: `未找到会话 ${v4Ptr.sessionId} 的帧日志` };
  }
  const target = frames.find((f) => f && Number(f.seq) === v4Ptr.seq);
  if (!target) {
    return { ok: false, code: 'NOT_FOUND', ptr: v4Ptr.ptr, error: `会话 ${v4Ptr.sessionId} 中不存在 seq=${v4Ptr.seq} 的帧` };
  }

  if (mode === 'children') {
    return {
      ok: true,
      ptr: v4Ptr.basePtr,
      source: 'v4log',
      children: [],
      note: '老会话 v4log 帧不包含 PTC 子调用树',
    };
  }

  if (mode === 'args') {
    let callFrame = target.type === FRAME.TOOL_CALL ? target : null;
    if (!callFrame && target.callId) {
      callFrame = frames.find((f) => f && f.type === FRAME.TOOL_CALL && f.callId === target.callId) || null;
    }
    const rawArgs = callFrame ? callFrame.args : target.args;
    const targetKey = String(args.argKey || v4Ptr.argKey || '').trim();
    if (targetKey && rawArgs && typeof rawArgs === 'object' && !Array.isArray(rawArgs)) {
      if (!(targetKey in rawArgs)) {
        return {
          ok: false,
          code: 'ARG_KEY_NOT_FOUND',
          ptr: v4Ptr.ptr,
          argKey: targetKey,
          availableKeys: Object.keys(rawArgs),
        };
      }
      const val = rawArgs[targetKey];
      const valText = typeof val === 'string' ? val : JSON.stringify(val, null, 2);
      const sliced = sliceLargeString(valText, args.startLine, args.limit, MAX_ARGS_CHARS);
      return {
        ok: true,
        ptr: v4Ptr.basePtr,
        source: 'v4log',
        toolName: (callFrame && callFrame.name) || target.name || 'tool',
        argKey: targetKey,
        ...sliced,
      };
    }
    const fullText = typeof rawArgs === 'string' ? rawArgs : JSON.stringify(rawArgs ?? {}, null, 2);
    const sliced = sliceLargeString(fullText, args.startLine, args.limit, MAX_ARGS_CHARS);
    return {
      ok: true,
      ptr: v4Ptr.basePtr,
      source: 'v4log',
      toolName: (callFrame && callFrame.name) || target.name || 'tool',
      ...sliced,
    };
  }

  const rawBody = String(target.content ?? target.text ?? '');
  if (mode === 'slice') {
    const sliced = sliceTextUtf8ByLines(rawBody, {
      startLine: args.startLine,
      limit: args.limit,
      maxBytes: args.maxBytes,
      offsetBytes: args.offsetBytes,
      offsetChars: args.offsetChars,
      prettyPrint: args.prettyPrint === true,
    });
    return {
      ok: true,
      ptr: v4Ptr.basePtr,
      source: 'v4log',
      toolName: target.name || target.type || 'frame',
      ...sliced,
    };
  }

  if (mode === 'grep') {
    const pattern = String(args.pattern || '').trim();
    if (!pattern) return { ok: false, code: 'INVALID_ARGS', error: 'mode="grep" 需要非空 pattern' };
    const gr = grepTextByLines(rawBody, {
      pattern,
      contextLines: args.contextLines,
      maxHits: args.limit || 50,
    });
    return {
      ok: true,
      ptr: v4Ptr.basePtr,
      source: 'v4log',
      toolName: target.name || target.type || 'frame',
      ...gr,
    };
  }

  return { ok: false, code: 'INVALID_MODE', error: `不支持的 mode="${mode}"` };
}

export function createToolLogReadDef({
  getClient = getActiveToolLogClient,
  store = null,
  getStore = null,
  dataDir = null,
  getPinRegistry = null,
} = {}) {
  const resolveClient = () => (typeof getClient === 'function' ? getClient() : getClient) || getActiveToolLogClient();
  const resolveStore = () => (typeof getStore === 'function' ? getStore() : store) || globalThis.__agentSoulStore || null;
  const resolvePinRegistry = (execCtx) => {
    if (execCtx && execCtx.pinRegistry && typeof execCtx.pinRegistry.pin === 'function') {
      return execCtx.pinRegistry;
    }
    if (typeof getPinRegistry === 'function') {
      const r = getPinRegistry(execCtx?.sessionId);
      if (r) return r;
    }
    return getFallbackPinRegistry(execCtx?.sessionId || 'default');
  };

  return {
    name: 'tool_log_read',
    description:
      '按 tool: 或老会话 v4log: 门牌回查被折叠的工具原始输出、历史大入参、PTC 子调用树，跨分卷检索，或显式钉住/解除钉住（pin/unpin）重要材料（只读）。',
    parameters: {
      type: 'object',
      properties: {
        ptr: {
          type: 'string',
          description: '工具门牌 tool:<shardId>:<sessionId>#call=<callId>[:args.<key>] 或老帧门牌 v4log:<sessionId>#seq=<seq>[:args.<key>]',
        },
        filePath: {
          type: 'string',
          description: 'mode="pin"/"unpin" 时可选传入文件路径进行钉住或解除钉住',
        },
        mode: {
          type: 'string',
          enum: ['slice', 'grep', 'args', 'children', 'search', 'pin', 'unpin'],
          description: '回查/控折模式：slice（默认，支持 offsetBytes 续读）| grep（命中居中窗口）| args | children | search | pin | unpin',
        },
        startLine: { type: 'integer', description: 'slice/args 起始行号（1-based，默认 1）' },
        limit: { type: 'integer', description: 'slice/search 最多返回行数或条数（slice 上限 200）' },
        maxBytes: { type: 'integer', description: 'slice 字节上限（默认 16384，上限 16384）' },
        offsetBytes: { type: 'integer', description: 'slice 字节续读游标（0-based，配合 nextOffsetBytes 完整翻阅单行超大 JSON）' },
        offsetChars: { type: 'integer', description: 'slice 字符续读游标（0-based）' },
        prettyPrint: { type: 'boolean', description: 'slice 遇到单行超大 JSON 时是否自动漂亮展开按行分页' },
        pattern: { type: 'string', description: 'grep 或 search 的检索关键词' },
        contextLines: { type: 'integer', description: 'grep 上下文行数（默认 2，上限 10）' },
        argKey: { type: 'string', description: 'mode="args" 时指定要回查的单个入参键名' },
        onlyFailed: { type: 'boolean', description: 'children 或 search 时是否仅看失败记录' },
        sessionId: { type: 'string', description: 'mode="search" 时可选限定会话 ID' },
        toolName: { type: 'string', description: 'mode="search" 时可选限定工具名' },
        pin: { type: 'boolean', description: 'mode="slice"/"grep" 时顺手钉住该目标（默认 false）' },
        reason: { type: 'string', description: 'mode="pin" 时可选说明钉住原因' },
        ttlTurns: { type: 'integer', description: 'mode="pin" 跨回合存活数（默认 3，上限 3）' },
        all: { type: 'boolean', description: 'mode="unpin" 时传 true 清空全部 pin 槽位' },
      },
    },
    digest: {
      kind: 'text',
      targetArgs: ['ptr', 'filePath', 'mode', 'pattern'],
      foldPolicy: 'never',
      tier: 0,
    },
    handler: async (args = {}, execCtx = null) => {
      const client = resolveClient();
      const activeStore = resolveStore();
      const rawMode = args.mode != null ? String(args.mode).trim().toLowerCase() : '';
      const ptr = String(args.ptr || '').trim();
      const filePath = String(args.filePath || '').trim();
      const pinReg = resolvePinRegistry(execCtx);

      // ── Layer 4: pin / unpin 显式主权 ────────────────────────────────────
      if (rawMode === 'unpin') {
        const res = pinReg.unpin({ ptr, filePath, all: args.all === true });
        return { ...res, mode: 'unpin' };
      }

      if (rawMode === 'pin') {
        if (!ptr && !filePath) {
          return { ok: false, code: 'INVALID_ARGS', error: 'mode="pin" 需要传入 ptr 或 filePath' };
        }
        const alreadyMasked = Boolean(
          ptr && (
            (execCtx && typeof execCtx.isPtrMasked === 'function' && execCtx.isPtrMasked(ptr))
            || (execCtx && execCtx.foldingFeedbackState && execCtx.foldingFeedbackState.committedMaskedKeys?.has?.(ptr))
          )
        );
        // 单调前缀规则：若目标在历史前缀里已经被折成 [TOOL_REF]，绝不改写历史旧帧，
        // 而是由本次 pin 返回值在尾部以 append-only 形式带出核心原文片段（上限 24KB）。
        let appendOnlyText = null;
        let appendOnlyTruncated = false;
        if (alreadyMasked && ptr) {
          const fetched = await fetchRawOutputForPtr(ptr, { client, store: activeStore, dataDir });
          if (fetched && typeof fetched.text === 'string') {
            const cap = pinReg.maxBytes || MAX_PIN_BYTES;
            appendOnlyTruncated = Buffer.byteLength(fetched.text, 'utf8') > cap;
            appendOnlyText = truncateUtf8Safe(fetched.text, cap);
          }
        }
        const pinRes = pinReg.pin({
          ptr,
          filePath,
          reason: args.reason || '',
          ttlTurns: args.ttlTurns,
          alreadyMasked,
          appendOnlyRef: alreadyMasked && appendOnlyText ? `append:${ptr}` : null,
        });
        return {
          ...pinRes,
          mode: 'pin',
          alreadyMasked,
          ...(alreadyMasked ? { appendOnly: true } : {}),
          ...(appendOnlyText !== null ? { text: appendOnlyText, truncated: appendOnlyTruncated } : {}),
        };
      }

      if (rawMode === 'search') {
        const query = String(args.pattern || args.query || '').trim();
        const res = await client.search({
          query,
          sessionId: args.sessionId ? String(args.sessionId).trim() : undefined,
          toolName: args.toolName ? String(args.toolName).trim() : undefined,
          onlyFailed: args.onlyFailed === true,
          limit: Math.max(1, Math.min(50, Number(args.limit) || 20)),
        });
        return res || { ok: false, error: 'tool log search unavailable' };
      }

      if (Array.isArray(args.ptrs) && args.ptrs.length > 0) {
        return batchReadV4LogFrames(args.ptrs, {
          kernel: execCtx?.kernel || null,
          store: activeStore,
          dataDir,
          maxBytes: args.maxBytes && Number(args.maxBytes) > 0 ? Number(args.maxBytes) : BATCH_OPEN_DEFAULT_MAX_BYTES,
          timeoutMs: args.timeoutMs && Number(args.timeoutMs) > 0 ? Number(args.timeoutMs) : 4000,
        });
      }

      if (!ptr) {
        return { ok: false, code: 'INVALID_TOOL_PTR', error: `mode="${rawMode || 'slice'}" 需要传入有效 ptr 门牌` };
      }

      // Layer 3: 抖动自愈通知（若回读了本回合刚被遮蔽的 ptr）
      const notifyReread = (targetPtr) => {
        if (execCtx && typeof execCtx.onRereadPtr === 'function') {
          try { execCtx.onRereadPtr(targetPtr, filePath); } catch { /* ignore */ }
        } else if (execCtx && execCtx.foldingFeedbackState) {
          recordRereadOfMaskedPtr(execCtx.foldingFeedbackState, targetPtr, filePath, execCtx.step || 0);
        }
      };

      const attachPinIfRequested = (result, targetPtr) => {
        if (!result || !result.ok || args.pin !== true) return result;
        const pinRes = pinReg.pin({
          ptr: targetPtr || ptr,
          filePath,
          reason: args.reason || 'pinned_on_read',
          ttlTurns: args.ttlTurns,
          alreadyMasked: false,
        });
        return {
          ...result,
          pinned: pinRes.pinned || null,
          evicted: pinRes.evicted || null,
          activePins: pinRes.activePins || [],
        };
      };

      // 兼容老帧运行期虚拟折叠门牌 v4log:<sessionId>#seq=<seq>[:args.<key>]
      const v4Parsed = tryParseV4LogPtr(ptr);
      if (v4Parsed) {
        const effMode = rawMode || (v4Parsed.argKey ? 'args' : 'slice');
        if (effMode === 'slice' || effMode === 'grep') notifyReread(v4Parsed.basePtr);
        const res = await handleV4LogRead(v4Parsed, effMode, args, { store: activeStore, dataDir });
        return (effMode === 'slice' || effMode === 'grep') ? attachPinIfRequested(res, v4Parsed.basePtr) : res;
      }

      const parsed = tryParseToolPtr(ptr);
      if (!parsed) {
        return { ok: false, code: 'INVALID_TOOL_PTR', error: `非法工具门牌格式: ${ptr}` };
      }

      const mode = rawMode || (parsed.argKey ? 'args' : 'slice');
      if (mode === 'slice' || mode === 'grep') notifyReread(parsed.basePtr);

      if (mode === 'slice') {
        const limit = Math.max(1, Math.min(MAX_SLICE_LIMIT, Number(args.limit) || 100));
        const maxBytes = Math.max(256, Math.min(MAX_SLICE_BYTES, Number(args.maxBytes) || MAX_SLICE_BYTES));
        const startLine = Math.max(1, Number(args.startLine) || 1);
        const wantsBytePaging = (args.offsetBytes !== undefined && args.offsetBytes !== null)
          || (args.offsetChars !== undefined && args.offsetChars !== null)
          || args.prettyPrint === true;

        if (wantsBytePaging) {
          const fetched = await fetchRawOutputForPtr(parsed.basePtr, { client, store: activeStore, dataDir });
          if (fetched) {
            const sliced = sliceTextUtf8ByLines(fetched.text, {
              startLine,
              limit,
              maxBytes,
              offsetBytes: args.offsetBytes,
              offsetChars: args.offsetChars,
              prettyPrint: args.prettyPrint === true,
            });
            return attachPinIfRequested({
              ok: true,
              ptr: parsed.basePtr,
              source: fetched.source,
              toolName: fetched.toolName,
              ...sliced,
            }, parsed.basePtr);
          }
        }

        const res = await client.slice(parsed.basePtr, { startLine, limit, maxBytes });
        if (res && res.ok) {
          // 检测返回结果为单行超大 JSON 被行首硬截断的情况，自动升级为字节无损续读分页
          const isSingleLineClipped = Number(res.totalLines) <= 3 && Number(res.totalBytes) > maxBytes && res.truncated;
          if (isSingleLineClipped) {
            const fetched = await fetchRawOutputForPtr(parsed.basePtr, { client, store: activeStore, dataDir });
            if (fetched) {
              const sliced = sliceTextUtf8ByLines(fetched.text, {
                startLine,
                limit,
                maxBytes,
                offsetBytes: args.offsetBytes,
                offsetChars: args.offsetChars,
                prettyPrint: args.prettyPrint === true,
              });
              return attachPinIfRequested({
                ok: true,
                ptr: parsed.basePtr,
                source: fetched.source,
                toolName: fetched.toolName || res.toolName,
                ...sliced,
              }, parsed.basePtr);
            }
          }
          return attachPinIfRequested(res, parsed.basePtr);
        }
        if (!isAmbiguousResponse(res) && !isPrunedOrArchivedResponse(res)) {
          const fb = await tryFallbackToolPtrFromFrames(parsed, ptr, 'slice', {
            startLine,
            limit,
            maxBytes,
            offsetBytes: args.offsetBytes,
            offsetChars: args.offsetChars,
            prettyPrint: args.prettyPrint === true,
          }, { store: activeStore, dataDir });
          if (fb) return attachPinIfRequested(fb, parsed.basePtr);
        }
        return formatUnavailable(res, ptr);
      }

      if (mode === 'grep') {
        const pattern = String(args.pattern || '').trim();
        if (!pattern) return { ok: false, code: 'INVALID_ARGS', error: 'mode="grep" 需要非空 pattern' };
        const contextLines = Math.max(0, Math.min(10, Number(args.contextLines ?? 2)));
        const maxHits = Math.max(1, Math.min(100, Number(args.limit) || 50));

        // 先尝试取回完整原文做居中窗口匹配（避免单行大 JSON 在 Rust 端从行首 512B 截断丢失行尾关键词）
        const fetched = await fetchRawOutputForPtr(parsed.basePtr, { client, store: activeStore, dataDir });
        if (fetched && typeof fetched.text === 'string' && fetched.text.length > 0) {
          const gr = grepTextByLines(fetched.text, { pattern, contextLines, maxHits });
          return attachPinIfRequested({
            ok: true,
            ptr: parsed.basePtr,
            source: fetched.source,
            toolName: fetched.toolName,
            ...gr,
          }, parsed.basePtr);
        }

        const res = await client.grep(parsed.basePtr, { pattern, contextLines, maxHits });
        if (res && res.ok) return attachPinIfRequested(res, parsed.basePtr);
        if (!isAmbiguousResponse(res) && !isPrunedOrArchivedResponse(res)) {
          const fb = await tryFallbackToolPtrFromFrames(parsed, ptr, 'grep', { pattern, contextLines, limit: maxHits }, { store: activeStore, dataDir });
          if (fb) return attachPinIfRequested(fb, parsed.basePtr);
        }
        return formatUnavailable(res, ptr);
      }

      if (mode === 'args') {
        const res = await client.get({ ptr: parsed.basePtr });
        if (!res || !res.ok || !res.record) {
          if (!isAmbiguousResponse(res) && !isPrunedOrArchivedResponse(res)) {
            const fb = await tryFallbackToolPtrFromFrames(parsed, ptr, 'args', args, { store: activeStore, dataDir });
            if (fb) return fb;
          }
          return formatUnavailable(res, ptr);
        }
        const rec = res.record;
        let parsedArgs = null;
        try { parsedArgs = JSON.parse(rec.rawArgsJson || '{}'); } catch { parsedArgs = rec.rawArgsJson; }
        const targetKey = String(args.argKey || parsed.argKey || '').trim();
        if (targetKey && parsedArgs && typeof parsedArgs === 'object' && !Array.isArray(parsedArgs)) {
          if (!(targetKey in parsedArgs)) {
            return {
              ok: false,
              code: 'ARG_KEY_NOT_FOUND',
              ptr,
              argKey: targetKey,
              availableKeys: Object.keys(parsedArgs),
            };
          }
          const val = parsedArgs[targetKey];
          const valText = typeof val === 'string' ? val : JSON.stringify(val, null, 2);
          const sliced = sliceLargeString(valText, args.startLine, args.limit, MAX_ARGS_CHARS);
          return {
            ok: true,
            ptr: rec.ptr,
            toolName: rec.toolName,
            argKey: targetKey,
            ...sliced,
          };
        }
        const fullText = typeof parsedArgs === 'string' ? parsedArgs : JSON.stringify(parsedArgs, null, 2);
        const sliced = sliceLargeString(fullText, args.startLine, args.limit, MAX_ARGS_CHARS);
        return {
          ok: true,
          ptr: rec.ptr,
          toolName: rec.toolName,
          ...sliced,
        };
      }

      if (mode === 'children') {
        const res = await client.children(parsed.basePtr, { onlyFailed: args.onlyFailed === true });
        if (!res || !res.ok) return formatUnavailable(res, ptr);
        return res;
      }

      return { ok: false, code: 'INVALID_MODE', error: `不支持的 mode="${mode}"` };
    },
  };
}

export function registerToolLogReadTool(registry, opts = {}) {
  if (!registry || typeof registry.register !== 'function') {
    throw new Error('registerToolLogReadTool 需要有效的 ToolRegistry');
  }
  if (registry.tools && registry.tools.has('tool_log_read')) return () => {};
  return registry.register(createToolLogReadDef(opts));
}
