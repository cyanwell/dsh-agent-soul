import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { listPayloadFiles, referencedFiles, importedFiles, isTestArtifact, USER_CLI_TOOLS, trackedMatcher } from '../tools/payload-policy.mjs';
import { signingConfig, signArgs, writeChecksums, signFiles, zipEntryNames, findUserPathsInBinary } from '../tools/dist-sign.mjs';

/** 手写一个最小的「仅存储」zip（不依赖 PowerShell / 第三方库），名字用反斜杠模拟 PS 5.1 的 Compress-Archive。 */
function storedZip(entries) {
  const locals = [], centrals = [];
  let offset = 0;
  for (const [name, body] of entries) {
    const nb = Buffer.from(name, 'utf8');
    const data = Buffer.from(body);
    const lh = Buffer.alloc(30);
    lh.writeUInt32LE(0x04034b50, 0); lh.writeUInt16LE(20, 4); lh.writeUInt32LE(data.length, 18); lh.writeUInt32LE(data.length, 22); lh.writeUInt16LE(nb.length, 26);
    const ch = Buffer.alloc(46);
    ch.writeUInt32LE(0x02014b50, 0); ch.writeUInt16LE(20, 4); ch.writeUInt16LE(20, 6); ch.writeUInt32LE(data.length, 20); ch.writeUInt32LE(data.length, 24); ch.writeUInt16LE(nb.length, 28); ch.writeUInt32LE(offset, 42);
    locals.push(lh, nb, data);
    centrals.push(ch, nb);
    offset += 30 + nb.length + data.length;
  }
  const cd = Buffer.concat(centrals);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0); eocd.writeUInt16LE(entries.length, 8); eocd.writeUInt16LE(entries.length, 10); eocd.writeUInt32LE(cd.length, 12); eocd.writeUInt32LE(offset, 16);
  return Buffer.concat([...locals, cd, eocd]);
}

