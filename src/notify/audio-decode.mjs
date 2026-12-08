// src/notify/audio-decode.mjs —— 音频格式自动探测与 16-bit PCM WAV 统一转码管线。
//
// ★ 支持：
//   · WAV (RIFF/WAVE) —— 直接走 normalizeWav，零子进程开销；
//   · MP3 (ID3 标签或 MPEG 帧同步头 0xFF 0xE0) / OGG (OggS) / FLAC (fLaC) / MP4 (ftyp)
//     —— 管道喂给 ffmpeg 转成标准 16-bit PCM WAV（24kHz 单声道，不落临时文件）；
//   · 裸 PCM16（如 CosyVoice FastAPI 流式返回）—— 可选按采样率自动包裹标准 WAV 头。
// ★ 非音频文本（JSON / HTML 报错体）会被精准识别并给出人话错误，绝不把错误页当 PCM 播放。

import { spawn } from 'node:child_process';
import { normalizeWav, PCM16_HEADER_BYTES } from './wav.mjs';

function codeErr(code, message) {
  const e = new Error(message);
  e.code = code;
  return e;
}

/** 魔数探测音频容器格式。 */
export function detectAudioFormat(buf) {
  if (!Buffer.isBuffer(buf) || buf.length < 4) return 'unknown';
  if (buf.length >= 12 && buf.toString('ascii', 0, 4) === 'RIFF' && buf.toString('ascii', 8, 12) === 'WAVE') {
    return 'wav';
  }
  if (buf.toString('ascii', 0, 3) === 'ID3') return 'mp3';
  if (buf[0] === 0xff && (buf[1] & 0xe0) === 0xe0 && (buf[1] & 0x18) !== 0x08 && (buf[1] & 0x06) !== 0x00) {
    return 'mp3';
  }
  if (buf.toString('ascii', 0, 4) === 'OggS') return 'ogg';
  if (buf.toString('ascii', 0, 4) === 'fLaC') return 'flac';
  if (buf.length >= 8 && buf.toString('ascii', 4, 8) === 'ftyp') return 'mp4';
  return 'unknown';
}

/** 判断是不是明显的文本错误响应（JSON / HTML / XML），避免误当裸 PCM。 */
export function looksLikeTextPayload(buf) {
  if (!Buffer.isBuffer(buf) || !buf.length) return true;
  const sample = buf.subarray(0, Math.min(256, buf.length));
  const head = sample.toString('utf8').trimStart();
  if (/^(?:\{|\[|<html|<!doctype|<\?xml|error:|unauthorized|forbidden)/i.test(head)) return true;
  let printable = 0;
  for (let i = 0; i < sample.length; i++) {
    const b = sample[i];
    if (b === 9 || b === 10 || b === 13 || (b >= 32 && b <= 126)) printable += 1;
  }
  return printable / sample.length > 0.92;
}

/** 把裸 16-bit 小端单声道 PCM 包裹成标准 WAV。 */
export function wrapRawPcm16ToWav(pcmBuf, { sampleRate = 22050, channels = 1 } = {}) {
  const usableLen = pcmBuf.length - (pcmBuf.length % (channels * 2));
  if (usableLen <= 0) throw codeErr('TTS_FORMAT', '返回的原始 PCM 数据为空');
  const header = Buffer.alloc(PCM16_HEADER_BYTES);
  header.write('RIFF', 0, 'ascii');
  header.writeUInt32LE(36 + usableLen, 4);
  header.write('WAVE', 8, 'ascii');
  header.write('fmt ', 12, 'ascii');
  header.writeUInt32LE(16, 16);
  header.writeUInt16LE(1, 20);
  header.writeUInt16LE(channels, 22);
  header.writeUInt32LE(sampleRate, 24);
  header.writeUInt32LE(sampleRate * channels * 2, 28);
  header.writeUInt16LE(channels * 2, 32);
  header.writeUInt16LE(16, 34);
  header.write('data', 36, 'ascii');
  header.writeUInt32LE(usableLen, 40);
  return Buffer.concat([header, pcmBuf.subarray(0, usableLen)]);
}

/** 经 ffmpeg 管道把压缩音频（MP3/OGG/FLAC/MP4）转成标准 16-bit PCM WAV。 */
export function transcodeToWavWithFfmpeg(inputBuf, {
  ffmpegBin = process.env.AGENT_SOUL_FFMPEG || 'ffmpeg',
  sampleRate = 24000,
  channels = 1,
  timeoutMs = 20000,
  maxBytes = 24 * 1024 * 1024,
} = {}) {
  return new Promise((resolve, reject) => {
    let child;
    try {
      child = spawn(
        ffmpegBin,
        [
          '-hide_banner',
          '-loglevel', 'error',
          '-i', 'pipe:0',
          '-f', 'wav',
          '-acodec', 'pcm_s16le',
          '-ar', String(sampleRate),
          '-ac', String(channels),
          'pipe:1',
        ],
        { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] },
      );
    } catch (e) {
      reject(codeErr('TTS_DECODE_UNAVAILABLE', '无法启动 ffmpeg 解码音频：' + String((e && e.message) || e)));
      return;
    }

    const outChunks = [];
    const errChunks = [];
    let outLen = 0;
    let settled = false;
    const done = (err, val) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      if (err) reject(err);
      else resolve(val);
    };

    const timer = setTimeout(() => {
      try { child.kill(); } catch { /* ignore */ }
      done(codeErr('TTS_TIMEOUT', '音频转码超时（ffmpeg 超过 ' + Math.round(timeoutMs / 1000) + ' 秒未完成）'));
    }, timeoutMs);
    timer.unref?.();

    child.stdout.on('data', (chunk) => {
      outLen += chunk.length;
      if (outLen > maxBytes) {
        try { child.kill(); } catch { /* ignore */ }
        done(codeErr('TTS_TOO_LARGE', '解码后的 WAV 超过大小上限'));
        return;
      }
      outChunks.push(chunk);
    });
    child.stderr.on('data', (chunk) => errChunks.push(chunk));
    child.on('error', (e) => {
      if (e && e.code === 'ENOENT') {
        done(codeErr('TTS_DECODE_UNAVAILABLE', '本机未找到 ffmpeg，无法解码 MP3/OGG 音频（请安装 ffmpeg 或将语音接口格式设为 wav）'));
        return;
      }
      done(codeErr('TTS_FORMAT', '启动 ffmpeg 失败：' + String((e && e.message) || e)));
    });
    child.on('close', (code) => {
      const stderr = Buffer.concat(errChunks).toString('utf8').replace(/\s+/g, ' ').trim();
      if (code !== 0) {
        done(codeErr('TTS_FORMAT', '音频解码失败（不是有效的可解码音频）：' + (stderr.slice(0, 180) || 'ffmpeg 退出码 ' + code)));
        return;
      }
      const rawWav = Buffer.concat(outChunks);
      if (rawWav.length < 44) {
        done(codeErr('TTS_FORMAT', '音频解码结果为空（输入流可能已损坏）'));
        return;
      }
      try {
        done(null, normalizeWav(rawWav).buf);
      } catch (e) {
        done(codeErr('TTS_FORMAT', '转码后的 WAV 解析失败：' + String((e && e.message) || e)));
      }
    });

    child.stdin.on('error', () => { /* ffmpeg 提前退出时忽略 EPIPE */ });
    child.stdin.end(inputBuf);
  });
}

