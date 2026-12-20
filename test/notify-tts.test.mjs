// 提示音 · 语音合成：接口合成（本地 mock 服务器，不连外网）、本机合成的命令构造与转义、密钥存储。
// ★ 真跑 Windows SAPI 的用例：非 Windows 或设置了 AGENT_SOUL_TEST_NO_SAPI=1 时跳过。
import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { speechUrl, apiHostOf, synthApi, redactSecret, buildApiRequest, API_PROVIDER_PRESETS } from '../src/notify/tts-api.mjs';
import { buildSapiRequest, createLocalTts, SAPI_SCRIPT, LOCAL_WAV_MAX_BYTES } from '../src/notify/tts-local.mjs';
import { generateSecMsGecV2, buildEdgeSsml, synthEdge, EDGE_VOICES } from '../src/notify/tts-edge.mjs';
import { cleanSpeechText, selectBreezeBlueVoice, breezeBlueUrl, synthBreezeBlue } from '../src/notify/tts-breezeblue.mjs';
import { detectAudioFormat, ensurePcm16Wav } from '../src/notify/audio-decode.mjs';
import { powershellArgs, parseEnvelope, runPowerShell } from '../src/notify/powershell.mjs';
import { createKeyStore, secretFileOf, DPAPI_SCRIPT, TTS_KEY_ENV, BREEZEBLUE_KEY_PROVIDER, BREEZEBLUE_KEY_ENV } from '../src/notify/secret.mjs';
import { parseWav, encodePcm16Wav } from '../src/notify/wav.mjs';
import { createNotifyService } from '../src/notify/service.mjs';
import { handleNotifyHttp, isNotifyPath } from '../src/notify/http.mjs';
import { createTts } from '../src/voice/tts.mjs';
import { toneWav, tmpDir, rmDir, sleep, fakeKeyStore, fakeLocalTts } from './notify-helpers.mjs';

const SKIP_SAPI = process.platform !== 'win32' || process.env.AGENT_SOUL_TEST_NO_SAPI === '1';
const MOCK_KEY = 'mock-tts-key-0123456789';

/** 起一个假的 OpenAI 兼容语音接口。handler(req, body, res) 自己回包。 */
async function mockApi(handler) {
  const seen = [];
  const server = http.createServer((req, res) => {
    const chunks = [];
    req.on('data', (c) => chunks.push(c));
    req.on('end', () => {
      const body = Buffer.concat(chunks).toString('utf8');
      seen.push({ method: req.method, url: req.url, headers: req.headers, body });
      handler(req, body, res);
    });
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const base = 'http://127.0.0.1:' + server.address().port;
  return { base, seen, close: () => new Promise((r) => { server.closeAllConnections?.(); server.close(() => r()); }) };
}

test('接口地址拼接：已经以 /v1 结尾不重复；完整端点原样；不合法给中文错误', () => {
  assert.equal(speechUrl('https://api.example.com'), 'https://api.example.com/v1/audio/speech');
  assert.equal(speechUrl('https://api.example.com/'), 'https://api.example.com/v1/audio/speech');
  assert.equal(speechUrl('https://api.example.com/v1'), 'https://api.example.com/v1/audio/speech');
  assert.equal(speechUrl('https://api.example.com/v1/'), 'https://api.example.com/v1/audio/speech');
  assert.equal(speechUrl('http://127.0.0.1:8080/openai/v1'), 'http://127.0.0.1:8080/openai/v1/audio/speech');
  assert.equal(speechUrl('http://127.0.0.1:8080/proxy'), 'http://127.0.0.1:8080/proxy/v1/audio/speech');
  assert.equal(speechUrl('https://api.example.com/v1/audio/speech'), 'https://api.example.com/v1/audio/speech');
  assert.equal(speechUrl(' https://api.example.com/V1 '), 'https://api.example.com/V1/audio/speech');
  assert.throws(() => speechUrl(''), /还没填/);
  assert.throws(() => speechUrl('not a url'), /不是合法的网址/);
  assert.throws(() => speechUrl('ftp://x.example.com'), /http/);
  assert.equal(apiHostOf('https://API.Example.com:8443/v1'), 'api.example.com:8443');
  assert.equal(apiHostOf('https://api.example.com/v1'), 'api.example.com');
});

test('接口合成：请求体（model / input / voice / response_format=wav）与鉴权头正确，流式 WAV 头被规整', async () => {
  const wav = Buffer.from(toneWav({ ms: 400, sampleRate: 24000 }));
  wav.writeUInt32LE(0xFFFFFFFF, 4);     // 模拟流式返回的头
  wav.writeUInt32LE(0xFFFFFFFF, 40);
  const api = await mockApi((req, body, res) => {
    res.writeHead(200, { 'Content-Type': 'audio/wav' });
    res.end(wav);
  });
  try {
    const out = await synthApi({ baseUrl: api.base + '/v1', model: 'tts-1', voice: 'alloy', text: '任务完成了', key: MOCK_KEY });
    assert.equal(api.seen.length, 1);
    const r = api.seen[0];
    assert.equal(r.method, 'POST');
    assert.equal(r.url, '/v1/audio/speech', '/v1 不重复拼接');
    assert.equal(r.headers.authorization, 'Bearer ' + MOCK_KEY);
    assert.match(r.headers['content-type'], /application\/json/);
    assert.deepEqual(JSON.parse(r.body), { model: 'tts-1', input: '任务完成了', voice: 'alloy', response_format: 'wav' });
    const info = parseWav(out);
    assert.equal(out.readUInt32LE(4), out.length - 8, 'RIFF 长度修正');
    assert.equal(out.readUInt32LE(40), out.length - 44, 'data 长度修正');
    assert.equal(info.sampleRate, 24000);
    assert.equal(info.durationMs, 400);
    // 没有密钥（本地自建服务）：不发 Authorization 头
    await synthApi({ baseUrl: api.base, model: 'm', voice: 'v', text: 'x', key: '' });
    assert.equal(api.seen[1].headers.authorization, undefined);
    assert.equal(api.seen[1].url, '/v1/audio/speech');
  } finally { await api.close(); }
});

test('接口合成：超时给出「几秒没响应」的中文错误', async () => {
  const api = await mockApi((req, body, res) => { setTimeout(() => { try { res.end(); } catch { /* ignore */ } }, 3000); });
  try {
    const t0 = Date.now();
    await assert.rejects(
      synthApi({ baseUrl: api.base, model: 'tts-1', voice: 'alloy', text: '慢', key: MOCK_KEY, timeoutMs: 300 }),
      (e) => e.code === 'TTS_TIMEOUT' && /超时/.test(e.message) && /127\.0\.0\.1/.test(e.message),
    );
    assert.ok(Date.now() - t0 < 2500, '超时按设定生效');
  } finally { await api.close(); }
});

test('接口合成：HTTP 错误说清状态码与原因，且错误里绝不带密钥', async () => {
  const api = await mockApi((req, body, res) => {
    // 对方把请求头原样回显进错误体（真有这种网关）
    res.writeHead(401, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ error: { message: 'Invalid API key: ' + req.headers.authorization } }));
  });
  try {
    let err = null;
    try { await synthApi({ baseUrl: api.base, model: 'tts-1', voice: 'alloy', text: '你好', key: MOCK_KEY }); } catch (e) { err = e; }
    assert.ok(err);
    assert.equal(err.code, 'TTS_HTTP');
    assert.match(err.message, /HTTP 401/);
    assert.match(err.message, /密钥/);
    assert.ok(!err.message.includes(MOCK_KEY), '错误信息里不能出现密钥：' + err.message);
    assert.ok(!err.message.includes('0123456789'), '连密钥的片段也不能有');
  } finally { await api.close(); }
  assert.equal(redactSecret('x ' + MOCK_KEY + ' y', MOCK_KEY), 'x *** y');
  assert.equal(redactSecret('Authorization: Bearer abc.def', ''), 'Authorization: Bearer ***');
});

