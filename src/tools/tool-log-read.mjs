// 专用工具日志回查工具：tool_log_read（Design §7.6）
//
// 只读、并行安全，自身声明 foldPolicy: 'turn-end'（翻完原文下轮自动折回指针，零回流膨胀）。
// 同时支持新协议 Domain 5 门牌（tool:<shardId>:<sid>#call=<cid>）与老帧虚拟折叠门牌（v4log:<sid>#seq=<n>）。

import fs from 'node:fs';
import path from 'node:path';
import { getActiveToolLogClient, tryParseToolPtr } from './digest-protocol.mjs';
import { FRAME } from '../session/frame.mjs';

export const TOOL_LOG_READ_MANUAL_NOTE =
  '【折叠工具回查协议】历史上下文中的 `[TOOL_REF tool:...]`、`[TOOL_REF v4log:...]` 或 `[FOLDED_ARG:... ref=...]` 为确定性折叠指针。' +
  '需查看原文、检索细节、回看大入参或钻取 PTC 子调用时，调用 `tool_log_read(ptr, mode="slice"|"grep"|"args"|"children"|"search")`；' +
  '严禁把 `[FOLDED_ARG:...]` 占位符直接当真实参数传给任何写入工具。';

const MAX_SLICE_LIMIT = 200;
const MAX_SLICE_BYTES = 16 * 1024;
const MAX_ARGS_CHARS = 16 * 1024;
const V4LOG_PTR_RE = /^v4log:([A-Za-z0-9._~-]{1,128})#seq=(\d{1,12})(?::args\.([A-Za-z0-9_.-]{1,128}))?$/;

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

function sliceTextUtf8ByLines(text, { startLine = 1, limit = 100, maxBytes = MAX_SLICE_BYTES } = {}) {
  const raw = String(text ?? '');
  const lines = raw ? raw.split(/\r?\n/) : [];
  const totalLines = lines.length;
  const st = Math.max(1, Math.floor(Number(startLine) || 1));
  const lim = Math.max(1, Math.min(MAX_SLICE_LIMIT, Math.floor(Number(limit) || 100)));
  const cap = Math.max(256, Math.min(MAX_SLICE_BYTES, Math.floor(Number(maxBytes) || MAX_SLICE_BYTES)));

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
    totalLines,
    totalBytes: Buffer.byteLength(raw, 'utf8'),
    truncated,
  };
}

