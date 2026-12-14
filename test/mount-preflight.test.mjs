import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(fileURLToPath(new URL('..', import.meta.url)));
const SCRIPT = path.join(ROOT, 'tools', 'mount-preflight.mjs');

function runScript(extraEnv = {}) {
  return spawnSync(process.execPath, [SCRIPT], {
    cwd: ROOT,
    encoding: 'utf8',
    timeout: 60000,
    env: {
      ...process.env,
      ...extraEnv,
    },
  });
}

test('Issue #60 回归①：已有 data/sessions/preflight-1/keep.txt 绝不被触碰或删除', () => {
  const sandbox = fs.mkdtempSync(path.join(os.tmpdir(), 'preflight-test-preserve-'));
  const fakeUserData = path.join(sandbox, 'user-data');
  const existingSessionDir = path.join(fakeUserData, 'sessions', 'preflight-1');
  const keepFile = path.join(existingSessionDir, 'keep.txt');
  const sentinelContent = 'user-precious-data-do-not-delete-' + Date.now();
  fs.mkdirSync(existingSessionDir, { recursive: true });
  fs.writeFileSync(keepFile, sentinelContent, 'utf8');

  const customTmp = path.join(sandbox, 'tmp');
  fs.mkdirSync(customTmp, { recursive: true });

  try {
    const res = runScript({
      AGENT_SOUL_HOME: sandbox,
      AGENT_SOUL_DATA: fakeUserData,
      TMP: customTmp,
      TEMP: customTmp,
      TMPDIR: customTmp,
    });
    assert.equal(res.status, 0, '预期正常退出，实际 stderr:\n' + res.stderr + '\nstdout:\n' + res.stdout);
    assert.equal(fs.existsSync(keepFile), true, '用户已有的 preflight-1/keep.txt 不得被删除');
    assert.equal(fs.readFileSync(keepFile, 'utf8'), sentinelContent, '用户已有文件内容不得被篡改');
    assert.equal(
      fs.existsSync(path.join(existingSessionDir, 'frames.jsonl')),
      false,
      '预演不得向用户数据目录写入 frames.jsonl',
    );
  } finally {
    fs.rmSync(sandbox, { recursive: true, force: true });
  }
});

test('Issue #60 回归②：AGENT_SOUL_READONLY=1 写入被拒时必须返回非零退出码并清理临时目录', () => {
  const customTmp = fs.mkdtempSync(path.join(os.tmpdir(), 'preflight-test-ro-tmp-'));
  try {
    const res = runScript({
      AGENT_SOUL_READONLY: '1',
      TMP: customTmp,
      TEMP: customTmp,
      TMPDIR: customTmp,
    });
    assert.notEqual(res.status, 0, '只读模式写入失败时必须返回非零退出码，实际 status=' + res.status);
    assert.match(
      res.stderr,
      /isError|只读|readonly|失败/i,
      'stderr 应明确输出失败原因，实际 stderr:\n' + res.stderr,
    );
    const leftovers = fs.readdirSync(customTmp).filter((n) => n.startsWith('agent-soul-preflight-'));
    assert.deepEqual(leftovers, [], '失败退出后仍须清理自身临时目录，实际残留: ' + JSON.stringify(leftovers));
  } finally {
    fs.rmSync(customTmp, { recursive: true, force: true });
  }
});

test('Issue #60 回归③：正常隔离运行返回 0、验证真实读回并彻底清理自身临时目录', () => {
  const customTmp = fs.mkdtempSync(path.join(os.tmpdir(), 'preflight-test-ok-tmp-'));
  try {
    const res = runScript({
      TMP: customTmp,
      TEMP: customTmp,
      TMPDIR: customTmp,
    });
    assert.equal(res.status, 0, '预期退出码 0，实际 stderr:\n' + res.stderr + '\nstdout:\n' + res.stdout);
    assert.match(res.stdout, /落盘校验:\s*preflight-1\s*有\s*\d+\s*帧且样本已读回\s*✓/);

    const m = res.stdout.match(/隔离目录\s+(.+)/);
    assert.ok(m && m[1], 'stdout 应输出隔离目录路径');
    const usedTmpDir = m[1].trim();
    assert.equal(
      path.resolve(usedTmpDir).startsWith(path.resolve(customTmp)),
      true,
      '隔离目录应创建在 os.tmpdir() 下，实际: ' + usedTmpDir,
    );
    assert.equal(fs.existsSync(usedTmpDir), false, '脚本退出后隔离目录必须已被删除: ' + usedTmpDir);

    const leftovers = fs.readdirSync(customTmp).filter((n) => n.startsWith('agent-soul-preflight-'));
    assert.deepEqual(leftovers, [], '临时目录下不得有残留目录: ' + JSON.stringify(leftovers));
  } finally {
    fs.rmSync(customTmp, { recursive: true, force: true });
  }
});
