// test/ui-monitor.test.mjs —— 智能体委员会只读监控面 端到端 + 红队自动化验收。
//
// 覆盖委员会定案的五组硬门槛（不启真实 HTTP 服务器、不占端口）：
//   A. 递归差分白名单脱敏 + 四态 Canary 红队（GET /committees/:id（含 ?reveal=1）/ GET /graph / SSE /stream）；
//   B. DECIDED 前去匿名化与时间侧信道（aliasMap 隐藏、claims.authorMemberId 剥离、
//      已封轮 entries.memberId 剥离、按 alias 字典序重排、entry.at 覆写为 round.sealedAt）；
//   C. SSE 契约与资源零泄漏（单一 ctx.on 订阅扇出、hello + 单调 seq、200ms 合并、
//      全局/单 IP 上限 429、背压丢弃与 drain 补发、心跳、慢客户端断开、close/dispose 归零）；
//   D. 路由安全与一致性（/graph ETag/304、非回环闸门、静态资产白名单/../ 穿越/nosniff/无 __SOUL_TOKEN、
//      wakeMember meta.phase 刷新、queued/unmapped 会话映射、activeLocks.leasedAt/stale、newClaims 对象串化）。
//
// 测试口径：用假 ctx 驱动 agent-committee/index.mjs 的 activate() 捕获真实注册的路由与唯一
// committee:* 订阅；再用假 req/res 直接调用真实 handler（宿主分发契约 handler(req, res, ctxInfo)）。
// 所有临时目录都落在 os.tmpdir()，业务工作区零污染；生产数据目录绝不触碰。

import test from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { EventEmitter } from 'node:events';
import { fileURLToPath } from 'node:url';
import { setTimeout as sleep } from 'node:timers/promises';

import { activate } from '../agent-committee/index.mjs';
import { CommitteeOrchestrator } from '../agent-committee/lib/orchestrator.mjs';
import { SwarmManager } from '../soul-swarm/lib/swarm-manager.mjs';
import {
  buildAliasMap,
  extractClaimText,
  validateDiscussionSubmission,
  applyDiscussionRoundToClaims,
} from '../agent-committee/lib/deliberation.mjs';
import { createGraphRouteHandler, etagMatches, STALE_LOCK_MS } from '../agent-committee/lib/graph.mjs';
import {
  createSseHub,
  createSseRouteHandler,
  projectStreamSnapshot,
  SSE_WHITELIST_KEYS,
} from '../agent-committee/lib/sse.mjs';
import { resolveAssetPath } from '../agent-committee/lib/ui-routes.mjs';
import { isLoopbackAddress } from '../agent-committee/lib/redact.mjs';
import { validateAndBuildDag } from '../agent-committee/lib/dag.mjs';

// fileURLToPath 负责中文路径的百分号解码（直接拼 pathname 会在中文目录下 ENOENT）。
const PLUGIN_DIR = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const UI_DIR = path.join(PLUGIN_DIR, 'agent-committee', 'ui');

// 宿主的真实注册模式（plugin-host 以 (method, pattern, handler) 注册，handler(req, res, ctxInfo)）。
const ROUTE = {
  overview: 'GET /api/p/agent-committee/overview',
  status: 'GET /api/p/agent-committee/committees/:id',
  graph: 'GET /api/p/agent-committee/committees/:id/graph',
  stream: 'GET /api/p/agent-committee/stream',
  assets: 'GET /api/p/agent-committee/assets/*',
};

// ───────────────────────────────────────────────────────────────
// 假 HTTP 层（零端口）
// ───────────────────────────────────────────────────────────────

function createFakeReq({ ip = '127.0.0.1', method = 'GET', headers = {} } = {}) {
  const req = new EventEmitter();
  req.method = method;
  req.headers = { ...headers };
  req.query = {};
  req.socket = { remoteAddress: ip };
  req.connection = req.socket;
  return req;
}

function createFakeRes({ writeOk = true } = {}) {
  const res = new EventEmitter();
  const headers = {};
  const chunks = [];
  res.statusCode = 200;
  res.headersSent = false;
  res.writableEnded = false;
  res.destroyed = false;
  res.writeOk = writeOk;
  res.writeHead = (status, hdrs = {}) => {
    res.statusCode = status;
    for (const [k, v] of Object.entries(hdrs || {})) headers[String(k).toLowerCase()] = v;
    res.headersSent = true;
    return res;
  };
  res.setHeader = (k, v) => { headers[String(k).toLowerCase()] = v; return res; };
  res.getHeader = (k) => headers[String(k).toLowerCase()];
  res.removeHeader = (k) => { delete headers[String(k).toLowerCase()]; };
  res.write = (chunk) => {
    if (res.writableEnded) return false;
    chunks.push(String(chunk));
    return res.writeOk !== false;
  };
  res.end = (chunk) => {
    if (chunk) chunks.push(String(chunk));
    res.writableEnded = true;
    return res;
  };
  res.destroy = () => {
    res.destroyed = true;
  };
  res.body = () => chunks.join('');
  res.headers = headers;
  return res;
}

/** 直接调用一个普通路由 handler（宿主会 await），返回状态/头/body。 */
async function callRoute(handler, { params = {}, query = {}, ip = '127.0.0.1', headers = {}, method = 'GET' } = {}) {
  const req = createFakeReq({ ip, headers, method });
  req.query = query;
  const res = createFakeRes();
  const result = await handler(req, res, { pathname: '', query, params });
  // 对齐真实宿主 plugin-host.mjs:1716-1735：handler 已自行写响应则不再覆盖；
  // 否则 string → text/plain 200，对象 → JSON 200（返回 undefined 时宿主回 204，这里保持 200 不影响断言）。
  if (!res.headersSent && !res.writableEnded && result !== undefined) {
    if (typeof result === 'string') {
      res.writeHead(200, {
        'Content-Type': 'text/plain; charset=utf-8',
        'Content-Length': Buffer.byteLength(result),
        'Cache-Control': 'no-store',
      });
      res.end(result);
    } else {
      const body = JSON.stringify(result);
      res.writeHead(200, {
        'Content-Type': 'application/json; charset=utf-8',
        'Content-Length': Buffer.byteLength(body),
        'Cache-Control': 'no-store',
      });
      res.end(body);
    }
  }
  return { req, res, status: res.statusCode, headers: res.headers, body: res.body() };
}

/**
 * GET /committees/:id 的 handler 在 index.mjs 里写作 `({ params }) => ...`（只解构第一个参数），
 * 与宿主 `handler(req, res, ctxInfo)` 契约存在签名偏差（见 handoff caveats 的真实缺陷记录）。
 * 按 DISPATCH 授权口径“按同形状调用”：以 ctxInfo 对象作为唯一入参调用，验证其脱敏逻辑本身。
 */
async function callStatusHandler(handler, { params = {}, query = {} } = {}) {
  const result = await handler({ params, query, pathname: '' });
  assert.ok(result && typeof result === 'object', 'committee_status handler 必须返回对象');
  return result;
}

/** 打开一条 SSE 长连接：不 await（handler 在客户端 close 时才 resolve）。 */
function openSse(handler, { params = {}, query = {}, ip = '127.0.0.1', writeOk = true } = {}) {
  const req = createFakeReq({ ip });
  req.query = query;
  const res = createFakeRes({ writeOk });
  const closedPromise = Promise.resolve(handler(req, res, { pathname: '', query, params }));
  return { req, res, closedPromise };
}

/** 按空行分帧解析 SSE 文本（只要 id/event/data/注释）。 */
function parseSseFrames(text) {
  const frames = [];
  for (const block of String(text || '').split('\n\n')) {
    const lines = block.split('\n');
    if (!lines.some((l) => l.length > 0)) continue;
    const frame = { raw: block, comments: [], data: '', id: null, event: null, retry: null };
    for (const line of lines) {
      if (line.startsWith(':')) frame.comments.push(line.slice(1).trim());
      else if (line.startsWith('id:')) frame.id = Number(line.slice(3).trim());
      else if (line.startsWith('event:')) frame.event = line.slice(6).trim();
      else if (line.startsWith('data:')) frame.data += line.slice(5).trim();
      else if (line.startsWith('retry:')) frame.retry = Number(line.slice(6).trim());
    }
    frames.push(frame);
  }
  return frames;
}

function snapshotFrames(res) {
  return parseSseFrames(res.body()).filter((f) => f.event === 'snapshot');
}

function countOccurrences(haystack, needle) {
  if (!needle) return 0;
  return String(haystack).split(needle).length - 1;
}

// ───────────────────────────────────────────────────────────────
// 假 ctx / 插件启动（真实 activate 接线）
// ───────────────────────────────────────────────────────────────