test('接口合成：返回的不是 WAV / 连不上 —— 各自的中文错误', async () => {
  const api = await mockApi((req, body, res) => {
    res.writeHead(200, { 'Content-Type': 'audio/mpeg' });
    res.end(Buffer.from('ID3\u0003\u0000\u0000\u0000 fake mp3 bytes'));
  });
  try {
    await assert.rejects(
      synthApi({ baseUrl: api.base, model: 'tts-1', voice: 'alloy', text: 'x', key: MOCK_KEY }),
      (e) => e.code === 'TTS_FORMAT' && /不是 WAV/.test(e.message) && /audio\/mpeg/.test(e.message),
    );
  } finally { await api.close(); }
  // 关掉之后再连：连接被拒绝
  await assert.rejects(
    synthApi({ baseUrl: api.base, model: 'tts-1', voice: 'alloy', text: 'x', key: MOCK_KEY, timeoutMs: 3000 }),
    (e) => e.code === 'TTS_NETWORK' && /连不上语音接口/.test(e.message) && !e.message.includes(MOCK_KEY),
  );
});

test('本机合成：命令行里只有固定脚本，文字 / 语音名只走 stdin（引号、$()、反引号、换行原样传过去）', () => {
  const evil = '他说"你好"; $(Remove-Item C:\\ -Recurse) `whoami` \'单引号\' & | > < %PATH%\n第二行 ${env:USERNAME}';
  const voice = 'Microsoft Huihui Desktop"; calc; "';
  const req = buildSapiRequest({ op: 'speak', text: evil, voice, rate: 3 });
  assert.equal(req.script, SAPI_SCRIPT, '脚本是常量');
  const args = powershellArgs(req.script);
  assert.deepEqual(args.slice(0, 3), ['-NoProfile', '-NonInteractive', '-Command']);
  assert.equal(args.length, 4);
  const joined = args.join(' ');
  for (const frag of ['你好', 'Remove-Item', 'whoami', 'Huihui', 'calc', '第二行', '%PATH%']) {
    assert.ok(!joined.includes(frag), '命令行里不该出现用户数据：' + frag);
  }
  assert.ok(!args.includes('-EncodedCommand') && !args.includes('Bypass'), '不用会被安全软件拦的 Bypass + EncodedCommand 组合');
  const payload = JSON.parse(req.stdin);
  assert.equal(payload.text, evil, 'stdin 里的文字逐字不变');
  assert.equal(payload.voice, voice);
  assert.equal(payload.rate, 3);
  assert.equal(payload.preferZh, true, '含中文 → 默认语音不是中文时换中文语音');
  assert.equal(JSON.parse(buildSapiRequest({ op: 'speak', text: 'hello' }).stdin).preferZh, false);
  assert.deepEqual(JSON.parse(buildSapiRequest({ op: 'voices' }).stdin), { op: 'voices' });
  // 固定脚本自身不含会被 Windows 命令行转义改写的字符
  assert.doesNotThrow(() => powershellArgs(SAPI_SCRIPT));
  assert.doesNotThrow(() => powershellArgs(DPAPI_SCRIPT));
  assert.throws(() => powershellArgs('Write-Output "x"'), /双引号或反斜杠/);
  // 脚本读的是 stdin，不读命令行参数
  assert.match(SAPI_SCRIPT, /OpenStandardInput/);
  assert.doesNotMatch(SAPI_SCRIPT, /\$args/);
});

