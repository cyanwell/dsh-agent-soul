// src/web/routes/composer-assist-routes.mjs —— Wave 9 输入框智能辅助轻量非阻塞后端路由
// ============================================================================
// 共享契约（供 Web 端与 Rust 原生桌面端共同复用）：
//   - POST /api/composer/predict  ：结合最近对话上下文预测下一句续写建议（单行 ≤ 120 字）
//   - POST /api/composer/enhance  ：将用户草稿润色增强为目标明确、边界清晰、可直接执行的提示词

import fs from 'node:fs/promises';
import path from 'node:path';
import {isDialogueFrame} from '../../memory/echo-context-scheduler.mjs';
import {buildAdvisor,predictLocally} from '../../harness/wanwo-advisor.mjs';

const PREDICT_PATH = '/api/composer/predict';
const ENHANCE_PATH = '/api/composer/enhance';
const PREDICT_TIMEOUT_MS = 6000;
const ENHANCE_TIMEOUT_MS = 18000;
const MAX_BODY_BYTES = 256 * 1024;
const MAX_CONTEXT_CHARS = 1600;
const MAX_RECENT_TURNS = 6;
const TAIL_READ_BYTES = 128 * 1024;
const MAX_SUGGESTION_CHARS = 120;
const MAX_ENHANCE_INPUT_CHARS = 8000;

export function isComposerAssistRoutePath(pathname) {
  const p = String(pathname || '');
  return p === PREDICT_PATH || p === ENHANCE_PATH;
}

function sendJson(res, status, payload, customJson) {
  if (res.writableEnded) return;
  if (typeof customJson === 'function') {
    customJson(res, status, payload, {'Cache-Control':'no-store'});
    return;
  }
  const body = JSON.stringify(payload);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Cache-Control': 'no-store',
  });
  res.end(body);
}

async function readJsonBody(req, customReadBody) {
  if (typeof customReadBody === 'function') {
    const raw = await customReadBody(req,{maxBytes:MAX_BODY_BYTES});
    if (raw && typeof raw === 'object') return raw;
    if (typeof raw === 'string') return raw.trim() ? JSON.parse(raw) : {};
    return {};
  }
  return await new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    let settled = false;
    const finish = (err, val) => {
      if (settled) return;
      settled = true;
      if (err) reject(err);
      else resolve(val);
    };
    req.on('data', (chunk) => {
      total += chunk.length;
      if (total > MAX_BODY_BYTES) {
        finish(Object.assign(new Error('PAYLOAD_TOO_LARGE'), { status: 413 }));
        return;
      }
      chunks.push(chunk);
    });
    req.on('end', () => {
      const text = Buffer.concat(chunks).toString('utf8').trim();
      if (!text) return finish(null, {});
      try {
        const parsed = JSON.parse(text);
        if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
          return finish(Object.assign(new Error('INVALID_JSON_OBJECT'), { status: 400 }));
        }
        finish(null, parsed);
      } catch {
        finish(Object.assign(new Error('INVALID_JSON'), { status: 400 }));
      }
    });
    req.on('error', (err) => finish(err));
  });
}

function splitProviderModelPair(rawProvider, rawModel) {
  let provider = String(rawProvider ?? '').trim();
  let model = String(rawModel ?? '').trim();
  if (!provider && model.includes('/')) {
    const idx = model.indexOf('/');
    const head = model.slice(0, idx).trim();
    const tail = model.slice(idx + 1).trim();
    if (head && tail) {
      provider = head;
      model = tail;
    }
  }
  return { provider, model };
}

/**
 * 模型解析优先级：
 *   1. 请求体显式 provider / model（model 为 "provider/modelId" 且 provider 为空时自动拆分）
 *   2. config.composer.<feature>.{ provider, model }（同上自动拆分）
 *   3. 当前生效 config.llm.{ provider, model }
 */
export function resolveComposerModel(body, config, featureKey) {
  const featureCfg = (config && config.composer && config.composer[featureKey]) || {};
  const llmCfg = (config && config.llm) || {};

  const reqPair = splitProviderModelPair(body && body.provider, body && body.model);
  const cfgPair = splitProviderModelPair(featureCfg.provider, featureCfg.model);
  const llmPair = splitProviderModelPair(llmCfg.provider, llmCfg.model);

  const provider = reqPair.provider || cfgPair.provider || llmPair.provider || '';
  const model = reqPair.model || cfgPair.model || llmPair.model || '';
  return { provider, model };
}

