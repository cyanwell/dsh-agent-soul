// test/v300-architecture-contract.test.mjs —— AgentSoul v3.0 Wave 3 架构拆解与统一契约验收
import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import * as memoryDomain from '../src/memory/index.mjs';
import { isHuanqiRoutePath, handleHuanqiRoutes } from '../src/web/routes/huanqi-routes.mjs';
import { isSystemV3RoutePath, handleSystemV3Routes, V3_PRIMARY_DOMAINS } from '../src/web/routes/system-v3-routes.mjs';

test('1. Layer 2 统一神经内存域 src/memory/index.mjs 完整导出 ECHO + HuanQi + Ledger', () => {
  assert.equal(typeof memoryDomain.createEchoMemoryKernel, 'function');
  assert.equal(typeof memoryDomain.supersedeLedgerEntry, 'function');
  assert.equal(typeof memoryDomain.tryStepMaskToolResult, 'function');
  assert.equal(typeof memoryDomain.computeWorkingSetBreakdown, 'function');
  assert.equal(typeof memoryDomain.shouldTriggerEpochCompaction, 'function');
});

test('2. 拆分后的换气领域路由 (/api/context/vitals) 与 v3 架构全景路由 (/api/v3/architecture/status) 完整契约', async () => {
  assert.equal(isHuanqiRoutePath('/api/context/vitals'), true);
  assert.equal(isHuanqiRoutePath('/api/context/huanqi'), true);
  assert.equal(isSystemV3RoutePath('/api/v3/architecture/status'), true);
  assert.equal(V3_PRIMARY_DOMAINS.length, 7);

  const mockStore = {
    list: () => [{ id: 'sess-v3-demo' }],
    readAll: () => [
      { seq: 1, type: 'user', text: '测试 v3 三层工作集水位' },
      { seq: 2, type: 'assistant', text: '收到，已启用步级无损观察遮蔽。' },
    ],
  };
  const mockLoop = {
    __sessionEngineSnapshots: new Map([[
      'sess-v3-demo',
      {
        workingSet: memoryDomain.computeWorkingSetBreakdown({
          slotTokens: { persona: 12000, manual: 6000, index: 2000, history: 18000, input: 1000, material: 500 },
          totalTokens: 39500,
          budgetTokens: 100000,
          foldedTools: { count: 6, savedTokens: 24000 },
          stepMasked: { count: 3, savedTokens: 14000 },
          cacheHitRatio: 0.92,
        }),
        stepMasked: { count: 3, savedChars: 30800, savedTokens: 14000, items: [] },
        usage: { cacheHitRatio: 0.92 },
      },
    ]]),
    __pagedOutRegistry: memoryDomain.createPagedOutRegistry(),
  };
  mockLoop.__pagedOutRegistry.record('sess-v3-demo', ['v4log:sess-v3-demo#seq=1']);

  const json = (res, status, data) => {
    const body = JSON.stringify(data);
    res.writeHead(status, { 'Content-Type': 'application/json; charset=utf-8' });
    res.end(body);
  };

  const server = http.createServer(async (req, res) => {
    const url = new URL(req.url, 'http://127.0.0.1');
    if (isHuanqiRoutePath(url.pathname)) {
      await handleHuanqiRoutes(req, res, url, {
        config: { llm: { model: 'deepseek-v4.1-flash', maxTokens: 4096 }, context: {} },
        llm: { model: 'deepseek-v4.1-flash' },
        store: mockStore,
        loop: mockLoop,
        tools: { specs: () => [] },
        json,
        readBody: async () => ({}),
        isLoopbackReq: () => true,
        readonlyEnabled: () => false,
        rejection: () => ({ ok: false }),
      });
      return;
    }
    if (isSystemV3RoutePath(url.pathname)) {
      await handleSystemV3Routes(req, res, url, {
        config: { context: {} },
        loop: mockLoop,
        echoKernel: { getObservabilitySnapshot: () => ({ ok: true, version: 'echo-kernel/3.0', counters: { totalRecalls: 12 } }) },
        json,
      });
      return;
    }
    res.writeHead(404);
    res.end();
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  const base = `http://127.0.0.1:${port}`;

  try {
    const vt = await fetch(`${base}/api/context/vitals?session=sess-v3-demo`).then((r) => r.json());
    assert.equal(vt.ok, true);
    assert.equal(vt.workingSet.version, 'huanqi-vm/3.0');
    assert.equal(vt.workingSet.layers.prefixLockedTokens, 20000);
    assert.equal(vt.workingSet.cacheShield.status, 'strong');
    assert.equal(vt.stepMasked.count, 3);
    assert.equal(vt.pagedOutCount, 1);

    const arch = await fetch(`${base}/api/v3/architecture/status`).then((r) => r.json());
    assert.equal(arch.ok, true);
    assert.equal(arch.architectureVersion, '3.0.0');
    assert.equal(arch.primaryDomains.length, 7);
    assert.equal(arch.huanqiVm.stepMaskKeepSteps, 3);
    assert.equal(arch.configCompat.preservesV2Config, true);
    assert.equal(arch.echoKernel.counters.totalRecalls, 12);
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
});