test('本机合成：信封解析、失败与超时的中文报错；非 Windows 直接「不可用」', async () => {
  const ok = parseEnvelope({ code: 0, stdout: Buffer.from('noise\r\nOK:' + Buffer.from('hi').toString('base64')), stderr: '' });
  assert.equal(ok.ok, true);
  assert.equal(ok.data.toString(), 'hi');
  const bad = parseEnvelope({ code: 1, stdout: Buffer.from('ERR:' + Buffer.from('不能设置语音', 'utf8').toString('base64')), stderr: '' });
  assert.deepEqual(bad, { ok: false, error: '不能设置语音' });
  assert.match(parseEnvelope({ code: -1, stdout: Buffer.alloc(0), stderr: '', timedOut: true }).error, /超时/);
  assert.match(parseEnvelope({ code: 1, stdout: Buffer.alloc(0), stderr: '#< CLIXML\r\n真正的错误\r\n' }).error, /真正的错误/);

  // 假的 PowerShell：检查收到的 stdin，回一段 WAV
  const runs = [];
  const fakeRun = async ({ script, stdin }) => {
    runs.push({ script, stdin });
    const req = JSON.parse(stdin);
    if (req.op === 'voices') return { code: 0, stdout: Buffer.from('OK:' + Buffer.from(JSON.stringify([{ name: 'V1', culture: 'zh-CN', gender: 'Female' }])).toString('base64')), stderr: '' };
    if (req.voice === 'bad') return { code: 1, stdout: Buffer.from('ERR:' + Buffer.from('未安装匹配的语音').toString('base64')), stderr: '' };
    return { code: 0, stdout: Buffer.from('OK:' + toneWav({ ms: 200 }).toString('base64')), stderr: '' };
  };
  let clockMs = 1_700_000_000_000;
  const tts = createLocalTts({ platform: 'win32', run: fakeRun, now: () => clockMs });
  assert.equal(tts.available(), true);
  const wav = await tts.synth({ text: '测试', voice: '', rate: -2 });
  assert.equal(parseWav(wav).durationMs, 200);
  assert.equal(JSON.parse(runs[0].stdin).rate, -2);
  await assert.rejects(tts.synth({ text: 'x', voice: 'bad' }), (e) => e.code === 'TTS_FAILED' && /未安装匹配的语音/.test(e.message));
  const v = await tts.voices();
  assert.deepEqual(v, { available: true, local: [{ name: 'V1', culture: 'zh-CN', gender: 'Female' }] });
  const n = runs.length;
  await tts.voices();
  assert.equal(runs.length, n, '语音清单有缓存');
  await tts.voices({ refresh: true });
  assert.equal(runs.length, n, '强制刷新也至少隔 3 秒（GET 不要令牌，跨站 <img> 循环刷不出一串 PowerShell）');
  clockMs += 3100;
  await tts.voices({ refresh: true });
  assert.equal(runs.length, n + 1, '隔够了就真的重列');
  await Promise.all([tts.voices({ refresh: true }), tts.voices({ refresh: true })]);
  assert.equal(runs.length, n + 1);

  // powershell.exe 不存在：一句人话，不是「spawn … ENOENT」
  const missing = await runPowerShell({ script: "Write-Output 'x'", exe: path.join(os.tmpdir(), 'no-such-dir-' + process.pid, 'powershell.exe'), timeoutMs: 5000 });
  assert.equal(missing.notFound, true);
  assert.match(parseEnvelope(missing).error, /找不到 PowerShell/);

  const linux = createLocalTts({ platform: 'linux', run: async () => { throw new Error('不该被调用'); } });
  assert.equal(linux.available(), false);
  await assert.rejects(linux.synth({ text: 'x' }), (e) => e.code === 'TTS_UNAVAILABLE' && /只支持 Windows/.test(e.message));
  assert.equal((await linux.voices()).available, false);
});

