/**
 * 实时语音插件 · HTTP 路由
 *
 * 路由（标准命名空间 /api/p/live-voice/*，另挂薄壳别名 /api/live-voice/*）：
 *   GET  /status           —— 就绪状态、引擎探测、音色列表、当前配置（脱敏）
 *   POST /asr              —— 收 16k/16bit/mono WAV，返回 { text }
 *   POST /tts              —— 收 { text }，返回音频二进制（单句）
 *   POST /tts/segments     —— 收 { text }，返回分句后的文本段（前端逐句请求 /tts）
 *   GET  /ui               —— 内置调试面板
 *
 * 设计：handler 只依赖注入的 cfg 与 fetch，不碰宿主内部对象，便于单测与复用。
 */

import fs from 'node:fs';
import path from 'node:path';
import { transcribeWavBuffer } from './asr.mjs';
import { synthesize, splitSentences, probeTts } from './tts.mjs';
import { resolveAsrApiKey, resolveAsrEndpoint } from './config.mjs';

function sendJson(res, status, payload) {
  const body = JSON.stringify(payload);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Cache-Control': 'no-store',
  });
  res.end(body);
}

function readRawBody(req, maxBytes) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on('data', (c) => {
      total += c.length;
      if (total > maxBytes) {
        reject(new Error('payload_too_large'));
        req.destroy();
        return;
      }
      chunks.push(c);
    });
    req.on('end', () => resolve(Buffer.concat(chunks)));
    req.on('error', reject);
  });
}

function readJsonBody(req, maxBytes = 256 * 1024) {
  return readRawBody(req, maxBytes).then((buf) => {
    if (!buf.length) return {};
    try {
      return JSON.parse(buf.toString('utf8'));
    } catch {
      throw new Error('bad_json');
    }
  });
}

/**
 * @param {object} deps
 * @param {() => object} deps.getConfig   返回当前插件配置
 * @param {string} deps.uiHtmlPath        面板 HTML 路径
 * @param {(entry:object)=>void} deps.ledger  ASR 记账回调
 * @param {Function} [deps.fetchImpl]
 * @param {(msg:string,level?:string)=>void} [deps.log]
 */
