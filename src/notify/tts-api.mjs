// src/notify/tts-api.mjs —— 在线 / 自建 API 语音合成：
//   兼容 OpenAI (/v1/audio/speech)、Fish Audio (/v1/tts)、CosyVoice (/inference_sft)、
//   GPT-SoVITS v2 (/tts)、火山豆包 (/api/v1/tts 或兼容网关)。
//
// ★ 多格式自动兼容：不再强制只接受 WAV！支持 WAV / MP3 (ID3 & MPEG 帧) / OGG / FLAC / 裸 PCM16，
//   统一经 audio-decode.mjs 自动探测魔数并转码规整为标准 16-bit PCM WAV。
// ★ 一定有超时（AbortController 同时管「等响应头」和「收响应体」），超时报「几秒没响应」。
// ★ 密钥只出现在请求头里：任何错误信息输出前一律经 redactSecret 脱敏，本模块不打日志。
// ★ 不跟随重定向：跨站跳转时 Authorization 头跟不跟过去各家实现不一 —— 宁可报错让用户填最终地址。

import crypto from 'node:crypto';
import { ensurePcm16Wav } from './audio-decode.mjs';

export const API_PROVIDERS = Object.freeze(['openai', 'fish', 'cosyvoice', 'gptsovits', 'doubao']);

export const API_PROVIDER_PRESETS = Object.freeze([
  {
    id: 'openai',
    name: 'OpenAI 兼容',
    baseUrl: 'https://api.openai.com/v1',
    model: 'tts-1',
    voice: 'alloy',
    format: 'auto',
    note: '标准 /v1/audio/speech，支持 WAV 与 MP3 自动兼容',
  },
  {
    id: 'fish',
    name: 'Fish Audio',
    baseUrl: 'https://api.fish.audio/v1/tts',
    model: 's1',
    voice: 'default',
    format: 'mp3',
    note: '音色栏填模型 reference_id，支持 MP3 / WAV',
  },
  {
    id: 'cosyvoice',
    name: 'CosyVoice 本地',
    baseUrl: 'http://127.0.0.1:50000',
    model: 'cosyvoice-sft',
    voice: '中文女',
    format: 'wav',
    note: '自动走 /inference_sft 并兼容流式裸 PCM16 / WAV',
  },
  {
    id: 'gptsovits',
    name: 'GPT-SoVITS v2',
    baseUrl: 'http://127.0.0.1:9880',
    model: 'gpt-sovits-v2',
    voice: 'default',
    format: 'wav',
    note: '自动走 /tts 接口，音色栏可填参考音频路径',
  },
  {
    id: 'doubao',
    name: '火山豆包',
    baseUrl: 'https://openspeech.bytedance.com/api/v1/tts',
    model: 'volcano_tts',
    voice: 'zh_female_cancan_mars_bigtts',
    format: 'mp3',
    note: '支持火山 TTS JSON/Base64 回包或兼容网关音频流',
  },
]);

function codeErr(code, message) {
  const e = new Error(message);
  e.code = code;
  return e;
}

/** baseUrl → 完整的 /v1/audio/speech 地址（OpenAI 兼容规则）。不合法时抛中文错误。 */
export function speechUrl(baseUrl) {
  const s = String(baseUrl == null ? '' : baseUrl).trim();
  if (!s) throw codeErr('TTS_NOT_CONFIGURED', '还没填语音接口地址');
  let u;
  try { u = new URL(s); } catch { throw codeErr('TTS_NOT_CONFIGURED', '语音接口地址不是合法的网址'); }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') throw codeErr('TTS_NOT_CONFIGURED', '语音接口地址要以 http:// 或 https:// 开头');
  let p = u.pathname.replace(/\/+$/, '');
  if (/\/audio\/speech$/i.test(p)) { /* 已经是完整端点 */ }
  else if (/\/v1$/i.test(p)) p += '/audio/speech';
  else p += '/v1/audio/speech';
  u.pathname = p;
  u.hash = '';
  return u.toString();
}

function validateHttpUrl(baseUrl) {
  const s = String(baseUrl == null ? '' : baseUrl).trim();
  if (!s) throw codeErr('TTS_NOT_CONFIGURED', '还没填语音接口地址');
  let u;
  try { u = new URL(s); } catch { throw codeErr('TTS_NOT_CONFIGURED', '语音接口地址不是合法的网址'); }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') throw codeErr('TTS_NOT_CONFIGURED', '语音接口地址要以 http:// 或 https:// 开头');
  u.hash = '';
  return u;
}