test('本机合成的异常输入：只有标点（没念出声音）、结果太长，都报人话；上限在 PowerShell 转 base64 之前就判', async () => {
  const req = JSON.parse(buildSapiRequest({ op: 'speak', text: '你好' }).stdin);
  assert.equal(req.maxBytes, LOCAL_WAV_MAX_BYTES, '上限作为数据走 stdin，不进命令行');
  assert.ok(LOCAL_WAV_MAX_BYTES * 4 / 3 + 16 < 32 * 1024 * 1024, '上限转成 base64 后仍在 stdout 的 32 MB 以内，「太长」一定先于「输出过大」');
  const iCheck = SAPI_SCRIPT.indexOf('$req.maxBytes');
  assert.ok(iCheck > 0 && iCheck < SAPI_SCRIPT.indexOf('ToBase64String($wav'), '先判大小、再转 base64');
  assert.doesNotThrow(() => powershellArgs(SAPI_SCRIPT), '加的那一行也没有双引号与反斜杠');

  const silent = encodePcm16Wav(new Float32Array(0), { sampleRate: 22050, channels: 1 });
  const tts = createLocalTts({
    platform: 'win32',
    run: async ({ stdin }) => {
      const r = JSON.parse(stdin);
      if (r.text === 'long') return { code: 1, stdout: Buffer.from('ERR:' + Buffer.from('AS_TOO_LONG').toString('base64')), stderr: '' };
      return { code: 0, stdout: Buffer.from('OK:' + silent.toString('base64')), stderr: '' };
    },
  });
  await assert.rejects(tts.synth({ text: '。。。！' }), (e) => e.code === 'TTS_FAILED' && /没念出任何声音.*标点或符号/.test(e.message));
  await assert.rejects(tts.synth({ text: 'long' }), (e) => e.code === 'TTS_FAILED' && /太长.*写短一些.*语速调快/.test(e.message));
});

test('本机合成（真跑 Windows SAPI）：异常输入 —— 只有标点报人话；表情符号、孤立代理项、像 SSML 的尖括号都当普通文字念', { skip: SKIP_SAPI ? '非 Windows 或设置了 AGENT_SOUL_TEST_NO_SAPI=1' : false }, async (t) => {
  const tts = createLocalTts();
  const v = await tts.voices({ refresh: true });
  if (!v.available || !v.local.length) { t.skip('本机没有可用的 SAPI 语音：' + (v.error || '空列表')); return; }
  await assert.rejects(tts.synth({ text: '。。。！' }), /没念出任何声音/);
  for (const text of ['😀😀', 'ab\ud800cd', '<speak>hi</speak> & <b>']) {
    const info = parseWav(await tts.synth({ text }));
    assert.ok(info.durationMs > 100, JSON.stringify(text) + ' → ' + info.durationMs + 'ms');
  }
});

test('本机合成（真跑 Windows SAPI）：列出语音、按已安装语言合成带引号的句子', { skip: SKIP_SAPI ? '非 Windows 或设置了 AGENT_SOUL_TEST_NO_SAPI=1' : false }, async (t) => {
  const tts = createLocalTts();
  const v = await tts.voices({ refresh: true });
  if (!v.available || !v.local.length) { t.skip('本机没有可用的 SAPI 语音：' + (v.error || '空列表')); return; }
  for (const x of v.local) { assert.equal(typeof x.name, 'string'); assert.equal(typeof x.culture, 'string'); }
  // English-only Windows images can synthesize an empty waveform for
  // all-Chinese input. Use Chinese whenever the installed voices support it.
  const zh = v.local.find(x => /^zh(?:-|$)/i.test(x.culture));
  const voice = zh?.name || v.local.find(x => /^en(?:-|$)/i.test(x.culture))?.name || '';
  const text = zh ? '测试"引号" $(不执行)' : 'Read "quoted text" $(literal) aloud.';
  t.diagnostic(zh ? 'SAPI Chinese voice' : 'SAPI fallback language, no Chinese voice installed');
  const wav = await tts.synth({ text, voice, rate: 2 });
  const info = parseWav(wav);
  assert.equal(info.format, 1);
  assert.equal(info.bitsPerSample, 16);
  assert.ok(info.durationMs > 200, '合成出了声音：' + info.durationMs + 'ms');
  await assert.rejects(tts.synth({ text: 'x', voice: '不存在的语音 xyz' }), /本机语音合成失败/);
  // 语音名里的引号 / 分号 / 反斜杠只是一个找不到的名字，不会被当成命令
  await assert.rejects(tts.synth({ text: 'x', voice: 'Huihui"; calc; "\\' }), /未安装匹配的语音|不能设置语音|本机语音合成失败/);
  // 并发：几句不同的话同时合成，各起各的进程，互不干扰
  const many = await Promise.all(['一', '二', '三', '四'].map((t,i) =>
    tts.synth({ voice, text: zh ? '并发第' + t + '句' : 'Simultaneous speech sample ' + (i+1) })));
  for (const w of many) assert.ok(parseWav(w).durationMs > 100);
});

test('PowerShell 超时：真的把进程杀掉，不留残余（Windows）', { skip: process.platform !== 'win32' ? '只在 Windows 上跑' : false }, async () => {
  let child = null;
  const { spawn } = await import('node:child_process');
  const t0 = Date.now();
  const r = await runPowerShell({
    script: 'Start-Sleep -Seconds 30',
    timeoutMs: 1500,
    spawnImpl: (...a) => { child = spawn(...a); return child; },
  });
  assert.equal(r.timedOut, true);
  assert.ok(Date.now() - t0 < 6000, '按时返回');
  assert.match(parseEnvelope(r).error, /超时/);
  for (let i = 0; i < 100 && child.exitCode === null && child.signalCode === null; i++) await sleep(20);
  assert.throws(() => process.kill(child.pid, 0), (e) => e.code === 'ESRCH', '进程已经不在了');
});

