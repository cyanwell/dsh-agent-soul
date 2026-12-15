// 实时语音面板 · 前端逻辑
// 只负责采集音频、VAD 断句、ASR 上传、TTS 播放；不发对话回合。

const BASE = location.pathname.replace(/\/ui\/?$/, '');
const $ = (id) => document.getElementById(id);
const logEl = $('log');

function log(msg) {
  const t = new Date().toLocaleTimeString('zh-CN', { hour12: false });
  logEl.textContent += `[${t}] ${msg}\n`;
  logEl.scrollTop = logEl.scrollHeight;
}

function esc(s) {
  return String(s).replace(/[&<>"']/g, (c) => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
  }[c]));
}

function postJson(path, body) {
  return fetch(BASE + path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
}

let CFG = {
  vadThreshold: 0.009,
  silenceMs: 900,
  minSpeechMs: 250,
  maxSpeechMs: 30000,
  sampleRate: 16000,
};

// ---------- 状态 ----------
async function refresh() {
  try {
    const d = await (await fetch(BASE + '/status')).json();
    const asrOk = !!(d && d.asr && d.asr.ready);
    $('s-asr').innerHTML =
      `<span class="dot ${asrOk ? 'ok' : 'err'}"></span>`
      + esc((d && d.asr && d.asr.provider) || '?')
      + (asrOk ? `（key 来自 ${esc(d.asr.keyFrom || 'env')}）` : '（缺少 API key）');

    const ttsOk = !!(d && d.tts && d.tts.online);
    const ttsDot = ttsOk ? (d.tts.ready ? 'ok' : 'warn') : 'err';
    $('s-tts').innerHTML =
      `<span class="dot ${ttsDot}"></span>`
      + esc((d && d.tts && d.tts.provider) || '?')
      + ' · ' + esc((d && d.tts && d.tts.voice) || '')
      + (ttsOk ? ` · ${d.tts.latencyMs}ms` : `（${esc((d && d.tts && d.tts.error) || '不可达')}）`);

    if (d && d.client) CFG = Object.assign({}, CFG, d.client);
    $('s-vad').textContent =
      `阈值 ${CFG.vadThreshold} · 静音 ${CFG.silenceMs}ms · 采样率 ${CFG.sampleRate}`;
    log(`状态已刷新：ASR=${asrOk ? 'ok' : 'missing'} TTS=${ttsOk ? 'ok' : 'down'}`);
  } catch (e) {
    log('状态获取失败：' + e.message);
  }
}
$('btn-refresh').onclick = refresh;

// ---------- 电平表 ----------
const BARS = 12;
const bars = [];
for (let i = 0; i < BARS; i++) {
  const b = document.createElement('i');
  b.style.height = '4px';
  $('meter').appendChild(b);
  bars.push(b);
}
function drawMeter(level) {
  const lit = Math.round(Math.min(1, level / 0.06) * BARS);
  bars.forEach((b, i) => {
    b.classList.toggle('on', i < lit);
    b.style.height = (4 + (i < lit ? 16 : 0)) + 'px';
  });
}

// ---------- 录音 / VAD ----------
let ac = null, stream = null, srcNode = null, proc = null, gain = null;
let recording = false, speechMs = 0, silenceMs = 0, inputRate = 16000;
const floatChunks = [];

function encodeWav16k(list, rate) {
  let total = 0;
  for (const c of list) total += c.length;
  const merged = new Float32Array(total);
  let off = 0;
  for (const c of list) { merged.set(c, off); off += c.length; }

  let samples = merged;
  const target = 16000;
  if (rate !== target) {
    const ratio = rate / target;
    const outLen = Math.max(1, Math.floor(merged.length / ratio));
    samples = new Float32Array(outLen);
    for (let i = 0; i < outLen; i++) {
      const idx = i * ratio, i0 = Math.floor(idx);
      const i1 = Math.min(merged.length - 1, i0 + 1), f = idx - i0;
      samples[i] = merged[i0] * (1 - f) + merged[i1] * f;
    }
  }

  const dataBytes = samples.length * 2;
  const buf = new ArrayBuffer(44 + dataBytes);
  const v = new DataView(buf);
  const ws = (p, s) => { for (let i = 0; i < s.length; i++) v.setUint8(p + i, s.charCodeAt(i)); };
  ws(0, 'RIFF'); v.setUint32(4, 36 + dataBytes, true); ws(8, 'WAVEfmt ');
  v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 1, true);
  v.setUint32(24, target, true); v.setUint32(28, target * 2, true);
  v.setUint16(32, 2, true); v.setUint16(34, 16, true);
  ws(36, 'data'); v.setUint32(40, dataBytes, true);

  let p = 44;
  for (let i = 0; i < samples.length; i++, p += 2) {
    const s = Math.max(-1, Math.min(1, samples[i]));
    v.setInt16(p, s < 0 ? s * 0x8000 : s * 0x7fff, true);
  }
  return new Blob([buf], { type: 'audio/wav' });
}

