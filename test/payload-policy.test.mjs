import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { listPayloadFiles, referencedFiles, importedFiles, isTestArtifact, USER_CLI_TOOLS, trackedMatcher, BUILD_ARTIFACTS } from '../tools/payload-policy.mjs';
import { signingConfig, signArgs, writeChecksums, signFiles, zipEntryNames, zipRawEntryNames, assertPosixZipEntries, createPosixZip, findUserPathsInBinary } from '../tools/dist-sign.mjs';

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

test('zipEntryNames normalises backslashes while assertPosixZipEntries rejects backslashes', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-zip-'));
  try {
    const f = path.join(dir, 'a.zip');
    fs.writeFileSync(f, storedZip([['app\\9.9.9\\src\\core-entry.mjs', 'x'], ['app\\9.9.9\\', '']]));
    assert.deepEqual(zipEntryNames(f), ['app/9.9.9/src/core-entry.mjs', 'app/9.9.9/']);
    assert.deepEqual(zipRawEntryNames(f), ['app\\9.9.9\\src\\core-entry.mjs', 'app\\9.9.9\\']);
    assert.throws(() => assertPosixZipEntries(f), /非 POSIX 反斜杠条目/);
    fs.writeFileSync(f, 'not a zip');
    assert.throws(() => zipEntryNames(f), /不是 zip/);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('createPosixZip writes strictly POSIX `/` separators into ZIP Central Directory (zero backslashes)', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-posix-zip-'));
  try {
    const src = path.join(dir, 'stage');
    fs.mkdirSync(path.join(src, 'app', '1.3.0', 'src', 'web'), { recursive: true });
    fs.mkdirSync(path.join(src, 'plugins', 'demo'), { recursive: true });
    fs.writeFileSync(path.join(src, 'README.md'), '# hello\n');
    fs.writeFileSync(path.join(src, 'app', '1.3.0', 'src', 'web', 'index.html'), '<html></html>');
    fs.writeFileSync(path.join(src, 'plugins', 'demo', 'index.js'), 'export default 1;\n');
    const outZip = path.join(dir, 'out.zip');
    const entries = createPosixZip(src, outZip);
    assert.equal(entries.length, 3);
    assert.ok(entries.every((e) => !e.includes('\\')), 'ZIP Central Directory 必须 0 条反斜杠: ' + JSON.stringify(entries));
    assert.deepEqual(assertPosixZipEntries(outZip), [
      'README.md',
      'app/1.3.0/src/web/index.html',
      'plugins/demo/index.js',
    ]);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('findUserPathsInBinary finds personal home paths in ASCII and UTF-16, ignores CI/build accounts', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-bin-'));
  try {
    const f = path.join(dir, 'k.exe');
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

if (process.platform === 'win32') {
  test('Windows signing uses the native module path in its own child only', () => {
    const previous = process.env.PSModulePath;
    const override = 'fixture-module-directory';
    const thumbprint = 'A'.repeat(40);
    try {
      process.env.PSModulePath = override;
      const calls = [];
      signFiles(['fixture-app.exe'], signingConfig({ AGENT_SOUL_SIGN_THUMBPRINT: thumbprint }), {
        signtool: '',
        exec(name, _args, options) {
          calls.push(name);
          assert.equal(Object.keys(options.env).some(k => k.toLowerCase() === 'psmodulepath'), false);
          assert.equal(options.env.AS_SIGN_THUMB, thumbprint);
          assert.equal(options.env.AS_SIGN_MODE, 'thumbprint');
          assert.equal(options.windowsHide, true);
        },
      });
      assert.deepEqual(calls, ['powershell']);
      assert.equal(process.env.PSModulePath, override);
    } finally {
      if (previous == null) delete process.env.PSModulePath;
      else process.env.PSModulePath = previous;
    }
  });
}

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
const FULL_TREE_LIST = listPayloadFiles(ROOT, { trackedOnly: false });
const FULL_TREE_SET = new Set(FULL_TREE_LIST);

test('payload whitelist never ships tests, fixtures, temp scripts, screenshots or author-only release tooling', () => {
  const forbidden = LIST.filter((r) =>
    isTestArtifact(r)
    || /(^|\/)_?tmp[-_.]/i.test(r)
    || /(^|\/)_[^/]*\.(png|jpe?g|md)$/i.test(r)
    || /^tools\/(release|make-dist|package|publish-release|patch-aurabot|run-all-selftests|rescan-selftests|start-all|start-soul|start-with-onebot|replay-wake|verify-[^/]*|bench-[^/]*|shoot-ui)\./i.test(r));
  assert.deepEqual(forbidden, []);
});

test('payload whitelist keeps complete single-package runtime, Aurabot Native, Rust kernel, and CLI tools', () => {
  assert.ok(BUILD_ARTIFACTS.includes('bin/agent-soul-kernel.exe'));
  for (const must of [
    'src/index.mjs', 'src/core-entry.mjs', 'seed/SELF.src.md', 'sql/ledger.sql',
    'src/aurabot/qq-connect.mjs',
    'src/aurabot/adapter/mount.mjs',
    'tools/echo-embed.mjs', 'tools/echo-index-import.mjs',
    'tools/echo-live-sync.mjs', 'tools/echo-vectorize-production.mjs',
    'tools/echo-window-vectorize.mjs', 'tools/db-sync.mjs',
    'tools/echo-v4-sync.mjs',
  ]) assert.ok(SET.has(must), 'payload must contain ' + must);
  if (fs.existsSync(path.join(ROOT, 'bin', 'agent-soul-kernel.exe'))) {
    assert.ok(SET.has('bin/agent-soul-kernel.exe'), '随包 Rust 内核必须进白名单载荷');
  }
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
  // 用工作区完整树检查依赖闭包（兼容工作区刚新增尚未 git add 的新模块）
  for (const rel of FULL_TREE_LIST) {
    if (!/\.(mjs|cjs|js)$/.test(rel)) continue;
    for (const dep of referencedFiles(ROOT, rel)) {
      if (FULL_TREE_SET.has(dep) || dep === 'package.json' || isTestArtifact(dep)) continue;
      missing.push(rel + ' -> ' + dep);
    }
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
