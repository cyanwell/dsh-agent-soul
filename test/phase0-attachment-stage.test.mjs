import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';

import { createAuth, GUARDED, needsAuth, isHeaderOnlyAuthPath } from '../src/web/auth.mjs';
import {
  ATTACHMENT_WRITE_DOMAIN,
  HTTP_WRITE_ROUTES,
  HTTP_GET_READ_ROUTES,
  classifyHttp,
} from '../src/security/write-manifest.mjs';
import {
  AttachmentStore,
  ATTACHMENT_ID_RE,
  MAX_STAGE_BYTES,
  MAX_INLINE_IMAGE_BYTES,
  MAX_ATTACHMENT_REF_BYTES,
  detectImageMagic,
} from '../src/session/attachment-store.mjs';
import { createServer } from '../src/web/server.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';

function makeTmpDir(tag) {
  return fs.mkdtempSync(path.join(os.tmpdir(), `as-phase0-att-${tag}-`));
}

function makePng(totalBytes = 64, fillByte = 0x42) {
  const buf = Buffer.alloc(Math.max(16, totalBytes), fillByte);
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(buf, 0);
  return buf;
}

function makeJpeg(totalBytes = 64, fillByte = 0x33) {
  const buf = Buffer.alloc(Math.max(16, totalBytes), fillByte);
  Buffer.from([0xff, 0xd8, 0xff, 0xe0]).copy(buf, 0);
  return buf;
}

function makeWebp(totalBytes = 64, fillByte = 0x55) {
  const buf = Buffer.alloc(Math.max(16, totalBytes), fillByte);
  Buffer.from('RIFF', 'ascii').copy(buf, 0);
  buf.writeUInt32LE(buf.length - 8, 4);
  Buffer.from('WEBP', 'ascii').copy(buf, 8);
  return buf;
}

function makeGif(totalBytes = 64, variant = 'GIF89a', fillByte = 0x66) {
  const buf = Buffer.alloc(Math.max(16, totalBytes), fillByte);
  Buffer.from(variant, 'ascii').copy(buf, 0);
  return buf;
}

