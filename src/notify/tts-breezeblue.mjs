// src/notify/tts-breezeblue.mjs —— BreezeBlue 专属语音合成引擎（ElevenLabs 兼容协议）。
//
// ★ 协议规范：
//   · 默认 Base URL：https://api.breeze.blue/v1
//   · 合成端点：POST {baseUrl}/text-to-speech/{voiceId}
//   · 请求头：Content-Type: application/json、Accept: audio/mpeg, audio/*、
//             xi-api-key: <apiKey>、Authorization: Bearer <apiKey>
//   · 请求体：{ text, voice_settings: { stability, similarity_boost } }
//   · 返回：高保真 MP3 二进制音频（经 audio-decode.mjs 自动规整转码为标准 16-bit PCM WAV）
// ★ 特性：
//   · 多语 voice_id 自动分流（主中文 voiceId + 可选英文 voiceIdEn / 日文 voiceIdJa）；
//   · Markdown / 代码块 / URL 清洗后再朗读，不念符号和网址；
//   · 严格隐私与密钥脱敏：零硬编码个人 voiceId / 密钥，错误文本自动抹掉 xi-api-key 与 Bearer。

import { ensurePcm16Wav } from './audio-decode.mjs';
import { apiHostOf, redactSecret } from './tts-api.mjs';

export const BREEZEBLUE_DEFAULT_BASE_URL = 'https://api.breeze.blue/v1';
export const BREEZEBLUE_DEFAULT_STABILITY = 0.5;
export const BREEZEBLUE_DEFAULT_SIMILARITY_BOOST = 0.78;

function codeErr(code, message) {
  const e = new Error(message);
  e.code = code;
  return e;
}