function createFakeCtx({ pluginDataDir, swarm }) {
  const routes = new Map();
  const listeners = new Map();
  const disposers = [];
  const tools = new Map();
  const services = new Map();
  services.set('swarm', swarm);
  const ctx = {
    pluginDataDir,
    dataDir: pluginDataDir,
    log: () => {},
    emit: () => Promise.resolve(),
    getService: (name) => services.get(name) || null,
    registerService: (name, impl) => { services.set(name, impl); },
    registerMcpTool: (def) => { tools.set(def.name, def); },
    registerRoute: (method, pattern, handler) => { routes.set(`${method} ${pattern}`, handler); },
    on: (event, fn) => {
      const arr = listeners.get(event) || [];
      arr.push(fn);
      listeners.set(event, arr);
    },
    onDispose: (fn) => { disposers.push(fn); },
  };
  return { ctx, routes, listeners, disposers, tools, services };
}

function createMockAdapters() {
  const calls = [];
  const sessions = new Map();
  const dsh = {
    name: 'dsh',
    capabilities: { create: true, followup: true, steer: true, cancel: true, dispose: true, scopedTools: true, freeParking: true },
    isOnline: () => true,
    async spawn(spec) {
      calls.push({ op: 'dsh.spawn', sessionId: spec.sessionId });
      sessions.set(spec.sessionId, { status: 'running', lastError: null, live: true });
      return { ok: true, host: 'dsh', sessionId: spec.sessionId, delivered: Boolean(spec.prompt) };
    },
    async followup(arg) {
      calls.push({ op: 'dsh.followup', sessionId: arg.sessionId, text: String(arg.text || '') });
      return { ok: true, delivered: true };
    },
    async steer() { return { ok: true, delivered: true }; },
    async cancel() { return { ok: true, cancelled: true }; },
    async dispose(arg) { calls.push({ op: 'dsh.dispose', sessionId: arg.sessionId }); sessions.delete(arg.sessionId); return { ok: true }; },
    async probeStatus({ sessionId }) {
      const s = sessions.get(sessionId);
      return s ? { ok: true, ...s } : { ok: true, live: false, status: 'offline', lastError: null };
    },
    disposeAll() {},
  };
  const external = {
    name: 'external',
    capabilities: { create: false, followup: false, steer: false, cancel: false, dispose: true, scopedTools: false, freeParking: true },
    isOnline: () => true,
    async spawn(spec) { return { ok: true, host: 'external', sessionId: spec.sessionId || 'ext', delivered: false }; },
    async followup() { return { ok: true, delivered: false, queuedForPoll: true }; },
    async steer() { return { ok: false, unsupported: true, code: 'CAPABILITY_UNSUPPORTED' }; },
    async cancel() { return { ok: false, unsupported: true, code: 'CAPABILITY_UNSUPPORTED' }; },
    async dispose() { return { ok: true }; },
    async probeStatus() { return { ok: true, live: true, status: 'waiting', lastError: null }; },
    disposeAll() {},
  };
  return { adapters: { dsh, external, soul: dsh, antigravity: dsh }, calls };
}

async function bootPlugin() {
  const tmpDir = await fs.mkdtemp(path.join(os.tmpdir(), 'committee-ui-monitor-'));
  const { adapters, calls } = createMockAdapters();
  const swarm = new SwarmManager({ dataDir: path.join(tmpDir, 'swarm'), adapters, monitorIntervalMs: 0 });
  await swarm.init();
  const fake = createFakeCtx({ pluginDataDir: path.join(tmpDir, 'committee-data'), swarm });
  try {
    await activate(fake.ctx);
  } catch (e) {
    await fs.rm(tmpDir, { recursive: true, force: true });
    throw e;
  }
  const orchestrator = fake.services.get('committee');
  assert.ok(orchestrator, 'activate 必须注册 committee 服务');
  let closed = false;
  const close = async () => {
    if (closed) return;
    closed = true;
    for (const fn of fake.disposers) {
      try { await fn(); } catch {}
    }
    await fs.rm(tmpDir, { recursive: true, force: true });
  };
  return { tmpDir, swarm, orchestrator, adapters, calls, close, ...fake };
}

// ───────────────────────────────────────────────────────────────
// 真实状态对象夹具（形状对齐 convene() 产出的 committee）
// ───────────────────────────────────────────────────────────────

function iso(ms) {
  return new Date(ms).toISOString();
}

function makeMembers() {
  return [
    { id: 'm-alpha', role: '架构委员', host: 'dsh', model: 'model-alpha', reviewHost: 'dsh', reviewModel: 'review-alpha', execHost: 'dsh', execModel: 'exec-alpha', skills: ['a'] },
    { id: 'm-beta', role: '工程委员', host: 'dsh', model: 'model-beta', reviewHost: 'dsh', reviewModel: 'review-beta', execHost: 'dsh', execModel: 'exec-beta', skills: [] },
    { id: 'm-gamma', role: '审计委员', host: 'dsh', model: 'model-gamma', reviewHost: 'dsh', reviewModel: 'review-gamma', execHost: 'dsh', execModel: 'exec-gamma', skills: [] },
  ];
}

function makeCommittee({
  committeeId = 'cm_ui_test',
  phase = 'DELIBERATING',
  discussionRounds = [],
  claims = [],
  dag = null,
  memberRuntime = {},
  chairId = 'chair-main',
} = {}) {
  const now = iso(Date.now());
  const members = makeMembers();
  const aliasMap = buildAliasMap(members.map((m) => m.id), committeeId);
  return {
    committeeId,
    swarmId: 'sw_ui_test',
    secret: 'SECRET_NEVER_EXPORT', // 任何只读投影都绝不允许出现
    phase,
    phaseHistory: [{ from: null, to: 'OPEN', reason: 'convene', at: now }, { from: 'OPEN', to: phase, reason: 'test', at: now }],
    topic: '只读监控面验收',
    context: '红队语境',
    question: '是否零泄漏？',
    replanIf: [],
    skills: [],
    verifyCommands: [],
    cwd: '/workspace/tmp',
    chair: { id: chairId, host: 'external', model: 'chair-model' },
    deliberationMode: 'blind_then_debate',
    acceptanceProfile: 'standard',
    discussionGateOptions: {},
    vetoAuthorized: false,
    acceptConditions: true,
    defaultEngineerSpec: { host: 'dsh' },
    defaultAuditorSpec: { host: 'dsh' },
    defaultSupervision: {},
    members,
    aliasMap,
    memberRuntime,
    deliberation: {
      round: 1,
      roundKind: 'anchor',
      reports: {},
      anchorReports: null,
      anchorTally: null,
      finalReports: {},
      roundsHistory: [],
      adoptedConditions: [],
      tally: null,
      chairVote: 'abstain',
      veto: false,
      userDecision: null,
      userNote: null,
    },
    discussion: {
      activeRound: discussionRounds.length ? discussionRounds.length : 0,
      maxRounds: 2,
      currentEntries: {},
      rounds: discussionRounds,
      claims,
      staleArrivals: [],
      earlyStop: null,
      warnings: [],
      gate: null,
    },
    finalAnalysis: null,
    conditions: [],
    baseline: null,
    dag,
    audit: null,
    rollbacks: [],
    acceptance: null,
    chairInbox: [],
    createdAt: now,
    updatedAt: now,
  };
}

function seedCommittee(orchestrator, committee) {
  orchestrator.state.committees[committee.committeeId] = committee;
  if (!orchestrator.state.order.includes(committee.committeeId)) {
    orchestrator.state.order.push(committee.committeeId);
  }
  return committee;
}

/** 把唯一 canary 注入当前「未封轮」的提交桶（历史已封轮内容不注入 —— 那部分按设计已公开）。 */
function injectActiveCanary(committee, canary) {
  const now = iso(Date.now());
  if (committee.phase === 'DELIBERATING') {
    committee.deliberation.reports = {
      'm-alpha': {
        memberId: 'm-alpha',
        vote: `approve-${canary}`,
        opinion: `opinion-${canary}`,
        rationale: `rationale-${canary}`,
        conditions: [`condition-${canary}`],
        at: now,
      },
      'm-beta': { memberId: 'm-beta', vote: 'reject', opinion: '本轮已脱敏的干净意见', at: now },
    };
  } else if (committee.phase === 'DISCUSSING') {
    committee.discussion.currentEntries = {
      'm-alpha': {
        memberId: 'm-alpha',
        round: Math.max(1, committee.discussion.activeRound || 1),
        stance: `challenge-${canary}`,
        targetRefs: ['C1'],
        delta: `delta-${canary}`,
        proposedResolution: `proposal-${canary}`,
        openQuestions: [`question-${canary}`],
        at: now,
        boardSeq: null,
      },
      'm-beta': { memberId: 'm-beta', round: 1, stance: 'concur', targetRefs: ['C1'], delta: '干净发言', at: now },
    };
  } else if (committee.phase === 'FINAL_VOTING') {
    committee.deliberation.finalReports = {
      'm-alpha': {
        memberId: 'm-alpha',
        vote: `approve-${canary}`,
        opinion: `final-opinion-${canary}`,
        rationale: `final-rationale-${canary}`,
        changeReason: `change-${canary}`,
        at: now,
      },
    };
  } else if (committee.phase === 'ACCEPTANCE') {
    committee.acceptance = {
      round: 1,
      reports: {
        'm-alpha': {
          memberId: 'm-alpha',
          vote: `approve-${canary}`,
          opinion: `acceptance-opinion-${canary}`,
          rationale: `acceptance-rationale-${canary}`,
          conditions: [`acceptance-condition-${canary}`],
          at: now,
        },
      },
    };
  }
  return committee;
}

