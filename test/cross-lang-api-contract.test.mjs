// test/cross-lang-api-contract.test.mjs —— 跨语言（Node HTTP ↔ Rust models.rs）API 契约自动化回归测试
//
// 覆盖 2.4.0 真实踩坑场景：
//   1. 真实 Node HTTP Server + 非空 Swarm/Committee/Sessions 夹具采样，拒绝空数组 [] 假绿；
//   2. serde alias 双键冲突守卫（防 name + id 共存导致 duplicate field）；
//   3. 标量类型漂移守卫（防 tier 整数 1 vs 字符串 "T1" 漏检）；
//   4. api.rs ↔ models.rs 静态映射完整性校验。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

import {
  DEFAULT_REPO_ROOT,
  extractApiRsContracts,
  extractModelsMetadata,
  detectAliasConflictsInPayload,
  detectStructAliasConflictsInPayload,
  detectScalarContractViolations,
  buildNullStressVariant,
  collectLiveContractSamples,
} from '../tools/verify-api-contract.mjs';

// 明确核实为有意动态 JSON 透传（serde_json::Value）的 GET 路由白名单；
// 任何新增未强类型化的路由或拼写错误都会触发测试失败，杜绝掩盖真实字段漂移。
const ALLOWED_DYNAMIC_VALUE_GET_ROUTES = new Set([
  '/api/aurabot/rust/status',
  '/api/aurabot/rust/api/config',
  '/api/aurabot/rust/api/personas',
  '/api/aurabot/rust/api/logs?limit=160',
  '/api/aurabot/rust/api/usage',
  '/api/aurabot/rust/api/stickers',
  '/api/aurabot/rust/api/modules',
  '/api/p/always-on-intent/status',
  '/api/p/always-on-intent/emotion',
  '/api/vms/env',
  '/api/vms',
  '/api/vms/engine/progress',
  '/api/harness/computer-use/approvals',
  '/api/echo/vault/proposals?limit=20',
  '/api/federation/jobs',
  '<dynamic>', // dynamic query-string routes (github/status, themes/store, harness/projects, aurabot logs)
]);

test('cross-lang contract: alias dual-key detector catches duplicate field hazard', () => {
  const fakeModels = `
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct TeamWorkerInfo {
        #[serde(default, deserialize_with = "de_null_default", alias = "id")]
        pub name: String,
        #[serde(default)]
        pub tier: Option<String>,
    }
  `;
  const meta = extractModelsMetadata(fakeModels);
  assert.equal(meta.structs.has('TeamWorkerInfo'), true);
  assert.equal(meta.aliasRules.length, 1);
  assert.equal(meta.aliasRules[0].canonicalKey, 'name');
  assert.deepEqual(meta.aliasRules[0].aliases, ['id']);

  // 反证：当 JSON 同时出现 name 与 id 时必须检出冲突（对应 2.4.0 duplicate field 'name'）
  const badPayload = {
    instances: [{ workers: [{ name: 'worker-1', id: 'worker-1', tier: 'T1' }] }],
  };
  const conflicts = detectAliasConflictsInPayload(badPayload, meta.aliasRules);
  assert.equal(conflicts.length, 1);
  assert.equal(conflicts[0].canonicalKey, 'name');
  assert.equal(conflicts[0].alias, 'id');

  // 正证：仅出现 name 时零冲突
  const goodPayload = {
    instances: [{ workers: [{ name: 'worker-1', tier: 'T1' }] }],
  };
  assert.deepEqual(detectAliasConflictsInPayload(goodPayload, meta.aliasRules), []);
});

test('cross-lang contract: scalar type drift detector catches integer tier vs string schema', () => {
  const badWorkers = [{ name: 'worker-a', tier: 1, status: 'waiting' }];
  const violations = detectScalarContractViolations(
    badWorkers,
    { tier: { type: 'string', nullable: true }, name: { type: 'string', nullable: false } },
    '$.instances[0].workers',
  );
  assert.equal(violations.length, 1);
  assert.equal(violations[0].jsonPath, '$.instances[0].workers[0].tier');
  assert.equal(violations[0].expected, 'string');
  assert.match(violations[0].actual, /^number\(1\)/);

  const okWorkers = [
    { name: 'worker-a', tier: 'T1', status: 'waiting' },
    { name: 'worker-b', tier: null, status: 'waiting' },
  ];
  assert.deepEqual(
    detectScalarContractViolations(
      okWorkers,
      { tier: { type: 'string', nullable: true }, name: { type: 'string', nullable: false } },
      '$.instances[0].workers',
    ),
    [],
  );
});