/** 清洗待朗读文本：去代码块、去 Markdown 符号与 URL，保留人话正文。 */
export function cleanSpeechText(raw) {
  let s = String(raw == null ? '' : raw);
  // 去掉围栏代码块（保留简短占位或直接移除）
  s = s.replace(/```[\s\S]*?```/g, ' ');
  // 去掉行内代码反引号但保留内部可读文字
  s = s.replace(/`([^`]+)`/g, '$1');
  // Markdown 图片 ![alt](url) → alt；链接 [text](url) → text
  s = s.replace(/!\[([^\]]*)\]\([^)]+\)/g, '$1');
  s = s.replace(/\[([^\]]+)\]\([^)]+\)/g, '$1');
  // 移除裸 HTTP(S) URL
  s = s.replace(/https?:\/\/[^\s)）\]】>]+/gi, ' ');
  // 去掉标题井号、引用符、粗斜体/删除线星号与下划线
  s = s.replace(/^\s{0,3}#{1,6}\s+/gm, '');
  s = s.replace(/^\s*>\s?/gm, '');
  s = s.replace(/[*_~]{1,3}([^*_~]+)[*_~]{1,3}/g, '$1');
  // 折叠多余空白
  s = s.replace(/\s+/g, ' ').trim();
  return s;
}

/** 根据文本字符分布自动分流中 / 英 / 日 voiceId（未配次语音色时一律回退主 voiceId）。 */
export function selectBreezeBlueVoice(text, { voiceId = '', voiceIdEn = '', voiceIdJa = '' } = {}) {
  const main = String(voiceId || '').trim();
  const en = String(voiceIdEn || '').trim();
  const ja = String(voiceIdJa || '').trim();
  const s = String(text || '');

  // 检测平假名 / 片假名 → 日语
  const kanaCount = (s.match(/[\u3040-\u309f\u30a0-\u30ff]/g) || []).length;
  if (ja && kanaCount >= 2) {
    return { voiceId: ja, lang: 'ja' };
  }

  // 检测汉字与拉丁字母比例 → 纯/主英文走 voiceIdEn
  const hanCount = (s.match(/[\u3400-\u9fff\uf900-\ufaff]/g) || []).length;
  const latinCount = (s.match(/[A-Za-z]/g) || []).length;
  if (en && latinCount >= 4 && hanCount === 0) {
    return { voiceId: en, lang: 'en' };
  }
  if (en && latinCount > hanCount * 3 && latinCount >= 8) {
    return { voiceId: en, lang: 'en' };
  }

  return { voiceId: main || en || ja, lang: 'zh' };
}

/** 构造 BreezeBlue ElevenLabs 兼容合成端点：POST {baseUrl}/text-to-speech/{voiceId} */
export function breezeBlueUrl(baseUrl, voiceId) {
  const rawBase = String(baseUrl == null ? '' : baseUrl).trim() || BREEZEBLUE_DEFAULT_BASE_URL;
  const vid = String(voiceId || '').trim();
  if (!vid) throw codeErr('TTS_NOT_CONFIGURED', '请先填写 BreezeBlue 音色 ID（voiceId）');
  let u;
  try { u = new URL(rawBase); } catch { throw codeErr('TTS_NOT_CONFIGURED', 'BreezeBlue 接口地址不是合法的网址'); }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') {
    throw codeErr('TTS_NOT_CONFIGURED', 'BreezeBlue 接口地址要以 http:// 或 https:// 开头');
  }
  let p = u.pathname.replace(/\/+$/, '');
  if (/\/text-to-speech\/[^/]+$/i.test(p)) {
    // 已包含完整端点与 voiceId，保持原样
  } else if (/\/text-to-speech$/i.test(p)) {
    p += '/' + encodeURIComponent(vid);
  } else if (/\/v1$/i.test(p)) {
    p += '/text-to-speech/' + encodeURIComponent(vid);
  } else {
    p += '/v1/text-to-speech/' + encodeURIComponent(vid);
  }
  u.pathname = p;
  u.hash = '';
  return u.toString();
}

function scrubBreezeError(text, key) {
  let s = redactSecret(text, key);
  s = s.replace(/(xi-api-key[\s:=]+)[^\s"',;]+/gi, '$1***');
  return s;
}

function errorDetail(buf) {
  const text = buf.toString('utf8').replace(/[\u0000-\u001f\u007f]+/g, ' ').trim();
  if (!text) return '';
  try {
    const j = JSON.parse(text);
    const d = j && j.detail;
    if (d && typeof d === 'object' && d.message) return String(d.message).slice(0, 200);
    if (typeof d === 'string') return d.slice(0, 200);
    const m = (j && j.error && (j.error.message || (typeof j.error === 'string' ? j.error : ''))) || (j && (j.message || j.msg));
    if (m) return String(m).slice(0, 200);
  } catch { /* fallback to plain text */ }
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
      throw codeErr('TTS_TOO_LARGE', 'BreezeBlue 返回的音频太大（超过 ' + Math.round(maxBytes / 1048576) + ' MB）');
    }
    parts.push(Buffer.from(value.buffer, value.byteOffset, value.byteLength));
  }
  return Buffer.concat(parts);
}

/**
 * 调用 BreezeBlue (ElevenLabs 兼容) 合成高保真语音，自动解码 MP3/WAV 并规整为标准 16-bit PCM WAV。
 */
export async function synthBreezeBlue({
  baseUrl = BREEZEBLUE_DEFAULT_BASE_URL,
  voiceId = '',
  voiceIdEn = '',
  voiceIdJa = '',
  stability = BREEZEBLUE_DEFAULT_STABILITY,
  similarityBoost = BREEZEBLUE_DEFAULT_SIMILARITY_BOOST,
  cleanMarkdown = true,
  text,
  key = '',
  timeoutMs = 25000,
  fetchImpl = globalThis.fetch,
  maxBytes = 16 * 1024 * 1024,
  ffmpegBin,
  transcodeFn,
} = {}) {
  const spoken = cleanMarkdown ? cleanSpeechText(text) : String(text == null ? '' : text).trim();
  if (!spoken) throw codeErr('BAD_TEXT', '清洗后没有可朗读的正文文字');

  const picked = selectBreezeBlueVoice(spoken, { voiceId, voiceIdEn, voiceIdJa });
  if (!picked.voiceId) {
    throw codeErr('TTS_NOT_CONFIGURED', '请先在 BreezeBlue 设置中填写音色 ID（voiceId）');
  }
  const url = breezeBlueUrl(baseUrl, picked.voiceId);
  const host = apiHostOf(url);
  const secs = Math.max(1, Math.round(timeoutMs / 1000));
  const stab = Math.max(0, Math.min(1, Number.isFinite(Number(stability)) ? Number(stability) : BREEZEBLUE_DEFAULT_STABILITY));
  const sim = Math.max(0, Math.min(1, Number.isFinite(Number(similarityBoost)) ? Number(similarityBoost) : BREEZEBLUE_DEFAULT_SIMILARITY_BOOST));

  const ac = new AbortController();
  const timer = setTimeout(() => ac.abort(), timeoutMs);
  const scrub = (s) => scrubBreezeError(s, key);
  try {
    let res;
    try {
      res = await fetchImpl(url, {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          Accept: 'audio/mpeg, audio/*;q=0.9',
          ...(key ? { 'xi-api-key': key, Authorization: 'Bearer ' + key } : {}),
        },
        body: JSON.stringify({
          text: spoken,
          voice_settings: {
            stability: Number(stab.toFixed(2)),
            similarity_boost: Number(sim.toFixed(2)),
          },
        }),
        signal: ac.signal,
        redirect: 'error',
      });
    } catch (e) {
      if (ac.signal.aborted) throw codeErr('TTS_TIMEOUT', 'BreezeBlue 语音接口超时：' + secs + ' 秒内没有响应（' + host + '）');
      throw codeErr('TTS_NETWORK', '连不上 BreezeBlue 语音接口（' + host + '）：' + scrub(String((e && e.message) || e)));
    }

    let body;
    try {
      body = await readLimited(res, res.ok ? maxBytes : 4096);
    } catch (e) {
      if (e && e.code === 'TTS_TOO_LARGE') { if (res.ok) throw e; body = Buffer.alloc(0); }
      else if (ac.signal.aborted) throw codeErr('TTS_TIMEOUT', 'BreezeBlue 语音接口超时：' + secs + ' 秒内没有传完音频（' + host + '）');
      else throw codeErr('TTS_NETWORK', '读取 BreezeBlue 音频流中断（' + host + '）：' + scrub(String((e && e.message) || e)));
    }

    if (!res.ok) {
      const detail = scrub(errorDetail(body));
      const hint = res.status === 401 ? '（API Key 无效或未填写）'
        : res.status === 404 ? '（接口地址或 Voice ID 不存在）'
        : res.status === 429 ? '（请求过于频繁或额度不足）'
        : '';
      throw codeErr('TTS_HTTP', 'BreezeBlue 返回 HTTP ' + res.status + hint + (detail ? '：' + detail : ''));
    }

    const ct = String((res.headers && res.headers.get && res.headers.get('content-type')) || 'audio/mpeg');
    const { wav } = await ensurePcm16Wav(body, {
      contentType: scrub(ct),
      ffmpegBin,
      transcodeFn,
    });
    return wav;
  } finally {
    clearTimeout(timer);
  }
}