test('zipEntryNames reads the central directory and normalises backslashes', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-zip-'));
  try {
    const f = path.join(dir, 'a.zip');
    fs.writeFileSync(f, storedZip([['app\\9.9.9\\src\\aurabot\\adapter\\mount.mjs', 'x'], ['app\\9.9.9\\', '']]));
    assert.deepEqual(zipEntryNames(f), ['app/9.9.9/src/aurabot/adapter/mount.mjs', 'app/9.9.9/']);
    fs.writeFileSync(f, 'not a zip');
    assert.throws(() => zipEntryNames(f), /不是 zip/);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('findUserPathsInBinary finds personal home paths in ASCII and UTF-16, ignores CI/build accounts', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-bin-'));
  try {
    const f = path.join(dir, 'k.exe');
    // 拼接写法：源码里不出现完整的「用户目录」字面量（否则仓库自己的隐私检查会拦这个测试文件）
    const U = 'C:\\' + 'Users\\';
    const ascii = Buffer.from('\0\0panicked at ' + U + 'alice' + '\\.cargo\\registry\\src\\x.rs\0', 'latin1');
    const wide = Buffer.from('D:\\x;' + U + 'Bob Smith' + '\\AppData\\y', 'utf16le');
    fs.writeFileSync(f, Buffer.concat([ascii, Buffer.from([0x90]), wide]));
    const hits = findUserPathsInBinary(f).join(' | ');
    assert.match(hits, /alice/);
    assert.match(hits, /Bob Smith/);
    fs.writeFileSync(f, Buffer.from(U + 'runneradmin\\.cargo\\ /home/runner/work/ ' + U + '<USER>\\x', 'latin1'));
    assert.deepEqual(findUserPathsInBinary(f), []);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('signFiles never surfaces the signtool command line (it carries the PFX password)', () => {
  const pw = ['fake', 'pfx', 'pw', '7f3a'].join('-');
  const cfg = signingConfig({ AGENT_SOUL_SIGN_PFX: 'C:\\c.pfx', AGENT_SOUL_SIGN_PFX_PASSWORD: pw });
  const exec = (exe, args) => { const e = new Error('Command failed: signtool ' + args.join(' ')); e.status = 1; throw e; };
  assert.throws(() => signFiles(['C:\\x\\AgentSoul.exe'], cfg, { signtool: 'signtool.exe', exec }), (e) => {
    assert.ok(!String(e.message).includes(pw), 'password must not appear in the error');
    assert.match(e.message, /AgentSoul\.exe/);
    return true;
  });
});

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const LIST = listPayloadFiles(ROOT);
const SET = new Set(LIST);

test('payload whitelist never ships tests, fixtures, temp scripts, screenshots or author-only release tooling', () => {
  const forbidden = LIST.filter((r) =>
    isTestArtifact(r)
    || /(^|\/)_?tmp[-_.]/i.test(r)
    || /(^|\/)_[^/]*\.(png|jpe?g|md)$/i.test(r)
    || /^tools\/(release|make-dist|package|publish-release|patch-aurabot|run-all-selftests|rescan-selftests|start-all|start-soul|start-with-onebot|replay-wake|verify-[^/]*|bench-[^/]*|shoot-ui)\./i.test(r));
  assert.deepEqual(forbidden, []);
});

test('payload whitelist keeps everything the runtime imports or spawns by name', () => {
  for (const must of [
    'src/index.mjs', 'src/core-entry.mjs', 'seed/SELF.src.md', 'sql/ledger.sql',
    'tools/echo-embed.mjs', 'tools/echo-index-import.mjs',            // 静态 import
    'tools/echo-live-sync.mjs', 'tools/echo-vectorize-production.mjs', // core 按名字拉起的子进程
    'tools/echo-window-vectorize.mjs', 'tools/db-sync.mjs',
    'tools/echo-v4-sync.mjs',                                          // echo-live 用 dirname(scriptPath) 拼路径拉起
  ]) assert.ok(SET.has(must), 'payload must contain ' + must);
  for (const gone of ['tools/build-ledger-db.mjs', 'tools/rebuild-index.mjs', 'tools/stop-agentsoul.mjs']) {
    assert.ok(!SET.has(gone), 'author-only tool with machine-specific defaults must not ship: ' + gone);
  }
  for (const cli of USER_CLI_TOOLS) {
    if (fs.existsSync(path.join(ROOT, 'tools', cli))) assert.ok(SET.has('tools/' + cli), 'CLI tool missing: ' + cli);
  }
});

test('every relative dependency of shipped code is shipped (closure), except package.json and test scripts', () => {
  const missing = [];
  const importsTests = [];
  for (const rel of LIST) {
    if (!/\.(mjs|cjs|js)$/.test(rel)) continue;
    for (const dep of referencedFiles(ROOT, rel)) {
      if (SET.has(dep) || dep === 'package.json' || isTestArtifact(dep)) continue;
      missing.push(rel + ' -> ' + dep);
    }
    // ★ 第二轮复核补：按名字提到自检脚本（面板上显示「自检命令」）可以；但**模块引用**测试文件不行 ——
    //   测试不进包，那样的 import 在用户机器上就是 ERR_MODULE_NOT_FOUND。以前这里一并豁免了。
    for (const dep of importedFiles(ROOT, rel)) if (isTestArtifact(dep)) importsTests.push(rel + ' -> ' + dep);
  }
  assert.deepEqual(missing, []);
  assert.deepEqual(importsTests, []);
});

test('tracked-file membership is case-insensitive on Windows, exact elsewhere', () => {
  const set = new Set(['src/web/Page.html']);
  assert.equal(trackedMatcher(set, 'win32')('src/web/page.html'), true);
  assert.equal(trackedMatcher(set, 'linux')('src/web/page.html'), false);
  assert.equal(trackedMatcher(set, 'linux')('src/web/Page.html'), true);
});

test('without a usable git the payload list refuses instead of silently shipping untracked files', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-nogit-'));
  try {
    fs.mkdirSync(path.join(dir, 'src'));
    fs.writeFileSync(path.join(dir, 'src', 'draft.mjs'), 'export const x = 1\n');
    // 临时目录不是 git 仓库：以前静默退回整树遍历，现在抛错
    assert.throws(() => listPayloadFiles(dir), (e) => e.code === 'GIT_UNAVAILABLE' || e.code === 'GIT_EMPTY');
    assert.deepEqual(listPayloadFiles(dir, { trackedOnly: false }), ['src/draft.mjs'], '显式不要求 git 时照旧');
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('the Antigravity bridge plugin can find src/ in the installed layout (app/<version>/src)', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-agy-'));
  try {
    fs.mkdirSync(path.join(dir, 'plugins', 'agy-agent-soul-bridge'), { recursive: true });
    fs.mkdirSync(path.join(dir, 'plugins', 'dsh-agent-soul-bridge'), { recursive: true });
    fs.copyFileSync(path.join(ROOT, 'plugins', 'agy-agent-soul-bridge', 'index.mjs'), path.join(dir, 'plugins', 'agy-agent-soul-bridge', 'index.mjs'));
    fs.copyFileSync(path.join(ROOT, 'plugins', 'dsh-agent-soul-bridge', 'ws.js'), path.join(dir, 'plugins', 'dsh-agent-soul-bridge', 'ws.js'));
    fs.mkdirSync(path.join(dir, 'app', '9.9.9', 'src', 'migrate'), { recursive: true });
    fs.writeFileSync(path.join(dir, 'app', 'current.txt'), '9.9.9\n');
    fs.writeFileSync(path.join(dir, 'app', '9.9.9', 'src', 'migrate', 'antigravity.mjs'),
      ['defaultAntigravityRoot', 'listAntigravityConversations', 'resolveTranscriptPath', 'readAntigravityTranscript', 'toAgyFrames']
        .map((n) => 'export function ' + n + '() { return "' + n + '"; }').join('\n') + '\n');
    // 只 import（不是直接运行，所以不会起监听 / 连控制通道）
    await import(pathToFileURL(path.join(dir, 'plugins', 'agy-agent-soul-bridge', 'index.mjs')).href);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('signing is opt-in via env only, and a missing password is never passed to signtool', () => {
  assert.equal(signingConfig({}).enabled, false);
  assert.match(signingConfig({}).reason, /AGENT_SOUL_SIGN_/);
  const t = signingConfig({ AGENT_SOUL_SIGN_THUMBPRINT: 'ab cd 12' });
  assert.equal(t.mode, 'thumbprint');
  assert.deepEqual(signArgs(t).slice(-2), ['/sha1', 'abcd12']);
  const p = signingConfig({ AGENT_SOUL_SIGN_PFX: 'C:\\certs\\x.pfx' });
  assert.equal(p.mode, 'pfx');
  assert.ok(!signArgs(p).includes('/p'));
  assert.throws(() => signArgs(signingConfig({})));
});

test('writeChecksums emits sha256sum-compatible lines and states the signing status', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-sums-'));
  try {
    const f = path.join(dir, 'AgentSoul-9.9.9-portable.zip');
    fs.writeFileSync(f, 'payload');
    const out = path.join(dir, 'SHA256SUMS.txt');
    writeChecksums(out, [f], { signed: false, note: 'no cert' });
    const text = fs.readFileSync(out, 'utf8');
    const want = crypto.createHash('sha256').update('payload').digest('hex');
    assert.ok(text.includes(want + ' *AgentSoul-9.9.9-portable.zip'));
    assert.match(text, /NOT signed — no cert/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
