import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';

import {
  makePtr,
  parsePtr,
  isPtr,
  makeToolPtr,
  parseToolPtr,
  parseCorpusPtr,
  formatCorpusPtr,
  isCorpusPtr,
} from '../src/db/ptr.mjs';
import { CODES } from '../src/db/errors.mjs';
import { estimateSegmentedTokens } from '../src/llm/token-estimate.mjs';
import {
  CorpusPager,
  L0_PAGE_BYTES,
  SCAN_CHUNK_BYTES,
  SPILL_MAX_BYTES,
  VCTX_ERROR_CODES,
  applyTieredOutputContract,
} from '../src/vctx/corpus-pager.mjs';
import {
  PARTITION_PAGES,
  WAYPOINT_FIELD_WHITELIST,
  buildStructTree,
  buildVctxCacheKey,
  clearStructTreeCache,
  containsConcreteValue,
  sanitizeWaypointLabel,
} from '../src/vctx/struct-tree.mjs';
import {
  CorpusMMU,
  MMU_ERROR_CODES,
  buildMmuCacheKey,
} from '../src/vctx/corpus-mmu.mjs';
import {
  BUDGET_ERROR_CODES,
  arbitrateTurnBudget,
  assertZeroAddedTools,
} from '../src/vctx/budget-arbiter.mjs';
import { runPtcScript } from '../src/harness/ptc-runtime.mjs';

function makeTmpDir(t, prefix = 'v4-w5-integ-') {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}

// 运行时拼接合成凭据，避免测试源码本身命中仓库静态密钥检查
function makeSecrets() {
  return {
    sk: ['sk', 'vctx', '0123456789abcdefghij9876'].join('-'),
    akia: 'AK' + 'IA1122334455667788',
    email: 'audit.user' + '@corp-internal.example.net',
    pemHead: '-----BEGIN ' + 'RSA ' + 'PRIVATE ' + 'KEY-----',
    pemMid1: 'MIIEpAIBAAKCAQEAz9x8c7v6b5n4m3l2k1j0h9g8f7d6s5a4',
    pemMid2: 'QWERTYUIOPASDFGHJKLZXCVBNM1234567890abcdefABCDEF',
    pemFoot: '-----END ' + 'RSA ' + 'PRIVATE ' + 'KEY-----',
  };
}

function createMockActiveTools() {
  const specs = [
    { type: 'function', function: { name: 'soul_echo_search', description: 'search echo' } },
    { type: 'function', function: { name: 'soul_echo_open', description: 'open ptr' } },
    { type: 'function', function: { name: 'soul_ptc_exec', description: 'run ptc' } },
  ];
  return {
    specs: () => specs.slice(),
    async execute(name, args) {
      return { ok: true, content: JSON.stringify({ tool: name, args }) };
    },
  };
}

// ============================================================================
// 1. A7：src/db/ptr.mjs 统一门牌接入与全兼容校验
// ============================================================================

test('A7.1 ptr.mjs 导出 parseCorpusPtr/formatCorpusPtr 并接入统一 parsePtr，既有门牌 100% 兼容', (t) => {
  const dir = makeTmpDir(t);
  const pagePtr = formatCorpusPtr('reg_alpha', 7);
  assert.equal(pagePtr, 'corpus:reg_alpha#p=00007');
  assert.equal(formatCorpusPtr({ corpusId: 'reg_alpha', resultHash: '0123456789abcdef' }), 'corpus:reg_alpha#result=0123456789abcdef');

  assert.equal(isPtr(pagePtr), true);
  assert.equal(isCorpusPtr(pagePtr), true);
  const parsedUnified = parsePtr(pagePtr);
  assert.equal(parsedUnified.namespace, 'corpus');
  assert.equal(parsedUnified.corpusId, 'reg_alpha');
  assert.equal(parsedUnified.kind, 'page');
  assert.equal(parsedUnified.page, 7);
  assert.deepEqual(parsedUnified, parseCorpusPtr(pagePtr));

  // 既有 log: / v4log: / tool: 100% 兼容
  assert.equal(makePtr('log', 'sess-1', 42), 'log:sess-1#seq=42');
  assert.equal(parsePtr('v4log:sess-2#seq=0').seq, 0);
  assert.equal(isPtr('log:sess-1#seq=01'), false);
  assert.throws(() => parsePtr('log:sess-1#seq=01'), (e) => e.code === CODES.PTR_MALFORMED);
  assert.equal(parseToolPtr(makeToolPtr('202612p1', 'sess-1', 'call-9')).callId, 'call-9');

  // 语料 ID 仅查注册表，绝不解释为文件路径
  const realFile = path.join(dir, 'secret.txt');
  fs.writeFileSync(realFile, 'should never be opened via corpusId path', 'utf8');
  const pager = new CorpusPager({ resultDir: path.join(dir, 'results') });
  assert.throws(() => parsePtr(`corpus:${realFile}#p=00001`), (e) => e.code === CODES.PTR_MALFORMED);
  assert.throws(() => pager.readByPtr('corpus:secret.txt#p=00001'), (e) => e.code === VCTX_ERROR_CODES.CORPUS_NOT_FOUND);
});

// ============================================================================
// 2. A7：跨 2,048 B 页边界对抗（中文 UTF-8、CRLF、sk- / AKIA / 跨多页 PEM 私钥）
// ============================================================================

