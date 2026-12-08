// src/notify/tts-edge.mjs —— Edge 神经语音合成（免费、免 Key、零 Python 依赖）。
//
// ★ 纯 Node 22 原生实现：
//   1. 内置 Sec-MS-GEC v2 令牌算法（CS64 + SHA-256 复合摘要 + 403 服务器时钟自动纠偏重试）；
//   2. 通过 node:https 原生 RFC6455 WebSocket 握手直连微软 Edge Read Aloud 服务，获取 MP3 音频流；
//   3. 经 audio-decode.mjs 自动规整转码为标准 16-bit PCM WAV，无缝对接现有缓存与桌面端 PlaySoundW 播放。

import crypto from 'node:crypto';
import https from 'node:https';
import { ensurePcm16Wav } from './audio-decode.mjs';

export const EDGE_TRUSTED_CLIENT_TOKEN = '6A5AA1D4EAFF4E9FB37E23D68491D6F4';
export const EDGE_CHROMIUM_FULL_VERSION = '143.0.3650.75';
export const EDGE_CHROMIUM_MAJOR = EDGE_CHROMIUM_FULL_VERSION.split('.')[0];
export const EDGE_SEC_MS_GEC_VERSION = `2-${EDGE_CHROMIUM_FULL_VERSION}`;
export const EDGE_DEFAULT_VOICE = 'zh-CN-XiaoxiaoNeural';

/** 内置高质量中文神经音色预设（免费免 Key）。 */
export const EDGE_VOICES = Object.freeze([
  { name: 'zh-CN-XiaoxiaoNeural', label: '晓晓（温暖自然 · 女声）', culture: 'zh-CN', gender: 'Female' },
  { name: 'zh-CN-XiaoyiNeural', label: '晓伊（灵动活泼 · 女声）', culture: 'zh-CN', gender: 'Female' },
  { name: 'zh-CN-YunxiNeural', label: '云希（阳光青年 · 男声）', culture: 'zh-CN', gender: 'Male' },
  { name: 'zh-CN-YunjianNeural', label: '云健（沉稳播音 · 男声）', culture: 'zh-CN', gender: 'Male' },
  { name: 'zh-CN-YunxiaNeural', label: '云夏（清亮少年 · 男声）', culture: 'zh-CN', gender: 'Male' },
  { name: 'zh-CN-YunyangNeural', label: '云扬（新闻专业 · 男声）', culture: 'zh-CN', gender: 'Male' },
  { name: 'zh-CN-liaoning-XiaobeiNeural', label: '晓北（东北风趣 · 女声）', culture: 'zh-CN', gender: 'Female' },
  { name: 'zh-CN-shaanxi-XiaoniNeural', label: '晓妮（陕西特色 · 女声）', culture: 'zh-CN', gender: 'Female' },
]);

function codeErr(code, message) {
  const e = new Error(message);
  e.code = code;
  return e;
}

// ── 1 · Sec-MS-GEC v2 令牌生成（移植自开源 edge-tts v7.3+ drm.py 规范）────

const WIN_EPOCH_SEC = 11644473600;
const SHA256_INITIAL = [
  0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
  0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];
const SHA256_STATE = [
  0xfd9fbea2, 0x91243ce7, 0xbe499094, 0xcd2e1e0a,
  0x6c006f49, 0x04bd35ab, 0xfeb0a7e4, 0x03effbd2,
];
const SHA256_SCHEDULE = [
  0xeb24bf9e, 0x1558691f, 0xa0c09ee2, 0x0cfa32ba,
  0xa622ee8c, 0xd1dd9491, 0xc0dd25a0, 0xf9e70ab6,
  0xf0c31573, 0x7058ce4e, 0x7188e606, 0x00e5ab33,
  0xd258b060, 0x72766564,
];
const SHA256_ROUND_CONSTANTS = [
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];
const SHA256_ADJUSTMENT = 0xc9dc06a7;
const SHA256_BLOCK_CONSTANTS = [
  ...SHA256_ROUND_CONSTANTS.slice(0, 14),
  SHA256_ADJUSTMENT,
  ...SHA256_ROUND_CONSTANTS.slice(15),
];
const SHA256_SIGMA0_ADJ = 0x059c0b80;
const SHA256_SIGMA1_ADJ = 0x000b92c0;
const CS64_COEFFICIENTS = [
  [0xe82e91b1, 0xb32700d0],
  [0x44de24c6, 0x88dff51d],
  [0x3beb65bc, 0x29514038],
  [0xc89c5933, 0xb328cbdf],
  [0x8d1ec211, 0xd405b4d5],
  [0x314ef5d5, 0x26e55f3c],
  [0xe92491b1, 0x607801c6],
  [0xf0a5b9d5, 0x82b2c1fb],
  [0x06064cf3, 0xfa51a3da],
  [0xda79fa60, 0x207cc464],
  [0xbed20560, 0x3c3c74f3],
  [0x89f9c9f8, 0xd2d14b61],
  [0x35fa38c6, 0xbb04a2c1],
  [0xcb49e3c6, 0xc5626167],
];
const CS64_FACTOR = 0x82893933;
const CS64_ADJ0 = 0xf2f90b1a;
const CS64_ADJ1 = 0x0b1a0000;