function grepTextByLines(text, { pattern, contextLines = 2, maxHits = 50 } = {}) {
  const raw = String(text ?? '');
  const lines = raw ? raw.split(/\r?\n/) : [];
  const ctx = Math.max(0, Math.min(10, Math.floor(Number(contextLines ?? 2))));
  const lim = Math.max(1, Math.min(100, Math.floor(Number(maxHits) || 50)));

  let matcher;
  try {
    const re = new RegExp(pattern, 'i');
    matcher = (line) => re.test(line);
  } catch {
    const needle = String(pattern).toLowerCase();
    matcher = (line) => line.toLowerCase().includes(needle);
  }

  const matches = [];
  let totalHits = 0;
  for (let i = 0; i < lines.length; i++) {
    if (!matcher(lines[i])) continue;
    totalHits += 1;
    if (matches.length < lim) {
      const beforeStart = Math.max(0, i - ctx);
      const afterEnd = Math.min(lines.length, i + 1 + ctx);
      matches.push({
        line: i + 1,
        text: truncateUtf8Safe(lines[i], 512),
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

function loadSessionFramesReadonly(store, sessionId, dataDir = null) {
  if (store && typeof store.load === 'function') {
    try {
      const s = store.load(sessionId);
      if (s && Array.isArray(s.frames)) return s.frames;
    } catch { /* fall through */ }
  }
  const rootDir = (store && store.root)
    || (dataDir ? path.join(dataDir, 'sessions') : null)
    || (process.env.AGENT_SOUL_DATA ? path.join(process.env.AGENT_SOUL_DATA, 'sessions') : null);
  if (!rootDir) return null;
  const fp = path.join(rootDir, sessionId, 'frames.jsonl');
  if (!fs.existsSync(fp)) return null;
  const frames = [];
  try {
    const raw = fs.readFileSync(fp, 'utf8');
    for (const line of raw.split('\n')) {
      const s = line.trim();
      if (!s) continue;
      try { frames.push(JSON.parse(s)); } catch { /* ignore */ }
    }
    return frames;
  } catch {
    return null;
  }
}

function formatUnavailable(res, ptr) {
  const code = (res && res.code) || 'NOT_FOUND';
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
    code,
    ptr: ptr || null,
    error: (res && res.error) || '未找到对应的工具原始日志',
  };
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

function handleV4LogRead(v4Ptr, mode, args, { store, dataDir }) {
  const frames = loadSessionFramesReadonly(store, v4Ptr.sessionId, dataDir);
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
} = {}) {
  const resolveClient = () => (typeof getClient === 'function' ? getClient() : getClient) || getActiveToolLogClient();
  const resolveStore = () => (typeof getStore === 'function' ? getStore() : store) || globalThis.__agentSoulStore || null;

  return {
    name: 'tool_log_read',
    description:
      '按 tool: 或老会话 v4log: 门牌回查被折叠的工具原始输出、历史大入参、PTC 子调用树，或跨分卷倒序检索历史工具摘要（只读）。',
    parameters: {
      type: 'object',
      properties: {
        ptr: {
          type: 'string',
          description: '工具门牌 tool:<shardId>:<sessionId>#call=<callId>[:args.<key>] 或老帧门牌 v4log:<sessionId>#seq=<seq>[:args.<key>]（mode="search" 时可省）',
        },
        mode: {
          type: 'string',
          enum: ['slice', 'grep', 'args', 'children', 'search'],
          description: '回查模式：slice（默认行号分页，上限200行/16KB）| grep | args | children | search',
        },
        startLine: { type: 'integer', description: 'slice/args 起始行号（1-based，默认 1）' },
        limit: { type: 'integer', description: 'slice/search 最多返回行数或条数（slice 上限 200）' },
        maxBytes: { type: 'integer', description: 'slice 字节上限（默认 16384，上限 16384）' },
        pattern: { type: 'string', description: 'grep 或 search 的检索关键词' },
        contextLines: { type: 'integer', description: 'grep 上下文行数（默认 2，上限 10）' },
        argKey: { type: 'string', description: 'mode="args" 时指定要回查的单个入参键名' },
        onlyFailed: { type: 'boolean', description: 'children 或 search 时是否仅看失败记录' },
        sessionId: { type: 'string', description: 'mode="search" 时可选限定会话 ID' },
        toolName: { type: 'string', description: 'mode="search" 时可选限定工具名' },
      },
    },
    digest: {
      kind: 'text',
      targetArgs: ['ptr', 'mode', 'pattern'],
      foldPolicy: 'turn-end',
    },
    handler: async (args = {}) => {
      const client = resolveClient();
      const rawMode = args.mode != null ? String(args.mode).trim().toLowerCase() : '';
      const ptr = String(args.ptr || '').trim();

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

      if (!ptr) {
        return { ok: false, code: 'INVALID_TOOL_PTR', error: `mode="${rawMode || 'slice'}" 需要传入有效 ptr 门牌` };
      }

      // 兼容老帧运行期虚拟折叠门牌 v4log:<sessionId>#seq=<seq>[:args.<key>]
      const v4Parsed = tryParseV4LogPtr(ptr);
      if (v4Parsed) {
        const effMode = rawMode || (v4Parsed.argKey ? 'args' : 'slice');
        return handleV4LogRead(v4Parsed, effMode, args, { store: resolveStore(), dataDir });
      }

      const parsed = tryParseToolPtr(ptr);
      if (!parsed) {
        return { ok: false, code: 'INVALID_TOOL_PTR', error: `非法工具门牌格式: ${ptr}` };
      }

      const mode = rawMode || (parsed.argKey ? 'args' : 'slice');

      if (mode === 'slice') {
        const limit = Math.max(1, Math.min(MAX_SLICE_LIMIT, Number(args.limit) || 100));
        const maxBytes = Math.max(256, Math.min(MAX_SLICE_BYTES, Number(args.maxBytes) || MAX_SLICE_BYTES));
        const startLine = Math.max(1, Number(args.startLine) || 1);
        const res = await client.slice(parsed.basePtr, { startLine, limit, maxBytes });
        if (!res || !res.ok) return formatUnavailable(res, ptr);
        return res;
      }

      if (mode === 'grep') {
        const pattern = String(args.pattern || '').trim();
        if (!pattern) return { ok: false, code: 'INVALID_ARGS', error: 'mode="grep" 需要非空 pattern' };
        const contextLines = Math.max(0, Math.min(10, Number(args.contextLines ?? 2)));
        const maxHits = Math.max(1, Math.min(100, Number(args.limit) || 50));
        const res = await client.grep(parsed.basePtr, { pattern, contextLines, maxHits });
        if (!res || !res.ok) return formatUnavailable(res, ptr);
        return res;
      }

      if (mode === 'args') {
        const res = await client.get({ ptr: parsed.basePtr });
        if (!res || !res.ok || !res.record) return formatUnavailable(res, ptr);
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
