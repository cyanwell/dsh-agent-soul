// test/privacy-sanitizer.test.mjs
// 2.6.0 审计：便携包缺模块导致 Core 起不来的回归守护（make-dist 的出包门禁之外，在测试期再兜一层）
//   1. Core 协作 / 主题商店模块的导入闭包全部落在发版载荷树内，不再引用 .githooks/；
//   2. 导入这些 Core 模块时零子进程（privacy-guard.mjs 导入期会跑 git --version，不能进 Core 启动路径）；
//   3. 运行时的 src/web/privacy-sanitizer.mjs 与 git 钩子 .githooks/privacy-guard.mjs 是两份规则，
//      这里用同一批输入逐项比对判定和脱敏结果，防止两份规则以后改着改着对不上。
//
// 语料里的密钥、路径、QQ 号都在运行时拼出来（源码里不出现完整字面量，免得被提交钩子拦下）。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

import { PAYLOAD_TREES } from '../tools/payload-policy.mjs';
import * as runtimeSanitizer from '../src/web/privacy-sanitizer.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');
const CORE_ENTRIES = ['src/web/github-collab-http.mjs', 'src/web/theme-store-http.mjs', 'src/web/privacy-sanitizer.mjs'];

/** 收集一个模块里所有相对路径的静态 / 动态 import。 */
function relativeImports(absFile) {
  const src = fs.readFileSync(absFile, 'utf8');
  const out = [];
  const re = /(?:\bfrom\s*|\bimport\s*\(\s*|\bimport\s+)['"](\.{1,2}\/[^'"]+)['"]/g;
  let m;
  while ((m = re.exec(src)) !== null) out.push(m[1]);
  return out;
}

test('Core 协作 / 主题商店模块的导入闭包全部落在发版载荷树内（不引用 .githooks/）', () => {
  const allowedTops = new Set([...PAYLOAD_TREES, 'tools']);
  const seen = new Set();
  const queue = CORE_ENTRIES.map((rel) => path.join(REPO_ROOT, rel));
  while (queue.length) {
    const abs = queue.shift();
    if (seen.has(abs)) continue;
    seen.add(abs);
    for (const spec of relativeImports(abs)) {
      const target = path.resolve(path.dirname(abs), spec);
      const rel = path.relative(REPO_ROOT, target).replace(/\\/g, '/');
      const top = rel.split('/')[0];
      assert.notEqual(top, '.githooks', `${path.relative(REPO_ROOT, abs)} 不得导入 .githooks/（发版载荷里没有）：${spec}`);
      assert.ok(allowedTops.has(top), `${path.relative(REPO_ROOT, abs)} 的导入 ${spec} 落在载荷树之外（${rel}）`);
      assert.ok(fs.existsSync(target), `导入目标必须存在：${rel}`);
      if (/\.m?js$/.test(target)) queue.push(target);
    }
  }
  assert.ok(seen.size >= CORE_ENTRIES.length);
});

test('导入 privacy-sanitizer / github-collab-http / theme-store-http 时零子进程', () => {
  // 子进程里先把 child_process 的全部入口换成「只记录、直接抛错」的桩（绝不真的起进程），再动态导入目标模块
  const probe = `
    import cp from 'node:child_process';
    import { syncBuiltinESMExports } from 'node:module';
    const calls = [];
    for (const k of ['execFileSync', 'execSync', 'spawnSync', 'spawn', 'execFile', 'exec', 'fork']) {
      cp[k] = (...a) => { calls.push(k + ':' + String(a[0])); throw new Error('probe: child_process blocked'); };
    }
    syncBuiltinESMExports();
    const root = process.env.PROBE_ROOT_URL;
    await import(new URL('src/web/privacy-sanitizer.mjs', root));
    await import(new URL('src/web/github-collab-http.mjs', root));
    await import(new URL('src/web/theme-store-http.mjs', root));
    const coreCalls = calls.length;
    try { await import(new URL('.githooks/privacy-guard.mjs', root)); } catch {}
    console.log(JSON.stringify({ coreCalls, guardCalls: calls.length - coreCalls }));
  `;
  const out = execFileSync(process.execPath, ['--input-type=module', '-e', probe], {
    encoding: 'utf8',
    windowsHide: true,
    env: { ...process.env, PROBE_ROOT_URL: pathToFileURL(REPO_ROOT + path.sep).href },
  });
  const r = JSON.parse(out.trim().split(/\r?\n/).pop());
  assert.equal(r.coreCalls, 0, 'Core 模块导入期不得起任何子进程');
  assert.ok(r.guardCalls >= 1, '对照组：privacy-guard.mjs 导入期确实会探测 git（所以它不能留在 Core 启动路径上）');
});

test('privacy-sanitizer 与 git 钩子对同一批输入的判定和脱敏结果一致', async () => {
  const hook = await import(pathToFileURL(path.join(REPO_ROOT, '.githooks', 'privacy-guard.mjs')).href);
  const rules = { literals: [] };
  const corpus = [
    ['普通文本', '普通的一段话，没有任何敏感信息。'],
    ['sk- 形态密钥', 'key: ' + 's' + 'k-' + 'Q'.repeat(24)],
    ['GitHub token', 'gh' + 'p_' + 'R'.repeat(36)],
    ['硬编码口令', 'pass' + 'word = "' + 'Zq7Lm2Pw9Rt4' + '"'],
    ['Windows 用户目录', 'see C:\\' + 'Users\\' + 'parityperson\\notes.txt'],
    ['POSIX 用户目录', 'open /ho' + 'me/' + 'parityperson/notes.txt now'],
    ['QQ 号', 'group' + '_id: ' + '2' + '84719365'],
    ['占位 QQ 号', 'group' + '_id: ' + '123456789'],
  ];
  for (const [label, text] of corpus) {
    for (const autoFix of [false, true]) {
      const a = runtimeSanitizer.scanAndSanitizeText('src/web/parity-check.md', text, rules, { autoFix });
      const b = hook.scanAndSanitizeText('src/web/parity-check.md', text, rules, { autoFix });
      const shape = (x) => ({
        secret: x.secretHits.length,
        privacy: x.privacyHits.length,
        unknownId: x.unknownIdHits.length,
        sanitized: x.sanitized,
      });
      assert.deepEqual(shape(a), shape(b), `${label}（autoFix=${autoFix}）：运行时脱敏与 git 钩子判定不一致`);
    }
  }
  // 语料本身要真能命中，否则比对没有意义
  const hits = (text) => runtimeSanitizer.scanAndSanitizeText('src/web/parity-check.md', text, rules, { autoFix: false });
  assert.equal(hits(corpus[1][1]).secretHits.length, 1);
  assert.equal(hits(corpus[4][1]).privacyHits.length, 1);
  assert.equal(hits(corpus[6][1]).unknownIdHits.length, 1);
  assert.equal(hits(corpus[7][1]).unknownIdHits.length, 0);
});
