import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { isDevelopmentResidualName } from '../tools/payload-policy.mjs';
import { fileURLToPath } from 'node:url';
import {
  isForbiddenRepoPath,
  checkSelfTemplateContract,
  scanAndSanitizeText,
  loadLocalPrivacyRules,
  listGitPaths,
  runRepo,
  runStaged,
  decodeForScan,
  parseGuardArgs,
  resolveGitBin,
} from '../.githooks/privacy-guard.mjs';

const GUARD = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', '.githooks', 'privacy-guard.mjs');
const GIT_BIN = resolveGitBin();
// 源码里不写完整的用户目录字面量（否则仓库自己的检查会拦这个测试文件）
const LEAK = 'C:/' + 'Users/' + 'alice' + '/Desktop/notes.txt';

function gitAvailable() {
  try { execFileSync(GIT_BIN, ['--version'], { stdio: 'ignore', windowsHide: true }); return true; } catch { return false; }
}

/** 临时 git 仓库，并对被测代码自己发起的 git 调用强制 core.quotepath=true。 */
function withTempRepo(fn) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'privacy-guard-git-'));
  const saved = { ...process.env };
  Object.assign(process.env, {
    GIT_CONFIG_COUNT: '3',
    GIT_CONFIG_KEY_0: 'core.quotepath', GIT_CONFIG_VALUE_0: 'true',
    GIT_CONFIG_KEY_1: 'user.name', GIT_CONFIG_VALUE_1: 'test',
    GIT_CONFIG_KEY_2: 'user.email', GIT_CONFIG_VALUE_2: 'test@example.invalid',
    AGENT_SOUL_PRIVACY_RULES: path.join(root, 'no-local-rules.json'),
  });
  try {
    execFileSync(GIT_BIN, ['init', '-q'], { cwd: root, stdio: 'pipe', windowsHide: true });
    return fn(root, (args) => execFileSync(GIT_BIN, args, { cwd: root, stdio: 'pipe', windowsHide: true }));
  } finally {
    for (const k of Object.keys(process.env)) if (!(k in saved)) delete process.env[k];
    Object.assign(process.env, saved);
    fs.rmSync(root, { recursive: true, force: true });
  }
}

test('listGitPaths returns real (unquoted) non-ASCII paths that exist on disk', { skip: !gitAvailable() }, () => {
  withTempRepo((root, git) => {
    fs.mkdirSync(path.join(root, 'docs'));
    fs.writeFileSync(path.join(root, 'docs', '接入-说明.md'), 'x\n');
    fs.writeFileSync(path.join(root, 'plain.md'), 'y\n');
    git(['add', '.']);
    const staged = listGitPaths(['diff', '--cached', '--name-only'], root);
    const tracked = listGitPaths(['ls-files'], root);
    for (const list of [staged, tracked]) {
      assert.ok(list.includes('docs/接入-说明.md'), 'non-ASCII path must come back verbatim, got ' + JSON.stringify(list));
      for (const rel of list) assert.ok(fs.existsSync(path.join(root, rel)), 'listed path must exist: ' + rel);
    }
  });
});

test('--check-repo blocks a leak inside a Chinese-named file (end to end)', { skip: !gitAvailable() }, () => {
  withTempRepo((root, git) => {
    fs.mkdirSync(path.join(root, 'docs'));
    fs.writeFileSync(path.join(root, 'docs', '接入-说明.md'), 'node = ' + LEAK + '\n');
    git(['add', '.']);
    git(['commit', '-q', '-m', 'x']);
    assert.equal(runRepo({ root }), 1);
    // 工作区里删掉、索引里还在：改查索引那一份，照样拦下
    fs.rmSync(path.join(root, 'docs', '接入-说明.md'));
    assert.equal(runRepo({ root }), 1);
  });
});

test('--staged blocks UTF-16 text and files deleted from the worktree after staging', { skip: !gitAvailable() }, () => {
  withTempRepo((root, git) => {
    fs.writeFileSync(path.join(root, 'ps-out.txt'), Buffer.concat([Buffer.from([0xff, 0xfe]), Buffer.from('path ' + LEAK + '\r\n', 'utf16le')]));
    git(['add', '.']);
    assert.equal(runStaged({ autoFix: false, root }), 1, 'UTF-16 (PowerShell 5.1 default) must be scanned');
    git(['reset', '-q']);
    fs.rmSync(path.join(root, 'ps-out.txt'));
    fs.writeFileSync(path.join(root, 'a.md'), LEAK + '\n');
    git(['add', '.']);
    fs.rmSync(path.join(root, 'a.md'));
    assert.equal(runStaged({ autoFix: false, root }), 1, 'staged content is checked even if the worktree file is gone');
  });
});

