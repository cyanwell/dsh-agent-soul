// 提示音 · 语音合成：接口合成（本地 mock 服务器，不连外网）、本机合成的命令构造与转义、密钥存储。
// ★ 真跑 Windows SAPI 的用例：非 Windows 或设置了 AGENT_SOUL_TEST_NO_SAPI=1 时跳过。
import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { speechUrl, apiHostOf, synthApi, redactSecret } from '../src/notify/tts-api.mjs';
import { buildSapiRequest, createLocalTts, SAPI_SCRIPT, LOCAL_WAV_MAX_BYTES } from '../src/notify/tts-local.mjs';
import { powershellArgs, parseEnvelope, runPowerShell } from '../src/notify/powershell.mjs';
import { createKeyStore, secretFileOf, DPAPI_SCRIPT, TTS_KEY_ENV } from '../src/notify/secret.mjs';
import { parseWav, encodePcm16Wav } from '../src/notify/wav.mjs';
import { toneWav, tmpDir, rmDir, sleep } from './notify-helpers.mjs';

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

test('本机合成（真跑 Windows SAPI）：列出语音、合成一句带引号的中文', { skip: SKIP_SAPI ? '非 Windows 或设置了 AGENT_SOUL_TEST_NO_SAPI=1' : false }, async (t) => {
  const tts = createLocalTts();
  const v = await tts.voices({ refresh: true });
  if (!v.available || !v.local.length) { t.skip('本机没有可用的 SAPI 语音：' + (v.error || '空列表')); return; }
  for (const x of v.local) { assert.equal(typeof x.name, 'string'); assert.equal(typeof x.culture, 'string'); }
  const wav = await tts.synth({ text: '测试"引号" $(不执行)', voice: '', rate: 2 });
  const info = parseWav(wav);
  assert.equal(info.format, 1);
  assert.equal(info.bitsPerSample, 16);
  assert.ok(info.durationMs > 200, '合成出了声音：' + info.durationMs + 'ms');
  await assert.rejects(tts.synth({ text: 'x', voice: '不存在的语音 xyz' }), /本机语音合成失败/);
  // 语音名里的引号 / 分号 / 反斜杠只是一个找不到的名字，不会被当成命令
  await assert.rejects(tts.synth({ text: 'x', voice: 'Huihui"; calc; "\\' }), /未安装匹配的语音|不能设置语音|本机语音合成失败/);
  // 并发：几句不同的话同时合成，各起各的进程，互不干扰
  const many = await Promise.all(['一', '二', '三', '四'].map((t) => tts.synth({ text: '并发第' + t + '句' })));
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