test('cross-lang contract: api.rs GET response structs all exist in models.rs', () => {
  const apiText = fs.readFileSync(
    path.join(DEFAULT_REPO_ROOT, 'native', 'agent-soul-desktop', 'src', 'api.rs'),
    'utf8',
  );
  const modelsText = fs.readFileSync(
    path.join(DEFAULT_REPO_ROOT, 'native', 'agent-soul-desktop', 'src', 'models.rs'),
    'utf8',
  );

  const contracts = extractApiRsContracts(apiText);
  const meta = extractModelsMetadata(modelsText);

  assert.ok(contracts.length >= 20, `expected >= 20 GET contracts in api.rs, got ${contracts.length}`);
  assert.ok(meta.aliasRules.length >= 10, `expected >= 10 serde alias rules in models.rs, got ${meta.aliasRules.length}`);

  const missing = contracts.filter(
    (c) => c.rustType !== 'Value' && !meta.structs.has(c.rustType),
  );
  assert.deepEqual(
    missing,
    [],
    `api.rs references missing models.rs structs: ${JSON.stringify(missing)}`,
  );

  const unexpectedValueRoutes = contracts.filter(
    (c) => c.rustType === 'Value' && !ALLOWED_DYNAMIC_VALUE_GET_ROUTES.has(c.route),
  );
  assert.deepEqual(
    unexpectedValueRoutes,
    [],
    `api.rs has unreviewed serde_json::Value GET routes: ${JSON.stringify(unexpectedValueRoutes)}`,
  );

  // 反证 + 正证：struct-scoped alias 检测精准拦截嵌套 TeamWorkerInfo(name/id)，不误报无关对象
  const teamBad = {
    ok: true,
    instances: [{ id: 'sw-1', title: 'Swarm', workers: [{ name: 'w1', id: 'w1', status: 'waiting' }] }],
  };
  const teamConflicts = detectStructAliasConflictsInPayload(
    teamBad,
    'TeamInstancesResponse',
    meta,
  );
  assert.equal(teamConflicts.length, 1);
  assert.equal(teamConflicts[0].structName, 'TeamWorkerInfo');
  assert.equal(teamConflicts[0].jsonPath, '$.instances[0].workers[0]');

  const unrelatedOk = { ok: true, harnesses: [{ id: 'h1', name: 'Default Harness' }] };
  assert.deepEqual(
    detectStructAliasConflictsInPayload(unrelatedOk, 'HarnessesResponse', meta),
    [],
  );
});

test('cross-lang contract: live Node HTTP server produces non-empty alias-clean samples', async () => {
  const report = await collectLiveContractSamples({ repoRoot: DEFAULT_REPO_ROOT });
  assert.equal(
    report.ok,
    true,
    `live contract collection failed: ${JSON.stringify(report.errors, null, 2)}`,
  );
  assert.ok(report.sampleCount >= 24, `expected >= 24 live route samples, got ${report.sampleCount}`);
  assert.ok(report.seededSwarmId, 'expected non-empty seeded Swarm instance');
  assert.ok(report.seededCommitteeId, 'expected non-empty seeded Committee instance');

  // 验证核心列表响应确实包含非空元素，杜绝空数组假绿
  const byId = new Map(report.samples.map((s) => [s.id, JSON.parse(s.rawJson)]));
  assert.ok(byId.get('sessions_active').sessions.length >= 1);
  assert.ok(byId.get('sessions_archived').sessions.length >= 1);
  assert.ok(byId.get('session_frames').frames.length >= 1);
  assert.ok(byId.get('llm_providers').providers.length >= 1);
  assert.ok(byId.get('avatars').avatars.length >= 1);
  assert.ok(byId.get('plugins').plugins.length >= 1);
  assert.ok(byId.get('swarm_overview').swarms.length >= 1);
  assert.ok(byId.get('committee_overview').committees.length >= 1);
  assert.ok(byId.get('committee_graph').sessions.length >= 1);

  // 验证 null 抗性变体生成不破坏原始结构
  const stressed = buildNullStressVariant({ ok: true, items: [{ id: 'x' }] });
  assert.equal(stressed.error, null);
  assert.equal(stressed.items.length, 1);
});
