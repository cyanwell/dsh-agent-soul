// 绿区独立模块：工具输出按需展开 HTTP 路由与前端历史帧轻量化映射（Design §§9.1, 10.1）
//
// 数据源优先级（GET /api/sessions/:id/tool-outputs/:callId）：
//   1. 进程内 200 条 LRU（loop.getToolOutput）→ source='lru'
//   2. Domain 5 滚动分卷库（按帧上 toolPtr 或 (sessionId, callId) 亚毫秒解压）→ source='tool-store'
//      （已超期淘汰/归档分卷优雅返回 HTTP 410 + TOOL_SHARD_PRUNED / TOOL_SHARD_ARCHIVED）
//   3. 老会话 frames.jsonl 尾读 2000 帧兜底 → source='frames'

import { FRAME } from '../session/frame.mjs';
import { getActiveToolLogClient } from '../tools/digest-protocol.mjs';

/**
 * 历史帧列表展示映射（GET /api/session/:id/frames）：
 * 保证新轻量指针帧在 shell.html / echo.html 工具卡片中无空白、首屏体积降 90%。
 */
export function normalizeFramesForUi(frames) {
  if (!Array.isArray(frames)) return [];
  return frames.map((f) => {
    if (!f || typeof f !== 'object') return f;
    if (f.type === FRAME.TOOL_RESULT) {
      const displayContent = (typeof f.inlineContent === 'string' && f.inlineContent)
        ? f.inlineContent
        : (typeof f.pointerText === 'string' && f.pointerText
            ? f.pointerText
            : String(f.content ?? ''));
      if (displayContent !== f.content || (f.toolPtr && f.folded === undefined)) {
        return {
          ...f,
          content: displayContent,
          ...(f.toolPtr ? { toolPtr: f.toolPtr, folded: Boolean(f.folded) } : {}),
        };
      }
      return f;
    }
    if (f.type === FRAME.TOOL_CALL && f.foldedArgs && typeof f.foldedArgs === 'object') {
      return {
        ...f,
        args: f.foldedArgs,
        folded: true,
      };
    }
    return f;
  });
}

function scanSessionFramesForCall(store, sid, callId) {
  let frames = [];
  try {
    const tf = typeof store.tailFrames === 'function' ? store.tailFrames(sid, 2000) : null;
    if (tf && Array.isArray(tf.frames)) frames = tf.frames;
    else {
      const loaded = store.load(sid);
      if (loaded && Array.isArray(loaded.frames)) frames = loaded.frames;
    }
  } catch { frames = []; }

  let callFrame = null;
  let resultFrame = null;
  for (let i = frames.length - 1; i >= 0; i--) {
    const f = frames[i];
    if (!f || f.callId !== callId) continue;
    if (!resultFrame && f.type === FRAME.TOOL_RESULT) resultFrame = f;
    if (!callFrame && f.type === FRAME.TOOL_CALL) callFrame = f;
    if (resultFrame && callFrame) break;
  }
  return { callFrame, resultFrame };
}

function defaultRedactText(raw) {
  return String(raw == null ? '' : raw)
    .replace(/\b(?:sk|rk|pk)-[A-Za-z0-9._-]{8,}\b/g, 'key-***')
    .replace(/\bAIza[0-9A-Za-z_-]{12,}\b/g, 'key-***')
    .replace(/\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b/g, 'jwt-***')
    .replace(/(bearer\s+)[A-Za-z0-9._-]{8,}/gi, '$1***');
}

function defaultSliceUtf8(str, maxBytes) {
  const s = String(str == null ? '' : str);
  const buf = Buffer.from(s, 'utf8');
  if (buf.byteLength <= maxBytes) return { text: s, truncated: false };
  return { text: buf.subarray(0, maxBytes).toString('utf8'), truncated: true };
}