test('decodeForScan: UTF-16 with and without BOM is text, real binary is not', () => {
  assert.equal(decodeForScan(Buffer.from([0xff, 0xfe, 0x41, 0x00])).encoding, 'utf16le');
  assert.equal(decodeForScan(Buffer.from('hello world, plain text', 'utf16le')).encoding, 'utf16le');
  assert.equal(decodeForScan(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48])), null);
});

function fakeId(len) {
  let s;
  do { s = Array.from({ length: len }, () => String(1 + Math.floor(Math.random() * 9))).join(''); } while (/^(\d)\1+$/.test(s));
  return s;
}

test('QQ/group ID detection: real-looking IDs in many spellings, no timestamp false positives', () => {
  const R = { literals: [] };
  const ids = (line) => scanAndSanitizeText('t.mjs', line, R, {}).unknownIdHits.length;
  const a = fakeId(9), b = fakeId(10), c = fakeId(10), g = fakeId(9);
  assert.equal(ids('[CQ:at,qq=' + a + ']'), 1);
  assert.equal(ids('{"qq": ' + b + '}'), 1);
  assert.equal(ids('userId: ' + c), 1);
  assert.equal(ids("chatId: 'group:" + g + "'"), 1);
  assert.equal(ids("from: 'qq:群" + g + "'"), 1);
  assert.equal(ids('if (e.group_id === ' + g + ') return'), 1);
  assert.equal(ids('group_id：' + g), 1);
  assert.equal(ids('ownerQQ: ' + a + ','), 1);
  assert.equal(ids("botQQ: '" + b + "'"), 1);
  assert.equal(ids('{"ownerQQ": ' + a + '}'), 1);
  assert.equal(ids('QQ 号：' + a), 1);
  assert.equal(ids('QQ号码：' + a), 1);
  assert.equal(ids('群号：' + g), 1);
  // 不该报的
  assert.equal(ids('self_id: SELF, time: 1733011200'), 0);
  assert.equal(ids("tool({ qq: '20003' })"), 0);
  assert.equal(ids('group_id: 90000002'), 0);
  assert.equal(ids("from: 'qq:群90000001'"), 0);
});

test('user home directories: more spellings caught, common non-personal paths left alone', () => {
  const R = { literals: [] };
  const hits = (line) => scanAndSanitizeText('d.md', line, R, {}).privacyHits.length;
  const U = 'Users', H = 'home';
  for (const s of [
    'C:/' + U + '/alice/Desktop/x',
    'USERPROFILE=C:\\' + U + '\\alice',
    '"C:\\\\' + U + '\\\\alice"',
    "'C:\\\\\\\\" + U + "\\\\\\\\alice\\\\\\\\Desktop'",
    'cd /c/' + U + '/alice/repo',
    'cd /mnt/c/' + U + '/alice/repo',
    'see file:///' + U + '/alice/doc.txt',
    'PATH=/usr/bin:/' + H + '/alice/bin',
    'C:\\' + U + '\\张三\\Desktop',
    'C:\\' + U + '\\Bob Smith\\Desktop',
  ]) assert.ok(hits(s) >= 1, 'should flag: ' + s);
  for (const s of [
    'WORKDIR /' + H + '/node/app',
    'brew at /' + H + '/linuxbrew/.linuxbrew',
    'open /' + U + '/Shared/x',
    'cp x /' + H + '/$USER/.config/',
    'mkdir "/' + U + '/${USER}/x"',
    "const re = /^C:\\\\" + U + "\\\\[^\\\\]+\\\\/i",
    '比如 C:\\' + U + '\\ 或 /' + H + '/ 下面',
    'C:\\' + U + '\\<USER>\\x',
    '<DshHome>/' + H + '/sessions',
  ]) assert.equal(hits(s), 0, 'should not flag: ' + s);
  const fixed = scanAndSanitizeText('d.md', 'a C:\\' + U + '\\alice\\b\r\nnext', R, { autoFix: true }).sanitized;
  assert.equal(fixed, 'a C:\\' + U + '\\<USER>\\b\r\nnext');
});