const u32 = (x) => x >>> 0;
const rotr = (x, n) => ((x >>> n) | (x << (32 - n))) >>> 0;
const rol16 = (x) => (((x << 16) | (x >>> 16)) >>> 0);
const sigma0 = (x) => (rotr(x, 7) ^ rotr(x, 18) ^ (x >>> 3)) >>> 0;
const sigma1 = (x) => (rotr(x, 17) ^ rotr(x, 19) ^ (x >>> 10)) >>> 0;
const Sigma0 = (x) => (rotr(x, 2) ^ rotr(x, 13) ^ rotr(x, 22)) >>> 0;
const Sigma1 = (x) => (rotr(x, 6) ^ rotr(x, 11) ^ rotr(x, 25)) >>> 0;

function expandSchedule(words, firstWord = 16) {
  for (let i = firstWord; i < 64; i++) {
    words[i] = u32(sigma1(words[i - 2]) + words[i - 7] + sigma0(words[i - 15]) + words[i - 16]);
  }
}

function runShaRounds(state, words, firstRound = 0) {
  let [a, b, c, d, e, f, g, h] = state;
  const K = firstRound === 14 ? SHA256_BLOCK_CONSTANTS : SHA256_ROUND_CONSTANTS;
  for (let i = firstRound; i < 64; i++) {
    const t1 = u32(h + Sigma1(e) + ((e & f) ^ ((~e) & g)) + K[i] + words[i]);
    const t2 = u32(Sigma0(a) + ((a & b) ^ (a & c) ^ (b & c)));
    h = g;
    g = f;
    f = e;
    e = u32(d + t1);
    d = c;
    c = b;
    b = a;
    a = u32(t1 + t2);
  }
  return [a, b, c, d, e, f, g, h];
}

function sha256TokenInit(prefix7) {
  const words = new Array(64).fill(0);
  words[14] = ((prefix7[0] << 16) | (prefix7[1] << 8) | prefix7[2]) >>> 0;
  words[15] = prefix7.readUInt32BE(3);
  for (let i = 16; i < 30; i++) {
    let v = SHA256_SCHEDULE[i - 16];
    if (i - 2 >= 14) {
      v = u32(v + (i === 16 ? u32(sigma1(words[i - 2]) ^ SHA256_SIGMA1_ADJ) : sigma1(words[i - 2])));
    }
    if (i - 7 >= 14) v = u32(v + words[i - 7]);
    if (i - 15 >= 14) {
      v = u32(v + (i === 29 ? u32(sigma0(words[i - 15]) ^ SHA256_SIGMA0_ADJ) : sigma0(words[i - 15])));
    }
    words[i] = v;
  }
  words[30] = u32(
    sigma1(words[28]) + words[23] + sigma0(words[15]) + words[14] +
    SHA256_ADJUSTMENT - SHA256_ROUND_CONSTANTS[14]
  );
  expandSchedule(words, 31);
  const working = runShaRounds(SHA256_STATE, words, 14);
  return SHA256_INITIAL.map((x, idx) => u32(x + working[idx]));
}

