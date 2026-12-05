// 提示音 · 默认提示音与 WAV 工具：RIFF 头、长度、16-bit PCM、峰值不削顶、首尾淡入淡出、流式头规整。
import test from 'node:test';
import assert from 'node:assert/strict';
import { chimeWav, chimeUrl, CHIME_KINDS, CHIME_SAMPLE_RATE } from '../src/notify/chime.mjs';
import { parseWav, normalizeWav, encodePcm16Wav, peakOfPcm16, decodeSamples } from '../src/notify/wav.mjs';

/** [fromSec, toSec) 区间的过零率（每秒过零次数 ≈ 2 × 主频）。 */
function zeroCrossRate(buf, fromSec, toSec) {
  const info = parseWav(buf);
  const s = decodeSamples(buf, info);
  const a = Math.floor(fromSec * info.sampleRate);
  const b = Math.min(s.length, Math.floor(toSec * info.sampleRate));
  let n = 0;
  for (let i = a + 1; i < b; i++) if ((s[i - 1] < 0) !== (s[i] < 0)) n += 1;
  return n / ((b - a) / info.sampleRate);
}

test('默认提示音：RIFF 头与各段长度逐字节正确、16-bit PCM 单声道 44.1kHz', () => {
  for (const kind of CHIME_KINDS) {
    const b = chimeWav(kind);
    assert.equal(b.toString('ascii', 0, 4), 'RIFF', kind);
    assert.equal(b.readUInt32LE(4), b.length - 8, kind + '：RIFF 长度 = 文件长度 - 8');
    assert.equal(b.toString('ascii', 8, 12), 'WAVE');
    assert.equal(b.toString('ascii', 12, 16), 'fmt ');
    assert.equal(b.readUInt32LE(16), 16, 'fmt 块 16 字节');
    assert.equal(b.readUInt16LE(20), 1, 'PCM');
    assert.equal(b.readUInt16LE(22), 1, '单声道');
    assert.equal(b.readUInt32LE(24), CHIME_SAMPLE_RATE);
    assert.equal(b.readUInt32LE(28), CHIME_SAMPLE_RATE * 2, 'byteRate');
    assert.equal(b.readUInt16LE(32), 2, 'blockAlign');
    assert.equal(b.readUInt16LE(34), 16, '16 位');
    assert.equal(b.toString('ascii', 36, 40), 'data');
    assert.equal(b.readUInt32LE(40), b.length - 44, 'data 长度 = 文件长度 - 44');
    assert.equal((b.length - 44) % 2, 0);
    const info = parseWav(b);
    assert.equal(info.format, 1);
    assert.equal(info.dataBytes, b.length - 44);
    assert.ok(info.durationMs >= 400 && info.durationMs <= 1500, kind + ' 时长 ' + info.durationMs + 'ms');
  }
  assert.ok(parseWav(chimeWav('done')).durationMs > parseWav(chimeWav('attention')).durationMs, '完成音比提醒音长');
  assert.equal(chimeUrl('done'), '/api/notify/chime/done');
  assert.throws(() => chimeWav('nope'), /没有这种提示音/);
});

test('默认提示音：峰值归一化、绝不削顶；首尾样本为 0（淡入淡出不爆音）', () => {
  for (const kind of CHIME_KINDS) {
    const b = chimeWav(kind);
    const peak = peakOfPcm16(b);
    assert.ok(peak < 32767 * 0.7, kind + ' 峰值 ' + peak + ' 应留足余量（< 0.7 满幅）');
    assert.ok(peak > 32767 * 0.5, kind + ' 峰值 ' + peak + ' 不能太小');
    assert.equal(b.readInt16LE(44), 0, kind + ' 第一个样本为 0');
    assert.ok(Math.abs(b.readInt16LE(b.length - 2)) <= 1, kind + ' 最后一个样本为 0');
    // 开头 2ms 与结尾 3ms 都只是很小的值：没有突变
    const info = parseWav(b);
    const s = decodeSamples(b, info);
    const head = Math.max(...Array.from(s.slice(0, Math.round(0.002 * info.sampleRate))).map(Math.abs));
    const tail = Math.max(...Array.from(s.slice(s.length - Math.round(0.003 * info.sampleRate))).map(Math.abs));
    assert.ok(head < 0.35, kind + ' 开头 2ms 的幅度 ' + head.toFixed(3));
    assert.ok(tail < 0.05, kind + ' 结尾 3ms 的幅度 ' + tail.toFixed(3));
    // 相邻样本没有大跳变（爆音的典型形状）
    let maxStep = 0;
    for (let i = 1; i < s.length; i++) maxStep = Math.max(maxStep, Math.abs(s[i] - s[i - 1]));
    assert.ok(maxStep < 0.25, kind + ' 相邻样本最大跳变 ' + maxStep.toFixed(3));
  }
});

test('默认提示音：attention 是上扬的双音，done 是下行的三连音', () => {
  const a = chimeWav('attention');
  assert.ok(zeroCrossRate(a, 0.30, 0.50) > zeroCrossRate(a, 0.02, 0.15) * 1.15, 'attention 后半段音高更高（上扬）');
  const d = chimeWav('done');
  assert.ok(zeroCrossRate(d, 0.02, 0.12) > zeroCrossRate(d, 0.60, 0.90) * 1.15, 'done 开头比结尾音高（下行）');
  assert.ok(!a.equals(d));
  assert.ok(chimeWav('done') === chimeWav('done'), '算一次就缓存');
});