/** 按协议模板构造具体请求（URL / method / headers / body）。 */
export function buildApiRequest({
  provider = 'openai',
  baseUrl,
  model = 'tts-1',
  voice = 'alloy',
  format = 'wav',
  text,
  key = '',
} = {}) {
  const prov = API_PROVIDERS.includes(String(provider || '').toLowerCase())
    ? String(provider).toLowerCase()
    : 'openai';
  const fmt = ['wav', 'mp3', 'auto'].includes(String(format || '').toLowerCase())
    ? String(format).toLowerCase()
    : 'wav';

  if (prov === 'fish') {
    const u = validateHttpUrl(baseUrl);
    let p = u.pathname.replace(/\/+$/, '');
    if (!/\/tts$/i.test(p)) p = /\/v1$/i.test(p) ? p + '/tts' : p + '/v1/tts';
    u.pathname = p;
    const reqFmt = fmt === 'wav' ? 'wav' : 'mp3';
    const payload = { text, format: reqFmt };
    if (voice && voice !== 'default') payload.reference_id = voice;
    const headers = {
      'Content-Type': 'application/json',
      Accept: 'audio/mpeg, audio/wav, audio/*;q=0.9, */*;q=0.1',
      ...(model ? { model: String(model) } : {}),
      ...(key ? { Authorization: 'Bearer ' + key } : {}),
    };
    return { url: u.toString(), method: 'POST', headers, body: JSON.stringify(payload), allowRawPcm: false, provider: prov };
  }

  if (prov === 'cosyvoice') {
    const u = validateHttpUrl(baseUrl);
    let p = u.pathname.replace(/\/+$/, '');
    if (!/\/inference_(?:sft|instruct|zero_shot)$/i.test(p)) p += '/inference_sft';
    u.pathname = p;
    const form = new URLSearchParams({ tts_text: String(text || ''), spk_id: String(voice || '中文女') });
    const headers = {
      'Content-Type': 'application/x-www-form-urlencoded',
      Accept: 'audio/wav, audio/*, application/octet-stream',
      ...(key ? { Authorization: 'Bearer ' + key } : {}),
    };
    return { url: u.toString(), method: 'POST', headers, body: form.toString(), allowRawPcm: true, rawPcmSampleRate: 22050, provider: prov };
  }

  if (prov === 'gptsovits') {
    const u = validateHttpUrl(baseUrl);
    let p = u.pathname.replace(/\/+$/, '');
    if (!/\/tts$/i.test(p)) p += '/tts';
    u.pathname = p;
    u.searchParams.set('text', String(text || ''));
    u.searchParams.set('text_lang', 'zh');
    if (voice && voice !== 'default') u.searchParams.set('ref_audio_path', String(voice));
    u.searchParams.set('prompt_lang', 'zh');
    u.searchParams.set('media_type', fmt === 'mp3' ? 'mp3' : 'wav');
    const headers = {
      Accept: 'audio/wav, audio/mpeg, audio/*;q=0.9',
      ...(key ? { Authorization: 'Bearer ' + key } : {}),
    };
    return { url: u.toString(), method: 'GET', headers, body: undefined, allowRawPcm: true, rawPcmSampleRate: 32000, provider: prov };
  }

  if (prov === 'doubao') {
    const u = validateHttpUrl(baseUrl);
    let p = u.pathname.replace(/\/+$/, '');
    if (!/\/(?:tts|audio\/speech)$/i.test(p)) p += '/api/v1/tts';
    u.pathname = p;
    const reqFmt = fmt === 'wav' ? 'wav' : 'mp3';
    // 支持 key 写成 "appid:token" 或单独 Bearer token；若指向 /audio/speech 兼容网关则走 OpenAI 体
    if (/\/audio\/speech$/i.test(u.pathname)) {
      const headers = {
        'Content-Type': 'application/json',
        Accept: 'audio/wav, audio/mpeg, audio/*;q=0.9',
        ...(key ? { Authorization: 'Bearer ' + key } : {}),
      };
      return {
        url: u.toString(),
        method: 'POST',
        headers,
        body: JSON.stringify({ model: model || 'volcano_tts', input: text, voice, response_format: reqFmt }),
        allowRawPcm: false,
        provider: prov,
      };
    }
    const colonIdx = String(key || '').indexOf(':');
    const appid = colonIdx > 0 ? String(key).slice(0, colonIdx) : String(model || 'volcano_tts');
    const token = colonIdx > 0 ? String(key).slice(colonIdx + 1) : String(key || '');
    const headers = {
      'Content-Type': 'application/json',
      Accept: 'application/json, audio/*;q=0.9',
      ...(token ? { Authorization: 'Bearer;' + token } : {}),
    };
    const payload = {
      app: { appid, token: token || 'fake_token', cluster: 'volcano_tts' },
      user: { uid: 'agentsoul-user' },
      audio: { voice_type: voice || 'zh_female_cancan_mars_bigtts', encoding: reqFmt, speed_ratio: 1.0 },
      request: { reqid: crypto.randomUUID(), text: String(text || ''), operation: 'query' },
    };
    return { url: u.toString(), method: 'POST', headers, body: JSON.stringify(payload), allowRawPcm: false, provider: prov };
  }

  // 默认：OpenAI 兼容（/v1/audio/speech）
  const url = speechUrl(baseUrl);
  const reqFmt = fmt === 'mp3' ? 'mp3' : (fmt === 'auto' ? 'mp3' : 'wav');
  const headers = {
    'Content-Type': 'application/json',
    Accept: 'audio/wav, audio/mpeg, audio/*;q=0.9, */*;q=0.1',
    ...(key ? { Authorization: 'Bearer ' + key } : {}),
  };
  return {
    url,
    method: 'POST',
    headers,
    body: JSON.stringify({ model, input: text, voice, response_format: reqFmt }),
    allowRawPcm: false,
    provider: 'openai',
  };
}

