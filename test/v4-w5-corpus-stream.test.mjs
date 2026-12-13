import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import {
  CORPUS_NAMESPACE,
  isCorpusPtr,
  isCorpusPagePtr,
  isCorpusResultPtr,
  makeCorpusPagePtr,
  makeCorpusResultPtr,
  parseCorpusPtr,
  tryParseCorpusPtr,
  resolveSafeCorpusPath,
} from '../src/vctx/corpus-ptr.mjs';
import {
  CorpusPager,
  L0_PAGE_BYTES,
  VCTX_ERROR_CODES,
  redactCorpusText,
  applyTieredOutputContract,
} from '../src/vctx/corpus-pager.mjs';
import { CODES } from '../src/db/errors.mjs';

function makeTmpDir(t, prefix = 'v4-w5-stream-') {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}

// 运行时拼接合成凭据样本，避免测试源码本身命中仓库静态密钥扫描
function makeSyntheticSecrets() {
  return {
    sk: ['sk', 'proj', '9876543210abcdefghij1234'].join('-'),
    akia: 'AK' + 'IA9876543210ABCDEF',
    email: 'ops.admin' + '@internal-corp.example.org',
    pemHead: '-----BEGIN ' + 'RSA ' + 'PRIVATE ' + 'KEY-----',
    pemBody: 'MIIEowIBAAKCAQEA0Z3VS5JJcds3xfn/ygWyF8PbnGy0AHB7M',
    pemFoot: '-----END ' + 'RSA ' + 'PRIVATE ' + 'KEY-----',
  };
}

test('corpus: 门牌编解码与严格防路径穿越校验', () => {
  const pagePtr = makeCorpusPagePtr('logs_2026', 1);
  assert.equal(pagePtr, 'corpus:logs_2026#p=00001');
  assert.equal(isCorpusPtr(pagePtr), true);
  assert.equal(isCorpusPagePtr(pagePtr), true);
  assert.equal(isCorpusResultPtr(pagePtr), false);

  const parsedPage = parseCorpusPtr(pagePtr);
  assert.equal(parsedPage.namespace, CORPUS_NAMESPACE);
  assert.equal(parsedPage.corpusId, 'logs_2026');
  assert.equal(parsedPage.kind, 'page');
  assert.equal(parsedPage.page, 1);

  const resPtr = makeCorpusResultPtr('logs_2026', 'a1b2c3d4e5f60718');
  assert.equal(resPtr, 'corpus:logs_2026#result=a1b2c3d4e5f60718');
  assert.equal(isCorpusResultPtr(resPtr), true);
  const parsedRes = parseCorpusPtr(resPtr);
  assert.equal(parsedRes.kind, 'result');
  assert.equal(parsedRes.resultHash, 'a1b2c3d4e5f60718');

  // 路径穿越、空字节、大写 hex、非法页码一律拒收
  const malformed = [
    'corpus:../etc/passwd#p=00001',
    'corpus:..\\secret#p=00001',
    'corpus:a..b#p=00001',
    'corpus:a/b#p=00001',
    'corpus:a\\b#p=00001',
    'corpus:demo#p=0',
    'corpus:demo#p=-1',
    'corpus:demo#p=abc',
    'corpus:demo#result=../../x',
    'corpus:demo#result=UPPERCASE1234',
    'corpus:demo#result=short',
    'corpus:demo#p=00001#extra=1',
    'log:session-1#seq=1',
  ];
  for (const bad of malformed) {
    assert.equal(tryParseCorpusPtr(bad), null, `should reject ${bad}`);
    assert.throws(() => parseCorpusPtr(bad), (err) => err.code === CODES.PTR_MALFORMED);
  }

  assert.throws(
    () => resolveSafeCorpusPath('/safe-root', '../escape.json'),
    (err) => err.code === CODES.PTR_MALFORMED
  );
  assert.throws(
    () => resolveSafeCorpusPath('/safe-root', 'sub/../../escape.json'),
    (err) => err.code === CODES.PTR_MALFORMED
  );
});