function sanitizeWorkspaceHint(raw) {
  const s = String(raw ?? '').trim();
  if (!s) return '';
  const cleaned = s.replace(/[\\/]+$/, '');
  if (!cleaned) return '';
  const base = path.basename(cleaned);
  return base && base !== '.' && base !== '..' ? base.slice(0, 80) : '';
}

function extractFrameText(frame) {
  if (!frame || typeof frame !== 'object') return '';
  const raw = frame.text ?? frame.content ?? frame.message ?? '';
  if (typeof raw === 'string') return raw.trim();
  if (Array.isArray(raw)) {
    const parts = [];
    for (const part of raw) {
      if (typeof part === 'string') parts.push(part);
      else if (part && typeof part === 'object' && typeof part.text === 'string') parts.push(part.text);
    }
    return parts.join('\n').trim();
  }
  return '';
}

function normalizeDialogueTurns(frames) {
  if (!Array.isArray(frames) || !frames.length) return [];
  const turns = [];
  for (const f of frames) {
    if (!isDialogueFrame(f)) continue;
    const roleRaw = String(f.type || f.role || '').toLowerCase();
    if (roleRaw !== 'user' && roleRaw !== 'assistant') continue;
    const text = extractFrameText(f);
    if (!text) continue;
    turns.push({ role: roleRaw, text });
  }
  if (!turns.length) return [];
  const recent = turns.slice(-MAX_RECENT_TURNS);
  const selected = [];
  let used = 0;
  for (let i = recent.length - 1; i >= 0; i--) {
    const item = recent[i];
    const perTurnCap = Math.min(480, Math.max(120, MAX_CONTEXT_CHARS - used));
    const compact = item.text.replace(/\s+/g, ' ').trim();
    if (!compact) continue;
    const clipped = compact.length > perTurnCap ? compact.slice(0, perTurnCap - 1) + '…' : compact;
    const lineLen = clipped.length + 12;
    if (used + lineLen > MAX_CONTEXT_CHARS && selected.length >= 2) break;
    selected.unshift({ role: item.role, text: clipped });
    used += lineLen;
    if (used >= MAX_CONTEXT_CHARS) break;
  }
  return selected;
}

async function readTailFramesAsyncFromDisk(filePath) {
  let fh;
  try {
    const st = await fs.stat(filePath);
    if (!st.isFile() || st.size <= 0) return [];
    const readLen = Math.min(st.size, TAIL_READ_BYTES);
    const start = Math.max(0, st.size - readLen);
    fh = await fs.open(filePath, 'r');
    const buf = Buffer.allocUnsafe(readLen);
    const { bytesRead } = await fh.read(buf, 0, readLen, start);
    let txt = buf.subarray(0, bytesRead).toString('utf8');
    if (start > 0) {
      const nl = txt.indexOf('\n');
      txt = nl >= 0 ? txt.slice(nl + 1) : '';
    }
    const frames = [];
    for (const line of txt.split(/\r?\n/)) {
      const s = line.trim();
      if (!s) continue;
      try {
        frames.push(JSON.parse(s));
      } catch { /* ignore truncated or malformed line */ }
    }
    return frames;
  } catch {
    return [];
  } finally {
    if (fh) await fh.close().catch(() => {});
  }
}

async function readRecentSessionDialogue(store, sessionId) {
  const sid = String(sessionId ?? '').trim();
  if (!sid || !store) return [];
  if (sid === '.' || sid === '..' || /[\\/\0]/.test(sid)) return [];

  try {
    if(typeof store.readHeader==='function'){
      const h=store.readHeader(sid)?.header;
      if(!h||h.id!==sid||h.revoked||h?.archived||h?.deleted||h?.accessDenied||h?.readable===false||h?.source?.chatKey||h?.source?.isGroup)return [];
    }
    if (typeof store.tailFramesAsync === 'function') {
      const res = await store.tailFramesAsync(sid, 24);
      return normalizeDialogueTurns(res && res.frames ? res.frames : res);
    }
    if (typeof store.dir!=='function'&&store.cache instanceof Map && store.cache.has(sid)) {
      const cached = store.cache.get(sid);
      if (cached && Array.isArray(cached.frames)) {
        return normalizeDialogueTurns(cached.frames.slice(-24));
      }
    }
    if (typeof store.dir === 'function') {
      const dir = store.dir(sid);
      if (dir) {
        const frames = await readTailFramesAsyncFromDisk(path.join(dir, 'frames.jsonl'));
        if (frames.length) return normalizeDialogueTurns(frames);
      }
    }
    if (typeof store.tailFrames === 'function') {
      const res = store.tailFrames(sid, 24);
      return normalizeDialogueTurns(res && res.frames ? res.frames : res);
    }
    if (typeof store.load === 'function') {
      const res = store.load(sid);
      return normalizeDialogueTurns(res && res.frames ? res.frames : res);
    }
  } catch {
    return [];
  }
  return [];
}