export function createLiveVoiceHttpHandler({
  getConfig,
  uiHtmlPath,
  ledger = null,
  fetchImpl = fetch,
  log = () => {},
} = {}) {
  return async function handleLiveVoiceHttp(req, res, urlObj) {
    const cfg = getConfig ? getConfig() : {};
    const pathname = urlObj?.pathname || '/';

    // 统一去掉 /api/p/live-voice 或 /api/live-voice 前缀，取子路径
    let sub = pathname;
    for (const prefix of ['/api/p/live-voice', '/api/live-voice']) {
      if (sub === prefix) { sub = ''; break; }
      if (sub.startsWith(prefix + '/')) { sub = sub.slice(prefix.length); break; }
    }

    // —— 面板与静态资源 ——
    // /ui           → 面板 HTML
    // /ui/<file>    → ui 目录下的同源静态文件（app.js 等），只允许该目录内的普通文件
    if (req.method === 'GET' && (sub === '/ui' || sub === '' || sub.startsWith('/ui/'))) {
      const uiDir = path.dirname(uiHtmlPath);
      const rel = sub.startsWith('/ui/') ? sub.slice(4) : '';
      const target = rel
        ? path.resolve(uiDir, rel)
        : path.resolve(uiHtmlPath);

      // 越界防护：必须仍在 ui 目录内
      if (!target.startsWith(uiDir + path.sep) && target !== path.resolve(uiHtmlPath)) {
        sendJson(res, 403, { ok: false, error: 'forbidden_path' });
        return true;
      }

      const ext = path.extname(target).toLowerCase();
      const mimeMap = {
        '.html': 'text/html; charset=utf-8',
        '.js': 'text/javascript; charset=utf-8',
        '.mjs': 'text/javascript; charset=utf-8',
        '.css': 'text/css; charset=utf-8',
        '.json': 'application/json; charset=utf-8',
        '.svg': 'image/svg+xml',
        '.png': 'image/png',
        '.ico': 'image/x-icon',
      };
      const mime = mimeMap[ext];
      if (!mime) {
        sendJson(res, 404, { ok: false, error: 'asset_not_found', path: pathname });
        return true;
      }
      try {
        const body = fs.readFileSync(target);
        res.writeHead(200, { 'Content-Type': mime, 'Cache-Control': 'no-store' });
        res.end(body);
      } catch (err) {
        sendJson(res, 404, { ok: false, error: 'asset_not_found', path: pathname });
      }
      return true;
    }

    // —— 状态 ——
    if (req.method === 'GET' && sub === '/status') {
      const tts = await probeTts(cfg, { fetchImpl });
      const { key, from } = resolveAsrApiKey(cfg);
      const provider = String(cfg?.asr?.provider || '').toLowerCase();
      sendJson(res, 200, {
        ok: true,
        mode: 'segmented',
        asr: {
          provider,
          endpoint: resolveAsrEndpoint(cfg) ? '(configured)' : '',
          ready: provider === 'none' ? false : Boolean(key),
          keyFrom: from || null,
        },
        tts: {
          provider: String(cfg?.tts?.provider || ''),
          voice: String(cfg?.tts?.voice || ''),
          online: tts.ok,
          ready: Boolean(tts.ok && tts.ready !== false),
          latencyMs: tts.latencyMs || 0,
          error: tts.error || null,
        },
        client: {
          vadThreshold: cfg?.client?.vadThreshold,
          silenceMs: cfg?.client?.silenceMs,
          minSpeechMs: cfg?.client?.minSpeechMs,
          maxSpeechMs: cfg?.client?.maxSpeechMs,
          sampleRate: cfg?.client?.sampleRate,
        },
      });
      return true;
    }

    // —— ASR ——
    if (req.method === 'POST' && sub === '/asr') {
      const maxBytes = Number(cfg?.asr?.maxBytes) || 8 * 1024 * 1024;
      let wavBuf;
      try {
        wavBuf = await readRawBody(req, maxBytes);
      } catch (err) {
        sendJson(res, err.message === 'payload_too_large' ? 413 : 400, { ok: false, error: err.message });
        return true;
      }
      const out = await transcribeWavBuffer(wavBuf, { cfg, fetchImpl, ledger });
      sendJson(res, out.status || 200, out);
      return true;
    }

    // —— TTS 单句 ——
    if (req.method === 'POST' && sub === '/tts') {
      let body;
      try {
        body = await readJsonBody(req);
      } catch (err) {
        sendJson(res, 400, { ok: false, error: err.message });
        return true;
      }
      const out = await synthesize(body.text, { cfg, fetchImpl });
      if (!out.ok) {
        sendJson(res, out.status || 502, { ok: false, error: out.error, detail: out.detail });
        return true;
      }
      res.writeHead(200, {
        'Content-Type': out.mime || 'audio/wav',
        'Content-Length': out.audio.length,
        'Cache-Control': 'no-store',
      });
      res.end(out.audio);
      return true;
    }

    // —— TTS 分句 ——
    if (req.method === 'POST' && sub === '/tts/segments') {
      let body;
      try {
        body = await readJsonBody(req);
      } catch (err) {
        sendJson(res, 400, { ok: false, error: err.message });
        return true;
      }
      const segs = splitSentences(body.text, {
        maxChars: cfg?.tts?.maxCharsPerSentence,
        gapMs: cfg?.tts?.sentenceGapMs,
      });
      sendJson(res, 200, { ok: true, count: segs.length, segments: segs });
      return true;
    }

    sendJson(res, 404, { ok: false, error: 'live_voice_route_not_found', path: pathname });
    return true;
  };
}