test('密钥存储：环境变量优先；SecretStore.exe 那条路密钥只走 stdin；没有 DPAPI 时拒绝、绝不落明文', async () => {
  const root = tmpDir('keystore');
  try {
    assert.equal(secretFileOf(root), path.join(root, 'data', 'secrets', 'notify-tts.dpapi'));
    // 环境变量
    const envKs = createKeyStore({ root, env: { [TTS_KEY_ENV]: ' env-mock-key ' }, platform: 'linux', exePath: '' });
    assert.equal(envKs.source(), 'env');
    assert.equal(await envKs.get(), 'env-mock-key');

    // 假的 SecretStore.exe：记录 argv 与 stdin
    const exe = path.join(root, 'SecretStore.exe');
    fs.writeFileSync(exe, 'fake');
    const calls = [];
    const runExe = async (file, argv, stdinText) => {
      calls.push({ file, argv, stdinText });
      const op = argv[0];
      if (op === 'set') { fs.mkdirSync(path.dirname(secretFileOf(root)), { recursive: true }); fs.writeFileSync(secretFileOf(root), 'CIPHERTEXT'); return { ok: true, out: 'stored' }; }
      if (op === 'get') return { ok: true, out: 'mock-secret-value' };
      if (op === 'delete') { fs.rmSync(secretFileOf(root), { force: true }); return { ok: true, out: 'deleted' }; }
      return { ok: false, error: 'bad' };
    };
    const ks = createKeyStore({ root, env: {}, exePath: exe, runExe });
    assert.equal(ks.backend(), 'secretstore');
    await ks.set('mock-secret-value');
    assert.deepEqual(calls[0].argv, ['set', '--provider', 'notify-tts', '--root', root]);
    assert.equal(calls[0].stdinText, 'mock-secret-value', '密钥从 stdin 进');
    assert.ok(!calls[0].argv.join(' ').includes('mock-secret'), '命令行里没有密钥');
    assert.equal(ks.source(), 'dpapi');
    const fresh = createKeyStore({ root, env: {}, exePath: exe, runExe });
    assert.equal(await fresh.get(), 'mock-secret-value');
    assert.deepEqual(calls.at(-1).argv, ['get', '--provider', 'notify-tts', '--root', root]);
    await fresh.clear();
    assert.equal(fresh.source(), 'none');
    assert.equal(await fresh.get(), '');

    // 非 Windows、也没有 SecretStore.exe：拒绝保存，不写任何文件
    const nix = createKeyStore({ root: path.join(root, 'nix'), env: {}, platform: 'linux', exePath: '' });
    await assert.rejects(nix.set('mock-plain-key'), /不会退回明文/);
    assert.ok(!fs.existsSync(path.join(root, 'nix')), '一个字节都没落盘');
  } finally { rmDir(root); }
});

test('密钥存储（真跑 Windows DPAPI）：PowerShell 退路写出的是密文，换个实例能解开', { skip: process.platform !== 'win32' ? '只在 Windows 上跑' : false }, async () => {
  const root = tmpDir('dpapi');
  try {
    const ks = createKeyStore({ root, env: {}, exePath: path.join(root, 'no-SecretStore.exe') });
    assert.equal(ks.backend(), 'powershell-dpapi');
    await ks.set('mock-dpapi-roundtrip-key');
    const blob = fs.readFileSync(ks.file);
    assert.ok(blob.length > 100);
    assert.ok(!blob.includes(Buffer.from('mock-dpapi')), '磁盘上不是明文');
    assert.ok(!blob.includes(Buffer.from('mock-dpapi', 'utf16le')));
    const again = createKeyStore({ root, env: {}, exePath: path.join(root, 'no-SecretStore.exe') });
    assert.equal(await again.get(), 'mock-dpapi-roundtrip-key');
    await again.clear();
    assert.equal(fs.existsSync(ks.file), false);
  } finally { rmDir(root); }
  await sleep(0);
});

/** 用本机 ffmpeg 把一段标准测试 WAV 现场编码成真实 MP3 字节流（无 ffmpeg 时返回 null）。 */
function makeRealMp3Buffer(ms = 350) {
  const wav = toneWav({ ms, sampleRate: 24000 });
  const r = spawnSync('ffmpeg', ['-hide_banner', '-loglevel', 'error', '-f', 'wav', '-i', 'pipe:0', '-f', 'mp3', '-b:a', '64k', 'pipe:1'], {
    input: wav,
    windowsHide: true,
    maxBuffer: 4 * 1024 * 1024,
  });
  if (r.status === 0 && Buffer.isBuffer(r.stdout) && r.stdout.length > 200) return r.stdout;
  return null;
}