/** 独立隔离的真实 HTTP Server（使用临时 dataDir，绝不触碰真实数据目录） */
async function bootTestServer(tag) {
  const savedWatchEnv = {
    AGENT_SOUL_DISABLE_DESKTOP_WATCH: process.env.AGENT_SOUL_DISABLE_DESKTOP_WATCH,
    AGENT_SOUL_DISABLE_AGY_WATCH: process.env.AGENT_SOUL_DISABLE_AGY_WATCH,
    AGENT_SOUL_DISABLE_CONTROL_WATCH: process.env.AGENT_SOUL_DISABLE_CONTROL_WATCH,
  };
  process.env.AGENT_SOUL_DISABLE_DESKTOP_WATCH = '1';
  process.env.AGENT_SOUL_DISABLE_AGY_WATCH = '1';
  process.env.AGENT_SOUL_DISABLE_CONTROL_WATCH = '1';

  const dir = makeTmpDir(tag);
  const config = {
    host: '127.0.0.1',
    port: 0,
    dataDir: dir,
    quiet: true,
    __managedTemp: true,
    llm: { protocol: 'openai', baseUrl: 'http://127.0.0.1:9', apiKey: '', model: 'mock-vision' },
    context: { maxFrames: 20, windowTokens: 128000 },
  };
  const store = new SessionStore(dir);
  const tools = new ToolRegistry();
  const seenLoopTurns = [];
  const fakeLoop = {
    llm: { ready: () => false, stats: () => ({ ready: false }) },
    config,
    async turn(sessionId, onEvent, turnOpts) {
      seenLoopTurns.push({ sessionId, turnOpts });
      if (typeof onEvent === 'function') {
        onEvent({ kind: 'text', text: 'mock-ack' });
      }
      return { text: 'mock-ack', steps: 1, maxSteps: turnOpts?.maxSteps ?? 1 };
    },
  };
  const harnessRuntime = createHarnessRuntime({ store, loop: fakeLoop, tools });
  const srv = createServer({ store, loop: fakeLoop, tools, config, harnessRuntime });
  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
  const port = srv.address().port;
  const token = fs.readFileSync(path.join(dir, 'token.txt'), 'utf8').trim();
  const baseUrl = `http://127.0.0.1:${port}`;

  const close = async () => {
    try { srv.closeAllConnections?.(); } catch { /* ignore */ }
    await new Promise((resolve) => srv.close(resolve));
    try { store.closeAll?.(); } catch { /* ignore */ }
    for (const [k, v] of Object.entries(savedWatchEnv)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
    fs.rmSync(dir, { recursive: true, force: true });
  };
  return { dir, store, srv, port, baseUrl, token, harnessRuntime, seenLoopTurns, close };
}

/** 使用 node:http 发送带 chunked 流的原始请求（用于测试无 Content-Length 时的边收边断 413） */
function sendChunkedRaw({ port, path: reqPath, headers = {}, chunks = [] }) {
  return new Promise((resolve, reject) => {
    let settled = false;
    const done = (val) => {
      if (settled) return;
      settled = true;
      resolve(val);
    };
    const req = http.request(
      { host: '127.0.0.1', port, method: 'POST', path: reqPath, headers },
      (res) => {
        const parts = [];
        res.on('data', (c) => parts.push(c));
        res.on('end', () => {
          const text = Buffer.concat(parts).toString('utf8');
          let jsonBody = null;
          try { jsonBody = JSON.parse(text); } catch { /* ignore */ }
          done({ status: res.statusCode, headers: res.headers, text, json: jsonBody });
        });
      }
    );
    req.on('error', (err) => {
      if (!settled) reject(err);
    });
    (async () => {
      for (const ch of chunks) {
        if (req.destroyed || settled) break;
        req.write(ch);
        await new Promise((r) => setImmediate(r));
      }
      if (!req.destroyed && !settled) req.end();
    })();
  });
}

test('1. 鉴权契约与写面清单：/api/attachments 全方法 GUARDED + header-only 禁 query token + write-manifest 登记', () => {
  assert.equal(GUARDED.includes('/api/attachments'), true);
  assert.equal(needsAuth('/api/attachments', 'GET'), true);
  assert.equal(needsAuth('/api/attachments/stage', 'POST'), true);
  assert.equal(needsAuth('/api/attachments/att_0123456789abcdef01234567', 'GET'), true);
  assert.equal(needsAuth('/api/attachments/att_0123456789abcdef01234567', 'HEAD'), true);
  assert.equal(needsAuth('/api/attachmentsx', 'GET'), false);

  assert.equal(isHeaderOnlyAuthPath('/api/attachments'), true);
  assert.equal(isHeaderOnlyAuthPath('/api/attachments/stage'), true);
  assert.equal(isHeaderOnlyAuthPath('/api/attachments/att_0123456789abcdef01234567'), true);
  assert.equal(isHeaderOnlyAuthPath('/api/attachmentsx'), false);
  assert.equal(isHeaderOnlyAuthPath('/api/turn'), false);

  // createAuth 内层兜底：直接调 auth.ok 对 /api/attachments* 也严禁 query ?token=
  const dir = makeTmpDir('auth-unit');
  try {
    const auth = createAuth({ dataDir: dir });
    const stageUrl = new URL(`http://127.0.0.1/api/attachments/stage?token=${encodeURIComponent(auth.token)}`);
    const getUrl = new URL(`http://127.0.0.1/api/attachments/att_0123456789abcdef01234567?token=${encodeURIComponent(auth.token)}`);
    const reqQueryOnly = { headers: {}, url: stageUrl.pathname + stageUrl.search };
    assert.equal(auth.okHeaderOnly(reqQueryOnly), false);
    assert.equal(auth.ok(reqQueryOnly, stageUrl), false);
    assert.equal(auth.ok({ headers: {}, url: getUrl.pathname + getUrl.search }, getUrl), false);
    assert.equal(auth.presented(reqQueryOnly, stageUrl), '');

    const reqXHeader = { headers: { 'x-soul-token': auth.token }, url: '/api/attachments/stage' };
    const reqBearer = { headers: { authorization: `Bearer ${auth.token}` }, url: '/api/attachments/stage' };
    assert.equal(auth.okHeaderOnly(reqXHeader), true);
    assert.equal(auth.okHeaderOnly(reqBearer), true);
    assert.equal(auth.ok(reqXHeader, new URL('http://127.0.0.1/api/attachments/stage')), true);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }

  // write-manifest 写域与路由登记
  assert.equal(ATTACHMENT_WRITE_DOMAIN.id, 'attachment-stage/2026-12-06');
  assert.equal(ATTACHMENT_WRITE_DOMAIN.dirRel, 'attachments');
  assert.equal(ATTACHMENT_WRITE_DOMAIN.dirFrom, 'AGENT_SOUL_DATA');
  assert.equal(ATTACHMENT_WRITE_DOMAIN.soleWriter, 'agent-soul-core');
  assert.equal(ATTACHMENT_WRITE_DOMAIN.writerFile, 'src/session/attachment-store.mjs');
  assert.ok(HTTP_WRITE_ROUTES['POST /api/attachments/stage']);
  assert.equal(classifyHttp('POST', '/api/attachments/stage').verdict, 'write');
  assert.equal(HTTP_GET_READ_ROUTES.includes('/api/attachments'), true);
  assert.equal(classifyHttp('GET', '/api/attachments/att_0123456789abcdef01234567').verdict, 'read');
});

test('2. HTTP 真实链路：/api/attachments/stage 与 GET /api/attachments/:id 鉴权、魔数、逐字节回取与只读门', async () => {
  const ctx = await bootTestServer('http-auth-magic');
  const prevReadonly = process.env.AGENT_SOUL_READONLY;
  try {
    const pngBuf = makePng(128, 0x2a);

    // 2.1 无 token → 401
    let r = await fetch(`${ctx.baseUrl}/api/attachments/stage`, {
      method: 'POST',
      headers: { 'Content-Type': 'image/png' },
      body: pngBuf,
    });
    assert.equal(r.status, 401);

    // 2.2 仅 query ?token= → 401（绝不接受 query 传参）
    r = await fetch(`${ctx.baseUrl}/api/attachments/stage?token=${encodeURIComponent(ctx.token)}`, {
      method: 'POST',
      headers: { 'Content-Type': 'image/png' },
      body: pngBuf,
    });
    assert.equal(r.status, 401);

    // 2.3 带 X-Soul-Token → 200，返回轻量 AttachmentRef（无 stagedPath，文件名清洗为纯 basename）
    r = await fetch(`${ctx.baseUrl}/api/attachments/stage`, {
      method: 'POST',
      headers: {
        'X-Soul-Token': ctx.token,
        'Content-Type': 'application/octet-stream', // 故意不传 image/png，验证按真实魔数识别
        'X-Attachment-Filename': encodeURIComponent('../../../dir/截图测试.png'),
      },
      body: pngBuf,
    });
    assert.equal(r.status, 200);
    const stagedJson = await r.json();
    assert.equal(stagedJson.ok, true);
    const att = stagedJson.attachment;
    assert.match(att.id, ATTACHMENT_ID_RE);
    assert.equal(att.id, 'att_' + att.sha256.slice(0, 24));
    assert.equal(att.mime, 'image/png');
    assert.equal(att.bytes, pngBuf.length);
    assert.equal(att.kind, 'image');
    assert.equal(att.filename, '截图测试.png');
    assert.equal('stagedPath' in att, false, 'AttachmentRef 绝不暴露 stagedPath');
    assert.ok(Buffer.byteLength(JSON.stringify(att), 'utf8') <= MAX_ATTACHMENT_REF_BYTES);

    // 2.4 GET /api/attachments/:id：无 token 401、仅 query ?token= 401
    r = await fetch(`${ctx.baseUrl}/api/attachments/${att.id}`);
    assert.equal(r.status, 401);

    r = await fetch(`${ctx.baseUrl}/api/attachments/${att.id}?token=${encodeURIComponent(ctx.token)}`);
    assert.equal(r.status, 401);

    // 2.5 GET /api/attachments/:id 带 X-Soul-Token → 200 且逐字节一致 + 安全头
    r = await fetch(`${ctx.baseUrl}/api/attachments/${att.id}`, {
      headers: { 'X-Soul-Token': ctx.token },
    });
    assert.equal(r.status, 200);
    assert.equal(r.headers.get('content-type'), 'image/png');
    assert.equal(r.headers.get('cache-control'), 'private, no-store');
    assert.equal(r.headers.get('x-content-type-options'), 'nosniff');
    const gotBuf = Buffer.from(await r.arrayBuffer());
    assert.equal(Buffer.compare(gotBuf, pngBuf), 0, '回取二进制必须与原图逐字节一致');

    // 2.6 Authorization: Bearer 头也允许
    r = await fetch(`${ctx.baseUrl}/api/attachments/${att.id}`, {
      headers: { Authorization: `Bearer ${ctx.token}` },
    });
    assert.equal(r.status, 200);

    // 2.7 非法 ID 返 400，不存在 ID 返 404
    r = await fetch(`${ctx.baseUrl}/api/attachments/not-valid-id`, {
      headers: { 'X-Soul-Token': ctx.token },
    });
    assert.equal(r.status, 400);

    r = await fetch(`${ctx.baseUrl}/api/attachments/att_000000000000000000000000`, {
      headers: { 'X-Soul-Token': ctx.token },
    });
    assert.equal(r.status, 404);

    // 2.8 魔数校验：JPEG / WEBP / GIF 全通过，伪造 Content-Type: image/png 的纯文本返 415，空体返 400
    for (const [label, buf, expectedMime] of [
      ['jpeg', makeJpeg(64, 0x11), 'image/jpeg'],
      ['webp', makeWebp(64, 0x22), 'image/webp'],
      ['gif89a', makeGif(64, 'GIF89a', 0x33), 'image/gif'],
      ['gif87a', makeGif(64, 'GIF87a', 0x44), 'image/gif'],
    ]) {
      assert.equal(detectImageMagic(buf), expectedMime, `detectImageMagic ${label}`);
      const resOk = await fetch(`${ctx.baseUrl}/api/attachments/stage`, {
        method: 'POST',
        headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'application/octet-stream' },
        body: buf,
      });
      assert.equal(resOk.status, 200, `${label} should stage`);
      const bodyOk = await resOk.json();
      assert.equal(bodyOk.attachment.mime, expectedMime);
      assert.equal('stagedPath' in bodyOk.attachment, false);
    }

    const resFake = await fetch(`${ctx.baseUrl}/api/attachments/stage`, {
      method: 'POST',
      headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'image/png' },
      body: Buffer.from('this is plain text pretending to be png', 'utf8'),
    });
    assert.equal(resFake.status, 415);
    const fakeBody = await resFake.json();
    assert.equal(fakeBody.code, 'UNSUPPORTED_MEDIA_TYPE');

    const resEmpty = await fetch(`${ctx.baseUrl}/api/attachments/stage`, {
      method: 'POST',
      headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'image/png' },
      body: Buffer.alloc(0),
    });
    assert.equal(resEmpty.status, 400);

    // 2.9 AGENT_SOUL_READONLY=1 拒收 POST /api/attachments/stage 返回 SOUL_READONLY，但保留 GET 回取
    process.env.AGENT_SOUL_READONLY = '1';
    const resRoPost = await fetch(`${ctx.baseUrl}/api/attachments/stage`, {
      method: 'POST',
      headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'image/png' },
      body: makePng(32, 0x77),
    });
    assert.equal(resRoPost.status, 403);
    const roBody = await resRoPost.json();
    assert.equal(roBody.code, 'SOUL_READONLY');
    assert.equal(roBody.reason, 'UNAVAILABLE');
    assert.notEqual(roBody.code, 'SOUL_OFFLINE');

    const resRoGet = await fetch(`${ctx.baseUrl}/api/attachments/${att.id}`, {
      headers: { 'X-Soul-Token': ctx.token },
    });
    assert.equal(resRoGet.status, 200);
  } finally {
    if (prevReadonly === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevReadonly;
    await ctx.close();
  }
});

