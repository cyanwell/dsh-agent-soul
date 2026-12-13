import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { CorpusPager } from '../src/vctx/corpus-pager.mjs';
import {
  PARTITION_PAGES,
  MACRO_SINGLE_CAP_TOKENS,
  MACRO_DUAL_CAP_TOKENS,
  buildStructTree,
  clearStructTreeCache,
  containsConcreteValue,
  inspectWaypointValueLeak,
  sanitizeWaypointLabel,
} from '../src/vctx/struct-tree.mjs';
import {
  DEFAULT_B_TOTAL,
  VCTX_ADDED_LLM_TOOLS,
  arbitrateTurnBudget,
  simulateBudgetTurns,
  assertZeroAddedTools,
  routeCorpusQuery,
} from '../src/vctx/budget-arbiter.mjs';

function makeTmpDir(t, prefix = 'v4-w5-tree-budget-') {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}

test('脱值路标校验：严禁在 L1–L3 路标中泄露版本号、端口号、IP 与配置数值', (t) => {
  const dir = makeTmpDir(t);
  clearStructTreeCache();

  // 1. 直接校验脱值净化器
  const noisy = 'Gateway v4.2.1 listens on 127.0.0.1:7310 timeout=30000ms memory=128MiB threshold=72% since 2026-12-13';
  const cleaned = sanitizeWaypointLabel(noisy);
  assert.equal(containsConcreteValue(cleaned), false, `leaked value in: ${cleaned}`);
  assert.equal(cleaned.includes('7310'), false);
  assert.equal(cleaned.includes('4.2.1'), false);
  assert.equal(cleaned.includes('30000'), false);
  assert.equal(cleaned.includes('128'), false);
  assert.equal(cleaned.includes('72%'), false);

  // 2. 代码库目录 + 轻量正则符号抽取，验证全树 L1/L2/L3 脱值且只留文件名/符号名与门牌
  const repoDir = path.join(dir, 'repo');
  fs.mkdirSync(path.join(repoDir, 'src', 'core'), { recursive: true });
  fs.mkdirSync(path.join(repoDir, 'src', 'net'), { recursive: true });
  fs.writeFileSync(
    path.join(repoDir, 'src', 'core', 'scheduler.mjs'),
    [
      '// Version v3.8.5, port: 8080, maxBudget=20000',
      'export async function dispatchPipeline(task) { return task; }',
      'export class BudgetController { constructor() { this.limit = 512; } }',
    ].join('\n'),
    'utf8'
  );
  fs.writeFileSync(
    path.join(repoDir, 'src', 'net', 'gateway.mjs'),
    [
      '// endpoint 10.0.0.1:9443 timeout=5000ms',
      'export function openSecureTunnel(cfg) { return cfg; }',
      'export const DEFAULT_RETRY_POLICY = { attempts: 5 };',
    ].join('\n'),
    'utf8'
  );

  const pager = new CorpusPager({ resultDir: path.join(dir, 'results') });
  pager.mount('codebase', repoDir);
  const tree = buildStructTree(pager, 'codebase', { mode: 'code', mutability: 'static' });

  assert.equal(tree.mode, 'code');
  const l1 = tree.getL1();
  const { nodes: l2 } = tree.getL2();
  const { nodes: l3 } = tree.getL3();
  assert.ok(l1.length === 2);
  assert.ok(l2.length >= 1);
  assert.ok(l3.length >= 1);

  // 检查抽取的符号存在
  const allSymbols = l1.flatMap((n) => n.symbols);
  assert.ok(allSymbols.includes('dispatchPipeline'));
  assert.ok(allSymbols.includes('BudgetController'));
  assert.ok(allSymbols.includes('openSecureTunnel'));

  // 逐节点断言 L1/L2/L3 标题与展开档完全脱值
  for (const node of [...l1, ...l2, ...l3]) {
    assert.equal(inspectWaypointValueLeak(node.title).clean, true, `L${node.level} title leaked value: ${node.title}`);
    if (node.expand) {
      assert.equal(inspectWaypointValueLeak(node.expand).clean, true, `L${node.level} expand leaked value: ${node.expand}`);
    }
    assert.match(node.ptr, /^corpus:codebase#p=\d{5,}$/);
  }

  // 槽 ③ 静态 L3 骨架与宏观导航打包同样脱值并受 token 上界约束
  const slot3 = tree.getSlot3Skeleton();
  assert.equal(slot3.slot, 3);
  assert.equal(slot3.pMut, 0);
  assert.equal(inspectWaypointValueLeak(slot3.text).clean, true);

  const macro1 = tree.packMacroNavigation('scheduler gateway tunnel', { branches: 1 });
  assert.ok(macro1.tokens <= MACRO_SINGLE_CAP_TOKENS);
  assert.equal(inspectWaypointValueLeak(macro1.text).clean, true);

  const macro2 = tree.packMacroNavigation('scheduler gateway tunnel', { branches: 2 });
  assert.ok(macro2.tokens <= MACRO_DUAL_CAP_TOKENS);
  assert.equal(inspectWaypointValueLeak(macro2.text).clean, true);
});

test('纯文本零 LLM L1 切页 + content_hash 懒缓存 L2/L3 + 动态 4,096 页分区骨架', (t) => {
  const dir = makeTmpDir(t);
  const cacheDir = path.join(dir, 'tree-cache');
  clearStructTreeCache();

  const textFile = path.join(dir, 'notes.txt');
  const body = Array.from({ length: 120 }, (_, i) =>
    `# Architecture Section\nStorage routing checksum recovery queue port=${7000 + i} version=2.1.${i} timeout=4500ms.\n`
  ).join('\n');
  fs.writeFileSync(textFile, body, 'utf8');

  const pager = new CorpusPager({ resultDir: path.join(dir, 'results') });
  pager.mount('prose_doc', textFile);

  // 初始构造仅切 L1，不立即生成 L2/L3（懒加载）
  const tree1 = buildStructTree(pager, 'prose_doc', { mode: 'text', cacheDir, mutability: 'dynamic' });
  assert.equal(tree1.hasUpperLevelsBuilt, false);
  assert.ok(tree1.getL1().length >= 1);

  // 首次访问 L3 触发计算并写入 content_hash 缓存
  const firstL3 = tree1.getL3();
  assert.equal(firstL3.cacheHit, false);
  assert.equal(tree1.upperBuildCount, 1);

  // 同内容重建树实例应命中磁盘/内存 content_hash 缓存，零重复计算
  clearStructTreeCache(); // 清空内存缓存以验证磁盘 content_hash 缓存生效
  const tree2 = buildStructTree(pager, 'prose_doc', { mode: 'text', cacheDir, mutability: 'dynamic' });
  const cachedL3 = tree2.getL3();
  assert.equal(cachedL3.cacheHit, true);
  assert.equal(cachedL3.source, 'disk');
  assert.equal(tree2.upperBuildCount, 0);

  // 内容变动后 content_hash 自动改变，缓存自动失效并重新构建
  fs.appendFileSync(textFile, '\n# Appendix Recovery Flow\nConsensus pipeline failover path.\n', 'utf8');
  pager.mount('prose_doc', textFile);
  const tree3 = buildStructTree(pager, 'prose_doc', { mode: 'text', cacheDir, mutability: 'dynamic' });
  assert.notEqual(tree3.contentHash, tree1.contentHash);
  const rebuiltL3 = tree3.getL3();
  assert.equal(rebuiltL3.cacheHit, false);

  // 动态可变语料 4,096 页分区骨架：连续写入 20 轮不跨边界时，槽 ③ 骨架 hash 100% 稳定（Prefix Cache 命中 100% >= 75%）
  const beforeHash = tree3.getSlot3Skeleton().skeletonHash;
  let hits = 0;
  for (let i = 0; i < 20; i++) {
    const tail = tree3.recordDynamicAppend(1, `dynamic append batch port=900${i}`);
    assert.equal(tail.slot, 5);
    assert.equal(tail.container, '<runtime_tail>');
    assert.equal(containsConcreteValue(tail.topic), false);
    const afterSkeleton = tree3.getSlot3Skeleton();
    assert.equal(afterSkeleton.partitionPages, PARTITION_PAGES);
    assert.ok(afterSkeleton.pMut <= 1 / 4096);
    if (afterSkeleton.skeletonHash === beforeHash) hits += 1;
  }
  assert.ok(hits / 20 >= 0.75, `expected Prefix Cache hit ratio >= 75%, got ${(hits / 20) * 100}%`);

  // 跨过 4,096 页分区边界时，分区数才 +1
  const beforePartitions = tree3.getSlot3Skeleton().partitionCount;
  const crossed = tree3.recordDynamicAppend(PARTITION_PAGES, 'cross partition boundary');
  assert.equal(crossed.slot3Changed, true);
  assert.equal(tree3.getSlot3Skeleton().partitionCount, beforePartitions + 1);
});

test('两阶段预算仲裁方程：单轮闭合、72% 裁半当轮恢复、30 轮连续增长 overflows === 0', () => {
  // 1. 正常充裕分支（remaining >= 1024 → min(6000, remaining)）
  const normal = arbitrateTurnBudget({
    B_total: 20_000,
    C_S123: 3200,
    C_S4: 4000,
    C_nav: 0,
    C_S6_reserve: 800,
  });
  assert.equal(normal.halved, false);
  assert.equal(normal.B_page_in, 6000);
  assert.equal(normal.overflow, false);
  assert.ok(normal.total <= 20_000);

  // 2. 单页降级分支（512 <= remaining < 1024 → B_page_in = remaining）
  const singlePage = arbitrateTurnBudget({
    B_total: 20_000,
    C_S123: 4000,
    C_S4: 14_400,
    C_nav: 0,
    C_S6_reserve: 800,
  });
  assert.equal(singlePage.halved, false);
  assert.equal(singlePage.phase1Remaining, 800);
  assert.equal(singlePage.B_page_in, 800);
  assert.equal(singlePage.mode, 'degraded_single_page');
  assert.equal(singlePage.total, 20_000);
  assert.equal(singlePage.overflow, false);

  // 3. 阶段 2 触发裁半并在当轮立即恢复换页
  const halved = arbitrateTurnBudget({
    B_total: 20_000,
    C_S123: 3500,
    C_S4: 13_200,
    C_nav: 2650,
    C_S6_reserve: 900,
  });
  assert.equal(halved.phase1Remaining < 512, true);
  assert.equal(halved.halved, true);
  assert.equal(halved.recoveredPageIn, true);
  assert.ok(halved.C_S4_after < halved.C_S4_before);
  assert.ok(halved.B_page_in >= 512);
  assert.ok(halved.total <= 20_000);
  assert.equal(halved.overflow, false);

  // 4. 极端高固定开销边界：绝不溢出（overflow === false）
  const extreme = arbitrateTurnBudget({
    B_total: 20_000,
    C_S123: 18_500,
    C_S4: 1000,
    C_nav: 2650,
    C_S6_reserve: 1200,
  });
  assert.equal(extreme.B_page_in, 0);
  assert.equal(extreme.overflow, false);
  assert.ok(extreme.total <= 20_000);

  // 5. 30 轮连续增长仿真：overflows === 0，且每次裁半当轮恢复
  const sim = simulateBudgetTurns({
    turns: 30,
    B_total: DEFAULT_B_TOTAL,
    C_S123: 3200,
    initialS4: 1500,
    s4GrowthPerTurn: 950,
    C_S6_reserve: 900,
  });
  assert.equal(sim.turns, 30);
  assert.equal(sim.overflows, 0);
  assert.ok(sim.maxTotal <= DEFAULT_B_TOTAL);
  assert.ok(sim.halveCount >= 2, `expected multiple halving cycles in 30 turns, got ${sim.halveCount}`);
  assert.equal(sim.halveRecoveries, sim.halveCount, 'every halving turn must recover page-in immediately');
});

test('零新增 LLM 工具断言与托管意图路由验证', () => {
  assert.equal(VCTX_ADDED_LLM_TOOLS.length, 0);

  const existingTools = [
    { type: 'function', function: { name: 'soul_echo_search' } },
    { type: 'function', function: { name: 'soul_echo_open' } },
    { type: 'function', function: { name: 'soul_ptc_exec' } },
  ];

  // 零增容通过
  const okRes = assertZeroAddedTools(existingTools, [...existingTools, ...VCTX_ADDED_LLM_TOOLS]);
  assert.equal(okRes.ok, true);
  assert.equal(okRes.addedTools.length, 0);

  // 一旦擅自增加任何新工具（如 vctx_zoom）必须立刻报错拦截
  assert.throws(() => assertZeroAddedTools(existingTools, [
    ...existingTools,
    { type: 'function', function: { name: 'vctx_zoom' } },
  ]));

  // 托管意图路由：微观 / 宏观 / 流式全扫均零新增工具、0 额外轮次
  const micro = routeCorpusQuery('dispatchPipeline 的返回值是什么？');
  assert.equal(micro.route, 'micro');
  assert.equal(micro.estimatedNavTokens, 0);
  assert.equal(micro.addedTools.length, 0);

  const macro = routeCorpusQuery('请帮我梳理一遍整体架构并对比调度与网关两个模块');
  assert.equal(macro.route, 'macro');
  assert.equal(macro.branches, 2);
  assert.equal(macro.addedTools.length, 0);

  const stream = routeCorpusQuery('全量统计日志里 ERROR 出现次数并按模块聚合');
  assert.equal(stream.route, 'stream_scan');
  assert.equal(stream.entrypoint, 'soul_ptc_exec');
  assert.equal(stream.addedTools.length, 0);
});
