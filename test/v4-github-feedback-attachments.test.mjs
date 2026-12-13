// test/v4-github-feedback-attachments.test.mjs
// AgentSoul v4 社区反馈拖拽附件 & 一键 GitHub CLI Issue/PR 回归测试：
//   1. 纯 Node.js PNG / JPEG / WebP 元数据与 EXIF 剥离验证
//   2. 扩展名/魔数伪造、可执行文件夹带、SVG 脚本、Zip Slip、体积/数量超限拦截
//   3. 文本/日志/补丁/文件名隐私与凭据脱敏门禁
//   4. 预览即提交 contentHash 绑定 mode + title + body + attachments(sha256, name)
//   5. Issue 模式：小文本内联 + 大日志 secret gist + 图片 fork asset 上传 + 部分失败诚实降级
//   6. PR 模式（POST /api/github/issue mode='pr' 与 POST /api/github/pr / handleGithubPr）：
//      安全白名单路径校验、拦截 .github/workflows / .githooks / .. 穿越、完整 mock gh/git 链路、幂等与降级
// 所有测试数据均为明显的假值并采用拼接写法，绝不触碰真实进程或网络。

import test, { beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import { EventEmitter } from 'node:events';

import {
  GITHUB_COLLAB_WRITE_ROUTES,
  isGithubCollabPath,
  handleGithubCollabApi,
  handleGithubPr,
  stripImageMetadata,
  stripPngMetadata,
  stripJpegMetadata,
  stripWebpMetadata,
  validateAndSanitizeAttachments,
  validatePrTargetPath,
  validatePatchTargets,
  computeIssueContentHash,
  MAX_ATTACHMENTS_COUNT,
  MAX_SINGLE_ATTACHMENT_BYTES,
  MAX_INLINE_TEXT_ATTACHMENT_BYTES,
  __resetGithubCollabStateForTests,
} from '../src/web/github-collab-http.mjs';

const ALLOW = { ok: () => true };
const FAKE_GH = 'gh-fake-bin';
const FAKE_GIT = 'git-fake-bin';
const FAKE_ID = { homeDir: '/tmp/fakeuser_example', userName: 'fakeuser_example' };

// ── HTTP / Stub 辅助 ────────────────────────────────────────────────────────

function makeMockReq({ method = 'POST', body = null, remoteAddress = '127.0.0.1' } = {}) {
  const req = new EventEmitter();
  req.method = method;
  req.headers = {};
  req.socket = { remoteAddress };
  req.destroy = () => {};
  process.nextTick(() => {
    if (body !== null && body !== undefined) {
      const payload = typeof body === 'string' ? body : JSON.stringify(body);
      req.emit('data', Buffer.from(payload, 'utf8'));
    }
    req.emit('end');
  });
  return req;
}

function makeMockRes() {
  return {
    statusCode: 0,
    bodyText: '',
    writableEnded: false,
    headersSent: false,
    writeHead(code) {
      this.statusCode = code;
      this.headersSent = true;
    },
    end(chunk) {
      if (chunk !== undefined) this.bodyText += String(chunk);
      this.writableEnded = true;
    },
  };
}

async function callApi(opts, deps = {}, handler = handleGithubCollabApi) {
  const req = makeMockReq(opts);
  const res = makeMockRes();
  const url = new URL(opts.url || '/api/github/issue', 'http://127.0.0.1:7310');
  const effDeps = {
    auth: ALLOW,
    readonly: false,
    ghExe: FAKE_GH,
    gitExe: FAKE_GIT,
    existsSyncFn: () => true,
    identity: FAKE_ID,
    ...deps,
  };
  const handled = await handler(req, res, url, effDeps);
  return {
    handled,
    status: res.statusCode,
    body: res.bodyText ? JSON.parse(res.bodyText) : null,
  };
}

function makeCliStub(handlers = {}) {
  const calls = [];
  const fn = async (file, args, opts) => {
    calls.push({ file, args: [...args], opts: { ...(opts || {}) } });
    if (args[0] === '--version') return 'gh version 2.99.0 (FAKE)\n';
    if (args[0] === 'auth' && args[1] === 'status') {
      if (handlers.auth) return handlers.auth(args, opts);
      return 'github.com\n  Logged in to github.com account fake-contrib (keyring)\n';
    }
    const key2 = args.slice(0, 2).join(' ');
    const key1 = args[0];
    if (handlers[key2]) return handlers[key2](args, opts, calls);
    if (handlers[key1]) return handlers[key1](args, opts, calls);
    if (handlers.default) return handlers.default(args, opts, calls);
    return '';
  };
  return {
    fn,
    calls,
    find: (pred) => calls.filter(pred),
  };
}

// ── 最小二进制夹具构造器（零外部依赖） ───────────────────────────────────────

function makePngChunk(type, dataBuf) {
  const typeBuf = Buffer.from(type, 'ascii');
  const lenBuf = Buffer.alloc(4);
  lenBuf.writeUInt32BE(dataBuf.length, 0);
  const crcBuf = Buffer.alloc(4, 0x11);
  return Buffer.concat([lenBuf, typeBuf, dataBuf, crcBuf]);
}

function buildTestPng({ withMetadata = true } = {}) {
  const sig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(1, 0);
  ihdr.writeUInt32BE(1, 4);
  ihdr[8] = 8;
  ihdr[9] = 2;
  const chunks = [sig, makePngChunk('IHDR', ihdr)];
  if (withMetadata) {
    chunks.push(makePngChunk('tEXt', Buffer.from('Author\0GPS_SECRET_31.2304N_121.4737E', 'utf8')));
    chunks.push(makePngChunk('iTXt', Buffer.from('Comment\0\0\0\0\0CameraSerial_998877', 'utf8')));
    chunks.push(makePngChunk('eXIf', Buffer.from('Exif\0\0MM\x00\x2aFAKE_GPS_TAG', 'binary')));
    chunks.push(makePngChunk('tIME', Buffer.from([0x07, 0xea, 12, 13, 4, 5, 6])));
  }
  chunks.push(makePngChunk('IDAT', Buffer.from([0x78, 0x9c, 0x63, 0x00, 0x00, 0x00, 0x02, 0x00, 0x01])));
  chunks.push(makePngChunk('IEND', Buffer.alloc(0)));
  return Buffer.concat(chunks);
}

function makeJpegSeg(markerByte, payload) {
  const len = payload.length + 2;
  const head = Buffer.alloc(4);
  head[0] = 0xff;
  head[1] = markerByte;
  head.writeUInt16BE(len, 2);
  return Buffer.concat([head, payload]);
}

function buildTestJpeg({ withExif = true } = {}) {
  const parts = [
    Buffer.from([0xff, 0xd8]), // SOI
    makeJpegSeg(0xe0, Buffer.from('JFIF\0\x01\x01\x00\x00\x01\x00\x01\x00\x00', 'binary')), // APP0
  ];
  if (withExif) {
    parts.push(makeJpegSeg(0xe1, Buffer.from('Exif\0\0GPS_LAT_39.9042_FAKE_CAMERA', 'utf8'))); // APP1
    parts.push(makeJpegSeg(0xed, Buffer.from('Photoshop 3.0 FAKE_IPTC_DATA', 'utf8'))); // APP13
    parts.push(makeJpegSeg(0xfe, Buffer.from('LOCAL_EDITOR_COMMENT_SECRET', 'utf8'))); // COM
  }
  parts.push(makeJpegSeg(0xdb, Buffer.alloc(65, 1))); // DQT
  parts.push(Buffer.from([0xff, 0xda, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3f, 0x00])); // SOS
  parts.push(Buffer.from([0x12, 0x34, 0x56, 0xff, 0xd9])); // Scan + EOI
  return Buffer.concat(parts);
}

function buildTestWebp({ withExif = true } = {}) {
  const mkChunk = (fourcc, data) => {
    const head = Buffer.alloc(8);
    head.write(fourcc, 0, 'ascii');
    head.writeUInt32LE(data.length, 4);
    const pad = (data.length & 1) ? Buffer.from([0x00]) : Buffer.alloc(0);
    return Buffer.concat([head, data, pad]);
  };
  const vp8xPayload = Buffer.alloc(10);
  vp8xPayload[0] = withExif ? (0x08 | 0x04) : 0x00;
  const chunks = [
    mkChunk('VP8X', vp8xPayload),
    mkChunk('VP8 ', Buffer.from([0x30, 0x01, 0x00, 0x9d, 0x01, 0x2a, 0x01, 0x00, 0x01, 0x00])),
  ];
  if (withExif) {
    chunks.push(mkChunk('EXIF', Buffer.from('EXIF_WEBP_GPS_SECRET_DATA', 'utf8')));
    chunks.push(mkChunk('XMP ', Buffer.from('<x:xmpmeta>FAKE_XMP_AUTHOR</x:xmpmeta>', 'utf8')));
  }
  const payload = Buffer.concat(chunks);
  const riff = Buffer.alloc(12);
  riff.write('RIFF', 0, 'ascii');
  riff.writeUInt32LE(4 + payload.length, 4);
  riff.write('WEBP', 8, 'ascii');
  return Buffer.concat([riff, payload]);
}

function buildMinimalZip(entryName, contentText = 'hello') {
  const nameBuf = Buffer.from(entryName, 'utf8');
  const dataBuf = Buffer.from(contentText, 'utf8');
  const lfh = Buffer.alloc(30);
  lfh.writeUInt32LE(0x04034b50, 0);
  lfh.writeUInt16LE(20, 4);
  lfh.writeUInt32LE(dataBuf.length, 18);
  lfh.writeUInt32LE(dataBuf.length, 22);
  lfh.writeUInt16LE(nameBuf.length, 26);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  return Buffer.concat([lfh, nameBuf, dataBuf, eocd]);
}

beforeEach(() => {
  __resetGithubCollabStateForTests();
});

// ═══════════════════════════════════════════════════════════════════════════
// 一、纯 Node.js 图片 EXIF / 元数据剥离（PNG / JPEG / WebP）
// ═══════════════════════════════════════════════════════════════════════════

test('EXIF 剥离：PNG 移除 tEXt / iTXt / eXIf / tIME 块并保留有效图像结构', () => {
  const raw = buildTestPng({ withMetadata: true });
  assert.ok(raw.includes(Buffer.from('GPS_SECRET_31.2304N_121.4737E')));
  const res = stripPngMetadata(raw);
  assert.equal(res.exifStripped, true);
  assert.deepEqual(res.removedChunks.sort(), ['eXIf', 'iTXt', 'tEXt', 'tIME']);
  assert.ok(!res.buffer.includes(Buffer.from('GPS_SECRET')));
  assert.ok(!res.buffer.includes(Buffer.from('CameraSerial')));
  assert.ok(!res.buffer.includes(Buffer.from('FAKE_GPS_TAG')));
  assert.ok(res.buffer.includes(Buffer.from('IHDR')));
  assert.ok(res.buffer.includes(Buffer.from('IDAT')));
  assert.ok(res.buffer.includes(Buffer.from('IEND')));
  // 二次剥离幂等
  const again = stripImageMetadata(res.buffer, '.png');
  assert.equal(again.exifStripped, false);
  assert.ok(again.buffer.equals(res.buffer));
});

test('EXIF 剥离：JPEG 移除 APP1–APP15 与 COM，保留 JFIF(APP0) 与扫描流', () => {
  const raw = buildTestJpeg({ withExif: true });
  assert.ok(raw.includes(Buffer.from('GPS_LAT_39.9042_FAKE_CAMERA')));
  const res = stripJpegMetadata(raw);
  assert.equal(res.exifStripped, true);
  assert.deepEqual(res.removedMarkers, ['APP1', 'APP13', 'COM']);
  assert.ok(!res.buffer.includes(Buffer.from('GPS_LAT')));
  assert.ok(!res.buffer.includes(Buffer.from('FAKE_IPTC_DATA')));
  assert.ok(!res.buffer.includes(Buffer.from('LOCAL_EDITOR_COMMENT')));
  assert.ok(res.buffer.includes(Buffer.from('JFIF')));
  assert.equal(res.buffer[0], 0xff);
  assert.equal(res.buffer[1], 0xd8);
  assert.equal(res.buffer[res.buffer.length - 2], 0xff);
  assert.equal(res.buffer[res.buffer.length - 1], 0xd9);
});

test('EXIF 剥离：WebP 移除 EXIF / XMP 块并清除 VP8X 标志位与更新 RIFF 长度', () => {
  const raw = buildTestWebp({ withExif: true });
  const res = stripWebpMetadata(raw);
  assert.equal(res.exifStripped, true);
  assert.ok(!res.buffer.includes(Buffer.from('EXIF_WEBP_GPS')));
  assert.ok(!res.buffer.includes(Buffer.from('FAKE_XMP_AUTHOR')));
  assert.equal(res.buffer.readUInt32LE(4), res.buffer.length - 8);
  // VP8X flags byte at offset 12 + 8 = 20 should have EXIF/XMP bits cleared
  assert.equal(res.buffer[20] & (0x08 | 0x04), 0);
});

// ═══════════════════════════════════════════════════════════════════════════
// 二、魔数欺骗 / 可执行文件 / SVG XSS / Zip Slip / 上限拦截
// ═══════════════════════════════════════════════════════════════════════════

test('安全门禁：拦截魔数伪造、PE/ELF 伪装文本、非法扩展名、SVG 脚本、Zip Slip 与路径穿越文件名', async () => {
  const mzBuf = Buffer.from([0x4d, 0x5a, 0x90, 0x00, 0x03, 0x00]);
  const elfBuf = Buffer.from([0x7f, 0x45, 0x4c, 0x46, 0x02, 0x01]);
  const badCases = [
    { name: 'spoof.png', mime: 'image/png', contentBase64: mzBuf.toString('base64') },
    { name: 'spoof.jpg', mime: 'image/jpeg', contentBase64: Buffer.from('not a jpeg').toString('base64') },
    { name: 'smuggled.txt', mime: 'text/plain', contentBase64: mzBuf.toString('base64') },
    { name: 'elf.log', mime: 'text/plain', contentBase64: elfBuf.toString('base64') },
    { name: 'nul.txt', mime: 'text/plain', contentBase64: Buffer.from('abc\x00def').toString('binary') },
    { name: 'run.exe', mime: 'application/octet-stream', contentBase64: mzBuf.toString('base64') },
    { name: 'xss.svg', mime: 'image/svg+xml', contentBase64: Buffer.from('<svg><script>alert(1)</script></svg>').toString('base64') },
    { name: 'zipslip.zip', mime: 'application/zip', contentBase64: buildMinimalZip('../../evil.txt').toString('base64') },
    { name: 'exeinzip.zip', mime: 'application/zip', contentBase64: buildMinimalZip('dropper.exe').toString('base64') },
    { name: '../traversal.txt', mime: 'text/plain', contentBase64: Buffer.from('hi').toString('base64') },
    { name: 'mismatch.png', mime: 'text/plain', contentBase64: buildTestPng({ withMetadata: false }).toString('base64') },
  ];
  for (const att of badCases) {
    const r = await callApi({
      method: 'POST',
      url: '/api/github/issue',
      body: { title: 'bad att', body: 'test', dryRun: true, attachments: [att] },
    });
    assert.equal(r.status, 400, `应拒绝 ${att.name}，实际 ${r.status}: ${JSON.stringify(r.body)}`);
    assert.equal(r.body.code, 'INVALID_ATTACHMENT_TYPE', `错误码应为 INVALID_ATTACHMENT_TYPE: ${att.name}`);
  }

  // 超过 6 个附件拦截
  const seven = Array.from({ length: MAX_ATTACHMENTS_COUNT + 1 }, (_, i) => ({
    name: `f${i}.txt`,
    mime: 'text/plain',
    contentBase64: Buffer.from('ok').toString('base64'),
  }));
  assert.throws(() => validateAndSanitizeAttachments(seven), (err) => err.code === 'TOO_MANY_ATTACHMENTS');

  // 单文件超 4 MiB 拦截
  const tooBig = Buffer.alloc(MAX_SINGLE_ATTACHMENT_BYTES + 16, 0x41);
  assert.throws(
    () => validateAndSanitizeAttachments([{ name: 'huge.log', mime: 'text/plain', contentBase64: tooBig.toString('base64') }]),
    (err) => err.code === 'ATTACHMENT_TOO_LARGE',
  );

  // 无附件大请求体仍受 256 KB 限制
  const bloatedNoAtt = await callApi({
    method: 'POST',
    url: '/api/github/issue',
    body: { title: 't', body: 'a'.repeat(300 * 1024), dryRun: true },
  });
  assert.equal(bloatedNoAtt.status, 413);
});

// ═══════════════════════════════════════════════════════════════════════════
// 三、文本/日志脱敏 + contentHash 绑定附件与模式
// ═══════════════════════════════════════════════════════════════════════════

test('脱敏与 contentHash：文本附件擦除凭据/邮箱/IP/路径，增删改附件或切模式立刻使 contentHash 变化', async () => {
  const fakeKey = 'sk-' + 'FAKEtestKey0123456789abcdef';
  const fakeMail = 'alice.fake' + '@' + 'example.org';
  const fakeIp = '10.20.' + '30.40';
  const logText = [
    `Authorization: Bearer FAKEbearerTokenEXAMPLE123456`,
    `api_key=${fakeKey}`,
    `contact=${fakeMail} host=${fakeIp}`,
    `path=${FAKE_ID.homeDir}/secret.conf`,
  ].join('\n');

  const dryNoAtt = await callApi({
    method: 'POST',
    url: '/api/github/issue',
    body: { title: 'Crash log', body: 'See attached', includeDiagnostics: false, dryRun: true },
  });
  assert.equal(dryNoAtt.status, 200);
  const hash0 = dryNoAtt.body.contentHash;

  const dryWithLog = await callApi({
    method: 'POST',
    url: '/api/github/issue',
    body: {
      title: 'Crash log',
      body: 'See attached',
      includeDiagnostics: false,
      dryRun: true,
      attachments: [
        { name: `${fakeMail}-crash.log`, mime: 'text/plain', contentBase64: Buffer.from(logText, 'utf8').toString('base64') },
      ],
    },
  });
  assert.equal(dryWithLog.status, 200);
  assert.equal(dryWithLog.body.verifiedClean, true);
  assert.ok(dryWithLog.body.blockedSecretsCount >= 2);
  assert.ok(!dryWithLog.body.body.includes(fakeKey));
  assert.ok(!dryWithLog.body.body.includes(fakeMail));
  assert.ok(!dryWithLog.body.body.includes(fakeIp));
  assert.ok(!dryWithLog.body.body.includes(FAKE_ID.homeDir));
  assert.ok(dryWithLog.body.body.includes('[REDACTED_SECRET]'));
  assert.equal(dryWithLog.body.attachmentsAudit.length, 1);
  assert.ok(!dryWithLog.body.attachmentsAudit[0].name.includes(fakeMail), '文件名里的邮箱也应被脱敏');
  assert.notEqual(dryWithLog.body.contentHash, hash0, '添加附件必须改变 contentHash');

  // 修改附件字节内容 -> contentHash 变化
  const dryModLog = await callApi({
    method: 'POST',
    url: '/api/github/issue',
    body: {
      title: 'Crash log',
      body: 'See attached',
      includeDiagnostics: false,
      dryRun: true,
      attachments: [
        { name: `${fakeMail}-crash.log`, mime: 'text/plain', contentBase64: Buffer.from(logText + '\nextra', 'utf8').toString('base64') },
      ],
    },
  });
  assert.notEqual(dryModLog.body.contentHash, dryWithLog.body.contentHash);

  // 切换 PR 模式 -> contentHash 变化
  const dryPr = await callApi({
    method: 'POST',
    url: '/api/github/issue',
    body: { mode: 'pr', title: 'Crash log', body: 'See attached', includeDiagnostics: false, dryRun: true },
  });
  assert.equal(dryPr.status, 200);
  assert.equal(dryPr.body.submissionMode, 'pr');
  assert.notEqual(dryPr.body.contentHash, hash0);

  // 直接核验 computeIssueContentHash 对无附件纯 Issue 保持兼容
  assert.equal(
    computeIssueContentHash('t', 'b'),
    crypto.createHash('sha256').update(JSON.stringify(['t', 'b']), 'utf8').digest('hex'),
  );
});

// ═══════════════════════════════════════════════════════════════════════════
// 四、Issue 模式带附件（内联 + Secret Gist + Fork Asset）与诚实降级
// ═══════════════════════════════════════════════════════════════════════════

test('Issue 模式：通过 mock gh CLI 内联小日志、gist 传大日志、fork 分支传去 EXIF 截图，且参数零 shell 注入', async () => {
  const pngWithExif = buildTestPng({ withMetadata: true });
  const bigLog = 'INFO ok\n'.repeat(Math.ceil((MAX_INLINE_TEXT_ATTACHMENT_BYTES + 2048) / 8));
  const smallLog = 'WARN retry once\n';
  let uploadedPngBase64 = null;
  let gistInput = null;
  let issueBodyStdin = null;

  const stub = makeCliStub({
    'repo fork': () => '',
    api: (args, opts) => {
      if (args.includes('PUT')) {
        const parsed = JSON.parse(opts.input);
        uploadedPngBase64 = parsed.content;
        return JSON.stringify({
          content: {
            download_url: 'https://raw.githubusercontent.com/fake-contrib/dsh-agent-soul/feedback-assets/shot.png',
          },
        });
      }
      return JSON.stringify({ object: { sha: 'a'.repeat(40) } });
    },
    'gist create': (args, opts) => {
      assert.ok(args.includes('--public=false'));
      gistInput = opts.input;
      return 'https://gist.github.com/fake-contrib/1234567890abcdef\n';
    },
    'issue create': (args, opts) => {
      assert.ok(args.includes('--body-file'));
      assert.ok(args.includes('-'));
      issueBodyStdin = opts.input;
      return 'https://github.com/cyanwell/dsh-agent-soul/issues/777\n';
    },
  });

  const dry = await callApi({
    method: 'POST',
    url: '/api/github/issue',
    body: {
      title: 'UI glitch $(whoami)',
      body: 'Screenshot + logs attached',
      includeDiagnostics: false,
      dryRun: true,
      attachments: [
        { name: 'shot.png', mime: 'image/png', contentBase64: pngWithExif.toString('base64') },
        { name: 'small.log', mime: 'text/plain', contentBase64: Buffer.from(smallLog).toString('base64') },
        { name: 'large.log', mime: 'text/plain', contentBase64: Buffer.from(bigLog).toString('base64') },
      ],
    },
  }, { execFileAsyncFn: stub.fn });

  assert.equal(dry.status, 200);
  assert.equal(dry.body.attachmentsAudit.length, 3);
  assert.equal(dry.body.attachmentsAudit[0].exifStripped, true);
  assert.equal(dry.body.attachmentsAudit[1].deliveryPlan, 'inline');
  assert.equal(dry.body.attachmentsAudit[2].deliveryPlan, 'gh-gist');
  assert.ok(dry.body.body.includes('WARN retry once'), '小文本附件应内联在预览正文里');

  // 确认提交：只传 contentHash
  const sub = await callApi({
    method: 'POST',
    url: '/api/github/issue',
    body: { contentHash: dry.body.contentHash },
  }, { execFileAsyncFn: stub.fn });

  assert.equal(sub.status, 200);
  assert.equal(sub.body.mode, 'gh-cli');
  assert.equal(sub.body.issueUrl, 'https://github.com/cyanwell/dsh-agent-soul/issues/777');
  assert.equal(sub.body.attachmentsPartialFallback, false);
  assert.ok(uploadedPngBase64, '截图应经 Contents API 上传');
  const uploadedPngBuf = Buffer.from(uploadedPngBase64, 'base64');
  assert.ok(!uploadedPngBuf.includes(Buffer.from('GPS_SECRET')), '上传到 GitHub 的截图绝不含 EXIF 元数据');
  assert.ok(gistInput && gistInput.length > MAX_INLINE_TEXT_ATTACHMENT_BYTES);
  assert.ok(issueBodyStdin.includes('![shot.png](https://raw.githubusercontent.com/fake-contrib/dsh-agent-soul/feedback-assets/shot.png)'));
  assert.ok(issueBodyStdin.includes('https://gist.github.com/fake-contrib/1234567890abcdef'));
});

test('Issue 模式：附件上传失败时绝不静默丢弃，如实标记 manual-upload-required', async () => {
  const pngClean = buildTestPng({ withMetadata: false });
  const stub = makeCliStub({
    'repo fork': () => { throw new Error('fork permission denied'); },
    api: () => { throw new Error('403 forbidden'); },
    'issue create': () => 'https://github.com/cyanwell/dsh-agent-soul/issues/778\n',
  });
  const sub = await callApi({
    method: 'POST',
    url: '/api/github/issue',
    body: {
      title: 'Partial fallback check',
      body: 'Body text',
      includeDiagnostics: false,
      attachments: [{ name: 'pic.png', mime: 'image/png', contentBase64: pngClean.toString('base64') }],
    },
  }, { execFileAsyncFn: stub.fn });

  assert.equal(sub.status, 200);
  assert.equal(sub.body.mode, 'gh-cli');
  assert.equal(sub.body.attachmentsPartialFallback, true);
  assert.equal(sub.body.attachmentUploads[0].status, 'manual-upload-required');
  assert.ok(sub.body.hint.includes('部分附件未能自动上传'));
});

// ═══════════════════════════════════════════════════════════════════════════
// 五、PR 模式与 /api/github/pr：路径守卫 + 补丁拦截 + 完整 gh/git 链路 + 降级
// ═══════════════════════════════════════════════════════════════════════════

test('PR 路径守卫：拒绝 .github/workflows、.githooks、.. 穿越、src/security 与恶意 .patch', async () => {
  assert.equal(isGithubCollabPath('/api/github/pr'), true);
  assert.ok(Object.prototype.hasOwnProperty.call(GITHUB_COLLAB_WRITE_ROUTES, 'POST /api/github/pr'));

  for (const badPath of [
    '.github/workflows/ci.yml',
    '.githooks/pre-commit',
    '../outside',
    'community/submissions/../../.github/workflows',
    'src/security/write-manifest.mjs',
    'src/web/server.mjs',
    '.env.local',
  ]) {
    assert.throws(() => validatePrTargetPath(badPath), (err) => err.code === 'FORBIDDEN_PR_PATH', badPath);
    const res = await callApi({
      method: 'POST',
      url: '/api/github/pr',
      body: { title: 'Bad PR path', body: 'nope', prTargetPath: badPath, dryRun: true },
    }, {}, handleGithubPr);
    assert.equal(res.status, 400, badPath);
    assert.equal(res.body.code, 'FORBIDDEN_PR_PATH', badPath);
  }

  // 恶意 .patch 企图改 .github/workflows
  const evilPatch = [
    'diff --git a/.github/workflows/release.yml b/.github/workflows/release.yml',
    '--- a/.github/workflows/release.yml',
    '+++ b/.github/workflows/release.yml',
    '@@ -1 +1 @@',
    '-old',
    '+evil',
  ].join('\n');
  assert.throws(() => validatePatchTargets(evilPatch, 'evil.patch'), (err) => err.code === 'FORBIDDEN_PR_PATH');

  const badPatchRes = await callApi({
    method: 'POST',
    url: '/api/github/issue',
    body: {
      mode: 'pr',
      title: 'Sneaky patch',
      body: 'trying workflow',
      dryRun: true,
      attachments: [{ name: 'evil.patch', mime: 'text/x-patch', contentBase64: Buffer.from(evilPatch).toString('base64') }],
    },
  });
  assert.equal(badPatchRes.status, 400);
  assert.equal(badPatchRes.body.code, 'FORBIDDEN_PR_PATH');
});

test('PR 模式：POST /api/github/pr（及 handleGithubPr）完整 mock gh/git 链路、去 EXIF 落盘与幂等', async () => {
  const pngWithExif = buildTestPng({ withMetadata: true });
  const goodPatch = [
    'diff --git a/docs/community/tips.md b/docs/community/tips.md',
    '--- a/docs/community/tips.md',
    '+++ b/docs/community/tips.md',
    '@@ -1 +1,2 @@',
    ' # Tips',
    '+Use sanitized attachments.',
  ].join('\n');

  let writtenPngBytes = null;
  let prBodyStdin = null;
  const stub = makeCliStub({
    'repo fork': () => '',
    'repo clone': (args) => {
      const dir = args[3];
      fs.mkdirSync(dir, { recursive: true });
      return '';
    },
    checkout: () => '',
    apply: () => '',
    add: (args, opts) => {
      const expectedFile = `${opts.cwd}/community/submissions/demo-pack/shot.png`;
      if (fs.existsSync(expectedFile)) {
        writtenPngBytes = fs.readFileSync(expectedFile);
      }
      return '';
    },
    commit: () => '',
    push: () => '',
    'pr create': (args, opts) => {
      assert.ok(args.includes('--base'));
      assert.ok(args.includes('v4main'));
      assert.ok(args.includes('--body-file'));
      assert.ok(args.includes('-'));
      prBodyStdin = opts.input;
      return 'https://github.com/cyanwell/dsh-agent-soul/pull/888\n';
    },
  });

  const dry = await callApi({
    method: 'POST',
    url: '/api/github/pr',
    body: {
      title: 'docs(community): add sanitized tips',
      body: 'Adds community tips and clean screenshot.',
      prTargetPath: 'community/submissions/demo-pack',
      branchPrefix: 'docs',
      includeDiagnostics: false,
      dryRun: true,
      attachments: [
        { name: 'shot.png', mime: 'image/png', contentBase64: pngWithExif.toString('base64') },
        { name: 'tips.patch', mime: 'text/x-patch', contentBase64: Buffer.from(goodPatch).toString('base64') },
      ],
    },
  }, { execFileAsyncFn: stub.fn }, handleGithubPr);

  assert.equal(dry.status, 200);
  assert.equal(dry.body.dryRun, true);
  assert.equal(dry.body.submissionMode, 'pr');
  assert.equal(dry.body.prTargetPath, 'community/submissions/demo-pack');
  assert.equal(dry.body.attachmentsAudit.length, 2);
  assert.equal(dry.body.attachmentsAudit[0].exifStripped, true);

  // 确认提交 PR（凭 contentHash）
  const sub = await callApi({
    method: 'POST',
    url: '/api/github/pr',
    body: { contentHash: dry.body.contentHash },
  }, { execFileAsyncFn: stub.fn }, handleGithubPr);

  assert.equal(sub.status, 200);
  assert.equal(sub.body.mode, 'gh-cli');
  assert.equal(sub.body.submissionMode, 'pr');
  assert.equal(sub.body.prUrl, 'https://github.com/cyanwell/dsh-agent-soul/pull/888');
  assert.ok(sub.body.branch.startsWith('docs/'));
  assert.ok(writtenPngBytes && !writtenPngBytes.includes(Buffer.from('GPS_SECRET')), '写入 PR 分支的图片必须已剥离 EXIF');
  assert.ok(prBodyStdin && prBodyStdin.includes('Community PR Checklist'));
  assert.ok(stub.find((c) => c.args[0] === 'apply' && c.args[1] === '--check').length === 1);
  assert.ok(stub.find((c) => c.args[0] === 'pr' && c.args[1] === 'create').length === 1);

  // 10 分钟内重复提交幂等返回，不重复创建 PR
  const dup = await callApi({
    method: 'POST',
    url: '/api/github/pr',
    body: { contentHash: dry.body.contentHash },
  }, { execFileAsyncFn: stub.fn }, handleGithubPr);
  assert.equal(dup.status, 200);
  assert.equal(dup.body.idempotent, true);
  assert.equal(dup.body.prUrl, 'https://github.com/cyanwell/dsh-agent-soul/pull/888');
  assert.equal(stub.find((c) => c.args[0] === 'pr' && c.args[1] === 'create').length, 1);
});

test('优雅降级：未安装 gh CLI 时，Issue 带附件与 PR 模式均安全降级为 Web 预填引导', async () => {
  const noGhDeps = {
    ghExe: 'nonexistent-gh-cli',
    existsSyncFn: () => false,
    execFileAsyncFn: async () => { throw new Error('ENOENT'); },
  };
  const png = buildTestPng({ withMetadata: false });

  const issueFb = await callApi({
    method: 'POST',
    url: '/api/github/issue',
    body: {
      title: 'Offline report',
      body: 'Cannot reach gh',
      includeDiagnostics: false,
      attachments: [{ name: 'cap.png', mime: 'image/png', contentBase64: png.toString('base64') }],
    },
  }, noGhDeps);
  assert.equal(issueFb.status, 200);
  assert.equal(issueFb.body.mode, 'web-fallback');
  assert.ok(issueFb.body.prefillUrl.startsWith('https://github.com/'));
  assert.equal(issueFb.body.attachmentsPartialFallback, true);
  assert.equal(issueFb.body.attachmentUploads[0].status, 'manual-upload-required');

  const prFb = await callApi({
    method: 'POST',
    url: '/api/github/pr',
    body: {
      title: 'Offline PR',
      body: 'No gh installed',
      includeDiagnostics: false,
    },
  }, noGhDeps, handleGithubPr);
  assert.equal(prFb.status, 200);
  assert.equal(prFb.body.mode, 'web-fallback');
  assert.equal(prFb.body.submissionMode, 'pr');
  assert.ok(prFb.body.webPrUrl.startsWith('https://github.com/'));
});