test('3. 体积边界与 /api/turn：raw 8MB+1B 返 413、内联 <=5.5MB 落轻量引用、内联 >5.5MB 返 413', async () => {
  const ctx = await bootTestServer('limits-turn');
  try {
    const sid = ctx.store.create(ctx.dir, null, { id: 's_phase0_turn_1' }).id;

    // 3.1 raw 8MB + 1B（带 Content-Length 与 chunked 无 Content-Length 均返 413）
    const over8Mb = makePng(MAX_STAGE_BYTES + 1, 0x51);
    const resRawOver = await fetch(`${ctx.baseUrl}/api/attachments/stage`, {
      method: 'POST',
      headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'image/png' },
      body: over8Mb,
    });
    assert.equal(resRawOver.status, 413);
    const rawOverJson = await resRawOver.json();
    assert.equal(rawOverJson.code, 'ATTACHMENT_TOO_LARGE');

    const chunk1 = makePng(4 * 1024 * 1024, 0x52);
    const chunk2 = Buffer.alloc(4 * 1024 * 1024 + 1, 0x53);
    const chunkedRes = await sendChunkedRaw({
      port: ctx.port,
      path: '/api/attachments/stage',
      headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'image/png' },
      chunks: [chunk1, chunk2],
    });
    assert.equal(chunkedRes.status, 413);
    assert.equal(chunkedRes.json?.code, 'ATTACHMENT_TOO_LARGE');

    // 3.2 /api/turn 内联图片 <= 5.5MB：自动暂存并在 frames.jsonl 仅落轻量引用（<=4KB、无 base64、无 stagedPath）
    const inlinePng = makePng(2048, 0x7b);
    const inlineB64 = inlinePng.toString('base64');
    const resInlineOk = await fetch(`${ctx.baseUrl}/api/turn`, {
      method: 'POST',
      headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'application/json' },
      body: JSON.stringify({
        sessionId: sid,
        text: '请看这张内联图',
        attachments: [{ dataUrl: `data:image/png;base64,${inlineB64}`, filename: 'C:\\secret\\screen.png' }],
      }),
    });
    assert.equal(resInlineOk.status, 200);
    const sseText = await resInlineOk.text();
    assert.ok(sseText.includes('"kind":"start"'));
    assert.ok(sseText.includes('"kind":"end"'));

    const framesPath = path.join(ctx.store.dir(sid), 'frames.jsonl');
    const framesRaw = fs.readFileSync(framesPath, 'utf8');
    assert.equal(framesRaw.includes(inlineB64.slice(0, 64)), false, 'frames.jsonl 严禁包含 base64');
    assert.equal(framesRaw.includes('stagedPath'), false, 'frames.jsonl 严禁包含 stagedPath');

    const loaded = ctx.store.load(sid);
    const userFrames = loaded.frames.filter((f) => f.type === FRAME.USER);
    assert.equal(userFrames.length, 1);
    assert.equal(userFrames[0].attachments.length, 1);
    const persistedRef = userFrames[0].attachments[0];
    assert.match(persistedRef.id, ATTACHMENT_ID_RE);
    assert.equal(persistedRef.mime, 'image/png');
    assert.equal(persistedRef.bytes, inlinePng.length);
    assert.equal(persistedRef.filename, 'screen.png');
    assert.equal('stagedPath' in persistedRef, false);
    assert.ok(Buffer.byteLength(JSON.stringify(persistedRef), 'utf8') <= MAX_ATTACHMENT_REF_BYTES);

    // 验证 bindToFrame 已绑定到该 USER 帧 seq
    const metaHit = ctx.srv.attachmentStore.get(persistedRef.id);
    assert.ok(metaHit);
    assert.deepEqual(metaHit.meta.refs[sid], [userFrames[0].seq]);

    // 3.3 /api/turn 引用已暂存 ID（允许 text 为空，且彻底剥离客户端夹带的 stagedPath）
    const resById = await fetch(`${ctx.baseUrl}/api/turn`, {
      method: 'POST',
      headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'application/json' },
      body: JSON.stringify({
        sessionId: sid,
        text: '',
        attachments: [{ id: persistedRef.id, stagedPath: '/should/be/stripped', extraHack: true }],
      }),
    });
    assert.equal(resById.status, 200);
    await resById.text();
    const afterById = ctx.store.load(sid).frames.filter((f) => f.type === FRAME.USER);
    assert.equal(afterById.length, 2);
    assert.equal('stagedPath' in afterById[1].attachments[0], false);
    assert.equal('extraHack' in afterById[1].attachments[0], false);
    assert.equal(ctx.seenLoopTurns.length, 2);
    assert.equal(ctx.seenLoopTurns[1].turnOpts.attachments[0].id, persistedRef.id);
    assert.equal('stagedPath' in ctx.seenLoopTurns[1].turnOpts.attachments[0], false);

    // 3.4 /api/turn 内联图片 > 5.5MB（例如 5.5MB + 1024B，base64 仍在 8MB JSON 之内）→ 精准返 413 INLINE_ATTACHMENT_TOO_LARGE
    const overInlineBuf = makePng(MAX_INLINE_IMAGE_BYTES + 1024, 0x88);
    const resOverInline = await fetch(`${ctx.baseUrl}/api/turn`, {
      method: 'POST',
      headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'application/json' },
      body: JSON.stringify({
        sessionId: sid,
        text: '超 5.5MB 内联图',
        attachments: [{ base64: overInlineBuf.toString('base64'), mime: 'image/png' }],
      }),
    });
    assert.equal(resOverInline.status, 413);
    const overInlineJson = await resOverInline.json();
    assert.equal(overInlineJson.code, 'INLINE_ATTACHMENT_TOO_LARGE');
    assert.match(overInlineJson.error, /\/api\/attachments\/stage/);

    // 3.5 /api/turn 请求体总长 > 8MB（例如 6.2MB raw base64 ≈ 8.27MB JSON）→ 精准返 413 PAYLOAD_TOO_LARGE（绝不 500）
    const overJsonBuf = makePng(Math.floor(6.2 * 1024 * 1024), 0x99);
    const resOverJson = await fetch(`${ctx.baseUrl}/api/turn`, {
      method: 'POST',
      headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'application/json' },
      body: JSON.stringify({
        sessionId: sid,
        text: '超 8MB JSON',
        attachments: [{ base64: overJsonBuf.toString('base64'), mime: 'image/png' }],
      }),
    });
    assert.equal(resOverJson.status, 413);
    const overJsonBody = await resOverJson.json();
    assert.equal(overJsonBody.code, 'PAYLOAD_TOO_LARGE');
  } finally {
    await ctx.close();
  }
});