test('secrets: every match on a line counts; refs are fine; env/dpapi words no longer excuse a line', () => {
  const R = { literals: [] };
  const sec = (line) => scanAndSanitizeText('s.mjs', line, R, {}).secretHits.length;
  const key = 'sk-' + 'proj-AbCdEfGhIjKlMnOpQrStUvWx1234';
  assert.equal(sec('const k = "' + key + '"; // latest <b>'), 1);
  assert.equal(sec('apiKey: "sk-' + 'test-xxxxxxxxxxxxxxxxxxxxxxxx"'), 0);
  assert.ok(sec("{ env: 'prod', apiKey: '" + key + "' }") >= 1, 'env: 不再让整行豁免');
  assert.ok(sec("apiKey: 'dpapi:x', // old " + key) >= 1, 'dpapi: 不再让整行豁免');
  assert.ok(sec('["sk-' + 'xxxxxxxxxxxxxxxxxxxxxxxx","' + key + '"]') >= 1, '前一个假 key 掩护不了后一个真 key');
  assert.equal(sec("apiKeyRef: 'dpapi:deepseek-official'"), 0);
  assert.equal(sec("apiKey: 'env:DEEPSEEK_API_KEY'"), 0);
  assert.ok(sec('k = "sk-' + 'proj-AbCxxxGhIjKlMnOpQrStUvWx1234"') >= 1, '随机 key 里碰巧有 xxx 不再被当成占位');
});

test('loadLocalPrivacyRules loads dynamic rules from AGENT_SOUL_PRIVACY_RULES longest-first', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'privacy-rules-'));
  const saved = process.env.AGENT_SOUL_PRIVACY_RULES;
  try {
    const f = path.join(tmp, 'privacy-rules.json');
    fs.writeFileSync(f, JSON.stringify({
      literals: [
        { name: 'short', match: 'SECRET_TOKEN', replace: '<SHORT>' },
        { name: 'long', match: 'SECRET_TOKEN_FULL', replace: '<LONG>' },
      ],
    }));
    process.env.AGENT_SOUL_PRIVACY_RULES = f;
    const rules = loadLocalPrivacyRules();
    assert.equal(rules.literals.length, 2);
    const res = scanAndSanitizeText('demo.md', 'value=SECRET_TOKEN_FULL\n', rules, { autoFix: true });
    assert.equal(res.sanitized, 'value=<LONG>\n');
  } finally {
    if (saved === undefined) delete process.env.AGENT_SOUL_PRIVACY_RULES;
    else process.env.AGENT_SOUL_PRIVACY_RULES = saved;
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('decodeForScan: Chinese UTF-16LE without BOM and UTF-8 with a stray NUL are still scanned', () => {
  const zh = decodeForScan(Buffer.from('路径在这里：中文为主的文本，没有 BOM。', 'utf16le'));
  assert.equal(zh && zh.encoding, 'utf16le');
  const withNul = decodeForScan(Buffer.concat([Buffer.from('path ' + LEAK), Buffer.from([0]), Buffer.from(' tail\n')]));
  assert.equal(withNul && withNul.encoding, 'utf8-with-nul');
  assert.ok(withNul.text.includes(LEAK));
});

test('CLI: misuse is a usage error (never an auto-fix run); --help just prints usage', () => {
  for (const argv of [['--check-dir'], ['--check-ids'], ['--check-dir', '--check-ids'], ['--check-rep'], ['--checkrepo'], ['--check-dir=dist'], ['--check-repo=1'], ['--staged', '--check-repo']]) {
    let code = 0;
    try { execFileSync(process.execPath, [GUARD, ...argv], { stdio: 'pipe', windowsHide: true }); } catch (e) { code = e.status; }
    assert.equal(code, 2, JSON.stringify(argv));
  }
  for (const h of ['--help', '-h']) {
    const out = execFileSync(process.execPath, [GUARD, h], { encoding: 'utf8', windowsHide: true });
    assert.match(out, /usage:/);
  }
  assert.deepEqual(parseGuardArgs([], { SOUL_PRIVACY_NO_AUTOFIX: '1' }), { mode: 'staged', autoFix: false, checkIds: false }, '不带参数时也认 SOUL_PRIVACY_NO_AUTOFIX');
});

test('the guard still runs when invoked through a junction / symlinked path', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'privacy-guard-link-'));
  try {
    const link = path.join(tmp, 'repo-link');
    try { fs.symlinkSync(path.resolve(path.dirname(GUARD), '..'), link, 'junction'); } catch { return; }
    const payload = path.join(tmp, 'payload');
    fs.mkdirSync(payload);
    fs.writeFileSync(path.join(payload, 'a.md'), 'x ' + LEAK + '\n');
    let code = 0;
    try { execFileSync(process.execPath, [path.join(link, '.githooks', 'privacy-guard.mjs'), '--check-dir', payload], { stdio: 'pipe', windowsHide: true, env: { ...process.env, AGENT_SOUL_PRIVACY_RULES: path.join(tmp, 'none.json') } }); } catch (e) { code = e.status; }
    assert.equal(code, 1, '经 junction 调用也要真的检查（以前静默退出 0）');
  } finally { fs.rmSync(tmp, { recursive: true, force: true }); }
});