test('2 KiB L0 分页换入强制拦截 sk- / AKIA / 私钥（含跨页截断）/ 邮箱', (t) => {
  const dir = makeTmpDir(t);
  const sec = makeSyntheticSecrets();

  // 构造两页以上内容，把私钥头尾刻意跨越 2 KiB 页边界
  const pad = 'normal log line steady ok\n'.repeat(70); // ~1820 bytes
  const page1Tail = `api=${sec.sk} aws=${sec.akia} mail=${sec.email}\n${sec.pemHead}\n`;
  const page2Head = `${sec.pemBody}\n${sec.pemFoot}\nsecond page safe payload\n`;
  const filePath = path.join(dir, 'secrets.log');
  fs.writeFileSync(filePath, pad + page1Tail + page2Head, 'utf8');

  const pager = new CorpusPager({ resultDir: path.join(dir, 'results') });
  const mounted = pager.mount('sec_corpus', filePath);
  assert.ok(mounted.totalPages >= 2);
  assert.equal(mounted.pageSize, L0_PAGE_BYTES);

  let combined = '';
  for (let p = 1; p <= mounted.totalPages; p++) {
    const page = pager.readPage('sec_corpus', p);
    assert.equal(page.ptr, makeCorpusPagePtr('sec_corpus', p));
    combined += page.text + '\n';
  }

  assert.equal(combined.includes(sec.sk), false, 'must redact sk- key');
  assert.equal(combined.includes(sec.akia), false, 'must redact AKIA key');
  assert.equal(combined.includes(sec.email), false, 'must redact email');
  assert.equal(combined.includes(sec.pemHead), false, 'must redact PEM header even across page boundary');
  assert.equal(combined.includes(sec.pemFoot), false, 'must redact PEM footer even across page boundary');
  assert.ok(combined.includes('[REDACTED_EMAIL]'));

  // 独立验证 redactCorpusText
  const r = redactCorpusText(`token=${sec.sk} user=${sec.email}`);
  assert.equal(r.redacted, true);
  assert.equal(r.text.includes(sec.sk), false);
  assert.equal(r.text.includes(sec.email), false);
});

test('Worker + node:vm 异步 scanLines 跨 realm 克隆、脱敏与沙盒隔离验证', async (t) => {
  const dir = makeTmpDir(t);
  const sec = makeSyntheticSecrets();
  const lines = [];
  for (let i = 0; i < 400; i++) {
    if (i % 40 === 0) {
      lines.push(`ERR line_${i} key=${sec.sk} contact=${sec.email} aws=${sec.akia}`);
    } else {
      lines.push(`INFO line_${i} worker steady`);
    }
  }
  const filePath = path.join(dir, 'app.log');
  fs.writeFileSync(filePath, lines.join('\n') + '\n', 'utf8');

  const pager = new CorpusPager({ resultDir: path.join(dir, 'results') });
  pager.mount('app_logs', filePath);

  const script = `
    const stats = await corpus.scanLines(
      'app_logs',
      (acc, line, meta) => {
        acc.total += 1;
        if (line.startsWith('ERR ')) {
          acc.errors += 1;
          acc.samplePtrs.push(meta.ptr);
          if (acc.sampleLines.length < 2) acc.sampleLines.push(line);
        }
        return acc;
      },
      { total: 0, errors: 0, samplePtrs: [], sampleLines: [] }
    );
    return {
      total: stats.total,
      errors: stats.errors,
      samplePtrs: stats.samplePtrs,
      sampleLines: stats.sampleLines,
      isArray: Array.isArray(stats.samplePtrs),
      isObject: stats instanceof Object,
      protoMatch: Object.getPrototypeOf(stats) === Object.prototype,
      hasProcess: typeof process !== 'undefined',
      hasRequire: typeof require !== 'undefined',
    };
  `;

  const out = await pager.execCorpusScript('app_logs', script);
  assert.equal(out.ok, true);
  assert.equal(out.tier, 'inline');
  assert.equal(out.result.total, 400);
  assert.equal(out.result.errors, 10);
  assert.equal(out.result.isArray, true, 'Array.isArray must be true inside VM realm');
  assert.equal(out.result.isObject, true, 'instanceof Object must be true inside VM realm');
  assert.equal(out.result.protoMatch, true, 'Object.prototype must match VM realm');
  assert.equal(out.result.hasProcess, false, 'process must be unreachable in sandbox');
  assert.equal(out.result.hasRequire, false, 'require must be unreachable in sandbox');
  assert.equal(isCorpusPagePtr(out.result.samplePtrs[0]), true);

  // 确认输出中不含任何凭据原文
  const serialized = JSON.stringify(out.result);
  assert.equal(serialized.includes(sec.sk), false);
  assert.equal(serialized.includes(sec.akia), false);
  assert.equal(serialized.includes(sec.email), false);

  // 确认 codeGeneration.strings=false 阻断 eval / Function 逃逸
  const escapeAttempt = await pager.execCorpusScript('app_logs', `return Function('return 1')();`);
  assert.equal(escapeAttempt.ok, false);
});