test('A7.2 跨 2,048 B 页边界：中文 UTF-8 起始字节归属无损、CRLF 不撕裂、跨页凭据与多页私钥零泄漏', (t) => {
  const dir = makeTmpDir(t);
  const sec = makeSecrets();

  // Case A：中文字符精确跨越 byte 2047..2049，CRLF 精确跨越 byte 4095..4096
  const p1Ascii = 'A'.repeat(L0_PAGE_BYTES - 1); // byte 0..2046（2047 bytes）
  const cnBridge = '中文跨页无损测试';           // 首字 '中' 占 byte 2047, 2048, 2049（精确跨越 2048！）
  const cnBytes = Buffer.byteLength(cnBridge, 'utf8');
  const fillerToPage2End = 'B'.repeat((2 * L0_PAGE_BYTES) - (p1Ascii.length + cnBytes) - 1);
  const crlfBridge = '\r\nTAIL_AFTER_CRLF';     // '\r' 在 byte 4095，'\n' 在 byte 4096（精确跨越第 2/3 页！）
  const fullText = p1Ascii + cnBridge + fillerToPage2End + crlfBridge;

  const utf8File = path.join(dir, 'utf8-crlf-cross-page.txt');
  fs.writeFileSync(utf8File, fullText, 'utf8');

  const pager = new CorpusPager({ resultDir: path.join(dir, 'results') });
  const m1 = pager.mount('utf8_pages', utf8File);
  assert.equal(m1.totalPages, 3);

  const page1 = pager.readPage('utf8_pages', 1);
  const page2 = pager.readPage('utf8_pages', 2);
  const page3 = pager.readPage('utf8_pages', 3);

  // 每页均无 UTF-8 替换乱码 \uFFFD，且拼接还原与原文 100% 逐字一致
  assert.equal(page1.text.includes('\uFFFD'), false);
  assert.equal(page2.text.includes('\uFFFD'), false);
  assert.equal(page3.text.includes('\uFFFD'), false);
  assert.equal(page1.text + page2.text + page3.text, fullText);
  assert.ok(page1.text.endsWith('中'), 'lead byte at 2047 assigns full char to page 1');
  assert.ok(page2.text.startsWith('文跨页无损测试'));
  assert.ok(page2.text.endsWith('\r\n'), 'CRLF starting at 4095 belongs completely to page 2');
  assert.ok(page3.text.startsWith('TAIL_AFTER_CRLF'));

  // Case B：sk-、AKIA、多行 PEM 私钥块跨越第 2,048 B 与第 4,096 B 页边界
  const preSk = 'P'.repeat(L0_PAGE_BYTES - 9) + ' '; // 让 sk- 前 8 字节在 Page 1，后半截在 Page 2
  const skLine = `${sec.sk}\n`;
  const midPad = 'M'.repeat(L0_PAGE_BYTES - (Buffer.byteLength(skLine, 'utf8') - 8) - 11) + ' ';
  const akiaLine = `${sec.akia}\n`;                  // AKIA 前 10 字节在 Page 2，后 10 字节在 Page 3
  // 多页 PEM 私钥块：BEGIN 在 Page 3 末，整整一页裸 Base64 私钥体填满 Page 4，END 在 Page 5 开头
  const pemChunk = [
    sec.pemHead,
    ...Array.from({ length: 90 }, (_, i) => `${sec.pemMid1}${String(i).padStart(2, '0')}`),
    sec.pemMid2,
    sec.pemFoot,
    'SAFE_EPILOGUE',
  ].join('\n');
  const secFile = path.join(dir, 'secrets-cross-page.log');
  fs.writeFileSync(secFile, preSk + skLine + midPad + akiaLine + pemChunk, 'utf8');

  const m2 = pager.mount('sec_cross', secFile);
  assert.ok(m2.totalPages >= 5);

  for (let p = 1; p <= m2.totalPages; p++) {
    const pg = pager.readPage('sec_cross', p);
    assert.equal(pg.text.includes(sec.sk.slice(0, 12)), false, `page ${p} leaked sk prefix`);
    assert.equal(pg.text.includes(sec.sk.slice(-10)), false, `page ${p} leaked sk suffix`);
    assert.equal(pg.text.includes(sec.akia.slice(0, 10)), false, `page ${p} leaked AKIA prefix`);
    assert.equal(pg.text.includes(sec.akia.slice(-8)), false, `page ${p} leaked AKIA suffix`);
    assert.equal(pg.text.includes(sec.pemHead), false, `page ${p} leaked PEM header`);
    assert.equal(pg.text.includes(sec.pemMid1), false, `page ${p} leaked PEM body`);
    assert.equal(pg.text.includes(sec.pemMid2), false, `page ${p} leaked PEM body 2`);
    assert.equal(pg.text.includes(sec.pemFoot), false, `page ${p} leaked PEM footer`);
  }
});

// ============================================================================
// 3. A7：跨 262,144 B 块边界对抗 + 超长无换行单行有界切片
// ============================================================================

test('A7.3 跨 262,144 B 块边界：中文 UTF-8、CRLF、sk-/AKIA/跨块 PEM 私钥 100% 脱敏 + 超长单行有界', async (t) => {
  const dir = makeTmpDir(t);
  const sec = makeSecrets();

  // 精确构造跨越 262,144 B（256 KiB）边界的数据：
  // 1) 块 1 边界（262,144）：中文字符 + sk- 跨块
  const prefix1 = 'L'.repeat(SCAN_CHUNK_BYTES - 10) + '\n';
  const remTo256k = SCAN_CHUNK_BYTES - Buffer.byteLength(prefix1, 'utf8'); // 9 bytes
  // 留 1 字节让 '跨'（3 bytes）落在 [262143, 262144, 262145]，后面紧跟 sk- 与 CRLF
  const crossLine1 = 'X'.repeat(Math.max(0, remTo256k - 1)) + `跨块中文_KEY=${sec.sk}\r\n`;

  // 2) 块 2 边界（524,288）：CRLF 精确跨块 + 跨块多行 PEM 私钥 + 跨块 AKIA
  const curLen = Buffer.byteLength(prefix1 + crossLine1, 'utf8');
  const to512k = (2 * SCAN_CHUNK_BYTES) - curLen;
  const pemBlock = `${sec.pemHead}\n${sec.pemMid1}\n${sec.pemMid2}\n${sec.pemFoot}\n`;
  // 让 pemHead 在 512 KiB 之前，pemMid2 和 pemFoot 在 512 KiB 之后！
  const padToPem = 'Q'.repeat(Math.max(0, to512k - Buffer.byteLength(sec.pemHead + '\n' + sec.pemMid1 + '\n', 'utf8') - 5)) + '\n';
  const afterPem = `AFTER_PEM_AKIA=${sec.akia} MAIL=${sec.email}\r\n`;

  const crossChunkFile = path.join(dir, 'cross-256k.log');
  fs.writeFileSync(crossChunkFile, prefix1 + crossLine1 + padToPem + pemBlock + afterPem, 'utf8');

  const pager = new CorpusPager({ resultDir: path.join(dir, 'results') });
  pager.mount('chunk256k', crossChunkFile);

  const scanRes = await pager.scanLines(
    'chunk256k',
    (acc, line) => {
      acc.lines += 1;
      if (line.includes('跨块中文_KEY=')) acc.cnLine = line;
      if (line.includes('AFTER_PEM_AKIA=')) acc.afterLine = line;
      if (line.includes('MIIEpAIBAA')) acc.leakedPemLines += 1;
      if (line.includes('\r')) acc.strayCR += 1;
      return acc;
    },
    { lines: 0, cnLine: '', afterLine: '', leakedPemLines: 0, strayCR: 0 }
  );

  assert.equal(scanRes.ok, true);
  assert.ok(scanRes.result.cnLine.includes('跨块中文_KEY='), `unexpected cnLine: ${scanRes.result.cnLine}`);
  assert.equal(scanRes.result.cnLine.includes('\uFFFD'), false);
  assert.equal(scanRes.result.cnLine.includes(sec.sk), false);
  assert.equal(scanRes.result.cnLine.includes(sec.sk.slice(0, 10)), false);
  assert.equal(scanRes.result.afterLine.includes(sec.akia), false);
  assert.equal(scanRes.result.afterLine.includes(sec.email), false);
  assert.equal(scanRes.result.leakedPemLines, 0, 'cross-chunk multi-line PEM body must be redacted by state machine');
  assert.equal(scanRes.result.strayCR, 0, 'CRLF must be cleanly stripped');

  // 超长无换行单行有界处理策略（maxLineChars=4096，写入 18 KiB 无换行且在切分边界塞入 sk-）
  const longNoNl = 'Z'.repeat(4085) + ' ' + sec.sk + ' ' + 'Y'.repeat(14_000);
  const longFile = path.join(dir, 'no-newline.txt');
  fs.writeFileSync(longFile, longNoNl, 'utf8');
  pager.mount('no_nl', longFile);

  const longRes = await pager.scanLines(
    'no_nl',
    (acc, line, meta) => {
      acc.segments += 1;
      if (meta.truncatedLine) acc.truncatedSegments += 1;
      if (line.includes('sk-vctx-')) acc.leaked += 1;
      return acc;
    },
    { segments: 0, truncatedSegments: 0, leaked: 0 },
    { maxLineChars: 4096 }
  );
  assert.equal(longRes.ok, true);
  assert.ok(longRes.result.segments >= 4);
  assert.ok(longRes.result.truncatedSegments >= 3);
  assert.equal(longRes.result.leaked, 0);
});