function formatContextBlock(turns, workspaceBase) {
  const lines = [];
  if (workspaceBase) {
    lines.push(`当前工作区目录名：${workspaceBase}`);
  }
  if (turns.length) {
    lines.push('最近对话摘录：');
    for (const t of turns) {
      lines.push(`${t.role === 'user' ? '用户' : '助手'}：${t.text}`);
    }
  }
  return lines.join('\n').slice(0, MAX_CONTEXT_CHARS);
}

/**
 * 清洗意图预测输出为单行干净续写建议（去代码块/引号/“建议：”等前缀，截断 ≤ 120 字）。
 */
export function cleanPredictSuggestion(raw) {
  let s = String(raw ?? '').trim();
  if (!s) return '';
  // 去除三反引号代码块包裹（保留内部内容）
  s = s.replace(/^```[a-zA-Z0-9_-]*\s*\r?\n?/, '').replace(/\r?\n?```\s*$/, '').trim();
  // 取第一条有内容的非空行
  const lines = s.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
  s = lines[0] || '';
  if (!s) return '';
  // 去除常见客套或标签前缀
  const prefixRe = /^(?:(?:建议|续写|预测|推荐|提示|下一步|下一句|用户输入|问题|Suggestion|Next|Prompt)\s*[:：\-—]\s*|[-*•]\s+)/i;
  for (let i = 0; i < 3; i++) {
    const next = s.replace(prefixRe, '').trim();
    if (next === s) break;
    s = next;
  }
  // 去除成对首尾引号或书名/方引号
  const quotePairs = [
    ['"', '"'],
    ["'", "'"],
    ['`', '`'],
    ['“', '”'],
    ['‘', '’'],
    ['「', '」'],
    ['『', '』'],
  ];
  for (let i = 0; i < 2; i++) {
    let stripped = false;
    for (const [l, r] of quotePairs) {
      if (s.startsWith(l) && s.endsWith(r) && s.length > l.length + r.length) {
        s = s.slice(l.length, s.length - r.length).trim();
        stripped = true;
        break;
      }
    }
    if (!stripped) break;
  }
  s = s.replace(/\s+/g, ' ').trim();
  if (s.length > MAX_SUGGESTION_CHARS) {
    s = s.slice(0, MAX_SUGGESTION_CHARS).trim();
  }
  return s;
}

function cleanEnhancedPrompt(raw, fallback) {
  let s = String(raw ?? '').trim();
  if (!s) return String(fallback ?? '').trim();
  // 若整段被单一三反引号包裹，剥离外层围栏
  const fence = /^```(?:[a-zA-Z0-9_-]*)?\r?\n([\s\S]*?)\r?\n```$/.exec(s);
  if (fence && fence[1] && fence[1].trim()) {
    s = fence[1].trim();
  }
  return s || String(fallback ?? '').trim();
}

function bindRequestAbort(req, res, timeoutMs) {
  const ac = new AbortController();
  let timedOut = false;
  let clientDisconnected = false;

  const onReqAborted = () => {
    clientDisconnected = true;
    ac.abort(new Error('CLIENT_ABORTED'));
  };
  const onResClose = () => {
    if (!res.writableEnded) {
      clientDisconnected = true;
      ac.abort(new Error('CLIENT_CLOSED'));
    }
  };
  req.on('aborted', onReqAborted);
  res.on('close', onResClose);

  const timer = setTimeout(() => {
    timedOut = true;
    ac.abort(new Error('TIMEOUT'));
  }, timeoutMs);
  if (typeof timer.unref === 'function') timer.unref();

  return {
    signal: ac.signal,
    isTimedOut: () => timedOut,
    isClientDisconnected: () => clientDisconnected,
    cleanup() {
      clearTimeout(timer);
      req.off('aborted', onReqAborted);
      res.off('close', onResClose);
    },
  };
}

