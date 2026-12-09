// test/github-collab-audit.test.mjs
// v2.6.0 审计修复回归（src/web/github-collab-http.mjs）：
//   1. 漏擦形态补齐（Cookie / Authorization / ?token= / JWT / 智谱 key / 邮箱 / IPv4 / QQ / 本机目录与用户名）
//   2. 预览即提交：dryRun 返回 contentHash，真提交凭 hash 原样提交缓存内容，过期 410 PREVIEW_EXPIRED
//   3. status 60 秒缓存 + 并发合并 + 异步探测；提交单飞锁 409 BUSY；10 分钟幂等
//   4. 正文经 stdin（--body-file -）传给 gh；最终正文超 GitHub 上限 400 BODY_TOO_LONG
//   5. 写端点未注入鉴权依赖时默认拒绝
// 全部 gh / git 调用都经 deps 注入的桩完成，绝不起真实进程、绝不联网。
// 测试数据一律是明显的假值（含 FAKE / EXAMPLE / test），并用拼接避免源码字面量触发仓库隐私门禁。

import test, { beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { EventEmitter } from 'node:events';

import {
  handleGithubCollabApi,
  sanitizeCollaboratorText,
  computeIssueContentHash,
  getGhStatusCached,
  __resetGithubCollabStateForTests,
  GH_STATUS_CACHE_TTL_MS,
  ISSUE_PREVIEW_TTL_MS,
  SUBMISSION_IDEMPOTENCY_TTL_MS,
  MAX_FINAL_ISSUE_BODY_CHARS,
} from '../src/web/github-collab-http.mjs';

// ── 测试辅助 ────────────────────────────────────────────────────────────────

function makeMockReq({ method = 'GET', body = null, remoteAddress = '127.0.0.1' } = {}) {
  const req = new EventEmitter();
  req.method = method;
  req.headers = {};
  req.socket = { remoteAddress };
  req.destroy = () => {};
  process.nextTick(() => {
    if (body !== null && body !== undefined) {
      req.emit('data', Buffer.from(typeof body === 'string' ? body : JSON.stringify(body), 'utf8'));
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

async function call(opts, deps) {
  const req = makeMockReq(opts);
  const res = makeMockRes();
  const url = new URL(opts.url || '/', 'http://127.0.0.1:7310');
  const handled = await handleGithubCollabApi(req, res, url, deps);
  return { handled, status: res.statusCode, body: res.bodyText ? JSON.parse(res.bodyText) : null };
}

const ALLOW = { ok: () => true };
const FAKE_GH = 'C:\\FAKE-gh\\gh.exe';
const R = { literals: [] };
const FAKE_ID = { homeDir: 'D:\\Profiles\\fakeuser_example', userName: 'fakeuser_example' };

/** 可编排的 gh / git 异步桩：记录每次调用（含 stdin），按 handlers 返回或抛错。 */
function makeGhStub(handlers = {}) {
  const calls = [];
  const fn = async (file, args, opts) => {
    calls.push({ file, args: [...args], opts: { ...(opts || {}) } });
    if (args[0] === '--version') return 'gh version 2.99.0 (FAKE)\n';
    if (args[0] === 'auth' && args[1] === 'status') {
      if (handlers.auth) return handlers.auth(args, opts);
      return 'github.com\n  Logged in to github.com account fake-contrib (keyring)\n';
    }
    const key = args.slice(0, 2).join(' ');
    if (handlers[key]) return handlers[key](args, opts, calls);
    if (handlers.default) return handlers.default(args, opts, calls);
    return '';
  };
  return { fn, calls, count: (key) => calls.filter((c) => c.args.slice(0, 2).join(' ') === key).length };
}

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

function baseDeps(extra = {}) {
  return {
    auth: ALLOW,
    readonly: false,
    ghExe: FAKE_GH,
    existsSyncFn: () => true,
    ...extra,
  };
}

beforeEach(() => {
  __resetGithubCollabStateForTests();
});

// ═══════════════════════════════════════════════════════════════════════════
// 一、脱敏规则补齐
// ═══════════════════════════════════════════════════════════════════════════

test('脱敏：设备 Cookie / X-Chat-Token / ?token= / JWT / 智谱 key / Basic / 键名 全部擦除且 verifiedClean', () => {
  const chatCookie = 'FAKEchatCookie' + 'EXAMPLE_abc123';
  const mainToken = 'FAKEmainToken' + 'EXAMPLE_0123456789';
  const jwt = ['eyJhbGciOiJIUzI1NiJ9', 'eyJzdWIiOiJGQUtFIn0', 'FAKEsignatureEXAMPLE'].join('.');
  const zhipu = 'abcdef0123456789abcdef0123456789' + '.' + 'FAKEexampleKEY01';
  const basic = 'ZmFrZTp0ZXN0' + 'RVhBTVBMRQ==';
  const cases = [
    { text: 'Cookie: as_chat=' + chatCookie + '; theme=dark', gone: [chatCookie, 'theme=dark'] },
    { text: 'Set-Cookie: as_chat=' + chatCookie + '; Path=/; HttpOnly', gone: [chatCookie] },
    { text: 'X-Chat-Token: ' + 'FAKEchatToken' + 'EXAMPLE123456', gone: ['FAKEchatTokenEXAMPLE123456'] },
    { text: 'open http://127.0.0.1:7310/?token=' + mainToken + '&view=1', gone: [mainToken], kept: ['127.0.0.1:7310', '&view=1'] },
    { text: 'jwt ' + jwt, gone: [jwt, 'eyJ'] },
    { text: 'zhipu ' + zhipu + ' end', gone: [zhipu], kept: [' end'] },
    { text: 'Authorization: Basic ' + basic, gone: [basic, 'Basic'] },
    { text: '{"authorization":"Bearer ' + 'FAKEbearer' + 'EXAMPLE1234567890","next":"keep"}', gone: ['FAKEbearerEXAMPLE1234567890'], kept: ['"next":"keep"'] },
    { text: 'refresh_token=FAKErefresh' + 'EXAMPLE99 session: FAKEsession' + 'EXAMPLE88', gone: ['FAKErefreshEXAMPLE99', 'FAKEsessionEXAMPLE88'] },
    { text: 'x-api-key: FAKEapiKey' + 'EXAMPLE77', gone: ['FAKEapiKeyEXAMPLE77'] },
    { text: 'as_chat=' + chatCookie, gone: [chatCookie] },
  ];
  for (const c of cases) {
    const r = sanitizeCollaboratorText(c.text, 't.md', R, { identity: FAKE_ID });
    for (const g of c.gone) assert.ok(!r.text.includes(g), `应擦除 ${g}：${r.text}`);
    for (const k of c.kept || []) assert.ok(r.text.includes(k), `应保留 ${k}：${r.text}`);
    assert.ok(r.text.includes('[REDACTED_SECRET]'), r.text);
    assert.ok(r.blockedSecretsCount >= 1, c.text);
    assert.equal(r.verifiedClean, true, c.text);
  }
});

test('脱敏：邮箱 / 非回环 IPv4 / QQ 行文写法擦除；回环地址、版本号、时间戳不误伤', () => {
  const email = 'fake.tester' + '@' + 'example.com';
  const lan = '192.168.' + '50.23';
  const qqDigits = '83920' + '1746';
  const group = '73920' + '1846';
  const text = [
    'mail ' + email + ' please',
    'lan ' + lan + ' loop 127.0.0.1 bind 0.0.0.0 ver v1.2.3.4 build 10.0.19045.3803 os 10.0.19045',
    'QQ ' + qqDigits + ' / 群' + group + ' / QQ群：' + group,
    'ts QQ ' + '1733712345678',
  ].join('\n');
  const r = sanitizeCollaboratorText(text, 't.md', R, { identity: FAKE_ID });
  assert.ok(!r.text.includes(email));
  assert.ok(r.text.includes('[REDACTED_EMAIL]'));
  assert.ok(!r.text.includes(lan));
  assert.ok(r.text.includes('[REDACTED_IP]'));
  for (const kept of ['127.0.0.1', '0.0.0.0', 'v1.2.3.4', '10.0.19045.3803', 'os 10.0.19045', '1733712345678']) {
    assert.ok(r.text.includes(kept), '不应误伤：' + kept);
  }
  assert.ok(!r.text.includes(qqDigits) && !r.text.includes(group));
  assert.ok(r.text.includes('QQ [REDACTED_QQ]') && r.text.includes('群[REDACTED_QQ]'));
  assert.ok(r.redactedPrivacyCount >= 5);
  assert.equal(r.verifiedClean, true);
});

test('脱敏：本机用户目录字面量（正反斜杠 / JSON 转义）与系统用户名；过短 / 通用用户名不全文替换；规则幂等', () => {
  const home = FAKE_ID.homeDir;
  const text = [
    'saved ' + home + '\\cfg.json',
    'posix-ish ' + home.replace(/\\/g, '/') + '/x',
    'json "' + home.replace(/\\/g, '\\\\') + '\\\\y"',
    'by fakeuser_example (fakeuser_example-pc), not fakeuser_example2',
  ].join('\n');
  const r = sanitizeCollaboratorText(text, 't.md', R, { identity: FAKE_ID });
  assert.ok(!r.text.includes('fakeuser_example\\') && !r.text.includes('fakeuser_example/'), r.text);
  assert.ok(r.text.includes('saved <HOME>\\cfg.json'), r.text);
  assert.ok(r.text.includes('<HOME>/x'), r.text);
  assert.ok(r.text.includes('"<HOME>\\\\y"'), r.text);
  assert.ok(r.text.includes('by <USER> (<USER>-pc)'), r.text);
  assert.ok(r.text.includes('fakeuser_example2'), '用户名只按完整词替换');
  assert.equal(r.verifiedClean, true);

  // 过短（<3）与通用用户名：不做全文替换，避免误抹正常词汇
  const short = sanitizeCollaboratorText('ab admin abc', 't.md', R, { identity: { homeDir: '', userName: 'ab' } });
  assert.equal(short.text, 'ab admin abc');
  const generic = sanitizeCollaboratorText('the admin panel', 't.md', R, { identity: { homeDir: '', userName: 'admin' } });
  assert.equal(generic.text, 'the admin panel');

  // 幂等：对已脱敏文本再跑一遍零改动、仍 verifiedClean
  const again = sanitizeCollaboratorText(r.text, 't.md', R, { identity: FAKE_ID });
  assert.equal(again.text, r.text);
  assert.equal(again.changed, false);
  assert.equal(again.verifiedClean, true);
});

// ═══════════════════════════════════════════════════════════════════════════
// 二、鉴权默认拒绝
// ═══════════════════════════════════════════════════════════════════════════

test('鉴权：未注入 auth / checkAuth 时写端点默认 401；显式放行后可用；只读 status 不受影响', async () => {
  const stub = makeGhStub();
  const noAuth = await call({ method: 'POST', url: '/api/github/diagnostics', body: {} }, {
    ghExe: FAKE_GH, existsSyncFn: () => true, execFileAsyncFn: stub.fn,
  });
  assert.equal(noAuth.status, 401);
  assert.equal(noAuth.body.code, 'UNAUTHORIZED');

  const viaCheck = await call({ method: 'POST', url: '/api/github/diagnostics', body: {} }, {
    ghExe: FAKE_GH, existsSyncFn: () => true, execFileAsyncFn: stub.fn, checkAuth: () => true, readonly: false,
  });
  assert.equal(viaCheck.status, 200);
  assert.equal(viaCheck.body.ok, true);

  const denied = await call({ method: 'POST', url: '/api/github/issue', body: { title: 't', body: 'b', dryRun: true } }, {
    auth: { ok: () => false },
  });
  assert.equal(denied.status, 401);

  const status = await call({ method: 'GET', url: '/api/github/status' }, {
    ghExe: FAKE_GH, existsSyncFn: () => true, execFileAsyncFn: stub.fn,
  });
  assert.equal(status.status, 200);
  assert.equal(status.body.installed, true);
});

// ═══════════════════════════════════════════════════════════════════════════
// 三、status 缓存 / 并发合并 / 异步探测
// ═══════════════════════════════════════════════════════════════════════════

test('status：60 秒缓存、过期重探、?fresh=1 仅带 token 时生效、并发合并、路由不走同步 execFileSync', async () => {
  let clock = 1_000_000;
  const stub = makeGhStub();
  const deps = {
    ghExe: FAKE_GH,
    existsSyncFn: () => true,
    execFileAsyncFn: stub.fn,
    execFileSyncFn: () => { throw new Error('HTTP 路由不得使用同步 execFileSync'); },
    nowFn: () => clock,
  };
  const probes = () => stub.count('--version');

  const r1 = await call({ method: 'GET', url: '/api/github/status' }, deps);
  assert.equal(r1.status, 200);
  assert.equal(r1.body.installed, true);
  assert.equal(r1.body.authenticated, true);
  assert.equal(r1.body.cached, false);
  assert.equal(probes(), 1);

  const r2 = await call({ method: 'GET', url: '/api/github/status' }, deps);
  assert.equal(r2.body.cached, true);
  assert.equal(probes(), 1, '缓存期内不再起子进程');

  // 未带 token 的 ?fresh=1 不能绕过缓存（防跨站反复触发）
  const r3 = await call({ method: 'GET', url: '/api/github/status?fresh=1' }, deps);
  assert.equal(r3.body.cached, true);
  assert.equal(probes(), 1);

  // 带有效 token 的 ?fresh=1 重新探测
  const r4 = await call({ method: 'GET', url: '/api/github/status?fresh=1' }, { ...deps, auth: ALLOW });
  assert.equal(r4.body.cached, false);
  assert.equal(probes(), 2);

  clock += GH_STATUS_CACHE_TTL_MS + 1;
  const r5 = await call({ method: 'GET', url: '/api/github/status' }, deps);
  assert.equal(r5.body.cached, false);
  assert.equal(probes(), 3, 'TTL 过后重新探测');

  // 并发：同一时刻多个探测合并成一次
  __resetGithubCollabStateForTests();
  const gate = deferred();
  const slowStub = makeGhStub();
  const slowFn = async (file, args, opts) => {
    if (args[0] === '--version') await gate.promise;
    return slowStub.fn(file, args, opts);
  };
  const slowDeps = { ghExe: FAKE_GH, existsSyncFn: () => true, execFileAsyncFn: slowFn };
  const p1 = getGhStatusCached(slowDeps);
  const p2 = getGhStatusCached(slowDeps);
  const p3 = call({ method: 'GET', url: '/api/github/status' }, slowDeps);
  await new Promise((r) => setTimeout(r, 10));
  gate.resolve();
  const [s1, s2, s3] = await Promise.all([p1, p2, p3]);
  assert.equal(s1.installed, true);
  assert.equal(s2.installed, true);
  assert.equal(s3.body.installed, true);
  assert.equal(slowStub.count('--version'), 1, '并发探测只起一次');
});

// ═══════════════════════════════════════════════════════════════════════════
// 四、预览即提交（contentHash）+ stdin 正文 + 幂等
// ═══════════════════════════════════════════════════════════════════════════

test('Issue：dryRun 返回最终全文与 contentHash；带 hash 真提交原样提交缓存内容、不重收诊断；重试幂等；过期 410', async () => {
  let clock = 5_000_000;
  let aurabotCalls = 0;
  let issueNo = 100;
  const stub = makeGhStub({
    'issue create': () => `https://github.com/cyanwell/dsh-agent-soul/issues/${++issueNo}\n`,
  });
  const deps = baseDeps({
    execFileAsyncFn: stub.fn,
    nowFn: () => clock,
    aurabotStatus: () => {
      aurabotCalls += 1;
      return { enabled: true, lastErrorCode: 'E_FAKE_TEST_' + aurabotCalls };
    },
  });
  const mail = 'fake.reporter' + '@' + 'example.com';

  const dry = await call({
    method: 'POST',
    url: '/api/github/issue',
    body: { title: 'Crash on start', body: 'Steps: open app. Contact ' + mail, category: 'bug', includeDiagnostics: true, dryRun: true },
  }, deps);
  assert.equal(dry.status, 200);
  assert.equal(dry.body.dryRun, true);
  assert.equal(aurabotCalls, 1);
  assert.ok(!dry.body.body.includes(mail));
  assert.ok(dry.body.body.includes('E_FAKE_TEST_1'), '预览正文含诊断包');
  assert.match(dry.body.contentHash, /^[a-f0-9]{64}$/);
  assert.equal(dry.body.contentHash, computeIssueContentHash(dry.body.title, dry.body.body));
  assert.equal(
    dry.body.contentHash,
    crypto.createHash('sha256').update(JSON.stringify([dry.body.title, dry.body.body]), 'utf8').digest('hex'),
  );
  assert.equal(dry.body.previewExpiresInSec, Math.round(ISSUE_PREVIEW_TTL_MS / 1000));
  assert.equal(stub.count('issue create'), 0);

  // 真提交：只带 contentHash（其余字段即使传了也被忽略），提交的就是预览那一份
  clock += 60 * 1000;
  const sub = await call({
    method: 'POST',
    url: '/api/github/issue',
    body: { contentHash: dry.body.contentHash, title: 'IGNORED', body: 'IGNORED', includeDiagnostics: true },
  }, deps);
  assert.equal(sub.status, 200);
  assert.equal(sub.body.mode, 'gh-cli');
  assert.equal(sub.body.previewed, true);
  assert.equal(sub.body.contentHash, dry.body.contentHash);
  assert.equal(sub.body.issueUrl, 'https://github.com/cyanwell/dsh-agent-soul/issues/101');
  assert.equal(aurabotCalls, 1, '带 hash 提交不得重新收集诊断包');
  const create = stub.calls.find((c) => c.args[0] === 'issue' && c.args[1] === 'create');
  assert.ok(create);
  assert.deepEqual(create.args.slice(0, 6), ['issue', 'create', '--repo', 'cyanwell/dsh-agent-soul', '--title', dry.body.title]);
  assert.ok(create.args.includes('--body-file'));
  assert.equal(create.args[create.args.indexOf('--body-file') + 1], '-');
  assert.equal(create.args.includes('--body'), false, '正文不再走命令行参数');
  assert.equal(create.opts.input, dry.body.body, 'stdin 写入的正是预览正文');

  // 客户端超时重试：同一 hash 直接返回上次结果，不再建第二个 Issue
  const retry = await call({ method: 'POST', url: '/api/github/issue', body: { contentHash: dry.body.contentHash } }, deps);
  assert.equal(retry.status, 200);
  assert.equal(retry.body.idempotent, true);
  assert.equal(retry.body.issueUrl, sub.body.issueUrl);
  assert.equal(stub.count('issue create'), 1);

  // 幂等窗口过后、预览也已过期：410
  clock += Math.max(SUBMISSION_IDEMPOTENCY_TTL_MS, ISSUE_PREVIEW_TTL_MS) + 1;
  const stale = await call({ method: 'POST', url: '/api/github/issue', body: { contentHash: dry.body.contentHash } }, deps);
  assert.equal(stale.status, 410);
  assert.equal(stale.body.code, 'PREVIEW_EXPIRED');

  // 新预览在 TTL 之后同样过期
  const dry2 = await call({
    method: 'POST', url: '/api/github/issue',
    body: { title: 'Another', body: 'Second report', category: 'question', includeDiagnostics: false, dryRun: true },
  }, deps);
  clock += ISSUE_PREVIEW_TTL_MS + 1;
  const expired = await call({ method: 'POST', url: '/api/github/issue', body: { contentHash: dry2.body.contentHash } }, deps);
  assert.equal(expired.status, 410);
  assert.equal(expired.body.code, 'PREVIEW_EXPIRED');

  const unknown = await call({ method: 'POST', url: '/api/github/issue', body: { contentHash: 'f'.repeat(64) } }, deps);
  assert.equal(unknown.status, 410);
  const invalid = await call({ method: 'POST', url: '/api/github/issue', body: { contentHash: 'not-a-hash' } }, deps);
  assert.equal(invalid.status, 400);
  assert.equal(invalid.body.code, 'INVALID_CONTENT_HASH');
  const ro = await call({ method: 'POST', url: '/api/github/issue', body: { contentHash: 'f'.repeat(64) } }, { ...deps, readonly: true });
  assert.equal(ro.status, 403);
  assert.equal(ro.body.code, 'SOUL_READONLY');
  assert.equal(stub.count('issue create'), 1, '过期 / 非法 / 只读都不得提交');
});

test('Issue：旧客户端不带 contentHash 仍可提交但标注 previewed:false；label 回退重试同样走 stdin', async () => {
  const stub = makeGhStub({
    'issue create': (args) => {
      if (args.includes('--label')) {
        const err = new Error('Command failed');
        err.stderr = "could not add label: 'community-report' not found";
        throw err;
      }
      return 'https://github.com/cyanwell/dsh-agent-soul/issues/7\n';
    },
  });
  const longBody = 'Long reproduction log line for FAKE test.\n'.repeat(650);
  assert.ok(longBody.trim().length > 27000 && longBody.trim().length <= 30000);
  const res = await call({
    method: 'POST',
    url: '/api/github/issue',
    body: { title: 'Legacy client', body: longBody, category: 'feature', includeDiagnostics: false },
  }, baseDeps({ execFileAsyncFn: stub.fn }));
  assert.equal(res.status, 200);
  assert.equal(res.body.mode, 'gh-cli');
  assert.equal(res.body.previewed, false);
  assert.match(res.body.contentHash, /^[a-f0-9]{64}$/);
  const creates = stub.calls.filter((c) => c.args[0] === 'issue' && c.args[1] === 'create');
  assert.equal(creates.length, 2, '带 label 失败后回退无 label 重试一次');
  for (const c of creates) {
    assert.equal(c.args.includes('--body'), false);
    assert.ok(c.args.includes('--body-file'));
    assert.equal(c.opts.input, longBody.trim());
    assert.ok(c.args.join(' ').length < 400, '命令行长度与正文长度无关');
  }
});

test('Issue：最终正文（脱敏占位符膨胀后）超过 GitHub 上限时 400 BODY_TOO_LONG，且不调用 gh', async () => {
  const stub = makeGhStub();
  const unit = 'a' + '@' + 'b.cc ';
  const body = unit.repeat(Math.floor(29990 / unit.length));
  assert.ok(body.length <= 30000);
  for (const dryRun of [true, false]) {
    const res = await call({
      method: 'POST',
      url: '/api/github/issue',
      body: { title: 'Too long after redaction', body, includeDiagnostics: false, dryRun },
    }, baseDeps({ execFileAsyncFn: stub.fn }));
    assert.equal(res.status, 400);
    assert.equal(res.body.code, 'BODY_TOO_LONG');
    assert.ok(res.body.finalBodyChars > MAX_FINAL_ISSUE_BODY_CHARS);
  }
  assert.equal(stub.count('issue create'), 0);
});

// ═══════════════════════════════════════════════════════════════════════════
// 五、单飞锁（409 BUSY）与 Theme PR 异步提交 / stdin / 幂等
// ═══════════════════════════════════════════════════════════════════════════

function makeValidThemeManifest(id) {
  return {
    schema: 'agentsoul.theme/v1',
    id,
    name: `Audit Fake Theme ${id}`,
    shortLabel: '审计',
    description: 'Clean community test theme with WCAG AAA contrast.',
    author: 'Community Tester',
    version: '1.0.0',
    colorScheme: 'dark',
    tags: ['dark', 'community'],
    tokens: {
      surface: { void: '#040812', canvas: '#081022', card: '#0F1B33' },
      text: { primary: '#F4F8FF', secondary: '#C2D8F2' },
      accent: { primary: '#66E3FF' },
    },
  };
}

test('单飞锁：Issue 提交进行中时，并发 Issue（含同 hash 重试）与 Theme PR 均 409 BUSY；完成后同 hash 幂等返回', async () => {
  const tmpData = fs.mkdtempSync(path.join(os.tmpdir(), 'as-collab-audit-'));
  try {
    const themeId = 'audit-fake-theme';
    fs.mkdirSync(path.join(tmpData, 'themes', themeId), { recursive: true });
    fs.writeFileSync(path.join(tmpData, 'themes', themeId, 'manifest.json'), JSON.stringify(makeValidThemeManifest(themeId), null, 2));

    const createStarted = deferred();
    const releaseCreate = deferred();
    const stub = makeGhStub({
      'issue create': async () => {
        createStarted.resolve();
        await releaseCreate.promise;
        return 'https://github.com/cyanwell/dsh-agent-soul/issues/55\n';
      },
    });
    const deps = baseDeps({ execFileAsyncFn: stub.fn, dataDir: tmpData });

    const dry = await call({
      method: 'POST', url: '/api/github/issue',
      body: { title: 'Busy lock', body: 'first', includeDiagnostics: false, dryRun: true },
    }, deps);
    const first = call({ method: 'POST', url: '/api/github/issue', body: { contentHash: dry.body.contentHash } }, deps);
    await createStarted.promise;

    const sameHashRetry = await call({ method: 'POST', url: '/api/github/issue', body: { contentHash: dry.body.contentHash } }, deps);
    assert.equal(sameHashRetry.status, 409);
    assert.equal(sameHashRetry.body.code, 'BUSY');

    const other = await call({
      method: 'POST', url: '/api/github/issue',
      body: { title: 'Other issue', body: 'second', includeDiagnostics: false },
    }, deps);
    assert.equal(other.status, 409);
    assert.equal(other.body.code, 'BUSY');

    const pr = await call({ method: 'POST', url: '/api/github/theme-pr', body: { themeId } }, deps);
    assert.equal(pr.status, 409);
    assert.equal(pr.body.code, 'BUSY');

    releaseCreate.resolve();
    const done = await first;
    assert.equal(done.status, 200);
    assert.equal(done.body.mode, 'gh-cli');

    const replay = await call({ method: 'POST', url: '/api/github/issue', body: { contentHash: dry.body.contentHash } }, deps);
    assert.equal(replay.status, 200);
    assert.equal(replay.body.idempotent, true);
    assert.equal(replay.body.issueUrl, done.body.issueUrl);
    assert.equal(stub.count('issue create'), 1, '整个过程只创建了一个 Issue');
  } finally {
    fs.rmSync(tmpData, { recursive: true, force: true });
  }
});

test('Theme PR：异步 gh / git 链路、PR 正文走 stdin、10 分钟内重复提交幂等返回', async () => {
  const tmpData = fs.mkdtempSync(path.join(os.tmpdir(), 'as-collab-audit-pr-'));
  try {
    const themeId = 'audit-fake-theme-pr';
    fs.mkdirSync(path.join(tmpData, 'themes', themeId), { recursive: true });
    fs.writeFileSync(path.join(tmpData, 'themes', themeId, 'manifest.json'), JSON.stringify(makeValidThemeManifest(themeId), null, 2));

    const stub = makeGhStub({
      'pr create': () => 'https://github.com/cyanwell/dsh-agent-soul/pull/7\n',
    });
    const deps = baseDeps({
      execFileAsyncFn: stub.fn,
      execFileSyncFn: () => { throw new Error('Theme PR 路由不得使用同步 execFileSync'); },
      dataDir: tmpData,
      gitExe: 'git-FAKE-not-run',
    });

    const r1 = await call({ method: 'POST', url: '/api/github/theme-pr', body: { themeId } }, deps);
    assert.equal(r1.status, 200);
    assert.equal(r1.body.mode, 'gh-cli', JSON.stringify(r1.body));
    assert.equal(r1.body.prUrl, 'https://github.com/cyanwell/dsh-agent-soul/pull/7');
    const gitCalls = stub.calls.filter((c) => c.file === 'git-FAKE-not-run').map((c) => c.args[0]);
    assert.deepEqual(gitCalls, ['checkout', 'add', 'commit', 'push']);
    const prCreate = stub.calls.find((c) => c.args[0] === 'pr' && c.args[1] === 'create');
    assert.equal(prCreate.args.includes('--body'), false);
    assert.equal(prCreate.args[prCreate.args.indexOf('--body-file') + 1], '-');
    assert.ok(String(prCreate.opts.input).includes('## Community Theme Submission'));

    const r2 = await call({ method: 'POST', url: '/api/github/theme-pr', body: { themeId } }, deps);
    assert.equal(r2.status, 200);
    assert.equal(r2.body.idempotent, true);
    assert.equal(r2.body.prUrl, r1.body.prUrl);
    assert.equal(stub.count('pr create'), 1, '重复提交不得再开第二个 PR');
  } finally {
    fs.rmSync(tmpData, { recursive: true, force: true });
  }
});