function sha256TokenDigest(data) {
  const length = 57 + data.length;
  const padZeros = (55 - (length % 64) + 64) % 64;
  const tail = data.subarray(7);
  const padded = Buffer.alloc(tail.length + 1 + padZeros + 8);
  tail.copy(padded, 0);
  padded[tail.length] = 0x80;
  padded.writeBigUInt64BE(BigInt(length) * 8n, padded.length - 8);

  let state = sha256TokenInit(data.subarray(0, 7));
  for (let off = 0; off < padded.length; off += 64) {
    const words = new Array(64);
    for (let i = 0; i < 16; i++) words[i] = padded.readUInt32BE(off + i * 4);
    expandSchedule(words, 16);
    const working = runShaRounds(state, words, 0);
    state = state.map((x, idx) => u32(x + working[idx]));
  }
  const out = Buffer.alloc(32);
  for (let i = 0; i < 8; i++) out.writeUInt32BE(state[i], i * 4);
  return out;
}

function wordsLe4Even(data) {
  const pad = (4 - (data.length % 4)) % 4;
  const padded = pad ? Buffer.concat([data, Buffer.alloc(pad)]) : data;
  const words = [];
  for (let i = 0; i < padded.length; i += 4) words.push(padded.readUInt32LE(i));
  if (words.length % 2 === 1) words.push(0);
  return words;
}

function cs64Digest(data, digest) {
  const keyA = u32(digest.readUInt32LE(0) | 1);
  const keyB = u32(digest.readUInt32LE(4) | 1);
  const factors = [u32(Math.imul(keyA, CS64_FACTOR)), u32(Math.imul(keyB, CS64_FACTOR))];
  const terms = CS64_COEFFICIENTS.map(([coeff], idx) => u32(Math.imul(coeff, factors[idx % 2])));
  const offsets = CS64_COEFFICIENTS.map(([, off]) => off);

  const prefixed = Buffer.concat([Buffer.from([0]), data]);
  const wList = wordsLe4Even(prefixed);
  for (let idx = 0; idx < wList.length; idx++) {
    const w = wList[idx];
    let term = u32(Math.imul(w, idx % 2 === 0 ? keyA : keyB));
    let off = u32(Math.imul(rol16(w), idx % 2 === 0 ? 0xef0569fb : 0xc31713db));
    if (idx === 0) {
      term = u32(term + Math.imul(CS64_ADJ0, factors[0]));
      off = u32(off + CS64_ADJ1);
    }
    terms.push(term);
    offsets.push(off);
  }

  let swapAcc = 0;
  let swapLast = 0;
  let state = 0;
  let acc = 0;
  for (let i = 0; i < terms.length; i += 2) {
    const x = terms[i];
    const y = terms[i + 1];
    let t = rol16(u32(offsets[i] + x));
    let q = u32(Math.imul(t, 0x76f50f34));
    swapAcc = u32(swapAcc + u32(Math.imul(rol16(q), 0xc3efea97) + q));
    t = rol16(u32(offsets[i + 1] + y));
    q = u32(Math.imul(t, 0x1881ce3c));
    swapLast = u32(Math.imul(rol16(q), 0x35bd1ec9) + q);
    swapAcc = u32(swapAcc + swapLast);

    state = u32(Math.imul(state, keyA) + x);
    state = u32(Math.imul(rol16(state), 0xcf98b111));
    state = u32(Math.imul(rol16(state), 0x87085b9f));
    state = u32(Math.imul(rol16(state), 0x12ceb96d));
    state = u32(Math.imul(rol16(state), 0x257e1d83));
    acc = u32(acc + state);

    t = u32(Math.imul(state, keyB) + y);
    t = u32(Math.imul(rol16(t), 0xa27416f5));
    t = u32(Math.imul(rol16(t), 0xd38396ff));
    state = u32(Math.imul(rol16(u32(Math.imul(rol16(t), 0x7c932b89))), 0xbfa49f69));
    acc = u32(acc + state);
  }
  return [u32(swapLast ^ state), u32(swapAcc ^ acc)];
}

