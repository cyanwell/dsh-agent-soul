import test from 'node:test';
import assert from 'node:assert/strict';
import { isDevelopmentResidualName } from '../tools/payload-policy.mjs';
import {
  isForbiddenRepoPath,
  checkSelfTemplateContract,
  scanAndSanitizeText,
} from '../.githooks/privacy-guard.mjs';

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