export async function handleComposerAssistRoutes(req, res, url, ctx = {}) {
  const pathname = url && url.pathname ? url.pathname : '';
  if (!isComposerAssistRoutePath(pathname)) return false;

  const { config, store, loop, auth, isLoopbackReq, json, readBody } = ctx;

  if (req.method !== 'POST') {
    sendJson(res, 405, { ok: false, error: 'METHOD_NOT_ALLOWED' }, json);
    return true;
  }

  // 1. 强制回环校验（非回环返回 403）
  if (typeof isLoopbackReq === 'function' && !isLoopbackReq(req)) {
    sendJson(res, 403, { ok: false, code: 'FORBIDDEN_NON_LOOPBACK', error: '仅允许本机回环调用输入框智能辅助接口' }, json);
    return true;
  }

  // 2. 鉴权校验（未鉴权返回 401）
  if (auth && typeof auth.ok === 'function' && !auth.ok(req, url)) {
    sendJson(res, 401, { ok: false, code: 'UNAUTHORIZED', error: 'missing-or-bad-token' }, json);
    return true;
  }

  let body;
  try {
    body = await readJsonBody(req, readBody);
  } catch (err) {
    const status = (err && err.status) || 400;
    sendJson(res, status, { ok: false, error: (err && err.message) || 'INVALID_BODY' }, json);
    return true;
  }

  const t0 = Date.now();

  if (pathname === PREDICT_PATH) {
    const { provider, model } = resolveComposerModel(body, config, 'intentPredict');
    const sessionId = String(body.sessionId ?? '').trim();
    const explicitHint = sanitizeWorkspaceHint(body.workspaceHint);
    const workspaceBase = explicitHint || sanitizeWorkspaceHint(config && config.workspace);
    if (config?.composer?.intentPredict?.enabled===false&&body.localOnly!==true) {
      sendJson(res,200,{ok:true,source:'disabled',suggestion:'',model:'',provider:'',tookMs:0},json);
      return true;
    }
    if (body.localOnly===true) {
      const turns = sessionId ? await readRecentSessionDialogue(store,sessionId) : [];
      sendJson(res,200,{ok:true,suggestion:predictLocally(turns),source:'wanwo-local',provider:'',model:'',tookMs:Date.now()-t0},json);
      return true;
    }

    if (!sessionId) {
      sendJson(res, 200, { ok: true, suggestion: '', provider, model, tookMs: 0 }, json);
      return true;
    }

    const turns = await readRecentSessionDialogue(store, sessionId);
    if (!turns.length && !explicitHint) {
      sendJson(res, 200, { ok: true, suggestion: '', provider, model, tookMs: 0 }, json);
      return true;
    }

    const llmClient = loop && loop.llm;
    if (!llmClient || typeof llmClient.chat !== 'function') {
      sendJson(res, 503, { ok: false, error: 'LLM_UNAVAILABLE' }, json);
      return true;
    }

    const ctxText = formatContextBlock(turns, workspaceBase);
    const messages = [
      {
        role: 'system',
        content: [
          '你是输入框意图预测助手。根据当前会话最近对话与工作区名称，预测用户接下来最可能输入的一句简短指令或追问。',
          '要求：',
          '1. 只输出单行中文或与最近对话一致语言的自然用户输入，不超过 60 字；',
          '2. 严禁输出引号、代码块、“建议：”/“续写：”等前缀或任何解释说明；',
          '3. 若无法可靠预测，输出空字符串。',
        ].join('\n'),
      },
      {
        role: 'user',
        content: ctxText + '\n\n请直接输出用户最可能输入的下一句话：',
      },
    ];

    const guard = bindRequestAbort(req, res, PREDICT_TIMEOUT_MS);
    try {
      const reply = await llmClient.chat(messages, [], null, {
        provider,
        model,
        maxTokens: 96,
        temperature: 0.35,
        reasoningEffort: 'off',
        signal: guard.signal,
      });
      if (guard.isClientDisconnected() || res.writableEnded) return true;
      const rawText = (reply && (reply.text ?? reply.content)) || '';
      const suggestion = cleanPredictSuggestion(rawText) || predictLocally(turns);
      sendJson(res, 200, {
        ok: true,
        suggestion,
        provider,
        model,
        tookMs: Date.now() - t0,
      }, json);
    } catch (err) {
      if (guard.isClientDisconnected() || res.writableEnded) return true;
      if (guard.isTimedOut()) {
        sendJson(res, 504, { ok: false, code: 'TIMEOUT', error: '意图预测请求超时', tookMs: Date.now() - t0 }, json);
      } else {
        sendJson(res, 502, { ok: false, error: String((err && err.message) || 'PREDICT_FAILED').slice(0, 240) }, json);
      }
    } finally {
      guard.cleanup();
    }
    return true;
  }

  if (pathname === ENHANCE_PATH) {
    const rawText = typeof body.text === 'string' ? body.text : '';
    const trimmed = rawText.trim();
    if (!trimmed) {
      sendJson(res, 400, { ok: false, error: '待增强文本不能为空' }, json);
      return true;
    }
    if (rawText.length > MAX_ENHANCE_INPUT_CHARS) {
      sendJson(res, 400, { ok: false, error: `待增强文本超过长度上限（最多 ${MAX_ENHANCE_INPUT_CHARS} 字符）` }, json);
      return true;
    }

    if (body.localOnly===true||config?.composer?.promptEnhance?.enabled===false) {
      const advice = buildAdvisor(rawText,{mode:body.mode==='compact'?'compact':'balanced'});
      sendJson(res,200,{ok:true,source:'wanwo-local',original:rawText,...advice,provider:'',model:'',tookMs:Date.now()-t0},json);
      return true;
    }
    const { provider, model } = resolveComposerModel(body, config, 'promptEnhance');
    const llmClient = loop && loop.llm;
    if (!llmClient || typeof llmClient.chat !== 'function') {
      sendJson(res, 503, { ok: false, error: 'LLM_UNAVAILABLE' }, json);
      return true;
    }

    const sessionId = String(body.sessionId ?? '').trim();
    const workspaceBase = sanitizeWorkspaceHint(body.workspaceHint) || sanitizeWorkspaceHint(config && config.workspace);
    const turns = sessionId ? await readRecentSessionDialogue(store, sessionId) : [];
    const advice = buildAdvisor(rawText,{mode:'compact'});
    const ctxText = formatContextBlock(turns, workspaceBase);

    const messages = [
      {
        role: 'system',
        content: [
          '你是提示词增强专家。你的任务是将用户草稿润色并结构化增强为目标明确、边界清晰、验收标准具体、可直接执行的提示词。',
          ...(advice.planOnly ? ['用户明确限定只读或暂停执行。不得把问题改成执行指令。'] : []),
          ...(advice.suitable ? ['可供参考的本地检查项，仅限原文已涉及的任务范围。', ...advice.checks] : []),
          '硬性约束：',
          '1. 严格保持与用户输入相同的语言（中文输入输出中文，英文输入输出英文）；',
          '2. 结合提供的对话与工作区上下文补全必要约束，但严禁捏造上下文中不存在的文件路径、函数名、接口或事实；',
          '3. 只直接输出增强后的提示词正文，严禁输出“好的”“增强如下”“以下是润色后的版本”等任何外层客套、标题说明或多余包裹。',
        ].join('\n'),
      },
      {
        role: 'user',
        content: (ctxText ? `【参考上下文】\n${ctxText}\n\n` : '') + `【用户原始草稿】\n${rawText}`,
      },
    ];

    const guard = bindRequestAbort(req, res, ENHANCE_TIMEOUT_MS);
    try {
      const reply = await llmClient.chat(messages, [], null, {
        provider,
        model,
        maxTokens: 1024,
        temperature: 0.3,
        reasoningEffort: 'off',
        signal: guard.signal,
      });
      if (guard.isClientDisconnected() || res.writableEnded) return true;
      const outText = (reply && (reply.text ?? reply.content)) || '';
      const enhanced = cleanEnhancedPrompt(outText, rawText);
      sendJson(res, 200, {
        ok: true,
        original: rawText,
        enhanced,
        provider,
        model,
        tookMs: Date.now() - t0,
      }, json);
    } catch (err) {
      if (guard.isClientDisconnected() || res.writableEnded) return true;
      if (guard.isTimedOut()) {
        sendJson(res, 504, { ok: false, code: 'TIMEOUT', error: '提示词增强请求超时', tookMs: Date.now() - t0 }, json);
      } else {
        sendJson(res, 502, { ok: false, error: String((err && err.message) || 'ENHANCE_FAILED').slice(0, 240) }, json);
      }
    } finally {
      guard.cleanup();
    }
    return true;
  }

  return false;
}