export function generateSecMsGecV2(unixSec = Date.now() / 1000) {
  let ticks = BigInt(Math.floor(unixSec)) + BigInt(WIN_EPOCH_SEC);
  ticks -= ticks % 300n;
  ticks *= 10_000_000n;
  const data = Buffer.from(`${ticks.toString()}${EDGE_TRUSTED_CLIENT_TOKEN}`, 'ascii');
  const digest = sha256TokenDigest(data);
  const [c0, c1] = cs64Digest(data, digest);
  const cs64Buf = Buffer.alloc(8);
  cs64Buf.writeUInt32LE(c0, 0);
  cs64Buf.writeUInt32LE(c1, 4);
  return `${cs64Buf.toString('hex').toUpperCase()}-${digest.toString('hex').toUpperCase()}`;
}

// ── 2 · SSML 构建与安全转义 ────────────────────────────────────────────

export function escapeXml(text) {
  return String(text == null ? '' : text)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&apos;');
}

/** 整数档位 (-10..10) 或百分比串 ('+20%') → Edge SSML rate 字符串。 */
export function formatEdgeRate(rate) {
  if (typeof rate === 'string' && /^[+-]?\d+%$/.test(rate.trim())) {
    const s = rate.trim();
    return /^[+-]/.test(s) ? s : '+' + s;
  }
  const n = Math.max(-10, Math.min(10, Math.trunc(Number(rate) || 0)));
  const pct = n * 5;
  return (pct >= 0 ? '+' : '') + pct + '%';
}

/** 整数 Hz (-50..50) 或 Hz 串 ('+10Hz') → Edge SSML pitch 字符串。 */
export function formatEdgePitch(pitch) {
  if (typeof pitch === 'string' && /^[+-]?\d+Hz$/i.test(pitch.trim())) {
    const s = pitch.trim().replace(/hz$/i, 'Hz');
    return /^[+-]/.test(s) ? s : '+' + s;
  }
  const n = Math.max(-50, Math.min(50, Math.trunc(Number(pitch) || 0)));
  return (n >= 0 ? '+' : '') + n + 'Hz';
}

export function buildEdgeSsml({ text, voice = EDGE_DEFAULT_VOICE, rate = 0, pitch = 0 } = {}) {
  const v = String(voice || EDGE_DEFAULT_VOICE).trim() || EDGE_DEFAULT_VOICE;
  const langMatch = /^([a-z]{2,3}-[A-Z]{2})/i.exec(v);
  const lang = langMatch ? langMatch[1] : 'zh-CN';
  const r = formatEdgeRate(rate);
  const p = formatEdgePitch(pitch);
  return `<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='${escapeXml(lang)}'>` +
    `<voice name='${escapeXml(v)}'>` +
    `<prosody pitch='${escapeXml(p)}' rate='${escapeXml(r)}' volume='+0%'>${escapeXml(text)}</prosody>` +
    `</voice></speak>`;
}

// ── 3 · 原生 RFC6455 WebSocket 传输与时钟纠偏 ──────────────────────────

let sharedClockSkewSec = 0;

function sendWsTextFrame(socket, text) {
  const payload = Buffer.from(text, 'utf8');
  const mask = crypto.randomBytes(4);
  let header;
  if (payload.length < 126) {
    header = Buffer.alloc(6);
    header[0] = 0x81;
    header[1] = 0x80 | payload.length;
    mask.copy(header, 2);
  } else if (payload.length < 65536) {
    header = Buffer.alloc(8);
    header[0] = 0x81;
    header[1] = 0x80 | 126;
    header.writeUInt16BE(payload.length, 2);
    mask.copy(header, 4);
  } else {
    header = Buffer.alloc(14);
    header[0] = 0x81;
    header[1] = 0x80 | 127;
    header.writeBigUInt64BE(BigInt(payload.length), 2);
    mask.copy(header, 10);
  }
  const masked = Buffer.allocUnsafe(payload.length);
  for (let i = 0; i < payload.length; i++) masked[i] = payload[i] ^ mask[i & 3];
  socket.write(Buffer.concat([header, masked]));
}

function sendWsPongFrame(socket, payload) {
  const mask = crypto.randomBytes(4);
  const len = Math.min(payload.length, 125);
  const header = Buffer.alloc(6);
  header[0] = 0x8a;
  header[1] = 0x80 | len;
  mask.copy(header, 2);
  const masked = Buffer.allocUnsafe(len);
  for (let i = 0; i < len; i++) masked[i] = payload[i] ^ mask[i & 3];
  socket.write(Buffer.concat([header, masked]));
}

