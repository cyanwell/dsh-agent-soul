// src/notify/chime.mjs —— 默认提示音：用代码现算的 16-bit PCM WAV，不带任何二进制素材。
//
// ★ 两种声音，听感上要一下就分得开：
//   attention（需要你操作）：上扬的双音 E5 → A5（纯四度上行），像「叮—咚↑」，是「抬头看一眼」；
//   done（任务完成）：柔和的下行大三和弦琶音 G5 → E5 → C5，尾音长一点，是「放下了」。
// ★ 不爆音的三道保险：
//   ① 每个音 8ms 余弦起音、20ms 余弦收尾 —— 不会从非零点突然开始或被截断（那就是「咔哒」）；
//   ② 叠加之后整体归一化到峰值 0.6（约 -4.4 dBFS），离满幅留足余量，绝不削顶；
//   ③ 整段首尾再各做一次淡入淡出，首尾样本都是 0。
// ★ 结果是确定的（同一份代码永远算出同一串字节），算一次就记在内存里。

import { encodePcm16Wav } from './wav.mjs';

export const CHIME_KINDS = Object.freeze(['attention', 'done']);
export const CHIME_SAMPLE_RATE = 44100;
export const CHIME_PEAK = 0.6;

const ATTACK_SEC = 0.008;
const RELEASE_SEC = 0.02;
const EDGE_FADE_IN_SEC = 0.004;
const EDGE_FADE_OUT_SEC = 0.03;

const SPECS = {
  attention: {
    total: 0.66,
    notes: [
      { freq: 659.25, at: 0.00, dur: 0.22, tau: 0.11, gain: 0.8 },
      { freq: 880.00, at: 0.17, dur: 0.49, tau: 0.18, gain: 1.0 },
    ],
  },
  done: {
    total: 1.2,
    notes: [
      { freq: 783.99, at: 0.00, dur: 0.55, tau: 0.22, gain: 0.7 },
      { freq: 659.25, at: 0.13, dur: 0.65, tau: 0.27, gain: 0.75 },
      { freq: 523.25, at: 0.26, dur: 0.94, tau: 0.36, gain: 0.85 },
    ],
  },
};

const raisedCos = (i, n) => 0.5 - 0.5 * Math.cos(Math.PI * i / n);

function render(spec, sr) {
  const n = Math.ceil(spec.total * sr);
  const out = new Float64Array(n);
  const att = Math.max(1, Math.round(ATTACK_SEC * sr));
  const rel = Math.max(1, Math.round(RELEASE_SEC * sr));
  for (const nt of spec.notes) {
    const start = Math.round(nt.at * sr);
    const len = Math.min(n - start, Math.round(nt.dur * sr));
    for (let i = 0; i < len; i++) {
      const t = i / sr;
      let env = Math.exp(-t / nt.tau);
      if (i < att) env *= raisedCos(i, att);
      const left = len - 1 - i;
      if (left < rel) env *= raisedCos(left, rel);
      const w = 2 * Math.PI * nt.freq * t;
      // 基音 + 两个衰减更快的泛音：像轻敲一下的钟，亮但不刺耳
      const s = Math.sin(w)
        + 0.18 * Math.exp(-t / (nt.tau * 0.6)) * Math.sin(2 * w)
        + 0.05 * Math.exp(-t / (nt.tau * 0.35)) * Math.sin(3 * w);
      out[start + i] += nt.gain * env * s;
    }
  }
  let peak = 0;
  for (let i = 0; i < n; i++) { const a = Math.abs(out[i]); if (a > peak) peak = a; }
  const k = peak > 0 ? CHIME_PEAK / peak : 0;
  const fi = Math.max(1, Math.round(EDGE_FADE_IN_SEC * sr));
  const fo = Math.max(1, Math.round(EDGE_FADE_OUT_SEC * sr));
  for (let i = 0; i < n; i++) {
    let g = k;
    if (i < fi) g *= raisedCos(i, fi);
    const left = n - 1 - i;
    if (left < fo) g *= raisedCos(left, fo);
    out[i] *= g;
  }
  return out;
}

const memo = new Map();

/** 某一类的默认提示音（WAV 字节）。★ 返回的是缓存里的同一份，调用方只读、别改。 */
export function chimeWav(kind) {
  if (!CHIME_KINDS.includes(kind)) throw new Error('没有这种提示音：' + kind);
  let b = memo.get(kind);
  if (!b) {
    b = encodePcm16Wav(render(SPECS[kind], CHIME_SAMPLE_RATE), { sampleRate: CHIME_SAMPLE_RATE, channels: 1 });
    memo.set(kind, b);
  }
  return b;
}

export function chimeUrl(kind) {
  return '/api/notify/chime/' + kind;
}