// ============================================================================
// 4. A7：精确边界（500/501 tok、65,536/65,537 B）、严格 JSON 拒绝与取消后迟到结果
// ============================================================================

test('A7.4 输出契约精确边界（500/501 tok、65536/65537 B）、非有限数/循环引用拒绝、取消不落盘', async (t) => {
  const dir = makeTmpDir(t);
  const resultDir = path.join(dir, 'results');

  // 1. 精确寻找 500 tok 与 501 tok 的 JSON 字符串长度
  const buildTextPayload = (len) => ({ t: 'a'.repeat(len) });
  let len500 = 1;
  while (estimateSegmentedTokens(JSON.stringify(buildTextPayload(len500))) < 500) len500 += 1;
  assert.equal(estimateSegmentedTokens(JSON.stringify(buildTextPayload(len500))), 500);
  let len501 = len500 + 1;
  while (estimateSegmentedTokens(JSON.stringify(buildTextPayload(len501))) <= 500) len501 += 1;

  const at500 = applyTieredOutputContract('bound', buildTextPayload(len500), { resultDir });
  assert.equal(at500.ok, true);
  assert.equal(at500.tier, 'inline');
  assert.equal(at500.tokens, 500);

  const at501 = applyTieredOutputContract('bound', buildTextPayload(len501), { resultDir });
  assert.equal(at501.ok, true);
  assert.equal(at501.tier, 'spill_ptr');
  assert.ok(at501.tokens >= 501);
  assert.match(at501.ptr, /^corpus:bound#result=[a-f0-9]{16}$/);

  // 2. 精确 65,536 B（通过，落盘 spill_ptr）vs 65,537 B（立即硬熔断 VCTX_MAX_OUTPUT_BYTES）
  const wrapperBytes = Buffer.byteLength(JSON.stringify({ s: '' }), 'utf8'); // 8 bytes
  const exact64k = { s: 'b'.repeat(SPILL_MAX_BYTES - wrapperBytes) };
  assert.equal(Buffer.byteLength(JSON.stringify(exact64k), 'utf8'), 65_536);
  const res64k = applyTieredOutputContract('bound', exact64k, { resultDir });
  assert.equal(res64k.ok, true);
  assert.equal(res64k.tier, 'spill_ptr');
  assert.equal(res64k.bytes, 65_536);

  const over64k = { s: 'b'.repeat(SPILL_MAX_BYTES - wrapperBytes + 1) };
  assert.equal(Buffer.byteLength(JSON.stringify(over64k), 'utf8'), 65_537);
  const resOver64k = applyTieredOutputContract('bound', over64k, { resultDir });
  assert.equal(resOver64k.ok, false);
  assert.equal(resOver64k.tier, 'fuse_overflow');
  assert.equal(resOver64k.code, VCTX_ERROR_CODES.MAX_OUTPUT_BYTES);
  assert.equal(resOver64k.bytes, 65_537);

  // 3. 严格拒绝非有限数、循环引用与非 JSON 类型
  const cyclic = { a: 1 };
  cyclic.self = cyclic;
  for (const bad of [
    { v: NaN },
    { v: Infinity },
    { v: -Infinity },
    cyclic,
    { m: new Map([['k', 1]]) },
    { b: 10n },
    { f: () => 1 },
  ]) {
    const rejected = applyTieredOutputContract('bound', bad, { resultDir });
    assert.equal(rejected.ok, false);
    assert.equal(rejected.code, VCTX_ERROR_CODES.NON_JSON_VALUE);
  }

  // 4. 取消后迟到结果不得落盘
  const cancelResultDir = path.join(dir, 'cancel-results');
  const logPath = path.join(dir, 'cancel.log');
  fs.writeFileSync(logPath, 'INFO steady line\n'.repeat(100_000), 'utf8');
  const pager = new CorpusPager({ resultDir: cancelResultDir });
  pager.mount('cancel_c', logPath);

  const ac = new AbortController();
  ac.abort('user_cancelled');
  const aborted = await pager.scanLines('cancel_c', (acc) => acc, { ok: true }, { signal: ac.signal });
  assert.equal(aborted.ok, false);
  assert.equal(aborted.code, VCTX_ERROR_CODES.SCAN_ABORTED);
  assert.equal(fs.existsSync(cancelResultDir), false, 'cancelled scan must never spill result files');
});

// ============================================================================
// 5. A7：PTC Runtime 薄接入（corpus.scanLines + 0 新增工具 + 全通道脱敏 + 硬熔断）
// ============================================================================

test('A7.5 PTC 沙盒薄接入 corpus.scanLines：tools[] 零增容、跨 realm 合法、全通道零泄密、>64KB 明确失败', async (t) => {
  const dir = makeTmpDir(t);
  const sec = makeSecrets();
  const logFile = path.join(dir, 'ptc-corpus.log');
  fs.writeFileSync(
    logFile,
    [
      `INFO normal boot ok`,
      `ERROR auth_failed token=${sec.sk} email=${sec.email}`,
      `ERROR aws_denied key=${sec.akia}`,
      sec.pemHead,
      sec.pemMid1,
      sec.pemFoot,
      `INFO shutdown clean`,
    ].join('\n') + '\n',
    'utf8'
  );

  const pager = new CorpusPager({ resultDir: path.join(dir, 'ptc-results') });
  pager.mount('ptc_logs', logFile);

  const activeTools = createMockActiveTools();
  const beforeSpecs = activeTools.specs();

  // 1. PTC 内执行 await corpus.scanLines + 写入 console.log 与 checkpoint，校验全通道脱敏与跨 realm 身份
  const ptcRes = await runPtcScript({
    code: `
      const stats = await corpus.scanLines(
        'ptc_logs',
        (acc, line, meta) => {
          acc.total += 1;
          if (line.startsWith('ERROR ')) {
            acc.errors += 1;
            acc.ptrs.push(meta.ptr);
            acc.samples.push(line);
          }
          return acc;
        },
        { total: 0, errors: 0, ptrs: [], samples: [] }
      );
      console.log('sample_log:', stats.samples[0], '${sec.email}');
      checkpoint('scan_done', { sample: stats.samples[0], contact: '${sec.email}' });
      return {
        total: stats.total,
        errors: stats.errors,
        ptrs: stats.ptrs,
        samples: stats.samples,
        isArray: Array.isArray(stats.ptrs),
        isObject: stats instanceof Object,
      };
    `,
    activeTools,
    corpusPager: pager,
  });

  // 校验 tools[] 严格零新增
  const afterSpecs = activeTools.specs();
  assertZeroAddedTools(beforeSpecs, afterSpecs);

  assert.equal(ptcRes.ok, true);
  assert.equal(ptcRes.vctxTier, 'inline');
  assert.equal(ptcRes.result.errors, 2);
  assert.equal(ptcRes.result.isArray, true);
  assert.equal(ptcRes.result.isObject, true);

  // 所有输出通道（result / logs / checkpoints）零凭据明文泄漏
  const allChannels = JSON.stringify({
    result: ptcRes.result,
    logs: ptcRes.logs,
    checkpoints: ptcRes.checkpoints,
  });
  assert.equal(allChannels.includes(sec.sk), false);
  assert.equal(allChannels.includes(sec.akia), false);
  assert.equal(allChannels.includes(sec.email), false);
  assert.equal(allChannels.includes(sec.pemHead), false);
  assert.equal(allChannels.includes(sec.pemMid1), false);

  // 2. PTC 返回超 64 KiB 结果时必须明确失败（VCTX_MAX_OUTPUT_BYTES），绝不用旧 PTC 截断冒充成功
  const fuseRes = await runPtcScript({
    code: `
      await corpus.scanLines('ptc_logs', (a) => a, { ok: true });
      return { big: 'x'.repeat(70000) };
    `,
    activeTools,
    corpusPager: pager,
  });
  assert.equal(fuseRes.ok, false);
  assert.equal(fuseRes.status, 'max_output_bytes');
  assert.equal(fuseRes.code, VCTX_ERROR_CODES.MAX_OUTPUT_BYTES);

  // 3. PTC 返回非有限数（NaN）时显式拒绝（VCTX_NON_JSON_VALUE）
  const nanRes = await runPtcScript({
    code: `
      await corpus.scanLines('ptc_logs', (a) => a, { ok: true });
      return { broken: NaN };
    `,
    activeTools,
    corpusPager: pager,
  });
  assert.equal(nanRes.ok, false);
  assert.equal(nanRes.code, VCTX_ERROR_CODES.NON_JSON_VALUE);
});

test('A7.6 对抗回归：corpusStrictOutput=true（不调用 scanLines）严格拒绝 NaN/Infinity/循环引用/BigInt + 全角数字脱值', async (t) => {
  const dir = makeTmpDir(t);
  const logFile = path.join(dir, 'strict-only.log');
  fs.writeFileSync(logFile, 'INFO ok\n', 'utf8');
  const pager = new CorpusPager({ resultDir: path.join(dir, 'strict-results') });
  pager.mount('strict_c', logFile);
  const activeTools = createMockActiveTools();

  // 不调用 corpus.scanLines，仅开启 corpusStrictOutput: true（覆盖传/不传 corpusPager 两种入口）
  const adversarialPayloads = [
    { label: 'NaN', code: 'return { v: NaN };' },
    { label: 'Infinity', code: 'return { v: Infinity };' },
    { label: '-Infinity', code: 'return { v: -Infinity };' },
    { label: 'circular', code: 'let q = {}; q.q = q; return q;' },
    { label: 'BigInt', code: 'return BigInt(42);' },
    { label: 'Map', code: 'return new Map([["k", 1]]);' },
  ];

  for (const item of adversarialPayloads) {
    const withPager = await runPtcScript({
      code: item.code,
      activeTools,
      corpusPager: pager,
      corpusStrictOutput: true,
    });
    assert.equal(withPager.ok, false, `withPager ${item.label} must fail`);
    assert.equal(withPager.code, VCTX_ERROR_CODES.NON_JSON_VALUE, `withPager ${item.label} code mismatch`);

    const withoutPager = await runPtcScript({
      code: item.code,
      activeTools,
      corpusStrictOutput: true,
    });
    assert.equal(withoutPager.ok, false, `withoutPager ${item.label} must fail`);
    assert.equal(withoutPager.code, VCTX_ERROR_CODES.NON_JSON_VALUE, `withoutPager ${item.label} code mismatch`);
  }

  // 合法小对象在 corpusStrictOutput: true（无 scanLines）时照常通过
  const okStrict = await runPtcScript({
    code: 'return { ok: true, count: 3 };',
    activeTools,
    corpusPager: pager,
    corpusStrictOutput: true,
  });
  assert.equal(okStrict.ok, true);
  assert.equal(okStrict.vctxTier, 'inline');
  assert.deepEqual(okStrict.result, { ok: true, count: 3 });

  // 全角数字（８０８０、v２.３、７２％）与带圈数字在脱值路标中必须被检测并彻底清洗
  const fullwidthNoisy = 'Gateway v２.３ listens on ：８０８０ threshold＝７２％ stage ②';
  assert.equal(containsConcreteValue(fullwidthNoisy), true, 'full-width digits must be detected');
  const cleaned = sanitizeWaypointLabel(fullwidthNoisy);
  assert.equal(containsConcreteValue(cleaned), false, `full-width digits leaked in: ${cleaned}`);
  assert.equal(cleaned.includes('８０８０'), false);
  assert.equal(cleaned.includes('8080'), false);
  assert.equal(cleaned.includes('２'), false);
  assert.equal(cleaned.includes('②'), false);
});

// ============================================================================
// 7. 审计返修全覆盖对抗回归（P0-1..P0-6 + P1-1..P1-5）
// ============================================================================

test('P0-1 对抗：未挂载语料的 result 门牌必须拒收（VCTX_CORPUS_NOT_MOUNTED）+ realpath 拦截符号链接逃逸', (t) => {
  const dir = makeTmpDir(t);
  const resultDir = path.join(dir, 'results');
  const pager = new CorpusPager({ resultDir });

  // 即使磁盘上被外部直接写入了未挂载语料的结果文件，readByPtr / readResultByPtr 必须拒收！
  const unmountedSpill = applyTieredOutputContract('unmounted_id', { items: Array.from({ length: 120 }, (_, i) => `item_${i}_padding`) }, { resultDir });
  assert.equal(unmountedSpill.ok, true);
  assert.equal(unmountedSpill.tier, 'spill_ptr');
  assert.throws(
    () => pager.readByPtr(unmountedSpill.ptr),
    (err) => err.code === VCTX_ERROR_CODES.CORPUS_NOT_MOUNTED
  );
  assert.throws(
    () => pager.readResultByPtr(unmountedSpill.ptr),
    (err) => err.code === VCTX_ERROR_CODES.CORPUS_NOT_MOUNTED
  );

  // 已挂载语料但磁盘子目录被符号链接/junction 指向 rootDir 之外时，realpath 校验必须拦截！
  const outsideDir = path.join(dir, 'outside');
  fs.mkdirSync(outsideDir, { recursive: true });
  fs.writeFileSync(path.join(outsideDir, '0123456789abcdef.json'), '{"stolen":true}', 'utf8');
  const dummyFile = path.join(dir, 'mounted.log');
  fs.writeFileSync(dummyFile, 'ok\n', 'utf8');
  pager.mount('escaped_c', dummyFile);
  fs.mkdirSync(resultDir, { recursive: true });
  const linkPath = path.join(resultDir, 'escaped_c');
  let symlinkCreated = false;
  try {
    fs.symlinkSync(outsideDir, linkPath, 'junction');
    symlinkCreated = true;
  } catch {
    // 若系统策略禁用 symlink 则跳过链接创建断言
  }
  if (symlinkCreated) {
    assert.throws(
      () => pager.readResultByPtr('corpus:escaped_c#result=0123456789abcdef'),
      (err) => err.code === CODES.ARTIFACT_PATH_ESCAPE
    );
  }
});

test('P0-2 对抗：KV 赋值跨 262,144 B 块不得泄入 reducer + 超长多行 PEM 中间页（>±4 KiB）L0 零明文', async (t) => {
  const dir = makeTmpDir(t);
  const sec = makeSecrets();

  // Bug A：password=... 与 secret=... 与 api_key=... 跨越 262,144 B 块边界，验证 reducer 自身拿不到任何明文！
  const padToBlock = 'N'.repeat(SCAN_CHUNK_BYTES - 12) + '\n';
  const crossKvLine = 'cfg password=SuperSecretVal999 secret=HiddenToken888 api_key=RawKey777777\r\n';
  const kvFile = path.join(dir, 'kv-cross.log');
  fs.writeFileSync(kvFile, padToBlock + crossKvLine, 'utf8');

  const pager = new CorpusPager({ resultDir: path.join(dir, 'results') });
  pager.mount('kv_cross', kvFile);

  // 在 reducer 内部主动检测是否见到原始密码子串（不把原始值放进返回值，以防出口脱敏掩盖入口泄漏！）
  const checkScript = `
    const res = await corpus.scanLines(
      'kv_cross',
      (acc, line) => {
        if (line.includes('SuperSecretVal999')) acc.pwHits += 1;
        if (line.includes('HiddenToken888')) acc.secHits += 1;
        if (line.includes('RawKey777777')) acc.akHits += 1;
        if (line.includes('password=[REDACTED]')) acc.redactedHits += 1;
        return acc;
      },
      { pwHits: 0, secHits: 0, akHits: 0, redactedHits: 0 }
    );
    return res;
  `;
  const pagerScan = await pager.execCorpusScript('kv_cross', checkScript);
  assert.equal(pagerScan.ok, true);
  assert.equal(pagerScan.result.pwHits, 0, 'CorpusPager reducer must NEVER see raw password');
  assert.equal(pagerScan.result.secHits, 0, 'CorpusPager reducer must NEVER see raw secret');
  assert.equal(pagerScan.result.akHits, 0, 'CorpusPager reducer must NEVER see raw api_key');
  assert.equal(pagerScan.result.redactedHits, 1);

  const ptcScan = await runPtcScript({
    code: checkScript,
    activeTools: createMockActiveTools(),
    corpusPager: pager,
  });
  assert.equal(ptcScan.ok, true);
  assert.equal(ptcScan.result.pwHits, 0, 'PTC worker reducer must NEVER see raw password');
  assert.equal(ptcScan.result.secHits, 0, 'PTC worker reducer must NEVER see raw secret');
  assert.equal(ptcScan.result.akHits, 0, 'PTC worker reducer must NEVER see raw api_key');
  assert.equal(ptcScan.result.redactedHits, 1);

  // Bug B：超长多行 PEM 私钥块（> 20 KiB，BEGIN 在 Page 1，END 在 Page 11，中间 Page 5 离头尾均远超 ±4 KiB！）
  const longPemBody = Array.from({ length: 420 }, (_, i) => `MIDPEMBODYSECRET${String(i).padStart(4, '0')}ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789`).join('\n');
  const longPemFile = path.join(dir, 'long-pem.txt');
  fs.writeFileSync(longPemFile, `HEADER_OK\n${sec.pemHead}\n${longPemBody}\n${sec.pemFoot}\nFOOTER_OK\n`, 'utf8');
  const mountedPem = pager.mount('long_pem', longPemFile);
  assert.ok(mountedPem.totalPages >= 10);

  for (let p = 1; p <= mountedPem.totalPages; p++) {
    const pg = pager.readPage('long_pem', p);
    assert.equal(pg.text.includes('MIDPEMBODYSECRET'), false, `page ${p} leaked mid-PEM secret body!`);
    assert.equal(pg.text.includes(sec.pemHead), false);
    assert.equal(pg.text.includes(sec.pemFoot), false);
  }
  const midPage = pager.readPage('long_pem', 5);
  assert.equal(midPage.text, '[REDACTED_PRIVATE_KEY]');
});

test('P0-3 对抗：脱敏缩短行与中文多字节行的流式 byteOffset 与 page 门牌 0 字节漂移', async (t) => {
  const dir = makeTmpDir(t);
  const line1 = 'audit@example.invalid\r\n';                      // 23 raw UTF-8 bytes (脱敏后仅 16 chars!)
  const line2 = '中文多字节偏移校准测试行\n';                     // 12*3 + 1 = 37 raw UTF-8 bytes (UTF-16 仅 13 chars!)
  const line3 = 'MARKER_LINE_THREE\n';                            // 起始精确在 23 + 37 = 60 字节！
  const padToPage2 = 'x'.repeat(L0_PAGE_BYTES - 60 - Buffer.byteLength(line3, 'utf8')) + '\n';
  const line5OnPage2 = 'EXACT_PAGE_TWO_START\n';                  // 精确在 2,048 字节之后（Page 2）！
  const content = line1 + line2 + line3 + padToPage2 + line5OnPage2;
  const f = path.join(dir, 'offset-drift.log');
  fs.writeFileSync(f, content, 'utf8');

  const expectedOffset2 = Buffer.byteLength(line1, 'utf8'); // 23
  const expectedOffset3 = expectedOffset2 + Buffer.byteLength(line2, 'utf8'); // 60
  const expectedOffset5 = expectedOffset3 + Buffer.byteLength(line3, 'utf8') + Buffer.byteLength(padToPage2, 'utf8');

  const pager = new CorpusPager({ resultDir: path.join(dir, 'results') });
  pager.mount('drift_c', f);

  const offsetScript = `
    return await corpus.scanLines(
      'drift_c',
      (acc, line, meta) => {
        acc.rows.push({ lineNo: meta.lineNo, byteOffset: meta.byteOffset, page: meta.page, ptr: meta.ptr });
        return acc;
      },
      { rows: [] }
    );
  `;

  const r1 = await pager.execCorpusScript('drift_c', offsetScript);
  assert.equal(r1.ok, true);
  assert.equal(r1.result.rows[0].byteOffset, 0);
  assert.equal(r1.result.rows[1].byteOffset, expectedOffset2, 'line 2 offset must be 23 (raw bytes), not redacted length');
  assert.equal(r1.result.rows[2].byteOffset, expectedOffset3, 'line 3 offset must be 60 (exact UTF-8 bytes after CJK)');
  assert.equal(r1.result.rows[4].byteOffset, expectedOffset5);
  assert.equal(r1.result.rows[4].page, Math.floor(expectedOffset5 / L0_PAGE_BYTES) + 1);

  const r2 = await runPtcScript({
    code: offsetScript,
    activeTools: createMockActiveTools(),
    corpusPager: pager,
  });
  assert.equal(r2.ok, true);
  assert.deepEqual(r2.result.rows, r1.result.rows, 'PTC worker offsets must match CorpusPager byte-for-byte');
});

test('P0-4 / P0-5 / P0-6 对抗：无 corpusPager 全通道脱敏 + Symbol.toStringTag/Getter TOCTOU + 64 KiB 硬顶不可抬高', async (t) => {
  const dir = makeTmpDir(t);
  const activeTools = createMockActiveTools();
  const fakeEmail = 'audit.leak' + '@example.invalid';

  // P0-4：无 corpusPager，仅传 corpusStrictOutput: true，验证 logs / checkpoints / onCheckpoint / error 全通道零明文泄漏
  const observedCheckpoints = [];
  const p04Err = await runPtcScript({
    code: `
      console.log('log leak ${fakeEmail}');
      checkpoint('cp_leak', { contact: '${fakeEmail}' });
      throw new Error('boom ${fakeEmail}');
    `,
    activeTools,
    corpusStrictOutput: true,
    onCheckpoint: (cp) => observedCheckpoints.push(cp),
  });
  assert.equal(p04Err.ok, false);
  const dumpedAll = JSON.stringify({
    error: p04Err.error,
    logs: p04Err.logs,
    checkpoints: p04Err.checkpoints,
    observedCheckpoints,
  });
  assert.equal(dumpedAll.includes(fakeEmail), false, `email leaked across channels: ${dumpedAll}`);

  // P0-5：Symbol.toStringTag 伪装 Map + getter TOCTOU（第 1 次返回有限数，第 2 次返回 Infinity）
  const tagSpoof = await runPtcScript({
    code: `
      const m = new Map([['a', 1]]);
      Object.defineProperty(m, Symbol.toStringTag, { value: 'Object' });
      return m;
    `,
    activeTools,
    corpusStrictOutput: true,
  });
  assert.equal(tagSpoof.ok, false);
  assert.equal(tagSpoof.code, VCTX_ERROR_CODES.NON_JSON_VALUE);

  const getterToctou = await runPtcScript({
    code: `
      let n = 0;
      const obj = {
        get x() {
          n += 1;
          return n === 1 ? 42 : Infinity;
        },
        get count() {
          return n;
        },
      };
      return obj;
    `,
    activeTools,
    corpusStrictOutput: true,
  });
  // 单遍物化只读 x 一次（读出 42），绝不二次求值得到 Infinity→null！count 必须是 1（若读两次会变成 2 或 null）
  assert.equal(getterToctou.ok, true);
  assert.equal(getterToctou.result.x, 42);
  assert.equal(getterToctou.result.count, 1, 'getter must only be evaluated ONCE during single-pass materialization');

  // 进一步验证：若 getter 第一次就返回 Infinity，直接报 VCTX_NON_JSON_VALUE
  const getterBad = await runPtcScript({
    code: `
      return { get x() { return Infinity; } };
    `,
    activeTools,
    corpusStrictOutput: true,
  });
  assert.equal(getterBad.ok, false);
  assert.equal(getterBad.code, VCTX_ERROR_CODES.NON_JSON_VALUE);

  // P0-6：调用方试图传入 maxOutputBytes: 70000 / corpusMaxOutputBytes: 70000 抬高 64 KiB 硬顶，必须仍熔断 65,537 B！
  const wrapperBytes = Buffer.byteLength(JSON.stringify({ s: '' }), 'utf8');
  const payload65537 = { s: 'b'.repeat(SPILL_MAX_BYTES - wrapperBytes + 1) };
  assert.equal(Buffer.byteLength(JSON.stringify(payload65537), 'utf8'), 65_537);

  const directRaise = applyTieredOutputContract('cap_c', payload65537, {
    resultDir: path.join(dir, 'cap-results'),
    maxOutputBytes: 70_000,
  });
  assert.equal(directRaise.ok, false);
  assert.equal(directRaise.code, VCTX_ERROR_CODES.MAX_OUTPUT_BYTES);

  const ptcRaise = await runPtcScript({
    code: `return { s: 'b'.repeat(${SPILL_MAX_BYTES - wrapperBytes + 1}) };`,
    activeTools,
    corpusStrictOutput: true,
    maxOutputBytes: 70_000,
    corpusMaxOutputBytes: 70_000,
  });
  assert.equal(ptcRaise.ok, false);
  assert.equal(ptcRaise.code, VCTX_ERROR_CODES.MAX_OUTPUT_BYTES);
});

test('P1-1 / P1-4 / P1-5 对抗：6 元键无碰撞 + >8 MiB 单字节修改失效 + 磁盘缓存篡改 fail-closed + 固定槽超预算不可行', (t) => {
  const dir = makeTmpDir(t);
  const cacheDir = path.join(dir, 'st-cache');
  clearStructTreeCache();

  // P1-1a：6 元缓存键不再因 '|' 发生碰撞
  const k1 = buildVctxCacheKey({ corpusId: 'c1', contentHash: 'a|b', indexSchema: 'c' });
  const k2 = buildVctxCacheKey({ corpusId: 'c1', contentHash: 'a', indexSchema: 'b|c' });
  assert.notEqual(k1.key, k2.key);
  assert.notEqual(k1.keyHash, k2.keyHash);

  // P1-1b：9 MiB 文件中间修改 1 字节（同 size、手动还原 mtime），全量流式 SHA-256 必须立即失效缓存！
  const bigFile = path.join(dir, 'nine-mb.log');
  const nineMiB = 9 * 1024 * 1024;
  const buf = Buffer.alloc(nineMiB, 0x41); // 'A'
  for (let i = 100; i < nineMiB; i += 100) buf[i] = 0x0a;
  fs.writeFileSync(bigFile, buf);
  const origStat = fs.statSync(bigFile);

  const pager = new CorpusPager({ resultDir: path.join(dir, 'results') });
  pager.mount('nine_m', bigFile);
  const tBefore = buildStructTree(pager, 'nine_m', { mode: 'text', cacheDir });

  // 在 9 MiB 正中间原位修改 1 字节并恢复原 mtime
  const fd = fs.openSync(bigFile, 'r+');
  try {
    fs.writeSync(fd, Buffer.from('Z'), 0, 1, Math.floor(nineMiB / 2) + 17);
  } finally {
    fs.closeSync(fd);
  }
  fs.utimesSync(bigFile, origStat.atime, origStat.mtime);
  pager.mount('nine_m', bigFile);
  const tAfter = buildStructTree(pager, 'nine_m', { mode: 'text', cacheDir });
  assert.notEqual(tAfter.contentHash, tBefore.contentHash, '1-byte edit in 9 MiB file must invalidate contentHash');

  // P1-4：篡改磁盘上的 struct-tree 缓存把 L3 标题改成 'port 8080'，加载时必须 fail-closed 拒收并干净重建！
  const smallFile = path.join(dir, 'clean.txt');
  fs.writeFileSync(smallFile, '# Scheduler Module\nRouting pipeline dispatch queue.\n'.repeat(30), 'utf8');
  pager.mount('clean_c', smallFile);
  const st1 = buildStructTree(pager, 'clean_c', { mode: 'text', cacheDir });
  st1.getL3();
  const cacheFile = path.join(cacheDir, `clean_c-${st1.cacheKeyHash}.tree.json`);
  assert.equal(fs.existsSync(cacheFile), true);
  const tampered = JSON.parse(fs.readFileSync(cacheFile, 'utf8'));
  tampered.l3[0].title = 'port 8080';
  fs.writeFileSync(cacheFile, JSON.stringify(tampered), 'utf8');

  clearStructTreeCache();
  const st2 = buildStructTree(pager, 'clean_c', { mode: 'text', cacheDir });
  const reloaded = st2.getL3();
  assert.equal(reloaded.cacheHit, false);
  assert.equal(reloaded.corruptCacheRejected, true);
  assert.equal(st2.getSlot3Skeleton().text.includes('8080'), false, 'tampered disk cache must never leak into slot 3');

  // P1-5：固定槽 C_S123 > B_total 时显式返回 ok:false, infeasible:true, code:VCTX_FIXED_SLOTS_EXCEED_BUDGET, overflow:false
  const infeasible = arbitrateTurnBudget({ B_total: 1024, C_S123: 1025, C_S4: 200, C_nav: 100, C_S6_reserve: 0 });
  assert.equal(infeasible.ok, false);
  assert.equal(infeasible.infeasible, true);
  assert.equal(infeasible.code, BUDGET_ERROR_CODES.FIXED_SLOTS_EXCEED_BUDGET);
  assert.equal(infeasible.B_page_in, 0);
  assert.equal(infeasible.C_S4_after, 0);
  assert.equal(infeasible.C_nav_after, 0);
  assert.equal(infeasible.overflow, false);
  assert.ok(infeasible.allocatedTotal <= 1024);
});

test('P1-2 / P1-3 对抗：MMU 切片 Buffer 紧致独立拷贝不挂大 ArrayBuffer + 真实目录磁盘峰值严守配额', (t) => {
  const dir = makeTmpDir(t);

  // P1-2：传入从 64,000 B 大池切出的 1,500 B Buffer 视图，存入 MMU 后底层 ArrayBuffer 必须紧致为 1,500 B
  const backing = Buffer.alloc(64_000, 0x55);
  const sliced = backing.subarray(100, 1600);
  assert.equal(sliced.byteLength, 1500);
  assert.equal(sliced.buffer.byteLength, 64_000);

  const mmuMem = new CorpusMMU({
    cacheDir: path.join(dir, 'mmu-tight'),
    maxMemoryBytes: 8192,
    maxDiskBytes: 65_536,
  });
  mmuMem.putIndex('tight_c', { symbols: { s: [1] }, quantizedVectors: sliced, pageCount: 10 });
  const hot = mmuMem.switchCorpus('tight_c');
  assert.equal(hot.entry.quantizedVectors.byteLength, 1500);
  assert.equal(hot.entry.quantizedVectors.buffer.byteLength, 1500, 'stored buffer must detach from 64,000 B backing pool');
  assert.ok(hot.entry.quantizedVectors.buffer.byteLength <= hot.entry.memoryBytes);

  // P1-3：在 4,096 B 极紧磁盘配额下连续写入两个 3,000 B 索引，实测目录真实总字节 <= 4,096 B（含 manifest 与瞬时写入）
  const tightDiskDir = path.join(dir, 'mmu-disk-4k');
  const mmuDisk = new CorpusMMU({
    cacheDir: tightDiskDir,
    maxMemoryBytes: 64 * 1024,
    maxDiskBytes: 4096,
  });

  const dirTotalBytes = (d) => {
    if (!fs.existsSync(d)) return 0;
    return fs.readdirSync(d).reduce((sum, name) => sum + fs.statSync(path.join(d, name)).size, 0);
  };

  mmuDisk.putIndex('k1', { symbols: { a: [1] }, quantizedVectors: Buffer.alloc(3000, 0x11), pageCount: 1 });
  assert.ok(dirTotalBytes(tightDiskDir) <= 4096, `after k1 dir bytes=${dirTotalBytes(tightDiskDir)} > 4096`);
  assert.ok(mmuDisk.stats().peakDiskBytes <= 4096);

  mmuDisk.putIndex('k2', { symbols: { b: [2] }, quantizedVectors: Buffer.alloc(3000, 0x22), pageCount: 1 });
  const actualDiskAfterK2 = dirTotalBytes(tightDiskDir);
  assert.ok(actualDiskAfterK2 <= 4096, `after k2 actual dir bytes=${actualDiskAfterK2} > 4096`);
  assert.ok(mmuDisk.stats().peakDiskBytes <= 4096, `peakDiskBytes=${mmuDisk.stats().peakDiskBytes} > 4096`);
  assert.equal(mmuDisk.stats().diskBytesUsed, actualDiskAfterK2, 'reported diskBytesUsed must match actual directory bytes');
  assert.equal(mmuDisk.hasOnDisk('k1'), false);
  assert.equal(mmuDisk.hasOnDisk('k2'), true);
});

// ============================================================================
// 6. A8：复合缓存键、结构化白名单、4095/4096/4097 分区增长、分配前预留、并发复用与防迟到回写
// ============================================================================

test('A8.1 复合缓存键 6 维度失效 + L1–L3 字段白名单 + 4,095/4,096/4,097 页增长边界', (t) => {
  const dir = makeTmpDir(t);
  const cacheDir = path.join(dir, 'struct-cache');
  clearStructTreeCache();

  const file = path.join(dir, 'doc.txt');
  fs.writeFileSync(file, '# Pipeline Overview\nRouting queue failover checkpoint.\n'.repeat(60), 'utf8');
  const pager = new CorpusPager({ resultDir: path.join(dir, 'results') });
  pager.mount('a8_doc', file);

  const baseOpts = {
    mode: 'text',
    cacheDir,
    mutability: 'dynamic',
    indexSchema: 'vctx-struct-v1',
    modelKey: 'rbq-qwen3',
    frameContentHash: 'frame-aaa',
    privacyPolicyVersion: 'priv-v1',
  };

  const t1 = buildStructTree(pager, 'a8_doc', baseOpts);
  assert.equal(t1.getL3().cacheHit, false);

  // 6 元维度任一变化（如 privacyPolicyVersion 或 modelKey 或 frameContentHash）立即失效旧缓存
  const tSame = buildStructTree(pager, 'a8_doc', baseOpts);
  assert.equal(tSame.getL3().cacheHit, true);

  const tDiffPolicy = buildStructTree(pager, 'a8_doc', { ...baseOpts, privacyPolicyVersion: 'priv-v2' });
  assert.equal(tDiffPolicy.getL3().cacheHit, false);

  const tDiffModel = buildStructTree(pager, 'a8_doc', { ...baseOpts, modelKey: 'rbq-bge' });
  assert.equal(tDiffModel.getL3().cacheHit, false);

  const tDiffFrame = buildStructTree(pager, 'a8_doc', { ...baseOpts, frameContentHash: 'frame-bbb' });
  assert.equal(tDiffFrame.getL3().cacheHit, false);

  // L1–L3 结构化字段严格落在白名单内
  for (const n of t1.getL1()) {
    for (const k of Object.keys(n)) assert.ok(WAYPOINT_FIELD_WHITELIST[1].includes(k), `unexpected L1 field: ${k}`);
  }
  for (const n of t1.getL2().nodes) {
    for (const k of Object.keys(n)) assert.ok(WAYPOINT_FIELD_WHITELIST[2].includes(k), `unexpected L2 field: ${k}`);
  }
  for (const n of t1.getL3().nodes) {
    for (const k of Object.keys(n)) assert.ok(WAYPOINT_FIELD_WHITELIST[3].includes(k), `unexpected L3 field: ${k}`);
  }

  // 精确测试 4,095 / 4,096 / 4,097 页增长边界
  t1.totalPages = PARTITION_PAGES - 1; // 4,095
  t1._partitionCount = 1;
  const hash4095 = t1.getSlot3Skeleton().skeletonHash;
  const step4096 = t1.recordDynamicAppend(1, 'page_4096_append');
  assert.equal(t1.totalPages, 4096);
  assert.equal(step4096.slot, 5);
  assert.equal(step4096.slot3Changed, false, '4095 -> 4096 stays inside partition 1');
  assert.equal(t1.getSlot3Skeleton().skeletonHash, hash4095);

  const step4097 = t1.recordDynamicAppend(1, 'page_4097_append');
  assert.equal(t1.totalPages, 4097);
  assert.equal(step4097.slot, 5);
  assert.equal(step4097.slot3Changed, true, '4096 -> 4097 crosses 4096 boundary and updates slot 3 partition skeleton');
  assert.equal(t1.getSlot3Skeleton().partitionCount, 2);
});

test('A8.2 MMU 分配前预留、同键并发 Promise 复用、同 ID 替换防迟到回写、全员 Pin 降级流读', async (t) => {
  const dir = makeTmpDir(t);
  const cacheDir = path.join(dir, 'mmu-a8');
  const maxMem = 2 * 1024 * 1024; // 2 MiB
  const maxDisk = 6 * 1024 * 1024; // 6 MiB
  const mmu = new CorpusMMU({ cacheDir, maxMemoryBytes: maxMem, maxDiskBytes: maxDisk });

  const sz = 900 * 1024; // ~0.88 MiB，内存最多同时容纳 2 个
  mmu.putIndex('m1', {
    symbols: { v: [1] },
    quantizedVectors: Buffer.alloc(sz, 0x11),
    contentHash: 'h_m1_v1',
    modelKey: 'modelA',
    frameContentHash: 'f1',
    privacyPolicyVersion: 'p1',
  });
  mmu.putIndex('m2', {
    symbols: { v: [2] },
    quantizedVectors: Buffer.alloc(sz, 0x22),
    contentHash: 'h_m2_v1',
    modelKey: 'modelA',
    frameContentHash: 'f2',
    privacyPolicyVersion: 'p1',
  });
  mmu.putIndex('m3', {
    symbols: { v: [3] },
    quantizedVectors: Buffer.alloc(sz, 0x33),
    contentHash: 'h_m3_v1',
    modelKey: 'modelA',
    frameContentHash: 'f3',
    privacyPolicyVersion: 'p1',
  });

  // 此时 m1 已被 LRU 换出到磁盘，m2/m3 在热内存
  assert.equal(mmu.isHot('m1'), false);
  assert.equal(mmu.hasOnDisk('m1'), true);

  // 1. 同键并发加载 Promise 复用：并发 5 次加载 m1，底层仅读盘 1 次，且瞬时占用 <= maxMem
  let diskReads = 0;
  const slowRead = async (fp) => {
    diskReads += 1;
    await new Promise((r) => setTimeout(r, 25));
    return await fs.promises.readFile(fp);
  };
  const concurrentResults = await Promise.all([
    mmu.loadCorpusAsync('m1', { readFileFn: slowRead }),
    mmu.loadCorpusAsync('m1', { readFileFn: slowRead }),
    mmu.loadCorpusAsync('m1', { readFileFn: slowRead }),
    mmu.loadCorpusAsync('m1', { readFileFn: slowRead }),
    mmu.loadCorpusAsync('m1', { readFileFn: slowRead }),
  ]);
  assert.equal(diskReads, 1, 'concurrent loads of identical cacheKey must share one Promise');
  assert.equal(concurrentResults.filter((r) => r.deduped).length, 4);
  assert.ok(mmu.stats().peakMemoryBytes <= maxMem, 'peakMemoryBytes must never exceed maxMemoryBytes');

  // 2. 语料变化后阻止旧请求的迟到结果回写（同 ID 内容替换对抗）
  assert.equal(mmu.evictFromMemory('m1'), true);
  let releaseOldRead;
  const oldReadStarted = new Promise((resolve) => {
    // 捕获启动信号
    releaseOldRead = resolve;
  });
  let finishOldRead;
  const delayedOldRead = async (fp) => {
    const buf = await fs.promises.readFile(fp);
    releaseOldRead();
    await new Promise((r) => { finishOldRead = r; });
    return buf;
  };

  const staleLoadPromise = mmu.loadCorpusAsync('m1', { readFileFn: delayedOldRead });
  await oldReadStarted;

  // 在旧加载未返回前，同 ID 写入新版本内容（v2）
  mmu.putIndex('m1', {
    symbols: { v: [999] },
    quantizedVectors: Buffer.alloc(sz, 0x99),
    contentHash: 'h_m1_v2',
    modelKey: 'modelA',
    frameContentHash: 'f1_v2',
    privacyPolicyVersion: 'p1',
  });
  const expectedV2Key = buildMmuCacheKey({
    corpusId: 'm1',
    contentHash: 'h_m1_v2',
    modelKey: 'modelA',
    frameContentHash: 'f1_v2',
    privacyPolicyVersion: 'p1',
  }).key;
  assert.equal(mmu.getCacheKey('m1'), expectedV2Key);

  // 放行旧请求迟到返回：必须被拦截丢弃，绝不能用 v1 覆盖 v2！
  finishOldRead();
  const staleRes = await staleLoadPromise;
  assert.equal(staleRes.tier, 'stale_discarded');
  assert.equal(staleRes.stale, true);
  assert.equal(staleRes.discarded, true);
  assert.equal(mmu.getCacheKey('m1'), expectedV2Key);
  assert.deepEqual(mmu.querySymbol('m1', 'v').pages, [999]);

  // 3. 全部热库均被 pin（在用引用计数 > 0）时，换入冷库必须降级流读而非驱逐在用页或超额
  // 先确保 m1 和 m3 在热内存（2 × 0.88 MiB = 1.76 MiB，无法再装入第 3 个 m2）
  mmu.switchCorpus('m1');
  mmu.switchCorpus('m3');
  assert.equal(mmu.isHot('m1'), true);
  assert.equal(mmu.isHot('m3'), true);
  assert.equal(mmu.isHot('m2'), false);

  assert.equal(mmu.pinCorpus('m1'), 1);
  assert.equal(mmu.pinCorpus('m3'), 1);

  const fallbackSync = mmu.switchCorpus('m2');
  assert.equal(fallbackSync.tier, 'stream_fallback');
  assert.equal(fallbackSync.degraded, true);
  assert.equal(mmu.isHot('m1'), true, 'pinned corpus m1 must not be evicted');
  assert.equal(mmu.isHot('m3'), true, 'pinned corpus m3 must not be evicted');

  const fallbackAsync = await mmu.loadCorpusAsync('m2');
  assert.equal(fallbackAsync.tier, 'stream_fallback');
  assert.equal(fallbackAsync.degraded, true);

  // 释放 pin 后，m2 恢复正常冷重载
  mmu.unpinCorpus('m1');
  const recovered = mmu.switchCorpus('m2');
  assert.equal(recovered.tier, 'cold');
  assert.equal(mmu.isHot('m2'), true);

  // 瞬时内存与磁盘峰值全程严格 <= 配额
  const st = mmu.stats();
  assert.ok(st.peakMemoryBytes <= maxMem, `peakMemoryBytes ${st.peakMemoryBytes} > ${maxMem}`);
  assert.ok(st.peakDiskBytes <= maxDisk, `peakDiskBytes ${st.peakDiskBytes} > ${maxDisk}`);
  assert.equal(st.memoryReservedBytes, 0);
  assert.equal(st.diskReservedBytes, 0);

  // 缓存键不匹配显式报错
  assert.throws(
    () => mmu.switchCorpus('m2', { expectedCacheKey: 'wrong-key' }),
    (e) => e.code === MMU_ERROR_CODES.CACHE_KEY_MISMATCH
  );
});