test('WAV 规整：流式头（长度 0xFFFFFFFF）修成真实长度，样本不变', () => {
  const src = encodePcm16Wav(Float32Array.from({ length: 1000 }, (_, i) => Math.sin(i / 10) * 0.5), { sampleRate: 24000 });
  const stream = Buffer.from(src);
  stream.writeUInt32LE(0xFFFFFFFF, 4);
  stream.writeUInt32LE(0xFFFFFFFF, 40);
  const { buf, info } = normalizeWav(stream);
  assert.equal(buf.readUInt32LE(4), buf.length - 8);
  assert.equal(buf.readUInt32LE(40), 2000);
  assert.equal(info.sampleRate, 24000);
  assert.equal(info.durationMs, Math.round(1000 / 24000 * 1000));
  assert.ok(buf.subarray(44).equals(src.subarray(44)), '16-bit 数据原样保留');

  // 长度写 0（另一种流式写法）+ 多一个奇数字节的尾巴
  const zero = Buffer.concat([Buffer.from(src), Buffer.from([7])]);
  zero.writeUInt32LE(0, 4);
  zero.writeUInt32LE(0, 40);
  assert.equal(normalizeWav(zero).info.dataBytes, 2000, '按 blockAlign 截掉不成对的尾字节');
});

test('WAV 规整：24 位整数 / 32 位浮点 → 16-bit PCM；fmt 前有别的块也能找到', () => {
  const n = 480;
  const vals = Float32Array.from({ length: n }, (_, i) => Math.sin(i / 7) * 0.8);
  // 32 位浮点，fmt 前面塞一个 LIST 块
  const list = Buffer.concat([Buffer.from('LIST'), Buffer.from([4, 0, 0, 0]), Buffer.from('INFO')]);
  const fmt = Buffer.alloc(24);
  fmt.write('fmt ', 0); fmt.writeUInt32LE(16, 4); fmt.writeUInt16LE(3, 8); fmt.writeUInt16LE(1, 10);
  fmt.writeUInt32LE(16000, 12); fmt.writeUInt32LE(64000, 16); fmt.writeUInt16LE(4, 20); fmt.writeUInt16LE(32, 22);
  const data = Buffer.alloc(8 + n * 4);
  data.write('data', 0); data.writeUInt32LE(n * 4, 4);
  for (let i = 0; i < n; i++) data.writeFloatLE(vals[i], 8 + i * 4);
  const body = Buffer.concat([Buffer.from('WAVE'), list, fmt, data]);
  const riff = Buffer.concat([Buffer.from('RIFF'), Buffer.alloc(4), body]);
  riff.writeUInt32LE(body.length, 4);
  const out = normalizeWav(riff);
  assert.equal(out.info.format, 1);
  assert.equal(out.info.bitsPerSample, 16);
  assert.equal(out.info.dataBytes, n * 2);
  const back = decodeSamples(out.buf, out.info);
  for (let i = 0; i < n; i += 37) assert.ok(Math.abs(back[i] - vals[i]) < 0.001, '浮点样本转换后误差 < 0.001');

  // 24 位整数
  const d24 = Buffer.alloc(n * 3);
  for (let i = 0; i < n; i++) d24.writeIntLE(Math.round(vals[i] * 8388607), i * 3, 3);
  const h24 = Buffer.alloc(44);
  h24.write('RIFF', 0); h24.writeUInt32LE(36 + d24.length, 4); h24.write('WAVE', 8); h24.write('fmt ', 12);
  h24.writeUInt32LE(16, 16); h24.writeUInt16LE(1, 20); h24.writeUInt16LE(1, 22); h24.writeUInt32LE(16000, 24);
  h24.writeUInt32LE(48000, 28); h24.writeUInt16LE(3, 32); h24.writeUInt16LE(24, 34); h24.write('data', 36); h24.writeUInt32LE(d24.length, 40);
  const o24 = normalizeWav(Buffer.concat([h24, d24]));
  assert.equal(o24.info.bitsPerSample, 16);
  assert.equal(o24.info.dataBytes, n * 2);
});

test('WAV 解析：不是 WAV / 头损坏 / 没有数据 —— 中文报错', () => {
  assert.throws(() => parseWav(Buffer.from('ID3\u0004\u0000\u0000 mp3 data here')), /不是 WAV/);
  assert.throws(() => parseWav(Buffer.alloc(4)), /不是 WAV/);
  const noData = encodePcm16Wav(new Float32Array(10)).subarray(0, 36);
  assert.throws(() => parseWav(noData), /缺少 data 块/);
  const empty = encodePcm16Wav(new Float32Array(0));
  assert.throws(() => parseWav(empty), /没有声音数据/);
  const broken = Buffer.from(encodePcm16Wav(new Float32Array(10)));
  broken.writeUInt32LE(9999, 16);   // fmt 块长度越界
  assert.throws(() => parseWav(broken), /越界/);
  // 不支持的编码（A-law = 6）
  const alaw = Buffer.from(encodePcm16Wav(new Float32Array(10)));
  alaw.writeUInt16LE(6, 20);
  assert.throws(() => parseWav(alaw), /不支持的 WAV 编码/);
});

test('encodePcm16Wav：超出 ±1 截住、NaN 当 0', () => {
  const b = encodePcm16Wav([2, -2, NaN, 0.5]);
  assert.equal(b.readInt16LE(44), 32767);
  assert.equal(b.readInt16LE(46), -32767);
  assert.equal(b.readInt16LE(48), 0);
  assert.equal(b.readInt16LE(50), Math.round(0.5 * 32767));
});