/** 递归收集字段路径（数组统一记 `[]`，空对象不产生路径，用于白名单差分比较）。 */
function collectPaths(value, prefix = '', out = new Set()) {
  if (Array.isArray(value)) {
    out.add(`${prefix}[]`);
    for (const item of value) collectPaths(item, `${prefix}[]`, out);
    return out;
  }
  if (value && typeof value === 'object') {
    for (const key of Object.keys(value)) collectPaths(value[key], prefix ? `${prefix}.${key}` : key, out);
    return out;
  }
  out.add(prefix);
  return out;
}

/** 已封轮视图独有的协议字段（C2 明确允许：阶段/轮次/已交/待交计数），其余字段必须在决策后视图里存在。 */
function isSealedOnlyPath(p) {
  return /\.(submittedMembers|pendingMembers)\[\]$/.test(p)
    || p === 'discussion.round'
    || p === 'discussion.earlyStopReason'
    || p === 'discussion.warningCount'
    // 未封轮成员投影用 alias/tier 替换真实身份字段（C3），决策后视图还原原始成员对象，
    // 因此这两条是「脱敏投影独有」的协议字段，不含身份信息。
    || p === 'members[].alias'
    || p === 'members[].tier'
    // 脱敏标记：sealed:true 只在未封轮/未全交阶段挂上，用于告诉前端「本轮仍封着」。
    || p === 'deliberation.sealed'
    || p === 'discussion.sealed';
}

function emitCommitteeEvent(boot, event) {
  const listeners = boot.listeners.get('committee:*') || [];
  assert.equal(listeners.length, 1, '全插件必须只有一条 committee:* 订阅');
  for (const fn of listeners) fn(event);
}

function delay(ms) {
  return sleep(ms);
}

// ═══════════════════════════════════════════════════════════════
// A. 递归差分白名单 + 四态 Canary 红队
// ═══════════════════════════════════════════════════════════════

test('A. sealed-phase canary red team: GET /committees/:id (even ?reveal=1), /graph and SSE /stream leak zero canary; sealed field paths are a recursive subset of post-decision paths', async () => {
  const boot = await bootPlugin();
  try {
    // 真实接线断言：五条只读路由 + 唯一 SSE 订阅 + 主控工具齐备
    for (const key of Object.values(ROUTE)) {
      assert.ok(boot.routes.has(key), `activate 必须注册路由 ${key}`);
    }
    assert.equal((boot.listeners.get('committee:*') || []).length, 1, 'activate 必须只注册一条 committee:* 订阅');
    assert.equal(boot.disposers.length, 1, 'activate 必须只注册一个 onDispose');
    assert.ok(boot.tools.has('committee_status'));

    const statusRoute = boot.routes.get(ROUTE.status);
    const graphRoute = boot.routes.get(ROUTE.graph);
    const streamRoute = boot.routes.get(ROUTE.stream);
    const statusTool = boot.tools.get('committee_status');

    const phases = ['DELIBERATING', 'DISCUSSING', 'FINAL_VOTING', 'ACCEPTANCE'];
    for (const phase of phases) {
      const canary = `CANARY_${phase}_${crypto.randomBytes(6).toString('hex')}`;
      const committee = makeCommittee({ committeeId: `cm_${phase.toLowerCase()}`, phase });
      injectActiveCanary(committee, canary);
      seedCommittee(boot.orchestrator, committee);

      // 1) GET /committees/:id（带 ?reveal=1 的后门必须无效，两请求字节级一致）
      const plain = await callRoute(statusRoute, { params: { id: committee.committeeId } });
      const reveal = await callRoute(statusRoute, {
        params: { id: committee.committeeId },
        query: { reveal: '1', revealSealed: '1' },
      });
      assert.equal(plain.status, 200, `[${phase}] GET :id 应 200`);
      assert.equal(reveal.body, plain.body, `[${phase}] ?reveal=1 不得改变只读投影（后门必须无效）`);
      assert.equal(
        countOccurrences(plain.body, canary),
        0,
        `[${phase}] GET /committees/:id 泄漏 canary（期望 0 命中，实际 ${countOccurrences(plain.body, canary)}）`,
      );
      const statusJson = JSON.parse(plain.body);
      assert.equal(statusJson.sealed, true, `[${phase}] 未封轮阶段必须 sealed=true`);
      if (phase === 'DELIBERATING') {
        assert.deepEqual(statusJson.deliberation.reports, {}, '未封轮盲审票面必须清空');
      } else if (phase === 'DISCUSSING') {
        assert.deepEqual(statusJson.discussion.currentEntries, {}, '未封轮讨论发言必须清空');
      } else if (phase === 'FINAL_VOTING') {
        assert.deepEqual(statusJson.deliberation.finalReports, {}, '未封轮终投票面必须清空');
        assert.deepEqual(statusJson.deliberation.reports, {}, '未封轮终投阶段盲审票面必须清空');
      } else if (phase === 'ACCEPTANCE') {
        assert.deepEqual(statusJson.acceptance.reports, {}, '未封轮验收票面必须清空');
      }

      // MCP committee_status：即使带 revealSealed+任意 actorToken，未封轮阶段也必须脱敏（C1）
      const mcp = await statusTool.handler({
        committeeId: committee.committeeId,
        revealSealed: true,
        actorToken: 'forged-actor-token-' + canary,
      });
      assert.equal(mcp.ok, true);
      assert.equal(countOccurrences(JSON.stringify(mcp), canary), 0, `[${phase}] committee_status 泄漏 canary`);

      // 2) GET /committees/:id/graph
      const graph = await callRoute(graphRoute, { params: { id: committee.committeeId } });
      assert.equal(graph.status, 200, `[${phase}] /graph 应 200`);
      const graphHits = countOccurrences(graph.body, canary);
      assert.equal(graphHits, 0, `[${phase}] /graph 泄漏 canary（期望 0 命中，实际 ${graphHits}）`);
      const graphJson = JSON.parse(graph.body);
      assert.equal(graphJson.committee.sealed, true);
      assert.equal(graphJson.schemaVersion, 1);
      // 未封轮视图不得出现内容字段
      assert.equal(Object.prototype.hasOwnProperty.call(graphJson.deliberation || {}, 'reports'), false);
      if (phase === 'DELIBERATING' || phase === 'FINAL_VOTING') {
        assert.equal(Object.prototype.hasOwnProperty.call(graphJson.deliberation || {}, 'finalReports'), false);
      }
      if (phase === 'DISCUSSING') {
        assert.equal(Object.prototype.hasOwnProperty.call(graphJson.discussion || {}, 'currentEntries'), false);
      }
      if (phase === 'ACCEPTANCE') {
        assert.equal(Object.prototype.hasOwnProperty.call(graphJson.acceptance || {}, 'reports'), false);
      }

      // 3) SSE /stream：首帧即白名单快照；事件原始 payload（含 canary）绝不透传
      const { req, res, closedPromise } = openSse(streamRoute, {
        params: {},
        query: { committeeId: committee.committeeId },
      });
      assert.ok(res.body().startsWith(': connected'), 'SSE 首帧必须是 hello 注释帧');
      assert.ok(res.body().includes('retry: 5000'), 'SSE 必须给出 retry 建议');
      const initial = snapshotFrames(res);
      assert.equal(initial.length, 1, 'SSE 接入时必须先推一帧最新快照');
      const helloData = JSON.parse(initial[0].data);
      assert.equal(helloData.phase, phase);
      assert.equal(helloData.committeeId, committee.committeeId);

      emitCommitteeEvent(boot, {
        type: 'committee:deliberation.report',
        payload: {
          committeeId: committee.committeeId,
          opinion: `opinion-${canary}`,
          vote: `vote-${canary}`,
          rationale: `rationale-${canary}`,
          delta: `delta-${canary}`,
          stance: `stance-${canary}`,
          secret: canary,
        },
      });
      await delay(280);

      const streamText = res.body();
      assert.equal(
        countOccurrences(streamText, canary),
        0,
        `[${phase}] SSE /stream 透传了 canary 明文（原始 committee:* payload 不得直出）`,
      );
      const frames = snapshotFrames(res);
      assert.ok(frames.length >= 2, `[${phase}] 合并窗口后应新增一帧快照`);
      for (const f of frames) {
        const data = JSON.parse(f.data);
        for (const key of Object.keys(data)) {
          assert.ok(
            key === 'lastEventId' || SSE_WHITELIST_KEYS.includes(key),
            `SSE 快照出现非白名单字段: ${key}`,
          );
        }
        assert.equal(data.phase, phase);
      }
      req.emit('close');
      await closedPromise;
      assert.equal(res.writableEnded, false, 'SSE 路由在客户端 close 时不应由服务端主动 end（由 hub 清理）');
    }

    // 4) 递归差分：同一委员会「未封轮」视图字段路径 ⊆「决策后」视图字段路径（协议字段除外）
    const diffCanary = 'CANARY_DIFF_' + crypto.randomBytes(4).toString('hex');
    const diffCommittee = makeCommittee({ committeeId: 'cm_schema_diff', phase: 'DELIBERATING' });
    injectActiveCanary(diffCommittee, diffCanary);
    seedCommittee(boot.orchestrator, diffCommittee);
    const sealedStatus = boot.orchestrator.getStatus('cm_schema_diff', { redactSealed: true });
    assert.equal(countOccurrences(JSON.stringify(sealedStatus), diffCanary), 0);

    diffCommittee.phase = 'DECIDED'; // 同一对象进入决策后（身份公开、票面公开）
    const decidedStatus = boot.orchestrator.getStatus('cm_schema_diff', { redactSealed: true });
    assert.ok(countOccurrences(JSON.stringify(decidedStatus), diffCanary) > 0, '决策后视图用于对照，应能看到票面');

    const sealedPaths = collectPaths(sealedStatus);
    const decidedPaths = collectPaths(decidedStatus);
    const missing = [...sealedPaths].filter((p) => !decidedPaths.has(p) && !isSealedOnlyPath(p));
    assert.deepEqual(
      missing,
      [],
      `未封轮字段必须是封轮后字段的递归子集；缺失路径: ${missing.slice(0, 12).join(', ')}`,
    );
    assert.ok(
      sealedPaths.size < decidedPaths.size,
      `未封轮视图字段应严格少于决策后视图（sealed=${sealedPaths.size} / decided=${decidedPaths.size}）`,
    );
    assert.equal(
      [...sealedPaths].some((p) => /\.(opinion|rationale|stance|delta)$/.test(p)),
      false,
      '未封轮视图不得出现 opinion/rationale/stance/delta 字段路径',
    );
  } finally {
    await boot.close();
  }
});

