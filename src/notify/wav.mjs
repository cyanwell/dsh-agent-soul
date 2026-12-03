// src/notify/wav.mjs —— WAV（RIFF）编码 / 解析 / 规整。只用 Buffer，零依赖。
//
// ★ 为什么所有进缓存的 WAV 都要「规整」一遍，而不是原样存：
//   ① OpenAI 兼容接口按流式返回 WAV 时，头里的长度常写成 0xFFFFFFFF 或 0
//      （先发头、后发数据，发头的时候还不知道多长）。浏览器多半能容忍，原生端的解码库未必 ——
//      缓存里只存「头里的长度与实际字节一致」的那一份，两端才都稳。
//   ② 采样格式五花八门（8 / 24 / 32 位整数、32 位浮点）。统一转成 16-bit PCM：
//      播放端只需要认这一种，接口约定里的 audio/wav 也就只有一个意思。
//   ③ durationMs 是接口约定的字段，要从数据长度算 —— 头不对，时长就不对。

export const PCM16_HEADER_BYTES = 44;
const MAX_CHANNELS = 8;

function pcm16Header(sampleRate, channels, dataBytes) {
  const h = Buffer.alloc(PCM16_HEADER_BYTES);
  h.write('RIFF', 0, 'ascii');
  h.writeUInt32LE(36 + dataBytes, 4);
  h.write('WAVE', 8, 'ascii');
  h.write('fmt ', 12, 'ascii');
  h.writeUInt32LE(16, 16);                       // fmt 块长度（PCM 固定 16）
  h.writeUInt16LE(1, 20);                        // 1 = PCM 整数
  h.writeUInt16LE(channels, 22);
  h.writeUInt32LE(sampleRate, 24);
  h.writeUInt32LE(sampleRate * channels * 2, 28); // byteRate
  h.writeUInt16LE(channels * 2, 32);             // blockAlign
  h.writeUInt16LE(16, 34);                       // bitsPerSample
  h.write('data', 36, 'ascii');
  h.writeUInt32LE(dataBytes, 40);
  return h;
}

/**
 * 浮点样本（-1..1，多声道时交错排列）→ 16-bit PCM WAV。
 * ★ 超出 ±1 的样本按 ±1 截住（不会回绕成反相的爆音）；NaN / Infinity 当 0。
 */
export function encodePcm16Wav(samples, { sampleRate = 44100, channels = 1 } = {}) {
  const n = samples.length - (samples.length % channels);
  const buf = Buffer.alloc(PCM16_HEADER_BYTES + n * 2);
  pcm16Header(sampleRate, channels, n * 2).copy(buf, 0);
  for (let i = 0; i < n; i++) {
    let v = Number(samples[i]);
    if (!Number.isFinite(v)) v = 0;
    if (v > 1) v = 1; else if (v < -1) v = -1;
    buf.writeInt16LE(Math.round(v * 32767), PCM16_HEADER_BYTES + i * 2);
  }
  return buf;
}

/**
 * 解析 WAV 头。容忍流式头（RIFF / data 长度为 0 或 0xFFFFFFFF、或比实际数据长）。
 * @returns {{ format, channels, sampleRate, bitsPerSample, blockAlign, dataOffset, dataBytes, durationMs }}
 *   format：1 = 整数 PCM，3 = IEEE 浮点（WAVE_FORMAT_EXTENSIBLE 已折算成它的子格式）
 */