test('4. AttachmentStore.pruneExpired：活跃检查点内与 pinned 绝不误删，折叠后超 TTL 与孤儿超 TTL 正确清理', () => {
  const dir = makeTmpDir('prune');
  try {
    const attStore = new AttachmentStore({ dataDir: dir });
    const t0 = 1_700_000_000_000;
    const ttlMs = 24 * 3600 * 1000;
    const now = t0 + ttlMs + 60_000;

    // 1) 已折叠（seq=3 <= covered 5）且超 TTL、未 pin → 应清理
    const refFolded = attStore.stageBuffer(makePng(64, 0x01), { nowMs: t0 });
    attStore.bindToFrame(refFolded.id, { sessionId: 's1', seq: 3, nowMs: t0 });

    // 2) 活跃检查点段内（seq=8 > covered 5）且超 TTL → 必须保留
    const refActive = attStore.stageBuffer(makePng(64, 0x02), { nowMs: t0 });
    attStore.bindToFrame(refActive.id, { sessionId: 's1', seq: 8, nowMs: t0 });

    // 3) 已折叠（seq=2 <= covered 5）但 pinned=true → 必须保留
    const refPinned = attStore.stageBuffer(makePng(64, 0x03), { nowMs: t0, pin: true });
    attStore.bindToFrame(refPinned.id, { sessionId: 's1', seq: 2, nowMs: t0 });

    // 4) 尚未有检查点的会话（s2 不在 coveredSeqBySession）且超 TTL → 必须保留
    const refUnfoldedSession = attStore.stageBuffer(makePng(64, 0x04), { nowMs: t0 });
    attStore.bindToFrame(refUnfoldedSession.id, { sessionId: 's2', seq: 1, nowMs: t0 });

    // 5) 多会话引用：s1 已折叠(seq=2<=5) 但 s3 仍活跃(seq=9>4) → 必须保留
    const refMultiActive = attStore.stageBuffer(makePng(64, 0x05), { nowMs: t0 });
    attStore.bindToFrame(refMultiActive.id, { sessionId: 's1', seq: 2, nowMs: t0 });
    attStore.bindToFrame(refMultiActive.id, { sessionId: 's3', seq: 9, nowMs: t0 });

    // 6) 已折叠但未超 TTL → 必须保留
    const refFresh = attStore.stageBuffer(makePng(64, 0x06), { nowMs: now - 5_000 });
    attStore.bindToFrame(refFresh.id, { sessionId: 's1', seq: 4, nowMs: now - 5_000 });

    // 7) 从未被帧引用的孤儿附件且超 TTL、未 pin → 应清理
    const refOrphan = attStore.stageBuffer(makePng(64, 0x07), { nowMs: t0 });

    const res = attStore.pruneExpired({
      nowMs: now,
      ttlMs,
      coveredSeqBySession: { s1: 5, s3: 4 },
    });

    assert.equal(res.scanned, 7);
    assert.deepEqual(res.deleted.slice().sort(), [refFolded.id, refOrphan.id].sort());
    assert.equal(attStore.get(refFolded.id), null);
    assert.equal(attStore.get(refOrphan.id), null);

    for (const kept of [refActive, refPinned, refUnfoldedSession, refMultiActive, refFresh]) {
      assert.ok(attStore.get(kept.id), `应保留附件 ${kept.id}`);
      assert.ok(res.preserved.includes(kept.id));
    }
  } finally {
    try { store.closeAll?.(); } catch { /* ignore */ }
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('5. SessionRuntime.runTurn：透传 attachments 写入 FRAME.USER（清洗 stagedPath/base64），input=null 不重复写帧', async () => {
  const dir = makeTmpDir('runtime-att');
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_runtime_att_1' }).id;
    const attStore = new AttachmentStore({ dataDir: dir });
    const ref1 = attStore.stageBuffer(makePng(64, 0xaa), { filename: 'a.png' });
    const ref2 = attStore.stageBuffer(makeJpeg(64, 0xbb), { filename: 'b.jpg' });

    const seenOpts = [];
    const runtime = createHarnessRuntime({
      store,
      tools: new ToolRegistry(),
      loop: {
        async turn(_sid, _onEv, turnOpts) {
          seenOpts.push(turnOpts);
          return { text: 'done', steps: 1 };
        },
      },
    });

    // 5.1 input 为 { text, attachments } 对象（含恶意夹带字段 stagedPath / base64）
    const out1 = await runtime.runTurn(sid, {
      text: '对象输入带图',
      attachments: [{ ...ref1, stagedPath: '/secret/a.bin', base64: 'AAAA' }],
    });
    assert.equal(out1.ok, true);

    // 5.2 input 为字符串 + opts.attachments
    const out2 = await runtime.runTurn(sid, '字符串输入带图', {
      attachments: [{ ...ref2, stagedPath: '/secret/b.bin' }],
    });
    assert.equal(out2.ok, true);

    // 5.3 input 为 null（如 server.mjs 已预先 append FRAME.USER）→ 不重复写帧，但仍透传干净 attachments
    const beforeNullCount = store.load(sid).frames.filter((f) => f.type === FRAME.USER).length;
    assert.equal(beforeNullCount, 2);

    const out3 = await runtime.runTurn(sid, null, {
      attachments: [{ ...ref1, stagedPath: '/secret/should-strip' }],
    });
    assert.equal(out3.ok, true);

    // 5.4 合法 kind: 'file' 附件引用经 frame.mjs sanitizeAttachmentRef 透传不被静默丢弃（且仍剥离 stagedPath / base64）
    const fileSha = 'f'.repeat(64);
    const fileRefClean = {
      id: 'att_' + fileSha.slice(0, 24),
      sha256: fileSha,
      mime: 'text/plain',
      bytes: 512,
      kind: 'file',
      filename: 'notes.txt',
    };
    const out4 = await runtime.runTurn(sid, {
      text: '读取附件文档',
      attachments: [{ ...fileRefClean, stagedPath: '/secret/notes.txt', base64: 'SGVsbG8=' }],
    });
    assert.equal(out4.ok, true);

    const userFrames = store.load(sid).frames.filter((f) => f.type === FRAME.USER);
    assert.equal(userFrames.length, 3, 'input=null 严禁重复写 FRAME.USER，第 4 次对象输入应新增 1 帧');

    assert.equal(userFrames[0].text, '对象输入带图');
    assert.deepEqual(userFrames[0].attachments, [ref1]);
    assert.equal('stagedPath' in userFrames[0].attachments[0], false);
    assert.equal('base64' in userFrames[0].attachments[0], false);

    assert.equal(userFrames[1].text, '字符串输入带图');
    assert.deepEqual(userFrames[1].attachments, [ref2]);
    assert.equal('stagedPath' in userFrames[1].attachments[0], false);

    assert.equal(userFrames[2].text, '读取附件文档');
    assert.deepEqual(userFrames[2].attachments, [fileRefClean]);
    assert.equal('stagedPath' in userFrames[2].attachments[0], false);
    assert.equal('base64' in userFrames[2].attachments[0], false);

    assert.equal(seenOpts.length, 4);
    assert.deepEqual(seenOpts[0].attachments, [ref1]);
    assert.deepEqual(seenOpts[1].attachments, [ref2]);
    assert.deepEqual(seenOpts[2].attachments, [ref1]);
    assert.equal('stagedPath' in seenOpts[2].attachments[0], false);
    assert.deepEqual(seenOpts[3].attachments, [fileRefClean]);
    assert.equal('stagedPath' in seenOpts[3].attachments[0], false);
    assert.equal('base64' in seenOpts[3].attachments[0], false);
  } finally {
    try { store.closeAll?.(); } catch { /* ignore */ }
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