/**
 * 自动探测音频格式并规整为标准 16-bit PCM WAV。
 * 支持：WAV / MP3 / OGG / FLAC / MP4 / 可选裸 PCM16。
 */
export async function ensurePcm16Wav(buf, {
  contentType = '',
  allowRawPcm = false,
  rawPcmSampleRate = 22050,
  ffmpegBin,
  transcodeFn = transcodeToWavWithFfmpeg,
} = {}) {
  if (!Buffer.isBuffer(buf) || buf.length < 12) {
    throw codeErr('TTS_FORMAT', '返回的音频数据太短（不足 12 字节）');
  }
  const fmt = detectAudioFormat(buf);
  if (fmt === 'wav') {
    try {
      return { wav: normalizeWav(buf).buf, detectedFormat: 'wav' };
    } catch (e) {
      throw codeErr('TTS_FORMAT', '语音接口返回的 WAV 解析不了：' + String((e && e.message) || e));
    }
  }
  if (fmt === 'mp3' || fmt === 'ogg' || fmt === 'flac' || fmt === 'mp4') {
    try {
      const wav = await transcodeFn(buf, { ffmpegBin });
      return { wav, detectedFormat: fmt };
    } catch (e) {
      const ct = String(contentType || fmt).slice(0, 80);
      const detail = String((e && e.message) || e);
      if (e && e.code === 'TTS_DECODE_UNAVAILABLE') {
        throw codeErr('TTS_FORMAT', '语音接口返回的不是 WAV（Content-Type：' + ct + '），且' + detail);
      }
      throw codeErr('TTS_FORMAT', '语音接口返回的不是 WAV（Content-Type：' + ct + '），尝试解码 ' + fmt.toUpperCase() + ' 也失败：' + detail);
    }
  }
  if (allowRawPcm && !looksLikeTextPayload(buf) && buf.length >= 400) {
    const wrapped = wrapRawPcm16ToWav(buf, { sampleRate: rawPcmSampleRate, channels: 1 });
    return { wav: normalizeWav(wrapped).buf, detectedFormat: 'pcm16' };
  }
  const ct = String(contentType || '未知').slice(0, 80);
  throw codeErr('TTS_FORMAT', '语音接口返回的不是 WAV 或受支持的 MP3/OGG 音频（Content-Type：' + ct + '）');
}