function edgeWebsocketOnce({ ssml, timeoutMs, clockSkewSec, maxBytes = 16 * 1024 * 1024 }) {
  return new Promise((resolve, reject) => {
    const nowSec = Date.now() / 1000 + clockSkewSec;
    const gec = generateSecMsGecV2(nowSec);
    const connId = crypto.randomUUID().replace(/-/g, '');
    const muid = crypto.randomBytes(16).toString('hex').toUpperCase();
    const wsKey = crypto.randomBytes(16).toString('base64');
    const reqPath =
      `/consumer/speech/synthesize/readaloud/edge/v1?TrustedClientToken=${EDGE_TRUSTED_CLIENT_TOKEN}` +
      `&Sec-MS-GEC=${gec}&Sec-MS-GEC-Version=${EDGE_SEC_MS_GEC_VERSION}&ConnectionId=${connId}`;

    let settled = false;
    let activeSocket = null;
    const finish = (err, val) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      if (err) reject(err);
      else resolve(val);
    };

    const req = https.request({
      hostname: 'speech.platform.bing.com',
      port: 443,
      path: reqPath,
      method: 'GET',
      headers: {
        Connection: 'Upgrade',
        Upgrade: 'websocket',
        'Sec-WebSocket-Version': '13',
        'Sec-WebSocket-Key': wsKey,
        Pragma: 'no-cache',
        'Cache-Control': 'no-cache',
        Origin: 'chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold',
        'User-Agent': `Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/${EDGE_CHROMIUM_MAJOR}.0.0.0 Safari/537.36 Edg/${EDGE_CHROMIUM_MAJOR}.0.0.0`,
        'Accept-Language': 'zh-CN,zh;q=0.9,en;q=0.8',
        Cookie: `muid=${muid};`,
      },
    });

    const timer = setTimeout(() => {
      try { req.destroy(); } catch { /* ignore */ }
      try { activeSocket?.destroy(); } catch { /* ignore */ }
      finish(codeErr('TTS_TIMEOUT', 'Edge 神经语音合成超时（' + Math.max(1, Math.round(timeoutMs / 1000)) + ' 秒未完成）'));
    }, timeoutMs);
    timer.unref?.();

    req.on('response', (res) => {
      const serverDate = res.headers.date ? Date.parse(res.headers.date) : NaN;
      res.resume();
      const err = codeErr('TTS_HTTP', 'Edge 神经语音握手被拒绝（HTTP ' + res.statusCode + '）');
      err.statusCode = res.statusCode;
      err.serverDate = serverDate;
      finish(err);
    });

    req.on('upgrade', (_res, socket, head) => {
      activeSocket = socket;
      const audioChunks = [];
      let audioBytes = 0;
      let buf = head && head.length ? Buffer.from(head) : Buffer.alloc(0);

      const ts = new Date().toUTCString();
      sendWsTextFrame(
        socket,
        `X-Timestamp:${ts}\r\nContent-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n` +
        `{"context":{"synthesis":{"audio":{"metadataoptions":{"sentenceBoundaryEnabled":"false","wordBoundaryEnabled":"false"},"outputFormat":"audio-24khz-48kbitrate-mono-mp3"}}}}\r\n`
      );
      const reqId = crypto.randomUUID().replace(/-/g, '');
      sendWsTextFrame(
        socket,
        `X-RequestId:${reqId}\r\nContent-Type:application/ssml+xml\r\nX-Timestamp:${ts}\r\nPath:ssml\r\n\r\n${ssml}`
      );

      function drain() {
        while (buf.length >= 2) {
          const b0 = buf[0];
          const b1 = buf[1];
          const opcode = b0 & 0x0f;
          const masked = (b1 & 0x80) !== 0;
          let len = b1 & 0x7f;
          let off = 2;
          if (len === 126) {
            if (buf.length < 4) return;
            len = buf.readUInt16BE(2);
            off = 4;
          } else if (len === 127) {
            if (buf.length < 10) return;
            len = Number(buf.readBigUInt64BE(2));
            off = 10;
          }
          let maskKey = null;
          if (masked) {
            if (buf.length < off + 4) return;
            maskKey = buf.subarray(off, off + 4);
            off += 4;
          }
          if (buf.length < off + len) return;
          const payload = Buffer.from(buf.subarray(off, off + len));
          buf = buf.subarray(off + len);
          if (maskKey) {
            for (let i = 0; i < payload.length; i++) payload[i] ^= maskKey[i & 3];
          }

          if (opcode === 0x1) {
            const text = payload.toString('utf8');
            if (text.includes('Path:turn.end')) {
              try { socket.end(); } catch { /* ignore */ }
              const out = Buffer.concat(audioChunks);
              if (!out.length) {
                finish(codeErr('TTS_FAILED', 'Edge 神经语音未返回音频内容（文字可能仅含标点或不受当前音色支持）'));
              } else {
                finish(null, out);
              }
              return;
            }
          } else if (opcode === 0x2 && payload.length >= 2) {
            const hLen = payload.readUInt16BE(0);
            if (2 + hLen <= payload.length) {
              const hdr = payload.subarray(2, 2 + hLen).toString('utf8');
              if (hdr.includes('Path:audio')) {
                const audioPart = payload.subarray(2 + hLen);
                audioBytes += audioPart.length;
                if (audioBytes > maxBytes) {
                  try { socket.destroy(); } catch { /* ignore */ }
                  finish(codeErr('TTS_TOO_LARGE', 'Edge 神经语音返回音频超过上限'));
                  return;
                }
                audioChunks.push(audioPart);
              }
            }
          } else if (opcode === 0x9) {
            try { sendWsPongFrame(socket, payload); } catch { /* ignore */ }
          } else if (opcode === 0x8) {
            const out = Buffer.concat(audioChunks);
            if (out.length) finish(null, out);
            else finish(codeErr('TTS_NETWORK', 'Edge 神经语音连接提前关闭'));
            return;
          }
        }
      }

      socket.on('data', (d) => { buf = Buffer.concat([buf, d]); drain(); });
      socket.on('end', () => {
        if (!settled) {
          const out = Buffer.concat(audioChunks);
          if (out.length) finish(null, out);
          else finish(codeErr('TTS_NETWORK', 'Edge 神经语音连接中断且未收到音频'));
        }
      });
      socket.on('error', (e) => {
        finish(codeErr('TTS_NETWORK', 'Edge 神经语音网络错误：' + String((e && e.message) || e)));
      });
      drain();
    });

    req.on('error', (e) => {
      finish(codeErr('TTS_NETWORK', '连不上 Edge 神经语音服务（请检查网络）：' + String((e && e.message) || e)));
    });
    req.end();
  });
}