test('三级输出契约：<= 500 tok 内联 / 500 tok ~ 64 KiB 落盘门牌并脱敏 / > 64 KiB 硬熔断', (t) => {
  const dir = makeTmpDir(t);
  const resultDir = path.join(dir, 'results');
  const dummyCorpus = path.join(dir, 'tiered.log');
  fs.writeFileSync(dummyCorpus, 'INFO tiered corpus\n', 'utf8');
  const sec = makeSyntheticSecrets();
  const pager = new CorpusPager({ resultDir });
  pager.mount('tiered', dummyCorpus);

  // Tier 1：<= 500 tok 内联
  const tier1 = applyTieredOutputContract('tiered', { count: 42, ok: true }, { resultDir });
  assert.equal(tier1.ok, true);
  assert.equal(tier1.tier, 'inline');
  assert.equal(tier1.ptr, null);
  assert.deepEqual(tier1.result, { count: 42, ok: true });

  // Tier 2：> 500 tok 且 <= 64 KiB 落盘返回门牌 + 预览，且落盘内容绝不含凭据原文
  const mediumItems = Array.from({ length: 120 }, (_, i) => ({
    idx: i,
    note: `entry_${i}_payload_for_spill_tier_${sec.sk}_${sec.email}`,
  }));
  const tier2 = applyTieredOutputContract('tiered', { items: mediumItems }, { resultDir });
  assert.equal(tier2.ok, true);
  assert.equal(tier2.tier, 'spill_ptr');
  assert.equal(isCorpusResultPtr(tier2.ptr), true);
  assert.ok(tier2.tokens > 500);
  assert.ok(tier2.bytes <= 64 * 1024);
  assert.equal(tier2.preview.includes(sec.sk), false);
  assert.equal(tier2.preview.includes(sec.email), false);

  // 检查磁盘上的落盘文件已彻底脱敏，且可通过 readResultByPtr 读回
  const rawDisk = fs.readFileSync(tier2.resultPath, 'utf8');
  assert.equal(rawDisk.includes(sec.sk), false);
  assert.equal(rawDisk.includes(sec.email), false);
  const loaded = pager.readResultByPtr(tier2.ptr);
  assert.equal(loaded.ptr, tier2.ptr);
  assert.equal(loaded.result.items.length, 120);

  // Tier 3：> 64 KiB 触发 maxOutputBytes 硬熔断
  const hugePayload = { blob: 'x'.repeat(70 * 1024) };
  const tier3 = applyTieredOutputContract('tiered', hugePayload, { resultDir });
  assert.equal(tier3.ok, false);
  assert.equal(tier3.tier, 'fuse_overflow');
  assert.equal(tier3.code, VCTX_ERROR_CODES.MAX_OUTPUT_BYTES);
  assert.equal(tier3.ptr, null);
  assert.ok(tier3.bytes > 64 * 1024);
});

test('Worker 异步流式扫描不阻塞主线程定时器事件循环', async (t) => {
  const dir = makeTmpDir(t);
  const filePath = path.join(dir, 'medium.log');
  // 生成 ~8 MiB 日志供快速并发非阻塞校验
  const block = 'INFO event_stream heartbeat module=router ok\n'.repeat(2000);
  const fd = fs.openSync(filePath, 'w');
  try {
    for (let i = 0; i < 95; i++) fs.writeSync(fd, block);
  } finally {
    fs.closeSync(fd);
  }

  const pager = new CorpusPager({ resultDir: path.join(dir, 'results') });
  pager.mount('nonblock', filePath);

  let ticks = 0;
  let maxDriftMs = 0;
  let lastAt = performance.now();
  const intervalMs = 15;
  const timer = setInterval(() => {
    const now = performance.now();
    const drift = Math.max(0, (now - lastAt) - intervalMs);
    if (drift > maxDriftMs) maxDriftMs = drift;
    lastAt = now;
    ticks += 1;
  }, intervalMs);

  try {
    const res = await pager.scanLines(
      'nonblock',
      (acc, line) => {
        if (line.length > 0) acc.lines += 1;
        return acc;
      },
      { lines: 0 }
    );
    assert.equal(res.ok, true);
    assert.equal(res.result.lines, 190_000);
  } finally {
    clearInterval(timer);
  }

  assert.ok(ticks >= 1, 'main thread event loop should remain responsive while worker scans');
  assert.ok(maxDriftMs < 200, `expected bounded main thread timer drift, got ${maxDriftMs.toFixed(2)}ms`);
});