test('auto-fix: stages exactly the fixed file (no pathspec globbing) and keeps CRLF line endings', { skip: !gitAvailable() }, () => {
  withTempRepo((root, git) => {
    fs.mkdirSync(path.join(root, 'pages'));
    fs.writeFileSync(path.join(root, 'pages', 'd.js'), 'export const d = 1\n');
    fs.writeFileSync(path.join(root, 'run.cmd'), 'echo a\r\n');
    git(['add', '.']);
    git(['commit', '-q', '-m', 'base']);
    fs.writeFileSync(path.join(root, 'pages', '[id].js'), "export const p = '" + LEAK + "'\n");
    fs.writeFileSync(path.join(root, 'pages', 'd.js'), "export const k = 'sk-" + "proj-AbCdEfGhIjKlMnOpQrStUvWx1234'\n");
    fs.writeFileSync(path.join(root, 'run.cmd'), 'echo ' + LEAK.replace(/\//g, '\\') + '\r\ngoto :eof\r\n');
    git(['add', '--', ':(literal)pages/[id].js', 'run.cmd']);
    assert.equal(runStaged({ autoFix: true, root }), 0);
    const staged = listGitPaths(['diff', '--cached', '--name-only'], root).sort();
    assert.deepEqual(staged, ['pages/[id].js', 'run.cmd'], '没暂存的 d.js 不能被一起加进去');
    const cmd = fs.readFileSync(path.join(root, 'run.cmd'), 'utf8');
    assert.ok(cmd.includes('<USER>') && cmd.includes('\r\n') && !/[^\r]\n/.test(cmd), '修复后工作区仍是 CRLF');
  });
});

test('payload-policy rejects _tmp-* scripts, logs, backups, config.json, token.txt', () => {
  assert.equal(isDevelopmentResidualName('_tmp-secret-context.mjs'), true);
  assert.equal(isDevelopmentResidualName('tmp-probe.mjs'), true);
  assert.equal(isDevelopmentResidualName('server.mjs.bak-20261110'), true);
  assert.equal(isDevelopmentResidualName('app.log'), true);
  assert.equal(isDevelopmentResidualName('config.json'), true);
  assert.equal(isDevelopmentResidualName('token.txt'), true);
  assert.equal(isDevelopmentResidualName('server.mjs'), false);
  assert.equal(isDevelopmentResidualName('config.release.json'), false);
});

test('privacy-guard blocks secrets, raw Windows user paths, real OneBot IDs, and broken SELF template', () => {
  const localRules = { literals: [] };
  const fakeKey = 'sk-proj-' + 'AbCdEfGhIjKlMnOpQrStUvWxYz123456';
  const secRes = scanAndSanitizeText('src/bad.mjs', `const k = "${fakeKey}";\n`, localRules, { autoFix: true });
  assert.equal(secRes.secretHits.length, 1);

  const pathSample = 'const p = "C:\\\\Users\\\\' + 'johndoe\\\\Desktop\\\\file.txt";\nconst c = "onebot_' + '888777666.json";\n';
  const pathRes = scanAndSanitizeText('tools/demo.mjs', pathSample, localRules, { autoFix: true });
  assert.equal(pathRes.privacyHits.length, 2);
  assert.equal(pathRes.changed, true);
  assert.match(pathRes.sanitized, /Users\\\\<USER>/);
  assert.match(pathRes.sanitized, /onebot_<botQQ>\.json/);

  const unknownIdSample = 'const q = { group_' + 'id: ' + '777666555 };\n';
  const unknownIdRes = scanAndSanitizeText('tools/test.mjs', unknownIdSample, localRules, { autoFix: false });
  assert.equal(unknownIdRes.unknownIdHits.length, 1);

  const safeIdRes = scanAndSanitizeText('tools/test.mjs', 'const q = { group_id: 90000001, user_id: 10000001 };\n', localRules, { autoFix: false });
  assert.equal(safeIdRes.unknownIdHits.length, 0);

  assert.ok(isForbiddenRepoPath('tools/_tmp-debug.mjs'));
  assert.ok(isForbiddenRepoPath('config.json'));
  assert.equal(isForbiddenRepoPath('src/index.mjs'), null);

  const badSelf = checkSelfTemplateContract('seed/SELF.src.md', 'Real author diary D:\\AI\\secret');
  assert.ok(badSelf.length >= 2);
  const goodSelf = checkSelfTemplateContract('seed/SELF.src.md', '# {助手名称}\n我是 {助手名称}，陪伴 {用户称呼}。\n');
  assert.equal(goodSelf.length, 0);
});
