// src/notify/tts-api.mjs —— 接口语音合成：OpenAI 兼容的 POST {baseUrl}/v1/audio/speech，要 WAV。
//
// ★ 地址拼接：用户填的 baseUrl 可能是 https://api.x.com、https://api.x.com/v1、
//   甚至整条 …/v1/audio/speech —— 三种都要落到同一个端点，不许拼出 /v1/v1。
// ★ 一定有超时（AbortController 同时管「等响应头」和「收响应体」），超时报「几秒没响应」，不是一句 aborted。
// ★ 密钥只出现在 Authorization 头里：错误句子先把它抹掉再往外报（对方把请求头回显进错误体也带不出去），
//   本模块不打任何日志。
// ★ 不跟随重定向：跨站跳转时 Authorization 头跟不跟过去，各家实现不一 —— 宁可报错让人填最终地址。

import { normalizeWav } from './wav.mjs';

function codeErr(code, message) {
  const e = new Error(message);
  e.code = code;
  return e;
}

/** baseUrl → 完整的 /v1/audio/speech 地址。不合法时抛中文错误。 */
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

/** 缓存键里的「API 主机名」：host（含非默认端口），小写。 */
export function apiHostOf(baseUrl) {
  try { return new URL(String(baseUrl).trim()).host.toLowerCase(); } catch { return ''; }
}

/** 把密钥从任何要往外报的文字里抹掉。 */
export function redactSecret(text, key) {
  let s = String(text == null ? '' : text);
  if (key && String(key).length >= 4) s = s.split(String(key)).join('***');
  return s
    .replace(/(Bearer\s+)[^\s"',;]+/gi, '$1***')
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
 * 调一次接口，返回规整过的 16-bit PCM WAV。
 * 失败抛带 code 的中文错误：TTS_NOT_CONFIGURED / TTS_TIMEOUT / TTS_NETWORK / TTS_HTTP / TTS_FORMAT / TTS_TOO_LARGE。
 */
export async function synthApi({
  baseUrl, model, voice, text, key = '',
  timeoutMs = 20000,
  fetchImpl = globalThis.fetch,
  maxBytes = 16 * 1024 * 1024,
} = {}) {
  const url = speechUrl(baseUrl);
  const host = apiHostOf(url);
  const secs = Math.max(1, Math.round(timeoutMs / 1000));
  const ac = new AbortController();
  const timer = setTimeout(() => ac.abort(), timeoutMs);
  const scrub = (s) => redactSecret(s, key);
  try {
    let res;
    try {
      res = await fetchImpl(url, {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          Accept: 'audio/wav, audio/*;q=0.9, */*;q=0.1',
          ...(key ? { Authorization: 'Bearer ' + key } : {}),
        },
        body: JSON.stringify({ model, input: text, voice, response_format: 'wav' }),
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
    if (body.length < 12 || body.toString('ascii', 0, 4) !== 'RIFF') {
      const ct = String((res.headers && res.headers.get && res.headers.get('content-type')) || '未知');
      throw codeErr('TTS_FORMAT', '语音接口返回的不是 WAV（Content-Type：' + scrub(ct).slice(0, 80) + '）—— 确认它支持 response_format=wav');
    }
    try {
      return normalizeWav(body).buf;
    } catch (e) {
      throw codeErr('TTS_FORMAT', '语音接口返回的 WAV 解析不了：' + String((e && e.message) || e));
    }
  } finally {
    clearTimeout(timer);
  }
}