test('音频格式魔数探测与 MP3/WAV/裸PCM16 自动转码规整', async (t) => {
  const wav = toneWav({ ms: 250, sampleRate: 24000 });
  assert.equal(detectAudioFormat(wav), 'wav');
  assert.equal(detectAudioFormat(Buffer.from('ID3\x03\x00\x00\x00test')), 'mp3');
  assert.equal(detectAudioFormat(Buffer.from([0xff, 0xfb, 0x90, 0x00, 0x00, 0x00])), 'mp3');
  assert.equal(detectAudioFormat(Buffer.from('OggS\x00\x02\x00\x00')), 'ogg');
  assert.equal(detectAudioFormat(Buffer.from('{"error":"bad"}')), 'unknown');

  // 裸 PCM16（CosyVoice 流式风格）自动包裹 WAV 头
  const rawPcm = Buffer.alloc(11024); // ~250ms 16-bit mono (2-byte aligned)
  for (let i = 0; i < rawPcm.length; i += 2) rawPcm.writeInt16LE(1200, i);
  const pcmOut = await ensurePcm16Wav(rawPcm, { allowRawPcm: true, rawPcmSampleRate: 22050 });
  assert.equal(pcmOut.detectedFormat, 'pcm16');
  assert.equal(parseWav(pcmOut.wav).sampleRate, 22050);

  // 真实 MP3 → ffmpeg 管道解码为标准 16-bit PCM WAV
  const realMp3 = makeRealMp3Buffer(350);
  if (!realMp3) { t.skip('本机未安装 ffmpeg'); return; }
  assert.equal(detectAudioFormat(realMp3), 'mp3');
  const decoded = await ensurePcm16Wav(realMp3, { contentType: 'audio/mpeg' });
  assert.equal(decoded.detectedFormat, 'mp3');
  const info = parseWav(decoded.wav);
  assert.equal(info.format, 1);
  assert.equal(info.bitsPerSample, 16);
  assert.ok(info.durationMs >= 200, '真实 MP3 解码后时长正确：' + info.durationMs);
});

test('BreezeBlue（ElevenLabs 兼容）：文本清洗、多语 voiceId 分流、双鉴权头与 MP3 解码、错误脱敏', async (t) => {
  assert.equal(
    cleanSpeechText('### 标题\n请看 **重点** [链接](https://example.com) 和 `code` ```js\nconst x=1;\n``` https://foo.bar/a'),
    '标题 请看 重点 链接 和 code',
  );
  assert.deepEqual(
    selectBreezeBlueVoice('你好世界', { voiceId: 'mock_zh', voiceIdEn: 'mock_en', voiceIdJa: 'mock_ja' }),
    { voiceId: 'mock_zh', lang: 'zh' },
  );
  assert.deepEqual(
    selectBreezeBlueVoice('Hello AgentSoul synthesis ready', { voiceId: 'mock_zh', voiceIdEn: 'mock_en', voiceIdJa: 'mock_ja' }),
    { voiceId: 'mock_en', lang: 'en' },
  );
  assert.deepEqual(
    selectBreezeBlueVoice('こんにちは、音声テストです', { voiceId: 'mock_zh', voiceIdEn: 'mock_en', voiceIdJa: 'mock_ja' }),
    { voiceId: 'mock_ja', lang: 'ja' },
  );
  assert.equal(
    breezeBlueUrl('https://api.breeze.blue/v1', 'mock_voice_01'),
    'https://api.breeze.blue/v1/text-to-speech/mock_voice_01',
  );

  const realMp3 = makeRealMp3Buffer(300);
  if (!realMp3) { t.skip('本机未安装 ffmpeg'); return; }

  const bbKey = 'mock-bb-secret-987654321';
  const api = await mockApi((req, body, res) => {
    if (req.url.includes('fail_voice')) {
      res.writeHead(401, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ detail: { message: 'bad xi-api-key: ' + req.headers['xi-api-key'] } }));
      return;
    }
    res.writeHead(200, { 'Content-Type': 'audio/mpeg' });
    res.end(realMp3);
  });
  try {
    const wav = await synthBreezeBlue({
      baseUrl: api.base + '/v1',
      voiceId: 'mock_voice_zh',
      voiceIdEn: 'mock_voice_en',
      stability: 0.5,
      similarityBoost: 0.78,
      text: '任务完成了，详见 https://example.com/report',
      key: bbKey,
    });
    assert.equal(api.seen.length, 1);
    const r = api.seen[0];
    assert.equal(r.method, 'POST');
    assert.equal(r.url, '/v1/text-to-speech/mock_voice_zh');
    assert.equal(r.headers['xi-api-key'], bbKey);
    assert.equal(r.headers.authorization, 'Bearer ' + bbKey);
    assert.deepEqual(JSON.parse(r.body), {
      text: '任务完成了，详见',
      voice_settings: { stability: 0.5, similarity_boost: 0.78 },
    });
    assert.ok(parseWav(wav).durationMs >= 200);

    // 401 错误绝不泄露 xi-api-key
    await assert.rejects(
      synthBreezeBlue({ baseUrl: api.base + '/v1', voiceId: 'fail_voice', text: '测试', key: bbKey }),
      (e) => e.code === 'TTS_HTTP' && /401/.test(e.message) && !e.message.includes(bbKey),
    );
  } finally { await api.close(); }
});

