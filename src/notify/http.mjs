// src/notify/http.mjs —— /api/notify/* 与两个网页脚本（/notify-client.js、/notify-settings.js）的路由。
//
// ★ 由 web/server.mjs 里一小块代码整体转进来；鉴权和 Host 白名单在那之前已经判过：
//   读（GET / HEAD）与其它只读 /api/* 同级、不要 token；写（POST / DELETE）与 POST /api/config 同级、要 token
//   （判据在 web/auth.mjs 的 needsAuth，内外两层都判）。
// ★ 错误一律回 JSON：{ ok:false, code, error:'中文说明' }。参数不对 400；没有这一条 404；方法不对 405；
//   本机语音不可用 503；接口合成失败 502、超时 504。
// ★ 两个网页脚本放在 src/web/ 顶层（不放 shared/）：发版的 htmlpatch 只收 src/web 顶层的 html / css / js，
//   放进 shared/ 的话，只打界面补丁的用户会拿到引用了却不存在的脚本。

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { installNotify } from './index.mjs';
import { AUDIO_ID_RE } from './cache.mjs';
import { ENGINES } from './settings.mjs';
import { EDGE_VOICES } from './tts-edge.mjs';
import { API_PROVIDER_PRESETS } from './tts-api.mjs';
import { BREEZEBLUE_DEFAULT_BASE_URL } from './tts-breezeblue.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const WEB_DIR = path.join(HERE, '..', 'web');
const WEB_FILES = Object.freeze({
  '/notify-client.js': 'notify-client.js',
  '/notify-settings.js': 'notify-settings.js',
});
const BODY_LIMIT = 64 * 1024;

export function isNotifyPath(p) {
  const s = String(p || '');
  return s === '/api/notify' || s.startsWith('/api/notify/') || s === '/api/tts' || s.startsWith('/api/tts/') || Object.prototype.hasOwnProperty.call(WEB_FILES, s);
}

function httpError(status, code, message) {
  const e = new Error(message);
  e.status = status;
  e.code = code;
  return e;
}

const msgOf = (e) => String((e && e.message) || e || '未知错误');

function statusOf(e) {
  if (e && Number.isInteger(e.status)) return e.status;
  switch (e && e.code) {
    case 'TTS_UNAVAILABLE': return 503;
    case 'TTS_NOT_CONFIGURED': return 400;
    case 'TTS_TIMEOUT': return 504;
    case 'TTS_HTTP': case 'TTS_NETWORK': case 'TTS_FORMAT': case 'TTS_TOO_LARGE': return 502;
    case 'READONLY': return 403;
    default: return 500;
  }
}

function sendJson(res, status, obj, head = false) {
  const body = JSON.stringify(obj);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  res.end(head ? undefined : body);
  return true;
}

function sendBuf(res, buf, type, head, cacheControl) {
  res.writeHead(200, { 'Content-Type': type, 'Content-Length': buf.length, 'Cache-Control': cacheControl });
  res.end(head ? undefined : buf);
  return true;
}

function methodNotAllowed(res, allow) {
  res.setHeader('Allow', allow);
  return sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '这个接口只接受 ' + allow });
}

function notFound(res, p) {
  return sendJson(res, 404, { ok: false, code: 'NOT_FOUND', error: '没有这个提示音接口：' + p });
}

/** 读 JSON 请求体（上限 64 KB）。超限时把剩下的读完丢掉再回 413，不硬断连接。 */
function readJson(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let n = 0;
    let over = false;
    req.on('data', (c) => {
      if (over) return;
      n += c.length;
      if (n > BODY_LIMIT) { over = true; reject(httpError(413, 'TOO_LARGE', '请求体太大（上限 64 KB）')); return; }
      chunks.push(c);
    });
    req.on('end', () => {
      if (over) return;
      const raw = Buffer.concat(chunks).toString('utf8').trim();
      if (!raw) { resolve({}); return; }
      try { resolve(JSON.parse(raw)); } catch { reject(httpError(400, 'BAD_JSON', '请求体不是合法的 JSON')); }
    });
    req.on('error', (e) => reject(httpError(400, 'BAD_BODY', '读请求体失败：' + msgOf(e))));
  });
}

async function readObject(req) {
  const body = await readJson(req);
  if (!body || typeof body !== 'object' || Array.isArray(body)) throw httpError(400, 'BAD_BODY', '请求体要是一个 JSON 对象');
  return body;
}

