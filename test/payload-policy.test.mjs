import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { listPayloadFiles, referencedFiles, isTestArtifact, USER_CLI_TOOLS } from '../tools/payload-policy.mjs';
import { signingConfig, signArgs, writeChecksums } from '../tools/dist-sign.mjs';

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
  ]) assert.ok(SET.has(must), 'payload must contain ' + must);
  for (const cli of USER_CLI_TOOLS) {
    if (fs.existsSync(path.join(ROOT, 'tools', cli))) assert.ok(SET.has('tools/' + cli), 'CLI tool missing: ' + cli);
  }
});

test('every relative dependency of shipped code is shipped (closure), except package.json and test scripts', () => {
  const missing = [];
  for (const rel of LIST) {
    if (!/\.(mjs|cjs|js)$/.test(rel)) continue;
    for (const dep of referencedFiles(ROOT, rel)) {
      if (SET.has(dep) || dep === 'package.json' || isTestArtifact(dep)) continue;
      missing.push(rel + ' -> ' + dep);
    }
  }
  assert.deepEqual(missing, []);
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