test('Edge 神经语音：v2 Sec-MS-GEC 令牌格式、SSML 安全转义、内置预设与 MP3 转 WAV', async (t) => {
  const token = generateSecMsGecV2(1796760000);
  assert.match(token, /^[0-9A-F]{16}-[0-9A-F]{64}$/);
  assert.ok(EDGE_VOICES.some((v) => v.name === 'zh-CN-XiaoxiaoNeural'));
  const ssml = buildEdgeSsml({ text: '<hello> & "world"', voice: 'zh-CN-XiaoyiNeural', rate: 4, pitch: -10 });
  assert.match(ssml, /zh-CN-XiaoyiNeural/);
  assert.match(ssml, /rate='\+20%'/);
  assert.match(ssml, /pitch='-10Hz'/);
  assert.match(ssml, /&lt;hello&gt; &amp; &quot;world&quot;/);

  const realMp3 = makeRealMp3Buffer(300);
  if (!realMp3) { t.skip('本机未安装 ffmpeg'); return; }
  const wav = await synthEdge({
    text: 'Edge 神经语音合成测试',
    voice: 'zh-CN-XiaoxiaoNeural',
    rate: 2,
    pitch: 5,
    transport: async ({ ssml: gotSsml }) => {
      assert.match(gotSsml, /Edge 神经语音合成测试/);
      return realMp3;
    },
  });
  assert.ok(parseWav(wav).durationMs >= 200);
});

test('在线 API 多协议兼容：OpenAI 返回真实 MP3 自动解码、Fish / CosyVoice / GPT-SoVITS / 火山豆包 Base64 JSON', async (t) => {
  assert.ok(API_PROVIDER_PRESETS.length >= 5);
  const realMp3 = makeRealMp3Buffer(300);
  if (!realMp3) { t.skip('本机未安装 ffmpeg'); return; }

  const fishReq = buildApiRequest({ provider: 'fish', baseUrl: 'https://api.fish.audio/v1/tts', model: 's1', voice: 'ref_123', format: 'mp3', text: 'hi', key: MOCK_KEY });
  assert.equal(fishReq.url, 'https://api.fish.audio/v1/tts');
  assert.equal(fishReq.headers.model, 's1');
  assert.deepEqual(JSON.parse(fishReq.body), { text: 'hi', format: 'mp3', reference_id: 'ref_123' });

  const gsvReq = buildApiRequest({ provider: 'gptsovits', baseUrl: 'http://127.0.0.1:9880', voice: 'ref.wav', text: '测试' });
  assert.equal(gsvReq.method, 'GET');
  assert.match(gsvReq.url, /\/tts\?/);

  const api = await mockApi((req, body, res) => {
    if (req.url === '/v1/audio/speech') {
      res.writeHead(200, { 'Content-Type': 'audio/mpeg' });
      res.end(realMp3);
      return;
    }
    if (req.url === '/inference_sft') {
      const pcm = Buffer.alloc(22050); // 0.5s PCM16 mono
      for (let i = 0; i < pcm.length; i += 2) pcm.writeInt16LE(1000, i);
      res.writeHead(200, { 'Content-Type': 'application/octet-stream' });
      res.end(pcm);
      return;
    }
    if (req.url === '/api/v1/tts') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ code: 3000, data: realMp3.toString('base64') }));
      return;
    }
    res.writeHead(404);
    res.end();
  });
  try {
    // OpenAI 接口返回 MP3 时不再报「不是 WAV」，自动解码成功
    const wavFromMp3 = await synthApi({ provider: 'openai', baseUrl: api.base, model: 'tts-1', voice: 'alloy', format: 'mp3', text: '你好', key: MOCK_KEY });
    assert.ok(parseWav(wavFromMp3).durationMs >= 200);

    // CosyVoice 返回裸 PCM16 自动封装标准 WAV
    const wavFromCosy = await synthApi({ provider: 'cosyvoice', baseUrl: api.base, voice: '中文女', text: '你好' });
    assert.equal(parseWav(wavFromCosy).sampleRate, 22050);

    // 火山豆包返回 JSON { data: base64(mp3) } 自动解包并解码
    const wavFromDoubao = await synthApi({ provider: 'doubao', baseUrl: api.base, voice: 'zh_female_cancan_mars_bigtts', text: '你好', key: 'app1:tok1' });
    assert.ok(parseWav(wavFromDoubao).durationMs >= 200);
  } finally { await api.close(); }
});