export function parseWav(buf) {
  if (!Buffer.isBuffer(buf) || buf.length < 12) throw new Error('不是 WAV：数据太短');
  if (buf.toString('ascii', 0, 4) !== 'RIFF' || buf.toString('ascii', 8, 12) !== 'WAVE') {
    throw new Error('不是 WAV：缺少 RIFF / WAVE 头');
  }
  let off = 12;
  let fmt = null;
  let data = null;
  while (off + 8 <= buf.length) {
    const id = buf.toString('ascii', off, off + 4);
    const size = buf.readUInt32LE(off + 4);
    const body = off + 8;
    if (id === 'data') {
      const avail = buf.length - body;
      // ★ 流式头：长度写 0 / 0xFFFFFFFF / 比实际多 —— 一律以实际收到的字节为准
      const usable = (size === 0 || size === 0xFFFFFFFF || size > avail) ? avail : size;
      data = { offset: body, size: usable };
      break;   // data 之后的块（LIST 之类）不关心
    }
    if (body + size > buf.length) throw new Error('WAV 头损坏：' + JSON.stringify(id) + ' 块越界');
    if (id === 'fmt ') {
      if (size < 16) throw new Error('WAV 头损坏：fmt 块太短');
      fmt = {
        format: buf.readUInt16LE(body),
        channels: buf.readUInt16LE(body + 2),
        sampleRate: buf.readUInt32LE(body + 4),
        blockAlign: buf.readUInt16LE(body + 12),
        bitsPerSample: buf.readUInt16LE(body + 14),
      };
      // WAVE_FORMAT_EXTENSIBLE：真实格式在子格式 GUID 的前两个字节
      if (fmt.format === 0xFFFE && size >= 40) fmt.format = buf.readUInt16LE(body + 24);
    }
    off = body + size + (size & 1);   // 块按偶数字节对齐
  }
  if (!fmt) throw new Error('WAV 头损坏：缺少 fmt 块');
  if (!data) throw new Error('WAV 头损坏：缺少 data 块');
  const { format, channels, sampleRate, bitsPerSample } = fmt;
  const intOk = format === 1 && [8, 16, 24, 32].includes(bitsPerSample);
  const floatOk = format === 3 && (bitsPerSample === 32 || bitsPerSample === 64);
  if (!intOk && !floatOk) throw new Error('不支持的 WAV 编码（格式 ' + format + '，' + bitsPerSample + ' 位）');
  if (channels < 1 || channels > MAX_CHANNELS) throw new Error('WAV 声道数不合理：' + channels);
  if (sampleRate < 4000 || sampleRate > 384000) throw new Error('WAV 采样率不合理：' + sampleRate);
  const blockAlign = channels * (bitsPerSample / 8);
  const dataBytes = data.size - (data.size % blockAlign);
  if (dataBytes <= 0) { const e = new Error('WAV 里没有声音数据'); e.code = 'WAV_EMPTY'; throw e; }
  return {
    format, channels, sampleRate, bitsPerSample, blockAlign,
    dataOffset: data.offset,
    dataBytes,
    durationMs: Math.round(dataBytes / (sampleRate * blockAlign) * 1000),
  };
}

/** 把 data 块解成浮点样本（交错排列）。 */
export function decodeSamples(buf, info) {
  const bps = info.bitsPerSample / 8;
  const count = Math.floor(info.dataBytes / bps);
  const out = new Float32Array(count);
  for (let i = 0; i < count; i++) {
    const p = info.dataOffset + i * bps;
    let v;
    if (info.format === 3) v = bps === 4 ? buf.readFloatLE(p) : buf.readDoubleLE(p);
    else if (bps === 1) v = (buf[p] - 128) / 128;
    else if (bps === 2) v = buf.readInt16LE(p) / 32768;
    else if (bps === 3) v = buf.readIntLE(p, 3) / 8388608;
    else v = buf.readInt32LE(p) / 2147483648;
    out[i] = Number.isFinite(v) ? v : 0;
  }
  return out;
}

/**
 * 规整成标准的 16-bit PCM WAV：44 字节头 + data，头里的长度与实际一致。
 * ★ 本来就是 16-bit PCM 的只重写头、不动样本（不白白再量化一次）。
 * @returns {{ buf: Buffer, info: object }}
 */
export function normalizeWav(buf) {
  const info = parseWav(buf);
  let out;
  if (info.format === 1 && info.bitsPerSample === 16) {
    const data = buf.subarray(info.dataOffset, info.dataOffset + info.dataBytes);
    out = Buffer.concat([pcm16Header(info.sampleRate, info.channels, data.length), data]);
  } else {
    out = encodePcm16Wav(decodeSamples(buf, info), { sampleRate: info.sampleRate, channels: info.channels });
  }
  return { buf: out, info: parseWav(out) };
}

/** 16-bit PCM 的峰值（0..32768），给测试与自检用。 */
export function peakOfPcm16(buf) {
  const info = parseWav(buf);
  if (info.format !== 1 || info.bitsPerSample !== 16) throw new Error('只量 16-bit PCM');
  let peak = 0;
  for (let p = info.dataOffset; p < info.dataOffset + info.dataBytes; p += 2) {
    const v = Math.abs(buf.readInt16LE(p));
    if (v > peak) peak = v;
  }
  return peak;
}