/** 缓存键里的「API 主机名」：host（含非默认端口），小写。 */
export function apiHostOf(baseUrl) {
  try { return new URL(String(baseUrl).trim()).host.toLowerCase(); } catch { return ''; }
}

/** 把密钥从任何要往外报的文字里抹掉。 */
export function redactSecret(text, key) {
  let s = String(text == null ? '' : text);
  if (key && String(key).length >= 4) s = s.split(String(key)).join('***');
  return s
    .replace(/(Bearer[\s;]+)[^\s"',;]+/gi, '$1***')
    .replace(/\bsk-[A-Za-z0-9_-]{6,}/g, 'sk-***');
}

const STATUS_HINT = {
  400: '（请求不被接受：模型名、音色或参数不对）',
  401: '（密钥不对或没填）',
  403: '（密钥没有这个权限）',
  404: '（地址或模型名不对）',
  413: '（文字太长）',
  415: '（对方不接受这个请求格式）',
  429: '（请求太频繁或额度用完了）',
};

function statusHint(code) {
  if (STATUS_HINT[code]) return STATUS_HINT[code];
  if (code >= 500) return '（对方服务出错）';
  return '';
}

function netReason(e) {
  const c = e && e.cause;
  const code = c && c.code;
  if (code === 'ECONNREFUSED') return '连接被拒绝（对方没在听这个端口）';
  if (code === 'ENOTFOUND' || code === 'EAI_AGAIN') return '找不到这个主机名';
  if (code === 'ECONNRESET') return '连接被对方重置';
  if (code && /CERT|SSL|TLS/i.test(code)) return '证书 / TLS 校验失败（' + code + '）';
  const m = String((c && c.message) || (e && e.message) || e || '');
  if (/redirect/i.test(m)) return '对方要求跳转到别的地址 —— 请直接填写最终地址';
  return m.slice(0, 160) || '未知网络错误';
}

function errorDetail(buf) {
  const text = buf.toString('utf8').replace(/[\u0000-\u001f\u007f]+/g, ' ').trim();
  if (!text) return '';
  try {
    const j = JSON.parse(text);
    const m = (j && j.error && (j.error.message || j.error.code || (typeof j.error === 'string' ? j.error : '')))
      || (j && (j.message || j.detail || j.msg));
    if (m) return String(typeof m === 'string' ? m : JSON.stringify(m)).slice(0, 200);
  } catch { /* 不是 JSON，按纯文字取 */ }
  return text.slice(0, 200);
}

async function readLimited(res, maxBytes) {
  if (!res.body) return Buffer.alloc(0);
  const reader = res.body.getReader();
  const parts = [];
  let total = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    total += value.byteLength;
    if (total > maxBytes) {
      try { await reader.cancel(); } catch { /* ignore */ }
      throw codeErr('TTS_TOO_LARGE', '语音接口返回的音频太大（超过 ' + Math.round(maxBytes / 1048576) + ' MB）');
    }
    parts.push(Buffer.from(value.buffer, value.byteOffset, value.byteLength));
  }
  return Buffer.concat(parts);
}

/**
 * 调一次在线 / 自建语音接口，自动兼容 WAV / MP3 / OGG / 裸 PCM16 / 豆包 Base64 JSON，
 * 统一返回规整过的 16-bit PCM WAV Buffer。
 */
export async function synthApi({
  provider = 'openai',
  baseUrl, model, voice, text, key = '',
  format = 'wav',
  timeoutMs = 20000,
  fetchImpl = globalThis.fetch,
  maxBytes = 16 * 1024 * 1024,
  ffmpegBin,
  transcodeFn,
} = {}) {
  const reqSpec = buildApiRequest({ provider, baseUrl, model, voice, format, text, key });
  const url = reqSpec.url;
  const host = apiHostOf(url);
  const secs = Math.max(1, Math.round(timeoutMs / 1000));
  const ac = new AbortController();
  const timer = setTimeout(() => ac.abort(), timeoutMs);
  const scrub = (s) => redactSecret(s, key);
  try {
    let res;
    try {
      res = await fetchImpl(url, {
        method: reqSpec.method,
        headers: reqSpec.headers,
        ...(reqSpec.body !== undefined ? { body: reqSpec.body } : {}),
        signal: ac.signal,
        redirect: 'error',
      });
    } catch (e) {
      if (ac.signal.aborted) throw codeErr('TTS_TIMEOUT', '语音接口超时：' + secs + ' 秒内没有响应（' + host + '）');
      throw codeErr('TTS_NETWORK', '连不上语音接口（' + host + '）：' + scrub(netReason(e)));
    }
    let body;
    try {
      body = await readLimited(res, res.ok ? maxBytes : 4096);
    } catch (e) {
      if (e && e.code === 'TTS_TOO_LARGE') { if (res.ok) throw e; body = Buffer.alloc(0); }
      else if (ac.signal.aborted) throw codeErr('TTS_TIMEOUT', '语音接口超时：' + secs + ' 秒内没有传完音频（' + host + '）');
      else throw codeErr('TTS_NETWORK', '读语音接口的响应时断开了（' + host + '）：' + scrub(netReason(e)));
    }
    if (!res.ok) {
      const detail = scrub(errorDetail(body));
      throw codeErr('TTS_HTTP', '语音接口返回 HTTP ' + res.status + statusHint(res.status) + (detail ? '：' + detail : ''));
    }

    const ct = String((res.headers && res.headers.get && res.headers.get('content-type')) || '');
    let audioBuf = body;

    // 兼容火山豆包等返回 JSON { code: 3000, data: "<base64>" } 的服务
    if (/application\/json/i.test(ct) || (body.length > 2 && body[0] === 0x7b)) {
      let parsed = null;
      try { parsed = JSON.parse(body.toString('utf8')); } catch { parsed = null; }
      if (parsed && typeof parsed === 'object') {
        if (typeof parsed.data === 'string' && parsed.data.length > 32) {
          audioBuf = Buffer.from(parsed.data, 'base64');
        } else {
          const detail = scrub(errorDetail(body));
          throw codeErr('TTS_HTTP', '语音接口返回了错误 JSON' + (detail ? '：' + detail : ''));
        }
      }
    }

    const { wav } = await ensurePcm16Wav(audioBuf, {
      contentType: scrub(ct),
      allowRawPcm: reqSpec.allowRawPcm,
      rawPcmSampleRate: reqSpec.rawPcmSampleRate || 22050,
      ffmpegBin,
      transcodeFn,
    });
    return wav;
  } finally {
    clearTimeout(timer);
  }
}