test('统一服务与 /api/tts/* + /api/notify/* 试听、独立 BreezeBlue DPAPI 密钥槽位、voice/tts.mjs 复用', async () => {
  const dir = tmpDir('tts-unified');
  const voiceOutDir = path.join(dir, 'voice-out');
  const apiKeys = fakeKeyStore();
  const bbKeys = fakeKeyStore();
  const localTts = fakeLocalTts();
  const wavSample = toneWav({ ms: 260, sampleRate: 24000 });
  const mockApiSrv = await mockApi((req, _body, res) => {
    res.writeHead(200, { 'Content-Type': 'audio/wav' });
    res.end(wavSample);
  });

  const svc = createNotifyService({
    dataDir: dir,
    root: dir,
    keyStore: apiKeys,
    breezeBlueKeyStore: bbKeys,
    localTts,
    edgeTts: {
      available: () => true,
      voices: () => EDGE_VOICES.map((v) => ({ ...v })),
      synth: async () => wavSample,
    },
  });

  try {
    // 1. 保存 BreezeBlue 配置与独立密钥（永不回显明文）
    const upd = await svc.updateConfig({
      tts: {
        engine: 'breezeblue',
        breezeblue: {
          baseUrl: mockApiSrv.base + '/v1',
          voiceId: 'mock_bb_voice',
          key: 'mock-bb-only-secret',
        },
      },
    });
    assert.equal(upd.status, 200);
    assert.equal(upd.body.tts.engine, 'breezeblue');
    assert.equal(upd.body.tts.breezeblue.hasKey, true);
    assert.equal('key' in upd.body.tts.breezeblue, false);
    assert.equal(await bbKeys.get(), 'mock-bb-only-secret');
    assert.equal(await apiKeys.get(), '');

    // 2. 草稿立即试听（BreezeBlue & Edge 均可直接出声）
    const bbTry = await svc.tts({ text: '立刻试听 BreezeBlue', engine: 'breezeblue' });
    assert.equal(bbTry.ok, true);
    assert.equal(bbTry.engine, 'breezeblue');
    assert.ok(bbTry.url.startsWith('/api/notify/audio/'));
    assert.equal(mockApiSrv.seen[0].headers['xi-api-key'], 'mock-bb-only-secret');

    // 安全隔离：草稿换了未保存的新 host，绝不把已存密钥发给新 host
    const otherSrv = await mockApi((_req, _body, res) => {
      res.writeHead(200, { 'Content-Type': 'audio/wav' });
      res.end(wavSample);
    });
    try {
      await svc.tts({ text: '换地址测试', engine: 'breezeblue', baseUrl: otherSrv.base + '/v1', voice: 'other_v' });
      assert.equal(otherSrv.seen[0].headers['xi-api-key'], undefined, '未保存新 host 不得携带旧 host 密钥');
    } finally { await otherSrv.close(); }

    const edgeTry = await svc.tts({ text: '试听 Edge 神经语音', engine: 'edge', voice: 'zh-CN-XiaoyiNeural', rate: 2, pitch: 5 });
    assert.equal(edgeTry.ok, true);
    assert.equal(edgeTry.engine, 'edge');

    // 3. /api/tts/* HTTP 路由验证（读公开、写必须鉴权、支持 raw WAV 返回）
    assert.equal(isNotifyPath('/api/tts/speak'), true);
    assert.equal(isNotifyPath('/api/tts/presets'), true);

    const httpSrv = http.createServer((req, res) => {
      const u = new URL(req.url, 'http://127.0.0.1');
      handleNotifyHttp(req, res, u, {
        service: svc,
        tokenOk: () => req.headers['x-soul-token'] === 'test-tok',
      });
    });
    await new Promise((r) => httpSrv.listen(0, '127.0.0.1', r));
    const base = 'http://127.0.0.1:' + httpSrv.address().port;
    try {
      const presetsRes = await fetch(`${base}/api/tts/presets`);
      assert.equal(presetsRes.status, 200);
      const presets = await presetsRes.json();
      assert.equal(presets.ok, true);
      assert.ok(presets.engines.includes('breezeblue'));
      assert.ok(presets.engines.includes('edge'));

      const unauthSpeak = await fetch(`${base}/api/tts/speak`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ text: '未鉴权测试', engine: 'edge' }),
      });
      assert.equal(unauthSpeak.status, 401);

      const rawSpeak = await fetch(`${base}/api/tts/speak`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', 'x-soul-token': 'test-tok' },
        body: JSON.stringify({ text: '直出 WAV 测试', engine: 'edge', raw: true }),
      });
      assert.equal(rawSpeak.status, 200);
      assert.match(rawSpeak.headers.get('content-type') || '', /audio\/wav/);
      const rawBuf = Buffer.from(await rawSpeak.arrayBuffer());
      assert.ok(parseWav(rawBuf).durationMs >= 200);
    } finally {
      await new Promise((r) => httpSrv.close(() => r()));
    }

    // 4. src/voice/tts.mjs 复用统一 Notify 多引擎并落盘真 WAV
    const voiceTts = createTts({ outDir: voiceOutDir, notifyService: svc });
    const spoken = await voiceTts.speak('通过统一语音引擎合成');
    assert.equal(spoken.ok, true);
    assert.equal(spoken.engine, 'breezeblue');
    assert.equal(fs.existsSync(spoken.file), true);
    assert.ok(fs.statSync(spoken.file).size >= 1000);

    // 5. BreezeBlue 独立密钥槽位命名约定验证
    assert.equal(secretFileOf(dir, BREEZEBLUE_KEY_PROVIDER), path.join(dir, 'data', 'secrets', 'notify-tts-breezeblue.dpapi'));
    assert.equal(BREEZEBLUE_KEY_ENV, 'AGENT_SOUL_BREEZEBLUE_KEY');
  } finally {
    await svc.dispose();
    await mockApiSrv.close();
    rmDir(dir);
  }
});