/** ?after= 的解析：缺省 → dflt；非负整数 → 数；其它 → undefined（= 参数不对）。 */
function parseAfter(v, dflt) {
  if (v === null || v === '') return dflt;
  if (!/^\d{1,15}$/.test(v)) return undefined;
  return Number(v);
}

function serveWebFile(res, name, head) {
  let buf;
  try { buf = fs.readFileSync(path.join(WEB_DIR, name)); }
  catch { return sendJson(res, 404, { ok: false, code: 'NOT_FOUND', error: '静态文件缺失：src/web/' + name }); }
  return sendBuf(res, buf, 'application/javascript; charset=utf-8', head, 'no-cache');
}

/**
 * @param {object} o
 * @param {boolean|(() => boolean)} [o.tokenOk]  这个请求带没带对令牌（server.mjs 传 auth.ok 的结果）。
 *   ★ 只读接口照旧不要令牌；它只决定 client=native 的连接 / 轮询算不算「原生端在线」。没传 = 不算。
 * @returns {Promise<boolean>} 总是 true（命中了提示音的路径就由这里负责回包）
 */
export async function handleNotifyHttp(req, res, url, { config, service, tokenOk = false } = {}) {
  const p = url.pathname;
  const m = String(req.method || 'GET').toUpperCase();
  const head = m === 'HEAD';
  const read = m === 'GET' || head;
  const verifiedNative = (client) => {
    if (client !== 'native') return false;
    try { return (typeof tokenOk === 'function' ? tokenOk() : tokenOk) === true; } catch { return false; }
  };
  try {
    if (Object.prototype.hasOwnProperty.call(WEB_FILES, p)) {
      if (!read) return methodNotAllowed(res, 'GET, HEAD');
      return serveWebFile(res, WEB_FILES[p], head);
    }
    const svc = service || installNotify({ config });

    // —— /api/tts/* 统一快捷路由（与 /api/notify/* 同源）——
    if (p === '/api/tts' || p.startsWith('/api/tts/')) {
      const sub = p === '/api/tts' ? '' : p.slice('/api/tts/'.length);
      if (sub === '' || sub === 'status') {
        if (!read) return methodNotAllowed(res, 'GET, HEAD');
        return sendJson(res, 200, { ok: true, ...svc.status().tts }, head);
      }
      if (sub === 'voices') {
        if (!read) return methodNotAllowed(res, 'GET, HEAD');
        const v = await svc.voices({ refresh: url.searchParams.get('refresh') === '1' });
        return sendJson(res, 200, { ok: true, ...v }, head);
      }
      if (sub === 'presets') {
        if (!read) return methodNotAllowed(res, 'GET, HEAD');
        return sendJson(res, 200, {
          ok: true,
          engines: ENGINES,
          edgeVoices: EDGE_VOICES,
          apiPresets: API_PROVIDER_PRESETS,
          breezeBlue: { defaultBaseUrl: BREEZEBLUE_DEFAULT_BASE_URL },
        }, head);
      }
      if (sub === 'speak') {
        if (m !== 'POST') return methodNotAllowed(res, 'POST');
        const authed = (() => { try { return (typeof tokenOk === 'function' ? tokenOk() : tokenOk) === true; } catch { return false; } })();
        if (!authed) {
          return sendJson(res, 401, { ok: false, code: 'UNAUTHORIZED', error: '缺少或无效的 X-Soul-Token 鉴权令牌' });
        }
        const body = await readObject(req);
        const result = await svc.tts(body);
        if (body.raw === true) {
          const wavBuf = svc.audio(result.id, { count: true });
          return sendBuf(res, wavBuf, 'audio/wav', false, 'private, no-store');
        }
        return sendJson(res, 200, result);
      }
      return notFound(res, p);
    }

    const seg = p === '/api/notify' ? [] : p.slice('/api/notify/'.length).split('/');
    const [a = '', b, ...rest] = seg;
    if (rest.length) return notFound(res, p);

    if (a === '' || a === 'status') {
      if (b !== undefined) return notFound(res, p);
      if (!read) return methodNotAllowed(res, 'GET, HEAD');
      return sendJson(res, 200, svc.status(), head);
    }

    if (a === 'config' && b === undefined) {
      if (read) return sendJson(res, 200, svc.getConfig(), head);
      if (m !== 'POST') return methodNotAllowed(res, 'GET, HEAD, POST');
      const body = await readJson(req);
      const r = await svc.updateConfig(body);
      return sendJson(res, r.status, r.body);
    }

    if (a === 'chime' && b !== undefined) {
      if (!read) return methodNotAllowed(res, 'GET, HEAD');
      return sendBuf(res, svc.chime(b), 'audio/wav', head, 'public, max-age=3600');
    }

    if (a === 'audio' && b !== undefined) {
      if (!read) return methodNotAllowed(res, 'GET, HEAD');
      return sendBuf(res, svc.audio(b, { count: !head }), 'audio/wav', head, 'private, max-age=3600');
    }

    if (a === 'tts' && b === undefined) {
      if (m !== 'POST') return methodNotAllowed(res, 'POST');
      return sendJson(res, 200, await svc.tts(await readObject(req)));
    }

    if (a === 'voices' && b === undefined) {
      if (!read) return methodNotAllowed(res, 'GET, HEAD');
      return sendJson(res, 200, await svc.voices({ refresh: url.searchParams.get('refresh') === '1' }), head);
    }

    if (a === 'phrases') {
      if (b === undefined) {
        if (read) return sendJson(res, 200, svc.listPhrases(), head);
        if (m !== 'POST') return methodNotAllowed(res, 'GET, HEAD, POST');
        return sendJson(res, 200, await svc.addPhrase(await readObject(req)));
      }
      if (!AUDIO_ID_RE.test(b)) return sendJson(res, 400, { ok: false, code: 'BAD_ID', error: '常用语音的编号格式不对（应为 16 位十六进制）' });
      if (read) return sendJson(res, 200, svc.getPhrase(b), head);
      if (m === 'POST') return sendJson(res, 200, await svc.updatePhrase(b, await readObject(req)));
      if (m === 'DELETE') return sendJson(res, 200, await svc.removePhrase(b));
      return methodNotAllowed(res, 'GET, HEAD, POST, DELETE');
    }

    if (a === 'stream' && b === undefined) {
      if (!read) return methodNotAllowed(res, 'GET, HEAD');
      const client = url.searchParams.get('client') || 'web';
      if (client !== 'web' && client !== 'native') return sendJson(res, 400, { ok: false, code: 'BAD_CLIENT', error: 'client 只能是 web 或 native' });
      const after = parseAfter(url.searchParams.get('after'), null);
      if (after === undefined) return sendJson(res, 400, { ok: false, code: 'BAD_AFTER', error: 'after 要是非负整数' });
      if (head) {
        res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8', 'Cache-Control': 'no-cache' });
        res.end();
        return true;
      }
      if (!svc.stream(req, res, { client, after, verified: verifiedNative(client) })) {
        return sendJson(res, 503, { ok: false, code: 'TOO_MANY_CLIENTS', error: '事件流的连接数满了，稍后再试（或改用 /api/notify/recent 轮询）' });
      }
      return true;
    }

    if (a === 'recent' && b === undefined) {
      if (!read) return methodNotAllowed(res, 'GET, HEAD');
      const after = parseAfter(url.searchParams.get('after'), 0);
      if (after === undefined) return sendJson(res, 400, { ok: false, code: 'BAD_AFTER', error: 'after 要是非负整数' });
      const client = url.searchParams.get('client');
      if (client !== null && client !== 'web' && client !== 'native') return sendJson(res, 400, { ok: false, code: 'BAD_CLIENT', error: 'client 只能是 web 或 native' });
      return sendJson(res, 200, svc.recent({ after, client, verified: verifiedNative(client) }), head);
    }

    if (a === 'test' && b === undefined) {
      if (m !== 'POST') return methodNotAllowed(res, 'POST');
      const body = await readObject(req);
      if (body.kind !== 'attention' && body.kind !== 'done') {
        return sendJson(res, 400, { ok: false, code: 'BAD_KIND', error: 'kind 只能是 attention（需要你操作）或 done（任务完成）' });
      }
      const r = await svc.test(body.kind);
      return sendJson(res, 200, { ok: true, event: r.event || null });
    }

    return notFound(res, p);
  } catch (e) {
    if (!res.headersSent) {
      try { sendJson(res, statusOf(e), { ok: false, code: (e && e.code) || 'ERROR', error: msgOf(e) }, head); } catch { /* ignore */ }
    } else {
      try { res.end(); } catch { /* ignore */ }
    }
    return true;
  }
}