async function startRec() {
  try {
    ac = new (window.AudioContext || window.webkitAudioContext)();
    if (ac.state === 'suspended') await ac.resume();
    stream = await navigator.mediaDevices.getUserMedia({
      audio: {
        channelCount: 1,
        echoCancellation: true,
        noiseSuppression: true,
        autoGainControl: true,
      },
    });
    srcNode = ac.createMediaStreamSource(stream);
    gain = ac.createGain();
    gain.gain.value = 0;
    proc = ac.createScriptProcessor(4096, 1, 1);
    inputRate = ac.sampleRate;
    floatChunks.length = 0;
    speechMs = 0;
    silenceMs = 0;

    proc.onaudioprocess = (e) => {
      if (!recording) return;
      const data = e.inputBuffer.getChannelData(0);
      let sum = 0;
      for (let i = 0; i < data.length; i++) sum += data[i] * data[i];
      const rms = Math.sqrt(sum / data.length);
      drawMeter(rms);

      const blockMs = (data.length / inputRate) * 1000;
      floatChunks.push(new Float32Array(data));
      if (rms >= CFG.vadThreshold) { speechMs += blockMs; silenceMs = 0; }
      else { silenceMs += blockMs; }

      const done = speechMs >= CFG.maxSpeechMs
        || (speechMs >= CFG.minSpeechMs && silenceMs >= CFG.silenceMs);
      if (done) { finishSegment().finally(stopRec); }
    };

    srcNode.connect(proc);
    proc.connect(gain);
    gain.connect(ac.destination);

    recording = true;
    $('btn-rec').classList.add('on');
    $('btn-rec').textContent = '■ 停止录音';
    log('录音已开始');
  } catch (e) {
    log('无法开始录音：' + e.message);
  }
}

function stopRec() {
  recording = false;
  if (proc) { try { proc.disconnect(); } catch (e) {} proc.onaudioprocess = null; }
  if (srcNode) { try { srcNode.disconnect(); } catch (e) {} }
  if (gain) { try { gain.disconnect(); } catch (e) {} }
  if (stream) { for (const t of stream.getTracks()) t.stop(); }
  if (ac) { try { ac.close(); } catch (e) {} }
  ac = stream = srcNode = proc = gain = null;
  drawMeter(0);
  $('btn-rec').classList.remove('on');
  $('btn-rec').textContent = '● 开始录音';
}

async function finishSegment() {
  if (floatChunks.length === 0) return;
  const list = floatChunks.slice();
  floatChunks.length = 0;
  speechMs = 0;
  silenceMs = 0;

  const blob = encodeWav16k(list, inputRate);
  $('rec-info').textContent = `发送 ${(blob.size / 1024).toFixed(0)}KB…`;
  try {
    const r = await fetch(BASE + '/asr', {
      method: 'POST',
      headers: { 'Content-Type': 'audio/wav' },
      body: blob,
    });
    const d = await r.json();
    if (d.ok) {
      $('asr-out').value += (d.text || '') + '\n';
      log(`识别完成：${d.seconds}s → ${JSON.stringify(d.text || '').slice(0, 60)}（${d.elapsedMs}ms）`);
    } else {
      log(`识别失败：${d.error} ${d.detail || ''}`);
    }
  } catch (e) {
    log('识别请求异常：' + e.message);
  }
  $('rec-info').textContent = '';
}

$('btn-rec').onclick = () => {
  if (recording) finishSegment().finally(stopRec);
  else startRec();
};

// ---------- 合成播放 ----------
let playCtx = null;
let currentSrc = null;
let sayAbort = false;

async function sayOne(text) {
  const r = await postJson('/tts', { text });
  if (!r.ok) {
    const d = await r.json().catch(() => null);
    throw new Error((d && d.error) || ('http_' + r.status));
  }
  const ab = await r.arrayBuffer();
  if (!playCtx) playCtx = new (window.AudioContext || window.webkitAudioContext)();
  if (playCtx.state === 'suspended') await playCtx.resume();
  const audioBuf = await playCtx.decodeAudioData(ab);

  return await new Promise((resolve) => {
    const src = playCtx.createBufferSource();
    src.buffer = audioBuf;
    src.connect(playCtx.destination);
    src.onended = () => { currentSrc = null; resolve(); };
    currentSrc = src;
    src.start();
  });
}

// 服务端 /tts/segments 返回的是 [{ text, gapMs }, ...]，这里统一取纯文本
function segText(s) {
  return typeof s === 'string' ? s : String((s && s.text) || '');
}

function renderSegments(list) {
  $('seg-box').innerHTML = list
    .map((s, i) => `<span class="seg">${i + 1}. ${esc(segText(s))}</span>`)
    .join('');
}

$('btn-seg').onclick = async () => {
  const text = $('tts-in').value.trim();
  if (!text) return;
  const r = await postJson('/tts/segments', { text });
  const d = await r.json();
  if (d.ok) { renderSegments(d.segments); log(`切成 ${d.segments.length} 句`); }
  else log('切句失败：' + d.error);
};

$('btn-say').onclick = async () => {
  const text = $('tts-in').value.trim();
  if (!text) return;
  sayAbort = false;
  let segs = null;
  try {
    const r = await postJson('/tts/segments', { text });
    const d = await r.json();
    if (d.ok) { segs = d.segments; renderSegments(segs); }
  } catch (e) { /* 切句失败就整段读 */ }
  if (!segs || !segs.length) segs = [text];

  for (let i = 0; i < segs.length; i++) {
    if (sayAbort) { log('已停止朗读'); break; }
    log(`朗读 ${i + 1}/${segs.length}`);
    try { await sayOne(segText(segs[i])); }
    catch (e) { log('合成失败：' + e.message); break; }
  }
};

$('btn-stop').onclick = () => {
  sayAbort = true;
  if (currentSrc) { try { currentSrc.stop(); } catch (e) {} currentSrc = null; }
};

refresh();