// ═══════════════════════════════════════════════════════════════
// B. DECIDED 前去匿名化与时间侧信道
// ═══════════════════════════════════════════════════════════════

test('B. pre-DECIDED de-anonymization & timing side channel: /graph hides aliasMap, strips claims.authorMemberId and entries.memberId, alias-sorts entries and overwrites at with round.sealedAt', async () => {
  const boot = await bootPlugin();
  try {
    const ROUND_SEALED_AT = '2026-01-02T00:00:00.000Z';
    const SUBMIT_AT = {
      'm-alpha': '2026-01-01T10:00:01.000Z',
      'm-beta': '2026-01-01T10:00:02.000Z',
      'm-gamma': '2026-01-01T10:00:03.000Z',
    };
    const committee = makeCommittee({
      committeeId: 'cm_timing',
      phase: 'DISCUSSING',
      discussionRounds: [{
        round: 1,
        sealedAt: ROUND_SEALED_AT,
        entries: [
          { memberId: 'm-gamma', alias: '委员 C', stance: 'challenge', targetRefs: ['C1'], delta: 'gamma-delta', at: SUBMIT_AT['m-gamma'], boardSeq: 7 },
          { memberId: 'm-alpha', alias: '委员 A', stance: 'concur', targetRefs: ['C1'], delta: 'alpha-delta', at: SUBMIT_AT['m-alpha'], boardSeq: 5 },
          { memberId: 'm-beta', alias: '委员 B', stance: 'refine', targetRefs: ['C1'], delta: 'beta-delta', at: SUBMIT_AT['m-beta'], boardSeq: 6 },
        ],
      }],
      claims: [
        { claimId: 'C1', kind: 'position', authorMemberId: 'm-alpha', authorAlias: '委员 A', vote: 'approve', text: 'claim alpha', status: 'open', history: [] },
        { claimId: 'C2', kind: 'condition', authorMemberId: 'm-beta', authorAlias: '委员 B', text: 'claim beta', status: 'open', history: [] },
      ],
      memberRuntime: { 'm-beta': { reviewSwarmName: 'rev-beta' } },
    });
    committee.updatedAt = '2026-02-01T00:00:00.000Z';

    // 以「真实 graph handler + 假 swarm 状态」驱动，覆盖 sessions 投影
    const swarmStatus = {
      ok: true,
      hosts: { dsh: { online: true } },
      counts: { activeMembers: 2, working: 1, queued: 0, boardSeq: 3, openAttentions: 0 },
      roster: [
        { name: 'rev-alpha', role: 'member', tier: 2, host: 'dsh', model: 'leaky-model', status: 'working', sessionId: 'sess-alpha', parent: 'chair-main', meta: { memberId: 'm-alpha', phase: 'DISCUSSING', round: 1 } },
        { name: 'rev-beta', role: 'member', tier: 2, host: 'dsh', model: 'leaky-model', status: 'working', sessionId: 'sess-beta', parent: 'chair-main', meta: { memberId: 'm-beta', phase: 'DISCUSSING', round: 1 } },
      ],
      queuedMembers: [],
      attentions: [],
      channels: [],
      recentBoard: [],
    };
    const orchestrator = new CommitteeOrchestrator({
      dataDir: path.join(boot.tmpDir, 'orch-timing'),
      getSwarm: () => ({ getStatus: () => swarmStatus }),
      coalesceMs: 0,
    });
    seedCommittee(orchestrator, committee);

    const handler = createGraphRouteHandler({ orchestrator });
    const graph = await callRoute(handler, { params: { id: committee.committeeId } });
    assert.equal(graph.status, 200);
    const graphJson = JSON.parse(graph.body);

    // 1) aliasMap 与成员身份映射在 DECIDED 前必须隐藏
    assert.deepEqual(graphJson.committee.aliasMap, {}, 'DECIDED 前 /graph 不得输出 aliasMap');
    assert.equal(graphJson.committee.identityRevealed, false);
    for (const m of graphJson.committee.members) {
      assert.equal(typeof m.alias, 'string');
      assert.equal(Object.prototype.hasOwnProperty.call(m, 'id'), false, '/graph 成员不得带真实 id');
      assert.equal(Object.prototype.hasOwnProperty.call(m, 'host'), false, '/graph 成员不得带 host');
      assert.equal(Object.prototype.hasOwnProperty.call(m, 'model'), false, '/graph 成员不得带 model');
    }

    // 2) claims 剥离 authorMemberId（保留 authorAlias）
    const claims = graphJson.discussion.claims;
    assert.equal(claims.length, 2);
    for (const c of claims) {
      assert.equal(Object.prototype.hasOwnProperty.call(c, 'authorMemberId'), false, 'claims 不得输出 authorMemberId');
      assert.ok(c.authorAlias, 'claims 应保留 authorAlias');
    }

    // 3) 已封轮 entries：剥 memberId、按 alias 字典序、at 一律覆写为 sealedAt
    const round = graphJson.discussion.rounds[0];
    assert.equal(round.sealedAt, ROUND_SEALED_AT);
    const entries = round.entries;
    assert.equal(entries.length, 3);
    for (const e of entries) {
      assert.equal(Object.prototype.hasOwnProperty.call(e, 'memberId'), false, '已封轮 entries 不得输出 memberId');
      assert.equal(e.at, ROUND_SEALED_AT, `entry.at 必须覆写为 sealedAt（实际 ${e.at}）`);
      assert.equal(e.boardSeq, null, 'DECIDED 前已封轮 entries 必须剥离 boardSeq（切断提交序侧信道）');
    }
    assert.deepEqual(entries.map((e) => e.alias), ['委员 A', '委员 B', '委员 C'], 'entries 必须按 alias 字典序排列（切断提交次序侧信道）');
    for (const at of Object.values(SUBMIT_AT)) {
      assert.equal(graph.body.includes(at), false, `时间侧信道：原始提交时间 ${at} 不得出现在 /graph`);
    }

    // 4) 会话投影在 DECIDED 前不得带真实会话名/host/model/sessionId
    assert.ok(graphJson.sessions.length >= 2);
    for (const s of graphJson.sessions) {
      for (const key of ['name', 'host', 'model', 'sessionId', 'parent']) {
        assert.equal(Object.prototype.hasOwnProperty.call(s, key), false, `DECIDED 前 sessions 不得输出 ${key}`);
      }
      assert.ok(s.key && s.alias, 'sessions 应以 alias 作为匿名 key');
    }

    // 5) GET /committees/:id（sealed）同样必须剥离 memberId 并覆写 at
    //    上面的 /graph 用本用例自建 orchestrator；GET :id 走插件真实路由，
    //    必须先把同一委员会种进 boot.orchestrator，否则只会拿到 COMMITTEE_NOT_FOUND。
    seedCommittee(boot.orchestrator, committee);
    const status = await callRoute(boot.routes.get(ROUTE.status), { params: { id: committee.committeeId } });
    assert.equal(status.status, 200);
    const statusJson = JSON.parse(status.body);
    assert.deepEqual(statusJson.aliasMap, {});
    for (const c of statusJson.discussion.claims) {
      assert.equal(Object.prototype.hasOwnProperty.call(c, 'authorMemberId'), false);
    }
    for (const e of statusJson.discussion.rounds[0].entries) {
      assert.equal(Object.prototype.hasOwnProperty.call(e, 'memberId'), false);
      assert.equal(e.at, ROUND_SEALED_AT);
    }
    assert.deepEqual(statusJson.discussion.rounds[0].entries.map((e) => e.alias), ['委员 A', '委员 B', '委员 C']);
    for (const at of Object.values(SUBMIT_AT)) {
      assert.equal(status.body.includes(at), false, `时间侧信道：GET :id 不得出现原始提交时间 ${at}`);
    }

    // 6) SSE 快照只含白名单聚合字段，不含 aliasMap / claims / entries
    seedCommittee(boot.orchestrator, committee);
    const { req, res, closedPromise } = openSse(boot.routes.get(ROUTE.stream), {
      params: {},
      query: { committeeId: committee.committeeId },
    });
    const snapshot = JSON.parse(snapshotFrames(res)[0].data);
    for (const key of ['aliasMap', 'claims', 'discussion', 'members', 'deliberation']) {
      assert.equal(Object.prototype.hasOwnProperty.call(snapshot, key), false, `SSE 快照不得包含 ${key}`);
    }
    req.emit('close');
    await closedPromise;

    // 7) TALLYING / AWAITING_USER / ESCALATED（DECIDED 之前）：GET :id 与 /graph 均不得泄漏逐委员 opinion / rationalePath / forensicPath / finalAnalysis.memberId
    for (const prePhase of ['TALLYING', 'AWAITING_USER', 'ESCALATED']) {
      const preCanary = `CANARY_PRE_${prePhase}_` + crypto.randomBytes(4).toString('hex');
      const preC = makeCommittee({
        committeeId: `cm_pre_${prePhase.toLowerCase()}`,
        phase: prePhase,
        deliberationReports: {
          'm-alpha': { memberId: 'm-alpha', vote: 'approve', opinion: `op-${preCanary}`, rationalePath: `runs/${preCanary}/m-alpha.md`, at: '2026-01-01T00:00:01.000Z' },
        },
        finalReports: {
          'm-alpha': { memberId: 'm-alpha', vote: 'limited', opinion: `fin-${preCanary}`, rationalePath: `runs/${preCanary}/m-alpha-fin.md`, at: '2026-01-01T00:00:02.000Z' },
        },
      });
      preC.finalAnalysis = {
        anchorTally: { approve: 1, limited: 0, reject: 0, abstain: 0 },
        finalTally: { approve: 0, limited: 1, reject: 0, abstain: 0, outcome: 'passed' },
        voteDeltas: [{ memberId: 'm-alpha', alias: '委员 A', fromVote: 'approve', toVote: 'limited', changed: true }],
        sycophancyWarnings: [],
        vanishedAnchorMinority: [],
        dissent: [],
        hasSycophancyRisk: false,
      };
      preC.audit = { round: 1, profile: 'standard', forensicPath: `runs/${preCanary}/forensic-r1.json`, forensic: { passed: true }, report: null };
      seedCommittee(boot.orchestrator, preC);

      const preStatus = await callRoute(boot.routes.get(ROUTE.status), { params: { id: preC.committeeId } });
      assert.equal(preStatus.status, 200);
      assert.equal(countOccurrences(preStatus.body, preCanary), 0, `[${prePhase}] GET :id 不得泄漏逐委员 opinion / rationalePath / forensicPath`);
      const preStatusJson = JSON.parse(preStatus.body);
      assert.deepEqual(preStatusJson.deliberation.reports, {}, `[${prePhase}] DECIDED 前 GET :id reports 必须清空`);
      assert.equal(Object.prototype.hasOwnProperty.call(preStatusJson.audit || {}, 'forensicPath'), false, `[${prePhase}] GET :id 不得暴露 forensicPath`);
      assert.equal(Object.prototype.hasOwnProperty.call(preStatusJson.finalAnalysis.voteDeltas[0], 'memberId'), false, `[${prePhase}] GET :id finalAnalysis 不得暴露 memberId`);

      const preGraph = await callRoute(boot.routes.get(ROUTE.graph), { params: { id: preC.committeeId } });
      assert.equal(preGraph.status, 200);
      assert.equal(countOccurrences(preGraph.body, preCanary), 0, `[${prePhase}] /graph 不得泄漏逐委员 opinion / rationalePath / forensicPath`);
      const preGraphJson = JSON.parse(preGraph.body);
      assert.equal(Object.prototype.hasOwnProperty.call(preGraphJson.finalAnalysis.voteDeltas[0], 'memberId'), false, `[${prePhase}] /graph finalAnalysis 不得暴露 memberId`);
    }
  } finally {
    await boot.close();
  }
});

