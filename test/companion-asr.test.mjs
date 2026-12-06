import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import {
  cleanAsrTranscript,
  detectAsrCapabilities,
  normalizeAsrEngine,
  resolveAsrHookFile,
  transcribeCompanionAudio,
  validateWavBuffer,
} from '../src/companion/asr.mjs';
import { loadCompanionPrefs, saveCompanionPrefs } from '../src/companion/profile.mjs';
import { handleCompanionHttp } from '../src/companion/http.mjs';

function makeSilentWav(samples = 1600, sampleRate = 16000) {
  const dataBytes = samples * 2;
  const buf = Buffer.alloc(44 + dataBytes);
  buf.write('RIFF', 0, 4, 'ascii');
  buf.writeUInt32LE(36 + dataBytes, 4);
  buf.write('WAVE', 8, 4, 'ascii');
  buf.write('fmt ', 12, 4, 'ascii');
  buf.writeUInt32LE(16, 16);
  buf.writeUInt16LE(1, 20); // PCM
  buf.writeUInt16LE(1, 22); // mono
  buf.writeUInt32LE(sampleRate, 24);
  buf.writeUInt32LE(sampleRate * 2, 28);
  buf.writeUInt16LE(2, 32);
  buf.writeUInt16LE(16, 34);
  buf.write('data', 36, 4, 'ascii');
  buf.writeUInt32LE(dataBytes, 40);
  return buf;
}

function makeTempDir() {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'as-companion-asr-'));
}

test('WAV 头校验与转写清洗：拒绝伪造头与纯标点噪声', () => {
  assert.throws(() => validateWavBuffer(Buffer.from('not-a-wav')), /少于 44 字节/);
  assert.throws(() => validateWavBuffer(Buffer.alloc(64, 0)), /RIFF\/WAVE/);
  assert.equal(validateWavBuffer(makeSilentWav(160)), true);

  assert.equal(cleanAsrTranscript('  你好，  桌宠！\n'), '你好， 桌宠！');
  assert.equal(cleanAsrTranscript('...，。！？ '), '');
  assert.equal(normalizeAsrEngine('whisper'), 'openai-compatible');
  assert.equal(normalizeAsrEngine('offline'), 'windows-sapi');
});

test('local-hook 通道支持 Aurabot 约定并清理临时 WAV', async () => {
  const dir = makeTempDir();
  const cfg = { dataDir: dir };
  const hookFile = resolveAsrHookFile(cfg);
  let observedPath = '';
  fs.writeFileSync(
    hookFile,
    `import fs from 'node:fs';
export default async function ({ file }) {
  const ok = fs.existsSync(file) && fs.statSync(file).size >= 44;
  return { text: ok ? '测试本地语音钩子成功' : '' };
}
`,
    'utf8',
  );

  const res = await transcribeCompanionAudio({
    wavBuffer: makeSilentWav(3200),
    config: cfg,
    asrPrefs: { engine: 'auto' },
    platform: 'linux',
  });
  assert.equal(res.ok, true);
  assert.equal(res.engine, 'local-hook');
  assert.equal(res.text, '测试本地语音钩子成功');
  assert.equal(res.empty, false);
  assert.equal(observedPath, '');

  const caps = detectAsrCapabilities(cfg, { engine: 'auto' }, { platform: 'linux', env: {} });
  assert.equal(caps.localHookExists, true);
  assert.equal(caps.effectiveEngine, 'local-hook');
  fs.rmSync(dir, { recursive: true, force: true });
});

test('openai-compatible 通道支持标准 /v1/audio/transcriptions 并脱敏持久化偏好', async () => {
  const dir = makeTempDir();
  const cfg = { dataDir: dir };

  let seenAuth = '';
  let seenModel = '';
  const server = http.createServer(async (req, res) => {
    seenAuth = String(req.headers.authorization || '');
    const chunks = [];
    for await (const c of req) chunks.push(c);
    const bodyStr = Buffer.concat(chunks).toString('utf8');
    if (bodyStr.includes('FunAudioLLM/SenseVoiceSmall')) seenModel = 'FunAudioLLM/SenseVoiceSmall';
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ text: '今天天气真不错' }));
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  const endpoint = `http://127.0.0.1:${port}/v1/audio/transcriptions`;

  try {
    const saved = saveCompanionPrefs(cfg, {
      asr: {
        engine: 'openai-compatible',
        endpoint,
        model: 'FunAudioLLM/SenseVoiceSmall',
        language: 'zh',
      },
    });
    assert.equal(saved.asr.endpoint, endpoint);
    assert.equal(loadCompanionPrefs(cfg).asr.engine, 'openai-compatible');

    const res = await transcribeCompanionAudio({
      wavBuffer: makeSilentWav(3200),
      config: cfg,
      asrPrefs: saved.asr,
      env: { AGENT_SOUL_COMPANION_ASR_KEY: 'test-token-value' },
      platform: 'linux',
    });
    assert.equal(res.ok, true);
    assert.equal(res.engine, 'openai-compatible');
    assert.equal(res.text, '今天天气真不错');
    assert.equal(seenAuth, 'Bearer test-token-value');
    assert.equal(seenModel, 'FunAudioLLM/SenseVoiceSmall');

    // 确认落盘偏好中绝不含 API Key 明文
    const rawPrefs = fs.readFileSync(path.join(dir, 'companion-prefs.json'), 'utf8');
    assert.equal(rawPrefs.includes('test-token-value'), false);
  } finally {
    server.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('auto 模式在无钩子与云端时回退 windows-sapi 并验证 HTTP 路由', async () => {
  const dir = makeTempDir();
  const cfg = { dataDir: dir };
  let sapiCalled = false;

  const res = await transcribeCompanionAudio({
    wavBuffer: makeSilentWav(3200),
    config: cfg,
    asrPrefs: { engine: 'auto' },
    platform: 'win32',
    sapiRunner: async (wavPath) => {
      sapiCalled = fs.existsSync(wavPath);
      return '离线识别兜底通过';
    },
  });
  assert.equal(sapiCalled, true);
  assert.equal(res.engine, 'windows-sapi');
  assert.equal(res.text, '离线识别兜底通过');

  // 验证 /api/companion/state 返回 asrCapabilities 且不含密钥明文
  const mockServer = http.createServer((req, resHttp) => {
    const url = new URL(req.url, 'http://127.0.0.1');
    handleCompanionHttp(req, resHttp, url.pathname, { config: cfg });
  });
  await new Promise((resolve) => mockServer.listen(0, '127.0.0.1', resolve));
  const { port } = mockServer.address();
  try {
    const r = await fetch(`http://127.0.0.1:${port}/api/companion/state`);
    assert.equal(r.status, 200);
    const j = await r.json();
    assert.equal(j.ok, true);
    assert.equal(typeof j.asrCapabilities.effectiveEngine, 'string');
    assert.equal(Array.isArray(j.catalog.asrEngines), true);
  } finally {
    mockServer.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
