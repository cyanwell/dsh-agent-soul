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
  listGitPaths,
  runRepo,
  runStaged,
  decodeForScan,
} from '../.githooks/privacy-guard.mjs';

const GUARD = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', '.githooks', 'privacy-guard.mjs');
// 源码里不写完整的用户目录字面量（否则仓库自己的检查会拦这个测试文件）
const LEAK = 'C:/' + 'Users/' + 'alice' + '/Desktop/notes.txt';

function gitAvailable() {
  try { execFileSync('git', ['--version'], { stdio: 'ignore' }); return true; } catch { return false; }
}

/** 临时 git 仓库，并对**被测代码自己发起的** git 调用也强制 core.quotepath=true（全局关掉了也测得出来）。 */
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
    execFileSync('git', ['init', '-q'], { cwd: root, stdio: 'pipe' });
    return fn(root, (args) => execFileSync('git', args, { cwd: root, stdio: 'pipe' }));
  } finally {
    for (const k of Object.keys(process.env)) if (!(k in saved)) delete process.env[k];
    Object.assign(process.env, saved);
    fs.rmSync(root, { recursive: true, force: true });
  }
}

// ★ 回归：git 默认 core.quotepath=true 会把非 ASCII 路径输出成带引号的八进制转义，
//   旧实现按行切分后拿去 fs.existsSync → 恒为 false → 中文文件名的文件全部被静默跳过。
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

test('QQ/group ID detection: real-looking IDs in many spellings, no timestamp false positives', () => {
  const R = { literals: [] };
  const ids = (line) => scanAndSanitizeText('t.mjs', line, R, {}).unknownIdHits.length;
  assert.equal(ids('[CQ:at,qq=' + '839124' + '348]'), 1);
  assert.equal(ids('{"qq": ' + '3937956' + '599}'), 1);
  assert.equal(ids('userId: ' + '2956663' + '656'), 1);
  assert.equal(ids("chatId: 'group:" + '661580' + "035'"), 1);
  assert.equal(ids('self_id: SELF, time: 1733011200'), 0);
  assert.equal(ids("tool({ qq: '20003' })"), 0);
  assert.equal(ids('group_id: 90000002'), 0);
});

test('a real key is not excused by unrelated words on the same line', () => {
  const R = { literals: [] };
  const key = 'sk-' + 'proj-AbCdEfGhIjKlMnOpQrStUvWx1234';
  assert.equal(scanAndSanitizeText('s.mjs', 'const k = "' + key + '"; // latest <b>', R, {}).secretHits.length, 1);
  assert.equal(scanAndSanitizeText('s.mjs', 'apiKey: "sk-' + 'test-xxxxxxxxxxxxxxxxxxxxxxxx"', R, {}).secretHits.length, 0);
});

test('CLI: a malformed check command is a usage error, never an auto-fix run', () => {
  for (const argv of [['--check-dir'], ['--check-ids'], ['--check-dir', '--check-ids']]) {
    let code = 0;
    try { execFileSync(process.execPath, [GUARD, ...argv], { stdio: 'pipe' }); } catch (e) { code = e.status; }
    assert.equal(code, 2, JSON.stringify(argv));
  }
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
  const pathRes = scanAndSanitizeText(
    'tools/demo.mjs',
    pathSample,
    localRules,
    { autoFix: true }
  );
  assert.equal(pathRes.privacyHits.length, 2);
  assert.equal(pathRes.changed, true);
  assert.match(pathRes.sanitized, /Users\\\\<USER>/);
  assert.match(pathRes.sanitized, /onebot_<botQQ>\.json/);

  const unknownIdSample = 'const q = { group_' + 'id: ' + '777666555 };\n';
  const unknownIdRes = scanAndSanitizeText(
    'tools/test.mjs',
    unknownIdSample,
    localRules,
    { autoFix: false }
  );
  assert.equal(unknownIdRes.unknownIdHits.length, 1);

  const safeIdRes = scanAndSanitizeText(
    'tools/test.mjs',
    "const q = { group_id: 90000001, user_id: 10000001 };\n",
    localRules,
    { autoFix: false }
  );
  assert.equal(safeIdRes.unknownIdHits.length, 0);

  assert.ok(isForbiddenRepoPath('tools/_tmp-debug.mjs'));
  assert.ok(isForbiddenRepoPath('config.json'));
  assert.equal(isForbiddenRepoPath('src/index.mjs'), null);

  const badSelf = checkSelfTemplateContract('seed/SELF.src.md', 'Real author diary D:\\AI\\secret');
  assert.ok(badSelf.length >= 2);
  const goodSelf = checkSelfTemplateContract('seed/SELF.src.md', '# {助手名称}\n我是 {助手名称}，陪伴 {用户称呼}。\n');
  assert.equal(goodSelf.length, 0);
});