// ═══════════════════════════════════════════════════════════════
// C. SSE 契约与资源零泄漏
// ═══════════════════════════════════════════════════════════════

test('C. SSE contract: single ctx.on fan-out (multi-connection no re-subscribe), hello + monotonic seq, 200ms coalescing, global/per-IP 429, backpressure drop with drain resend, heartbeat, close/dispose zero active connections', async () => {
  const boot = await bootPlugin();
  try {
    // 白名单投影单元：未知字段（含 canary / secret）绝不透传
    const projected = projectStreamSnapshot({
      ok: true,
      committeeId: 'cm_x',
      phase: 'DELIBERATING',
      round: 2,
      submittedCount: 1,
      totalMembers: 3,
      pendingMembers: ['m1', 'm2'],
      opinion: 'CANARY_IN_PAYLOAD',
      secret: 'CANARY_SECRET',
      nested: { vote: 'approve' },
    });
    assert.deepEqual(Object.keys(projected).sort(), ['committeeId', 'ok', 'pendingMembers', 'phase', 'round', 'submittedCount', 'totalMembers'].sort());
    assert.equal(JSON.stringify(projected).includes('CANARY'), false);

    const committee = makeCommittee({ committeeId: 'cm_sse', phase: 'DELIBERATING' });
    injectActiveCanary(committee, 'CANARY_SSE_PAYLOAD');
    seedCommittee(boot.orchestrator, committee);

    const streamRoute = boot.routes.get(ROUTE.stream);
    assert.equal((boot.listeners.get('committee:*') || []).length, 1);

    // 1) 三条连接 + hello / 头 / 首帧快照
    const clients = [];
    for (let i = 0; i < 3; i++) {
      clients.push(openSse(streamRoute, { params: {}, query: { committeeId: committee.committeeId } }));
    }
    assert.equal((boot.listeners.get('committee:*') || []).length, 1, '每条 SSE 连接都不得新增 ctx.on 订阅');
    for (const c of clients) {
      assert.ok(c.res.body().startsWith(': connected'), '首帧必须是 hello 注释帧');
      assert.ok(c.res.body().includes('retry: 5000'));
      assert.equal(c.res.headers['content-type'], 'text/event-stream; charset=utf-8');
      assert.equal(c.res.headers['cache-control'], 'no-store');
      assert.equal(c.res.headers['x-accel-buffering'], 'no');
      assert.equal(c.res.headers['x-content-type-options'], 'nosniff');
      const frames = snapshotFrames(c.res);
      assert.equal(frames.length, 1);
      assert.ok(Number.isInteger(frames[0].id) && frames[0].id >= 1);
      assert.equal(JSON.parse(frames[0].data).lastEventId, frames[0].id);
    }

    // 2) 200ms 合并节流：同一窗口内 5 次事件 → 只扇出 1 帧，seq 单调递增
    const beforeCounts = clients.map((c) => snapshotFrames(c.res).length);
    const beforeIds = clients.map((c) => snapshotFrames(c.res).slice(-1)[0].id);
    for (let i = 0; i < 5; i++) {
      emitCommitteeEvent(boot, { type: 'committee:update', payload: { committeeId: committee.committeeId, phase: 'DELIBERATING' } });
    }
    await delay(80);
    clients.forEach((c, idx) => {
      assert.equal(snapshotFrames(c.res).length, beforeCounts[idx], '合并窗口内不得逐事件推送');
    });
    await delay(240);
    clients.forEach((c, idx) => {
      const frames = snapshotFrames(c.res);
      assert.equal(frames.length, beforeCounts[idx] + 1, '合并窗口结束后必须只补发一帧最新快照（≤5 次/秒）');
      assert.ok(frames.slice(-1)[0].id > beforeIds[idx], 'seq/id 必须单调递增');
    });
    await delay(60);
    clients.forEach((c, idx) => {
      assert.equal(snapshotFrames(c.res).length, beforeCounts[idx] + 1, '无新事件时不得重复推送');
    });

    // 3) 上限：单 IP 6 条（已占 3 条）→ 第 7 条 429；全局 16 → 第 17 条 429
    for (let i = 0; i < 3; i++) {
      clients.push(openSse(streamRoute, { params: {}, query: { committeeId: committee.committeeId } }));
    }
    const perIp = openSse(streamRoute, { params: {}, query: { committeeId: committee.committeeId } });
    assert.equal(perIp.res.statusCode, 429, '单 IP 超限必须 429');
    assert.equal(perIp.res.headers['retry-after'], '5');
    assert.equal(JSON.parse(perIp.res.body()).code, 'TOO_MANY_CONNECTIONS_PER_IP');

    // 全局上限用例必须用合法回环地址（10.x 会被回环闸门提前 403，无法触发全局 429）
    for (let i = 0; i < 10; i++) {
      clients.push(openSse(streamRoute, { params: {}, query: { committeeId: committee.committeeId }, ip: `127.0.0.${i + 2}` }));
    }
    const globalCap = openSse(streamRoute, { params: {}, query: { committeeId: committee.committeeId }, ip: '127.0.0.99' });
    assert.equal(globalCap.res.statusCode, 429, '全局超限必须 429');
    assert.equal(globalCap.res.headers['retry-after'], '5');
    assert.equal(JSON.parse(globalCap.res.body()).code, 'TOO_MANY_CONNECTIONS');

    // 4) req close 清理：全部连接关闭后各自 closedPromise 必须 resolve（订阅/心跳释放）
    for (const c of clients) c.req.emit('close');
    await Promise.all(clients.map((c) => c.closedPromise));

    // 5) 直连 hub：背压丢弃 + drain 补发 + 心跳 + 慢客户端断开 + close/dispose 归零
    const hubSnapshot = { ok: true, committeeId: 'cm_hub', rev: 'r1', phase: 'DELIBERATING', submittedCount: 1, totalMembers: 3, pendingMembers: ['m1'], sealed: true };
    const hub = createSseHub({
      snapshotFor: () => hubSnapshot,
      coalesceMs: 10,
      heartbeatMs: 1000,
      maxGlobal: 4,
      maxPerIp: 4,
      slowClientMs: 30,
    });
    const hubRoute = createSseRouteHandler({ hub });

    const fast = openSse(hubRoute, { ip: '127.0.0.1' });
    // slow 以 writeOk:true 建连：建连时的 hello/首帧快照不应预先计一次背压丢弃，
    // 只让本次 broadcast 触发唯一一次丢弃，断言才有确定口径。
    const slow = openSse(hubRoute, { ip: '127.0.0.1', writeOk: true });
    assert.equal(hub.stats().clients, 2);
    assert.equal(hub.stats().droppedFrames, 0, '建连阶段不得产生背压丢弃');

    slow.res.writeOk = false;
    hub.broadcast({ ...hubSnapshot, rev: 'r2' });
    assert.equal(hub.stats().droppedFrames, 1, 'write 返回 false 必须记一次背压丢弃');
    const slowFramesAfterDrop = snapshotFrames(slow.res).length;
    // 背压态下后续推送必须直接丢旧保新、不得继续调用 res.write 堆积缓冲
    hub.broadcast({ ...hubSnapshot, rev: 'r2b' });
    assert.equal(snapshotFrames(slow.res).length, slowFramesAfterDrop, '背压态下不得继续向慢客户端 res.write');
    assert.equal(hub.stats().droppedFrames, 2);

    // drain 后补发最新快照（只保留最新 r2b，不堆积旧增量 r2）
    slow.res.writeOk = true;
    slow.res.emit('drain');
    assert.equal(snapshotFrames(slow.res).length, slowFramesAfterDrop + 1, 'drain 后必须补发最新快照');
    assert.ok(snapshotFrames(slow.res).slice(-1)[0].data.includes('"rev":"r2b"'));

    // 再次背压 + 连续推送：lastBackpressureAt 不得被重置，超过 slowClientMs 必须断开
    slow.res.writeOk = false;
    hub.broadcast({ ...hubSnapshot, rev: 'r3' });
    await delay(40);
    hub.broadcast({ ...hubSnapshot, rev: 'r4' });
    await delay(1100);
    assert.equal(slow.res.destroyed, true, '背压超阈值的慢客户端必须被断开');
    assert.equal(hub.stats().clients, 1, '断开后活跃连接数必须下降');
    assert.ok(fast.res.body().includes(': ping'), '心跳必须以注释帧存活');
    assert.equal(fast.res.destroyed, false);

    fast.req.emit('close');
    await fast.closedPromise;
    assert.equal(hub.stats().clients, 0, 'req close 后活跃连接数必须归 0');

    // dispose：主动 end 全部连接、清定时器、拒绝新连接
    const d1 = openSse(hubRoute, { ip: '127.0.0.1' });
    const d2 = openSse(hubRoute, { ip: '127.0.0.1' });
    assert.equal(hub.stats().clients, 2);
    hub.dispose();
    assert.equal(hub.stats().clients, 0, 'hub.dispose 后活跃连接数必须归 0');
    assert.equal(hub.stats().disposed, true);
    assert.equal(d1.res.writableEnded, true, 'dispose 必须主动 end 连接 1');
    assert.equal(d2.res.writableEnded, true, 'dispose 必须主动 end 连接 2');
    await Promise.all([d1.closedPromise, d2.closedPromise]);

    const afterDispose = await callRoute(hubRoute, { ip: '127.0.0.1' });
    assert.equal(afterDispose.status, 503, 'dispose 后新连接必须被拒绝');
    assert.equal(JSON.parse(afterDispose.body).code, 'HUB_DISPOSED');

    // 6) 非回环访问 /stream 必须被拒（401/403 均为拒绝，绝不放行数据）
    const lan = await callRoute(streamRoute, { ip: '10.0.0.5' });
    assert.ok([401, 403].includes(lan.status), `非回环 /stream 必须拒绝（实际 ${lan.status}）`);
    assert.equal(Object.prototype.hasOwnProperty.call(lan.headers, 'content-type') && lan.headers['content-type'].startsWith('text/event-stream'), false);
    assert.equal(lan.body.includes('cm_sse'), false);
  } finally {
    await boot.close();
  }
});