/**
 * 合成 Edge 神经语音，返回规整好的 16-bit PCM WAV Buffer。
 */
export async function synthEdge({
  text,
  voice = EDGE_DEFAULT_VOICE,
  rate = 0,
  pitch = 0,
  timeoutMs = 20000,
  transport = null,
  ffmpegBin,
  transcodeFn,
} = {}) {
  const clean = String(text == null ? '' : text).trim();
  if (!clean) throw codeErr('BAD_TEXT', '要合成的文字是空的');
  const ssml = buildEdgeSsml({ text: clean, voice, rate, pitch });

  let rawAudio;
  if (typeof transport === 'function') {
    rawAudio = await transport({ text: clean, voice, rate, pitch, ssml, timeoutMs });
  } else {
    try {
      rawAudio = await edgeWebsocketOnce({ ssml, timeoutMs, clockSkewSec: sharedClockSkewSec });
    } catch (e) {
      if (e && e.statusCode === 403 && Number.isFinite(e.serverDate)) {
        sharedClockSkewSec = (e.serverDate - Date.now()) / 1000;
        rawAudio = await edgeWebsocketOnce({ ssml, timeoutMs, clockSkewSec: sharedClockSkewSec });
      } else {
        throw e;
      }
    }
  }

  const { wav } = await ensurePcm16Wav(rawAudio, {
    contentType: 'audio/mpeg',
    ffmpegBin,
    transcodeFn,
  });
  return wav;
}

export function createEdgeTts(opts = {}) {
  return {
    available: () => true,
    voices: () => EDGE_VOICES.map((v) => ({ ...v })),
    synth: (params) => synthEdge({ ...opts, ...params }),
  };
}