function defaultSanitizeArgs(args) {
  if (args == null || typeof args !== 'object') return args;
  if (Array.isArray(args)) return args.map(defaultSanitizeArgs);
  const out = {};
  for (const [k, v] of Object.entries(args)) {
    if (/(?:api[_-]?key|token|secret|password|passwd|auth)/i.test(k)) {
      out[k] = '***';
    } else if (typeof v === 'string') {
      out[k] = defaultRedactText(v);
    } else if (v && typeof v === 'object') {
      out[k] = defaultSanitizeArgs(v);
    } else {
      out[k] = v;
    }
  }
  return out;
}

/**
 * 处理 GET /api/sessions/:id/tool-outputs/:callId（供 server.mjs 极简委托调用）。
 */
export async function handleToolOutputsHttp(req, res, {
  sidRaw,
  callIdRaw,
  url,
  store,
  loop,
  toolLogClient = null,
  isLoopbackReq,
  json,
  redactArtifactText = defaultRedactText,
  sliceUtf8ByMaxBytes = defaultSliceUtf8,
  sanitizeToolArgsForHttp = defaultSanitizeArgs,
  maxHttpBytes = 256 * 1024,
}) {
  if (!isLoopbackReq(req)) {
    return json(res, 403, { ok: false, error: '只接受本机回环读取工具输出' });
  }
  let sid = '';
  let callId = '';
  try {
    sid = decodeURIComponent(sidRaw).trim();
    callId = decodeURIComponent(callIdRaw).trim();
  } catch {
    return json(res, 400, { ok: false, error: '非法 sessionId 或 callId 编码' });
  }
  if (!/^[\w-]+$/.test(sid)) {
    return json(res, 400, { ok: false, error: '非法 sessionId' });
  }
  if (!callId || callId.length > 160 || /[\\/\0\r\n]/.test(callId) || callId.includes('..')) {
    return json(res, 400, { ok: false, error: '非法 callId' });
  }

  // 严格 session 校验：会话必须在 store 中真实存在，防止越权探测
  const sessExists = (() => {
    try {
      if (typeof store.tailFrames === 'function') return Boolean(store.tailFrames(sid, 1));
      return Boolean(store.load(sid));
    } catch {
      return false;
    }
  })();
  if (!sessExists) {
    return json(res, 404, { ok: false, code: 'SESSION_NOT_FOUND', error: '会话不存在' });
  }

  const rawMaxBytes = Number(url.searchParams.get('maxBytes'));
  const maxBytes = Number.isFinite(rawMaxBytes) && rawMaxBytes > 0
    ? Math.max(1024, Math.min(maxHttpBytes, Math.floor(rawMaxBytes)))
    : maxHttpBytes;

  // 1. 内存 LRU 快路径
  let record = (loop && typeof loop.getToolOutput === 'function')
    ? loop.getToolOutput(sid, callId)
    : null;
  let source = 'lru';

  // 2. Domain 5 滚动分卷库（优先按帧上的 toolPtr 直达，其次按 (sessionId, callId) 查）
  let scanned = null;
  if (!record) {
    scanned = scanSessionFramesForCall(store, sid, callId);
    const frameToolPtr = (scanned.resultFrame && scanned.resultFrame.toolPtr)
      || (scanned.callFrame && scanned.callFrame.toolPtr)
      || null;
    const client = toolLogClient || (loop && loop.__toolLogClient) || getActiveToolLogClient();
    if (client && typeof client.get === 'function') {
      try {
        const resStore = frameToolPtr
          ? await client.get({ ptr: frameToolPtr })
          : await client.get({ sessionId: sid, callId });
        if (resStore && resStore.ok && resStore.record && resStore.record.sessionId === sid) {
          const rec = resStore.record;
          let parsedArgs = {};
          try { parsedArgs = JSON.parse(rec.rawArgsJson || '{}'); } catch { parsedArgs = rec.rawArgsJson; }
          source = 'tool-store';
          record = {
            sessionId: sid,
            callId,
            name: rec.toolName || 'tool',
            tool: rec.toolName || 'tool',
            args: parsedArgs,
            ok: Boolean(rec.ok),
            content: String(rec.rawOutput ?? ''),
            fullLength: String(rec.rawOutput ?? '').length,
            durationMs: Number.isFinite(Number(rec.durationMs)) ? Math.round(Number(rec.durationMs)) : null,
            toolPtr: rec.ptr || frameToolPtr || null,
            createdAt: rec.createdAt || null,
          };
        } else if (resStore && (resStore.code === 'TOOL_SHARD_PRUNED' || resStore.code === 'TOOL_SHARD_ARCHIVED')) {
          return json(res, 410, {
            ok: false,
            code: resStore.code,
            sessionId: sid,
            callId,
            shardId: resStore.shardId || null,
            ...(resStore.archivePath ? { archivePath: resStore.archivePath } : {}),
            toolPtr: frameToolPtr,
            note: resStore.note || (resStore.code === 'TOOL_SHARD_ARCHIVED'
              ? '该分卷已归档至冷备目录，请以对话内折叠摘要为准'
              : '该分卷已超期清理，请以对话内折叠摘要为准'),
            fallbackSummary: scanned.resultFrame
              ? (scanned.resultFrame.pointerText || scanned.resultFrame.digestSummary || '')
              : '',
          }, { 'Cache-Control': 'no-store' });
        }
      } catch { /* 回退 frames.jsonl */ }
    }
  }

  // 3. 老会话兜底扫 frames.jsonl（未走 Domain 5 的历史帧）
  if (!record) {
    source = 'frames';
    const { callFrame, resultFrame } = scanned || scanSessionFramesForCall(store, sid, callId);
    if (resultFrame) {
      const rawContent = String(resultFrame.inlineContent ?? resultFrame.content ?? resultFrame.pointerText ?? '');
      record = {
        sessionId: sid,
        callId,
        name: String(resultFrame.name || (callFrame && callFrame.name) || 'tool'),
        tool: String(resultFrame.name || (callFrame && callFrame.name) || 'tool'),
        args: (callFrame && (callFrame.args || callFrame.foldedArgs)) || {},
        ok: resultFrame.ok !== undefined ? Boolean(resultFrame.ok) : !rawContent.startsWith('[失败] '),
        content: rawContent,
        fullLength: Number.isFinite(Number(resultFrame.fullLength)) ? Number(resultFrame.fullLength) : rawContent.length,
        durationMs: Number.isFinite(Number(resultFrame.durationMs)) ? Number(resultFrame.durationMs) : null,
        toolPtr: resultFrame.toolPtr || null,
        createdAt: resultFrame.t ? new Date(resultFrame.t).toISOString() : null,
      };
    }
  }

  if (!record || record.sessionId !== sid) {
    return json(res, 404, { ok: false, code: 'TOOL_OUTPUT_NOT_FOUND', error: '找不到该会话的工具调用输出' });
  }

  const sanitizedOutput = redactArtifactText(record.content ?? record.output ?? '');
  const sliced = sliceUtf8ByMaxBytes(sanitizedOutput, maxBytes);
  const sanitizedArgs = sanitizeToolArgsForHttp(record.args);

  return json(res, 200, {
    ok: true,
    sessionId: sid,
    callId,
    tool: record.name || record.tool || 'tool',
    name: record.name || record.tool || 'tool',
    args: sanitizedArgs,
    okResult: Boolean(record.ok),
    durationMs: record.durationMs ?? null,
    output: sliced.text,
    content: sliced.text,
    fullLength: Number.isFinite(Number(record.fullLength)) ? Number(record.fullLength) : sanitizedOutput.length,
    totalBytes: sliced.totalBytes,
    returnedBytes: sliced.returnedBytes,
    maxBytes,
    truncated: Boolean(sliced.truncated || record.storageTruncated),
    source,
    ...(record.toolPtr ? { toolPtr: record.toolPtr } : {}),
    createdAt: record.createdAt || null,
  }, { 'Cache-Control': 'no-store' });
}