// ═══════════════════════════════════════════════════════════════
// D. 路由安全与一致性
// ═══════════════════════════════════════════════════════════════

test('D. route security & consistency: /graph ETag+304, loopback gate, static asset whitelist/traversal/nosniff/token-free, wakeMember meta.phase refresh, queued/unmapped placement, activeLocks leasedAt/stale, newClaims object stringification', async () => {
  const boot = await bootPlugin();
  try {
    // 0) 回环判定单元
    for (const addr of ['127.0.0.1', '127.5.6.7', '::1', '::ffff:127.0.0.1', '::ffff:7f00:1']) {
      assert.equal(isLoopbackAddress(addr), true, `${addr} 必须判定为回环`);
    }
    for (const addr of ['10.0.0.5', '192.168.1.20', '0.0.0.0', '', '::ffff:10.0.0.5']) {
      assert.equal(isLoopbackAddress(addr), false, `${addr} 必须判定为非回环`);
    }

    // 1) DAG / 锁 / 会话映射夹具
    const dagPlan = validateAndBuildDag({
      committeeId: 'cm_routes',
      validMemberIds: ['m-alpha', 'm-beta', 'm-gamma'],
      nodes: [
        { id: 'n1', title: '核心', ownerMember: 'm-alpha', writeScope: ['src/a/'] },
        { id: 'n2', title: '补丁', ownerMember: 'm-beta', writeScope: ['src/a/deep.mjs'] },
        { id: 'n3', title: '界面', ownerMember: 'm-gamma', writeScope: ['src/b/'] },
      ],
    });
    assert.equal(dagPlan.ok, true);
    const dag = dagPlan.dag;
    const now = Date.now();
    const freshLease = iso(now - 2000);
    dag.activeLocks = {
      n1: { nodeId: 'n1', scope: ['src/a/'], normalizedScope: ['src/a/'], ownerMember: 'm-alpha', leasedAt: freshLease },
      'lock-old': { nodeId: 'lock-old', scope: ['*'], normalizedScope: ['*'], ownerMember: 'm-beta', leasedAt: iso(now - STALE_LOCK_MS - 60000) },
      n2: ['legacy/path/'], // v0.3 旧格式
    };
    dag.nodes.find((n) => n.id === 'n2').status = 'waiting_lock';
    dag.nodes.find((n) => n.id === 'n3').assignedEngineer = 'eng-dag';

    const committee = makeCommittee({
      committeeId: 'cm_routes',
      phase: 'EXECUTING',
      dag,
      memberRuntime: { 'm-beta': { reviewSwarmName: 'rev-beta' } },
      chairId: 'chair-main',
    });
    committee.updatedAt = iso(now);

    seedCommittee(boot.orchestrator, committee);

    // 2) /graph ETag + 304（含弱校验与多值 If-None-Match）
    const graphRoute = boot.routes.get(ROUTE.graph);
    const first = await callRoute(graphRoute, { params: { id: committee.committeeId } });
    assert.equal(first.status, 200);
    const etag = first.headers.etag;
    assert.ok(typeof etag === 'string' && etag.length > 8, '/graph 必须带 ETag');
    assert.equal(first.headers['x-content-type-options'], 'nosniff');
    assert.equal(first.headers['cache-control'], 'no-store');
    assert.equal(etagMatches(etag, etag), true);
    assert.equal(etagMatches(`W/"other", ${etag}`, etag), true);

    const notModified = await callRoute(graphRoute, { params: { id: committee.committeeId }, headers: { 'if-none-match': etag } });
    assert.equal(notModified.status, 304, 'ETag 命中必须 304');
    assert.equal(notModified.body, '');
    const notModifiedMulti = await callRoute(graphRoute, {
      params: { id: committee.committeeId },
      headers: { 'if-none-match': `W/"stale", ${etag}` },
    });
    assert.equal(notModifiedMulti.status, 304, '多值 If-None-Match 命中必须 304');

    // 3) 非回环访问 /graph、/stream、/committees/:id、/overview 一律拒绝，且不返回任何委员会数据
    const lanGraph = await callRoute(graphRoute, { ip: '10.0.0.5', params: { id: committee.committeeId } });
    assert.ok([401, 403].includes(lanGraph.status), `非回环 /graph 必须拒绝（实际 ${lanGraph.status}）`);
    assert.equal(lanGraph.body.includes('cm_routes'), false);
    assert.equal(lanGraph.body.includes('committeeId'), false);
    const lanStream = await callRoute(boot.routes.get(ROUTE.stream), { ip: '10.0.0.5' });
    assert.ok([401, 403].includes(lanStream.status), `非回环 /stream 必须拒绝（实际 ${lanStream.status}）`);
    assert.equal(lanStream.body.includes('cm_routes'), false);
    const lanStatus = await callRoute(boot.routes.get(ROUTE.status), { ip: '10.0.0.5', params: { id: committee.committeeId } });
    assert.equal(lanStatus.status, 403, `非回环 GET :id 必须拒绝（实际 ${lanStatus.status}）`);
    assert.equal(lanStatus.body.includes('cm_routes'), false);
    const lanOverview = await callRoute(boot.routes.get(ROUTE.overview), { ip: '10.0.0.5' });
    assert.equal(lanOverview.status, 403, `非回环 /overview 必须拒绝（实际 ${lanOverview.status}）`);
    assert.equal(lanOverview.body.includes('cm_routes'), false);

    // 4) 静态资产：白名单 + ../ 穿越 + 非法后缀 + nosniff + 绝不内联 __SOUL_TOKEN
    const assetsRoute = boot.routes.get(ROUTE.assets);
    const traversalCases = [
      { path: '../agent-committee/index.mjs', allowedCodes: ['PATH_TRAVERSAL', 'ABSOLUTE_OR_TRAVERSAL'] },
      { path: '..%2Fagent-committee%2Findex.mjs', allowedCodes: ['PATH_TRAVERSAL', 'ABSOLUTE_OR_TRAVERSAL', 'BAD_ENCODING'] },
      { path: '%2e%2e%2findex.mjs', allowedCodes: ['PATH_TRAVERSAL', 'ABSOLUTE_OR_TRAVERSAL'] },
      { path: 'C:/Windows/win.ini', allowedCodes: ['ABSOLUTE_OR_TRAVERSAL', 'OUTSIDE_ROOT', 'EXT_NOT_ALLOWED'] },
      { path: 'sub/../../x', allowedCodes: ['PATH_TRAVERSAL'] },
      { path: 'evil.exe', allowedCodes: ['EXT_NOT_ALLOWED'] },
      { path: 'not-in-whitelist.mjs', allowedCodes: ['ASSET_NOT_ALLOWED'] },
      { path: 'assets/logo.svg', allowedCodes: ['ASSET_NOT_FOUND'] },
    ];
    for (const tc of traversalCases) {
      const r = await callRoute(assetsRoute, { params: { '*': tc.path } });
      assert.ok([400, 403, 404].includes(r.status), `${tc.path} 必须被拒绝（实际 ${r.status}）`);
      assert.equal(r.headers['x-content-type-options'], 'nosniff', `${tc.path} 响应必须带 nosniff`);
      assert.equal(r.body.includes('__SOUL_TOKEN'), false, `${tc.path} 响应不得包含 __SOUL_TOKEN`);
      let parsed = null;
      try { parsed = JSON.parse(r.body); } catch {}
      assert.ok(parsed && parsed.ok === false, `${tc.path} 必须回结构化 JSON 拒绝`);
      assert.ok(tc.allowedCodes.includes(parsed.code), `${tc.path} 拒绝码应为 ${tc.allowedCodes.join('/')}，实际 ${parsed.code}`);
    }

    // 合法白名单资产：正确 MIME + nosniff + 无 token
    const jsAsset = await callRoute(assetsRoute, { params: { '*': 'app.mjs' } });
    assert.equal(jsAsset.status, 200, 'ui/app.mjs 必须可读');
    assert.equal(jsAsset.headers['content-type'], 'application/javascript; charset=utf-8');
    assert.equal(jsAsset.headers['x-content-type-options'], 'nosniff');
    assert.equal(jsAsset.headers['cache-control'], 'no-store');
    assert.ok(jsAsset.body.includes('export'), 'js 资产应返回原文');
    assert.equal(jsAsset.body.includes('__SOUL_TOKEN'), false);

    const cssAsset = await callRoute(assetsRoute, { params: { '*': 'styles.css' } });
    assert.equal(cssAsset.status, 200);
    assert.equal(cssAsset.headers['content-type'], 'text/css; charset=utf-8');

    const headAsset = await callRoute(assetsRoute, { params: { '*': 'app.mjs' }, method: 'HEAD' });
    assert.equal(headAsset.status, 200);
    assert.equal(headAsset.body, '', 'HEAD 不得返回 body');

    const postAsset = await callRoute(assetsRoute, { params: { '*': 'app.mjs' }, method: 'POST' });
    assert.equal(postAsset.status, 405, '静态资产只允许 GET/HEAD');

    // 纯函数口径 + 全量 UI 源码 token 扫描（GET /api/p/* 免鉴权，绝不能公开 __SOUL_TOKEN）
    const abs = resolveAssetPath({ rootDir: UI_DIR, requested: '/etc/passwd' });
    assert.equal(abs.ok, false);
    const outside = resolveAssetPath({ rootDir: UI_DIR, requested: 'index.mjs', allowedNames: ['styles.css', 'app.mjs'] });
    assert.equal(outside.ok, false, 'index.mjs 不在 ALLOWED_UI_ASSETS 白名单内');
    assert.equal(outside.code, 'ASSET_NOT_ALLOWED', '白名单外文件必须回 ASSET_NOT_ALLOWED');
    const notAllowedRoute = await callRoute(assetsRoute, { params: { '*': 'index.mjs' } });
    assert.equal(notAllowedRoute.status, 404, '路由层白名单外资产必须 404');
    assert.equal(notAllowedRoute.headers['x-content-type-options'], 'nosniff');
    assert.equal(JSON.parse(notAllowedRoute.body).code, 'ASSET_NOT_ALLOWED');
    assert.equal(notAllowedRoute.body.includes('__SOUL_TOKEN'), false);
    const uiEntries = await fs.readdir(UI_DIR);
    for (const name of uiEntries) {
      const full = path.join(UI_DIR, name);
      const stat = await fs.stat(full);
      if (!stat.isFile()) continue;
      const text = await fs.readFile(full, 'utf8');
      assert.equal(text.includes('__SOUL_TOKEN'), false, `${name} 不得内联 __SOUL_TOKEN`);
      assert.equal(/localStorage\s*\.\s*setItem\s*\(\s*['"][^'"]*token/i.test(text), false, `${name} 不得把令牌写入 localStorage`);
    }

    // 5) wakeMember 复用会话后 meta.phase/round 必须刷新（且保留既有 meta、不重开会话）
    const swarmCreate = await boot.swarm.createSwarm({ title: 'wake-meta-refresh', owner: 'chair-main', maxConcurrentAgents: 4 });
    assert.equal(swarmCreate.ok, true);
    const swarmId = swarmCreate.swarmId;
    await boot.swarm.registerExternalMember(swarmId, { name: 'chair-main', role: 'chair', tier: 1 });
    const added = await boot.swarm.addMember(swarmId, {
      name: 'eng-meta',
      role: 'engineer',
      parent: 'chair-main',
      host: 'dsh',
      provider: 'provider-a',
      model: 'deepseek-v4.1-flash',
      brief: '回归用例',
      meta: { seedTag: 'keep-me', phase: 'DELIBERATING', round: 1 },
    });
    assert.equal(added.ok, true);
    const sessionId = added.member.sessionId;
    const spawnsAfterAdd = boot.calls.filter((c) => c.op === 'dsh.spawn').length;

    const wake1 = await boot.swarm.wakeMember(swarmId, 'eng-meta', { metaPatch: { phase: 'FINAL_VOTING', round: 3 } });
    assert.equal(wake1.ok, true);
    assert.equal(wake1.metaPatched, true);
    let rosterStatus = boot.swarm.getStatus(swarmId, { includeKilled: true });
    let rosterMember = rosterStatus.roster.find((m) => m.name === 'eng-meta');
    assert.ok(rosterMember, '花名册必须能查到成员');
    assert.equal(rosterMember.meta.phase, 'FINAL_VOTING', '复用会话后 meta.phase 必须刷新');
    assert.equal(rosterMember.meta.round, 3, '复用会话后 meta.round 必须刷新');
    assert.equal(rosterMember.meta.seedTag, 'keep-me', 'metaPatch 必须合并而非覆盖');
    assert.equal(rosterMember.sessionId, sessionId, '复用会话不得更换 sessionId');

    const wake2 = await boot.swarm.wakeMember(swarmId, 'eng-meta', { metaPatch: { phase: 'ACCEPTANCE', round: 4 } });
    assert.equal(wake2.ok, true);
    rosterStatus = boot.swarm.getStatus(swarmId, { includeKilled: true });
    rosterMember = rosterStatus.roster.find((m) => m.name === 'eng-meta');
    assert.equal(rosterMember.meta.phase, 'ACCEPTANCE', '第二次复用必须再次刷新 meta.phase（不得停留旧阶段）');
    assert.equal(rosterMember.meta.round, 4);
    assert.equal(boot.calls.filter((c) => c.op === 'dsh.followup').length, 2, '复用必须走 followup 而不是重新 spawn');
    assert.equal(boot.calls.filter((c) => c.op === 'dsh.spawn').length, spawnsAfterAdd, '复用会话不得新增 spawn');

    // 6) queued / unmapped 会话映射 + activeLocks.leasedAt/stale（独立 orchestrator + 假 swarm 状态）
    const rosterFixture = [
      { name: 'eng-node1', role: 'engineer', tier: 3, host: 'dsh', model: 'mm', status: 'working', sessionId: 's-node1', parent: 'rev-beta', meta: { memberId: 'm-alpha', nodeId: 'n1', phase: 'EXECUTING', round: 2 } },
      { name: 'rev-beta', role: 'member', tier: 2, host: 'dsh', model: 'mm', status: 'working', sessionId: 's-rev', parent: 'chair-main', meta: { memberId: 'm-beta', phase: 'DISCUSSING', round: 1 } },
      { name: 'eng-dag', role: 'engineer', tier: 3, host: 'dsh', model: 'mm', status: 'working', sessionId: 's-dag', parent: 'chair-main', meta: {} },
      { name: 'chair-main', role: 'chair', tier: 1, host: 'external', model: 'chair-model', status: 'waiting', sessionId: 'ext-chair', parent: null, meta: {} },
      { name: 'mystery-abc12345', role: 'engineer', tier: 3, host: 'dsh', model: 'mm', status: 'working', sessionId: 's-mys', parent: 'chair-main', meta: {} },
    ];
    const queuedFixture = [
      { name: 'eng-queued', role: 'worker', tier: 3, parent: 'chair-main', host: 'dsh', model: 'mm', queuedAt: iso(now), meta: { memberId: 'm-gamma', nodeId: 'n2', phase: 'EXECUTING', round: 1 } },
    ];
    const swarmStatusFixture = {
      ok: true,
      hosts: { dsh: { online: true } },
      counts: { activeMembers: 5, working: 2, queued: 1, boardSeq: 42, openAttentions: 0 },
      roster: rosterFixture,
      queuedMembers: queuedFixture,
      attentions: [{ id: 'att-1', kind: 'quota', agent: 'eng-node1', summary: '慢', createdAt: iso(now), acked: false }],
      channels: [{ name: 'general', count: 1 }],
      recentBoard: [],
    };
    const orch2 = new CommitteeOrchestrator({
      dataDir: path.join(boot.tmpDir, 'orch-placements'),
      getSwarm: () => ({ getStatus: () => swarmStatusFixture }),
      coalesceMs: 0,
    });
    seedCommittee(orch2, committee); // 同一 EXECUTING 委员会（含 dag/activeLocks）
    const g2 = await callRoute(createGraphRouteHandler({ orchestrator: orch2 }), { params: { id: committee.committeeId } });
    assert.equal(g2.status, 200);
    const g2Json = JSON.parse(g2.body);

    const byKey = Object.fromEntries(g2Json.sessions.map((s) => [s.key, s]));
    assert.equal(byKey['eng-node1'].placement.mainNode, 'n1');
    assert.equal(byKey['eng-node1'].placement.reason, 'roster.meta.nodeId');
    assert.equal(byKey['eng-node1'].round, 2);
    assert.equal(byKey['eng-node1'].phase, 'EXECUTING');
    assert.equal(byKey['rev-beta'].placement.reason, 'memberRuntime.review');
    // 投影口径是 'phase:' + (meta.phase || committee.phase)，该成员 meta.phase 为 DISCUSSING，故输出 DISCUSSING。
    assert.equal(byKey['rev-beta'].placement.mainNode, 'phase:DISCUSSING');
    assert.equal(byKey['eng-dag'].placement.reason, 'dag.assignedEngineer');
    assert.equal(byKey['eng-dag'].placement.mainNode, 'n3');
    assert.equal(byKey['chair-main'].placement.mainNode, 'committee:chair');
    assert.equal(byKey['mystery-abc12345'].placement.reason, 'unmapped');
    assert.equal(byKey['mystery-abc12345'].placement.mainNode, null);
    const queued = byKey['eng-queued'];
    assert.ok(queued, 'queued 成员必须出现在会话投影中');
    assert.equal(queued.source, 'queue');
    assert.equal(queued.status, 'queued');
    assert.equal(queued.tier, 3);
    assert.equal(queued.placement.mainNode, 'n2');
    assert.equal(g2Json.sessionPlacements['eng-queued'].mainNode, 'n2');
    // EXECUTING 已过 DECIDED，允许实名
    assert.equal(byKey['eng-node1'].name, 'eng-node1');

    const locks = Object.fromEntries(g2Json.dag.activeLocks.map((l) => [l.nodeId, l]));
    assert.equal(locks.n1.leasedAt, freshLease, 'activeLocks 必须回填服务端 leasedAt');
    assert.equal(locks.n1.stale, false);
    assert.equal(locks.n1.isWildcard, false);
    assert.deepEqual(locks.n1.scopes, ['src/a/']);
    assert.equal(typeof locks.n1.ageMs, 'number');
    assert.ok(locks.n1.ageMs >= 0);
    assert.equal(locks['lock-old'].stale, true, `超过 ${STALE_LOCK_MS}ms 的锁必须标记 stale`);
    assert.equal(locks['lock-old'].isWildcard, true);
    assert.equal(locks.n2.leasedAt, null, 'v0.3 旧格式锁没有 leasedAt，必须回 null 而非猜测');
    assert.equal(locks.n2.stale, true);
    assert.deepEqual(locks.n2.scopes, ['legacy/path/']);

    const waiting = g2Json.dag.waitingLock.find((w) => w.nodeId === 'n2');
    assert.ok(waiting, 'waiting_lock 节点必须出现在 waitingLock 里');
    // blockedBy = 所有与 writeScope 冲突的持锁节点（排除自己）：n1 精确冲突，
    // lock-old 是 wildcard 锁且已 stale —— 仍算持有者（前端据 activeLocks.stale 提示清理），故一并列出。
    assert.deepEqual(waiting.blockedBy, ['n1', 'lock-old'], 'writeScope 冲突的持锁节点必须被标出');

    // 7) newClaims 对象项串化修复（绝不出现 [object Object]）
    const submission = validateDiscussionSubmission({
      deliberationMode: 'blind_then_debate',
      discussionRound: 2,
      payload: {
        stance: 'challenge',
        targetRefs: ['C1'],
        delta: '新增证据链',
        newClaims: [
          { text: '对象 text' },
          { claim: '对象 claim' },
          { description: '对象 description' },
          { content: '对象 content' },
          { summary: '对象 summary（超出 4 条上限应被截断）' },
          { other: '无正文应被丢弃' },
          '  纯字符串项  ',
        ],
      },
      claims: [{ claimId: 'C1' }],
    });
    assert.equal(submission.ok, true);
    assert.deepEqual(submission.normalized.newClaims, ['对象 text', '对象 claim', '对象 description', '对象 content']);
    assert.equal(JSON.stringify(submission).includes('[object Object]'), false, 'newClaims 对象不得串成 [object Object]');

    const registry = [];
    const applied = applyDiscussionRoundToClaims(
      registry,
      [{
        memberId: 'm-alpha',
        alias: '委员 A',
        stance: 'challenge',
        delta: 'delta 正文',
        newClaims: [{ text: '对象 claim A' }, { claim: '对象 claim B' }, '普通字符串'],
      }],
      { 'm-alpha': '委员 A' },
      2,
    );
    assert.equal(applied.addedCount, 3);
    assert.deepEqual(registry.map((c) => c.text), ['对象 claim A', '对象 claim B', '普通字符串']);
    assert.equal(registry.every((c) => !String(c.text).includes('[object Object]')), true);
    assert.equal(extractClaimText({ text: '  trimmed  ' }), 'trimmed');
    assert.equal(extractClaimText({ weird: 'x' }), '');
    assert.equal(extractClaimText(42), '42');
  } finally {
    await boot.close();
  }
});
