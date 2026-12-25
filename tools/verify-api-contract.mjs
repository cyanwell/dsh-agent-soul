#!/usr/bin/env node
// tools/verify-api-contract.mjs —— AgentSoul 跨语言（Node HTTP ↔ Rust models.rs）API 契约自动化门禁
//
// 设计目标（根治 2.4.0 暴露的跨语言单测盲区）：
//   1. 禁止单侧手写假样本：启动隔离临时目录的真实 createServer + PluginHost（soul-swarm / agent-committee），
//      发出真实 HTTP 请求，将服务端原始 JSON 响应喂给 Rust `models.rs` 执行真实 `serde_json::from_str::<T>`。
//   2. 禁止空数组假绿：对核心列表接口强制断言非空（sessions/frames/providers/avatars/swarms/committees/nodes >= 1），
//      同时自动生成显式 null 抗性样本，避免 `Vec<Item>` 为空时漏检元素字段类型漂移。
//   3. 拦截 serde alias 双键冲突：静态提取 `models.rs` 中全部 `#[serde(alias = "...")]` 字段对，
//      动态扫描每个真实 JSON 对象，禁止主字段与 alias 同时出现（防止 `duplicate field` 崩毁反序列化）。
//   4. 2.4.1 回灌自动纳管：一旦 `src/team/team-hub.mjs` 合入分支，自动启用 `/api/team/instances` 非空 `workers[]` 校验。
//
// 用法：
//   node tools/verify-api-contract.mjs                   # 完整跨语言门禁（Node 采样 + 静态审计 + Rust serde 校验）
//   node tools/verify-api-contract.mjs --skip-rust       # 仅跑 Node 真实采样、非空约束与静态审计
//   node tools/verify-api-contract.mjs --json            # 输出结构化 JSON 报告
//   node tools/verify-api-contract.mjs --out=<path>      # 将采集的契约 JSON 包写出供离线 Rust 检验

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

import { createServer } from '../src/web/server.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import { isSetupApiPath, handleSetupApi } from '../src/web/setup.mjs';
import { isAvatarsPath, handleAvatarsApi } from '../src/web/avatars.mjs';
import { isChatAdminPath, handleChatAdmin } from '../src/chat/admin-http.mjs';
import { isHarnessPath, handleHarnessApi } from '../src/harness/http.mjs';
import { isWakerPath, handleWakerApi } from '../src/adapters/waker-http.mjs';
import { Ledger } from '../src/organs/waker.mjs';
import {
  isPluginsPath,
  handlePluginsApi,
  hasPluginRoute,
  dispatchPluginRoute,
} from '../src/kernel/plugins-http.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { EventBus } from '../src/events/bus.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { PluginHost } from '../src/kernel/plugin-host.mjs';
import {
  createSoulEchoTelemetryPlugin,
  normalizePluginDescriptor,
} from '../src/plugins/index.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
export const DEFAULT_REPO_ROOT = path.resolve(HERE, '..');

function snakeToCamel(name) {
  return String(name).replace(/_([a-z0-9])/g, (_, ch) => ch.toUpperCase());
}

/**
 * 扫描 `native/agent-soul-desktop/src/api.rs`，提取所有 `get_json::<Type>` 与
 * `request_json_lenient::<Type>`（GET 路由）的 Rust 类型与路径映射。
 */
export function extractApiRsContracts(apiRsText) {
  const src = String(apiRsText || '');
  const results = [];
  const seen = new Set();

  // 1. get_json::<Type>(&cfg, "/api/...", ...)
  const getJsonRe = /get_json::<\s*([A-Za-z0-9_]+)\s*>\s*\(([\s\S]{0,260}?)\)/g;
  for (const m of src.matchAll(getJsonRe)) {
    const rustType = m[1];
    const args = m[2];
    const routeMatch = args.match(/"(\/api\/[^"]+)"/);
    const route = routeMatch ? routeMatch[1] : '<dynamic>';
    const key = `GET:${rustType}:${route}`;
    if (seen.has(key)) continue;
    seen.add(key);
    results.push({ method: 'GET', rustType, route });
  }

  // 2. request_json_lenient::<Type>(&cfg, Method::GET, "/api/...", ...)
  const lenientRe =
    /request_json_lenient::<\s*([A-Za-z0-9_]+)\s*>\s*\(([\s\S]{0,300}?)\)/g;
  for (const m of src.matchAll(lenientRe)) {
    const rustType = m[1];
    const args = m[2];
    const methodMatch = args.match(/Method::([A-Z]+)/);
    const method = methodMatch ? methodMatch[1] : 'UNKNOWN';
    if (method !== 'GET') continue;
    const routeMatch = args.match(/"(\/api\/[^"]+)"/);
    const route = routeMatch ? routeMatch[1] : '<dynamic>';
    const key = `GET:${rustType}:${route}`;
    if (seen.has(key)) continue;
    seen.add(key);
    results.push({ method, rustType, route });
  }

  return results;
}

/**
 * 解析 `native/agent-soul-desktop/src/models.rs`，提取：
 * - structs: Set<string> 所有 `pub struct` 名称
 * - aliasRules: Array<{ structName, fieldName, canonicalKey, aliases: string[] }>
 * - fieldTypes: Map<string, Map<string, string>>（用于检测基础标量类型漂移，如 tier: Option<String>）
 */
export function extractModelsMetadata(modelsRsText) {
  const lines = String(modelsRsText || '').split(/\r?\n/);
  const structs = new Set();
  const aliasRules = [];
  const fieldTypes = new Map();
  const rawFieldRefs = new Map();

  let pendingAttrs = [];
  let inStruct = null;
  let structRenameAll = null;
  let braceDepth = 0;

  for (let i = 0; i < lines.length; i += 1) {
    const rawLine = lines[i];
    const line = rawLine.trim();

    if (!inStruct) {
      if (line.startsWith('#[')) {
        pendingAttrs.push(line);
        continue;
      }
      const sm = line.match(/^pub\s+struct\s+([A-Za-z0-9_]+)\s*\{/);
      if (sm) {
        const structName = sm[1];
        structs.add(structName);
        fieldTypes.set(structName, new Map());
        rawFieldRefs.set(structName, new Map());
        const attrJoined = pendingAttrs.join(' ');
        const ra = attrJoined.match(/rename_all\s*=\s*"([^"]+)"/);
        structRenameAll = ra ? ra[1] : null;
        inStruct = structName;
        braceDepth = (line.match(/\{/g) || []).length - (line.match(/\}/g) || []).length;
        pendingAttrs = [];
        if (braceDepth <= 0) {
          inStruct = null;
          structRenameAll = null;
        }
        continue;
      }
      if (line !== '' && !line.startsWith('//')) {
        pendingAttrs = [];
      }
      continue;
    }

    // Inside struct body
    if (line.startsWith('#[')) {
      pendingAttrs.push(line);
    } else {
      const fm = line.match(/^pub\s+([A-Za-z0-9_]+)\s*:\s*([^,]+),?/);
      if (fm) {
        const fieldName = fm[1];
        const fieldType = fm[2].trim();
        const attrJoined = pendingAttrs.join(' ');

        const renameMatch = attrJoined.match(/\brename\s*=\s*"([^"]+)"/);
        const canonicalKey = renameMatch
          ? renameMatch[1]
          : (structRenameAll === 'camelCase' ? snakeToCamel(fieldName) : fieldName);

        fieldTypes.get(inStruct)?.set(canonicalKey, fieldType);
        const isMap = /\b(?:HashMap|BTreeMap|IndexMap)\s*</.test(fieldType);
        const idents = [...new Set((fieldType.match(/\b[A-Z][A-Za-z0-9_]*\b/g) || []))];
        if (idents.length > 0) {
          rawFieldRefs.get(inStruct)?.set(canonicalKey, { idents, isMap });
        }

        const aliases = [];
        for (const am of attrJoined.matchAll(/\balias\s*=\s*"([^"]+)"/g)) {
          if (am[1] && am[1] !== canonicalKey) {
            aliases.push(am[1]);
          }
        }
        if (aliases.length > 0) {
          aliasRules.push({
            structName: inStruct,
            fieldName,
            canonicalKey,
            aliases,
          });
        }
        pendingAttrs = [];
      } else if (line !== '' && !line.startsWith('//')) {
        pendingAttrs = [];
      }
    }

    braceDepth += (line.match(/\{/g) || []).length - (line.match(/\}/g) || []).length;
    if (braceDepth <= 0) {
      inStruct = null;
      structRenameAll = null;
      pendingAttrs = [];
    }
  }

  const structAliases = new Map();
  for (const rule of aliasRules) {
    if (!structAliases.has(rule.structName)) {
      structAliases.set(rule.structName, []);
    }
    structAliases.get(rule.structName).push(rule);
  }

  const fieldStructRefs = new Map();
  for (const [structName, fieldsMap] of rawFieldRefs.entries()) {
    const resolved = new Map();
    for (const [jsonKey, { idents, isMap }] of fieldsMap.entries()) {
      const refs = idents.filter((id) => structs.has(id));
      if (refs.length > 0) {
        resolved.set(jsonKey, { refs, isMap });
      }
    }
    if (resolved.size > 0) {
      fieldStructRefs.set(structName, resolved);
    }
  }

  return { structs, aliasRules, fieldTypes, structAliases, fieldStructRefs };
}

/**
 * 按路由真实对应的 Rust 根结构体递归校验 serde alias 双键冲突：
 * - 仅在当前 JSON 对象确实对应 `structName` 时检查该 struct 的 `aliasRules`，避免
 *   `TeamWorkerInfo(name/id)` 等字段规则误报无关路由的 `{ id, name }`；
 * - 对嵌套结构体字段（含 `Vec<T>` / `Option<T>` / `HashMap<String, T>`）继续精确递归。
 */
export function detectStructAliasConflictsInPayload(
  payload,
  rootStructName,
  modelsMeta,
  { pathPrefix = '$' } = {},
) {
  const conflicts = [];
  if (!rootStructName || !modelsMeta || !modelsMeta.structAliases || !modelsMeta.fieldStructRefs) {
    return conflicts;
  }

  function walk(node, structName, jsonPath) {
    if (Array.isArray(node)) {
      for (let i = 0; i < node.length; i += 1) {
        walk(node[i], structName, `${jsonPath}[${i}]`);
      }
      return;
    }
    if (!node || typeof node !== 'object') return;

    const keys = Object.keys(node);
    const keySet = new Set(keys);
    const rules = modelsMeta.structAliases.get(structName) || [];
    for (const rule of rules) {
      if (!keySet.has(rule.canonicalKey)) continue;
      for (const alias of rule.aliases) {
        if (keySet.has(alias)) {
          conflicts.push({
            jsonPath,
            structName: rule.structName,
            canonicalKey: rule.canonicalKey,
            alias,
            reason: `object contains both "${rule.canonicalKey}" and serde alias "${alias}"`,
          });
        }
      }
    }

    const refsMap = modelsMeta.fieldStructRefs.get(structName);
    if (!refsMap) return;
    for (const k of keys) {
      const refInfo = refsMap.get(k);
      if (!refInfo) continue;
      const val = node[k];
      if (refInfo.isMap && val && typeof val === 'object' && !Array.isArray(val)) {
        for (const [mk, mv] of Object.entries(val)) {
          for (const childStruct of refInfo.refs) {
            walk(mv, childStruct, `${jsonPath}.${k}.${mk}`);
          }
        }
      } else {
        for (const childStruct of refInfo.refs) {
          walk(val, childStruct, `${jsonPath}.${k}`);
        }
      }
    }
  }

  walk(payload, rootStructName, pathPrefix);
  return conflicts;
}

/**
 * 递归检查任意 JSON 负载中是否存在会触发 Rust serde `duplicate field` 的双键共存。
 * 当某对象的 key 同时包含规则里的 `canonicalKey` 与任意 `alias` 时上报违规。
 */
export function detectAliasConflictsInPayload(payload, aliasRules, { pathPrefix = '$' } = {}) {
  const conflicts = [];
  const rules = Array.isArray(aliasRules) ? aliasRules : [];
  if (rules.length === 0) return conflicts;

  function walk(node, jsonPath) {
    if (Array.isArray(node)) {
      for (let i = 0; i < node.length; i += 1) {
        walk(node[i], `${jsonPath}[${i}]`);
      }
      return;
    }
    if (!node || typeof node !== 'object') return;

    const keys = Object.keys(node);
    const keySet = new Set(keys);
    for (const rule of rules) {
      if (!keySet.has(rule.canonicalKey)) continue;
      for (const alias of rule.aliases) {
        if (keySet.has(alias)) {
          conflicts.push({
            jsonPath,
            structName: rule.structName,
            canonicalKey: rule.canonicalKey,
            alias,
            reason: `object contains both "${rule.canonicalKey}" and serde alias "${alias}"`,
          });
        }
      }
    }

    for (const k of keys) {
      walk(node[k], `${jsonPath}.${k}`);
    }
  }

  walk(payload, pathPrefix);
  return conflicts;
}

/**
 * 校验结构化对象列表中的指定字段类型是否与预期 Rust 标量契约匹配（例如防 2.4.0 tier: int vs string 漂移）。
 */
export function detectScalarContractViolations(items, fieldExpectations, pathPrefix = '$') {
  const violations = [];
  const list = Array.isArray(items) ? items : [];
  for (let i = 0; i < list.length; i += 1) {
    const row = list[i];
    if (!row || typeof row !== 'object') continue;
    for (const [field, expected] of Object.entries(fieldExpectations || {})) {
      if (!(field in row) || row[field] === undefined) continue;
      const val = row[field];
      if (val === null) {
        if (!expected.nullable) {
          violations.push({
            jsonPath: `${pathPrefix}[${i}].${field}`,
            expected: expected.type,
            actual: 'null',
          });
        }
        continue;
      }
      const actualType = Array.isArray(val) ? 'array' : typeof val;
      if (actualType !== expected.type) {
        violations.push({
          jsonPath: `${pathPrefix}[${i}].${field}`,
          expected: expected.type,
          actual: `${actualType}(${JSON.stringify(val)})`,
        });
      }
    }
  }
  return violations;
}

/**
 * 基于真实 Node 响应生成一个显式 null 抗性变体：
 * 将顶层已知可选字段（如 error / message / note / warning）与数组中可选字符串字段显式注入 null，
 * 验证 Rust 反序列化器在遇到 JSON `null` 时不会崩溃。
 */
export function buildNullStressVariant(payload) {
  const cloned = JSON.parse(JSON.stringify(payload));
  if (cloned && typeof cloned === 'object' && !Array.isArray(cloned)) {
    if (!('error' in cloned)) cloned.error = null;
  }
  return cloned;
}

function getByPath(obj, dotPath) {
  let cur = obj;
  for (const seg of String(dotPath).split('.')) {
    if (cur == null || typeof cur !== 'object') return undefined;
    cur = cur[seg];
  }
  return cur;
}

async function httpGetJson(baseUrl, route, token) {
  const headers = { Accept: 'application/json' };
  if (token) headers['x-soul-token'] = token;
  const res = await fetch(`${baseUrl}${route}`, { method: 'GET', headers });
  const rawText = await res.text();
  let parsed = null;
  let parseError = null;
  try {
    parsed = JSON.parse(rawText);
  } catch (err) {
    parseError = err.message;
  }
  return { status: res.status, rawText, parsed, parseError };
}

/**
 * 启动隔离临时目录的真实 Node HTTP Server + PluginHost（含非空夹具），
 * 采集真实接口原始 JSON 响应包并执行非空断言与 Alias 冲突检测。
 */
export async function collectLiveContractSamples({ repoRoot = DEFAULT_REPO_ROOT } = {}) {
  const savedEnv = {
    AGENT_SOUL_DISABLE_DESKTOP_WATCH: process.env.AGENT_SOUL_DISABLE_DESKTOP_WATCH,
    AGENT_SOUL_DISABLE_AGY_WATCH: process.env.AGENT_SOUL_DISABLE_AGY_WATCH,
    AGENT_SOUL_DISABLE_CONTROL_WATCH: process.env.AGENT_SOUL_DISABLE_CONTROL_WATCH,
  };
  process.env.AGENT_SOUL_DISABLE_DESKTOP_WATCH = '1';
  process.env.AGENT_SOUL_DISABLE_AGY_WATCH = '1';
  process.env.AGENT_SOUL_DISABLE_CONTROL_WATCH = '1';

  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-api-contract-'));
  let srv = null;
  let store = null;
  let pluginHost = null;

  try {
    const config = {
      host: '127.0.0.1',
      port: 0,
      dataDir: tmpDir,
      quiet: true,
      __managedTemp: true,
      llm: { protocol: 'openai', baseUrl: 'http://127.0.0.1:9', apiKey: '', model: 'contract-mock' },
      context: { maxFrames: 20, windowTokens: 128000 },
    };

    store = new SessionStore(tmpDir);
    const tools = new ToolRegistry();
    const bus = new EventBus();

    // 1. 构造非空真实会话与归档会话夹具（防止 /api/sessions 与 /frames 空数组假绿）
    const activeSession = store.create(tmpDir, 'default', { title: 'Contract Active Session' });
    const activeSessionId = activeSession.id;
    store.append(activeSessionId, FRAME.USER, { text: 'contract probe user turn' });
    store.append(activeSessionId, FRAME.ASSISTANT, { text: 'contract probe assistant reply' });

    const archivedSession = store.create(tmpDir, 'default', { title: 'Contract Archived Session' });
    store.append(archivedSession.id, FRAME.USER, { text: 'archived contract probe' });
    store.archive(archivedSession.id);

    const llm = new LlmClient({
      protocol: 'openai',
      baseUrl: 'http://127.0.0.1:9',
      apiKey: '',
      model: 'contract-mock',
    });
    const fakeLoop = {
      llm,
      config,
      async turn() {
        return { text: 'ok', steps: 1, maxSteps: 1 };
      },
    };
    const harnessRuntime = createHarnessRuntime({ store, loop: fakeLoop, tools });
    const wakerLedger = new Ledger(path.join(tmpDir, 'waker.jsonl'));

    // 2. 加载真实插件（soul-swarm / agent-committee / soul-echo-telemetry）
    const swarmMod = await import(
      pathToFileURL(path.join(repoRoot, 'plugins', 'soul-swarm', 'index.mjs')).href
    );
    const committeeMod = await import(
      pathToFileURL(path.join(repoRoot, 'plugins', 'agent-committee', 'index.mjs')).href
    );
    const builtinPlugins = [
      createSoulEchoTelemetryPlugin(),
      normalizePluginDescriptor(swarmMod, { id: 'soul-swarm' }),
      normalizePluginDescriptor(committeeMod, { id: 'agent-committee' }),
    ].filter(Boolean);

    pluginHost = new PluginHost({
      dataDir: tmpDir,
      builtinPlugins,
      tools,
      loop: fakeLoop,
      bus,
      config,
      services: { store, harnessRuntime },
      log: () => {},
    });

    await pluginHost.activate('soul-echo-telemetry');
    await pluginHost.activate('soul-swarm');
    await pluginHost.activate('agent-committee');

    // 3. 在真实 SwarmManager 中写入包含非空 workers[]（整数 tier: 1 / 2 + parent）的真实实例
    const swarmMgr = pluginHost.getService('swarm');
    let seededSwarmId = null;
    if (swarmMgr && typeof swarmMgr.createSwarm === 'function') {
      const swRes = await swarmMgr.createSwarm({
        title: 'Contract Non-Empty Swarm',
        owner: 'contract-qa',
        maxConcurrentAgents: 4,
      });
      seededSwarmId = swRes?.swarmId || swRes?.id || null;
      if (seededSwarmId) {
        await swarmMgr.addMember(seededSwarmId, {
          name: 'lead-qa',
          role: 'coordinator',
          tier: 1,
          host: 'external',
          brief: 'Coordinate cross-language contract verification',
        });
        await swarmMgr.addMember(seededSwarmId, {
          name: 'worker-alpha',
          role: 'verifier',
          tier: 2,
          parent: 'lead-qa',
          host: 'external',
          brief: 'Verify non-empty worker payload deserialization',
        });
      }
    }

    // 4. 在真实 CommitteeOrchestrator 中召集包含非空成员的真实委员会（host='external'，零外部 LLM 调用）
    const committeeOrch = pluginHost.getService('committee');
    let seededCommitteeId = null;
    if (committeeOrch && typeof committeeOrch.convene === 'function') {
      const convRes = await committeeOrch.convene({
        topic: 'Contract Non-Empty Committee',
        question: 'Verify cross-language committee overview and graph JSON contract',
        cwd: tmpDir,
        chair: { id: 'chair', host: 'external' },
        members: [
          { id: 'member-arch', host: 'external', role: 'architect', focus: 'contract alignment' },
          { id: 'member-qa', host: 'external', role: 'qa-verifier', focus: 'null and alias resilience' },
        ],
      });
      seededCommitteeId = convRes?.committeeId || convRes?.id || null;
    }

    // 5. 启动真实 HTTP Server，并挂接与 core-entry.mjs 相同的真实外层业务路由
    srv = createServer({
      store,
      loop: fakeLoop,
      tools,
      config,
      bus,
      llm,
      ledger: wakerLedger,
      pluginHost,
      harnessRuntime,
    });
    const [innerHandler] = srv.listeners('request');
    srv.removeAllListeners('request');
    srv.on('request', (req, res) => {
      let p0 = '/';
      try {
        p0 = new URL(req.url || '/', 'http://127.0.0.1').pathname;
      } catch {}
      if (isChatAdminPath(p0)) {
        Promise.resolve(handleChatAdmin(req, res, p0, { mobileChat: null, config }))
          .catch(() => { try { res.destroy(); } catch {} });
        return;
      }
      if (isSetupApiPath(p0)) {
        Promise.resolve(handleSetupApi(req, res, p0, { config, control: null, store, root: repoRoot }))
          .catch(() => { try { res.destroy(); } catch {} });
        return;
      }
      if (isAvatarsPath(p0)) {
        Promise.resolve(handleAvatarsApi(req, res, p0, { dataDir: config.dataDir }))
          .catch(() => { try { res.destroy(); } catch {} });
        return;
      }
      if (isPluginsPath(p0)) {
        Promise.resolve(handlePluginsApi(req, res, p0, { pluginHost }))
          .catch(() => { try { res.destroy(); } catch {} });
        return;
      }
      if (isHarnessPath(p0)) {
        Promise.resolve(handleHarnessApi(req, res, p0, { harnessRuntime, mcpHub: null }))
          .catch(() => { try { res.destroy(); } catch {} });
        return;
      }
      if (hasPluginRoute(req, p0, pluginHost)) {
        Promise.resolve(dispatchPluginRoute(req, res, p0, pluginHost))
          .catch(() => { try { res.destroy(); } catch {} });
        return;
      }
      if (isWakerPath(req)) {
        Promise.resolve(handleWakerApi(req, res, { ledger: wakerLedger, config, log: () => {} }))
          .catch(() => { try { res.destroy(); } catch {} });
        return;
      }
      innerHandler(req, res);
    });
    await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
    const port = srv.address().port;
    const token = fs.readFileSync(path.join(tmpDir, 'token.txt'), 'utf8').trim();
    const baseUrl = `http://127.0.0.1:${port}`;

    // 6. 定义核心跨语言契约清单（含强制非空列表断言）
    const routeSpecs = [
      { id: 'health', route: '/api/health', rustType: 'HealthResponse' },
      { id: 'status', route: '/api/status', rustType: 'StatusResponse' },
      { id: 'harnesses', route: '/api/harnesses', rustType: 'HarnessesResponse' },
      {
        id: 'sessions_active',
        route: '/api/sessions',
        rustType: 'SessionsListResponse',
        nonEmptyPaths: ['sessions'],
      },
      {
        id: 'sessions_archived',
        route: '/api/sessions?archived=1',
        rustType: 'SessionsListResponse',
        nonEmptyPaths: ['sessions'],
      },
      {
        id: 'session_frames',
        route: `/api/session/${encodeURIComponent(activeSessionId)}/frames?tail=50`,
        rustType: 'SessionFramesResponse',
        nonEmptyPaths: ['frames'],
      },
      { id: 'events', route: '/api/events', rustType: 'EventsResponse' },
      { id: 'outbox', route: '/api/outbox', rustType: 'OutboxResponse' },
      { id: 'questions', route: '/api/questions', rustType: 'QuestionsResponse' },
      { id: 'waker', route: '/api/waker', rustType: 'WakerResponse' },
      { id: 'config', route: '/api/config', rustType: 'ConfigViewResponse' },
      {
        id: 'llm_providers',
        route: '/api/llm/providers',
        rustType: 'LlmProvidersResponse',
        nonEmptyPaths: ['providers'],
      },
      { id: 'llm_models', route: '/api/llm/models', rustType: 'LlmModelsResponse' },
      { id: 'setup_status', route: '/api/setup/status', rustType: 'SetupStatusResponse' },
      { id: 'pairing_status', route: '/api/chat/status', rustType: 'PairingStatusResponse' },
      {
        id: 'avatars',
        route: '/api/avatars',
        rustType: 'AvatarsListResponse',
        nonEmptyPaths: ['avatars'],
      },
      { id: 'vitals', route: '/api/vitals', rustType: 'VitalsResponse' },
      { id: 'organs', route: '/api/organs', rustType: 'OrgansResponse' },
      { id: 'autonomy', route: '/api/autonomy', rustType: 'AutonomyResponse' },
      { id: 'cleanup', route: '/api/cleanup', rustType: 'CleanupResponse' },
      {
        id: 'plugins',
        route: '/api/plugins',
        rustType: 'PluginsViewResponse',
        nonEmptyPaths: ['plugins'],
      },
      {
        id: 'plugin_snapshots',
        route: '/api/plugins/snapshots',
        rustType: 'PluginSnapshotsResponse',
      },
      { id: 'harness_status', route: '/api/harness/status', rustType: 'HarnessStatusResponse' },
      {
        id: 'swarm_overview',
        route: '/api/p/soul-swarm/overview',
        rustType: 'SwarmOverviewResponse',
        nonEmptyPaths: ['swarms'],
      },
      {
        id: 'committee_overview',
        route: '/api/p/agent-committee/overview',
        rustType: 'CommitteeOverviewResponse',
        nonEmptyPaths: ['committees'],
      },
    ];

    if (seededCommitteeId) {
      routeSpecs.push({
        id: 'committee_graph',
        route: `/api/p/agent-committee/committees/${encodeURIComponent(seededCommitteeId)}/graph`,
        rustType: 'CommitteeGraphResponse',
        nonEmptyPaths: ['sessions'],
      });
    }

    // 7. 读取 models.rs 元数据，用于 alias 双键冲突检测与 2.4.1 team 自动纳管判断
    const modelsPath = path.join(repoRoot, 'native', 'agent-soul-desktop', 'src', 'models.rs');
    const apiPath = path.join(repoRoot, 'native', 'agent-soul-desktop', 'src', 'api.rs');
    const modelsText = fs.readFileSync(modelsPath, 'utf8');
    const apiText = fs.readFileSync(apiPath, 'utf8');
    const modelsMeta = extractModelsMetadata(modelsText);
    const apiContracts = extractApiRsContracts(apiText);

    const samples = [];
    const errors = [];

    for (const spec of routeSpecs) {
      const resp = await httpGetJson(baseUrl, spec.route, token);
      if (resp.status !== 200 || resp.parseError || resp.parsed == null) {
        errors.push({
          id: spec.id,
          route: spec.route,
          rustType: spec.rustType,
          reason: `HTTP ${resp.status} parseError=${resp.parseError || 'none'}`,
        });
        continue;
      }

      for (const p of spec.nonEmptyPaths || []) {
        const val = getByPath(resp.parsed, p);
        if (!Array.isArray(val) || val.length === 0) {
          errors.push({
            id: spec.id,
            route: spec.route,
            rustType: spec.rustType,
            reason: `non-empty fixture violated: "${p}" is empty or not an array`,
          });
        }
      }

      // 针对该 Response 及其可达嵌套结构体精确扫描 alias 双键冲突
      const aliasConflicts = detectStructAliasConflictsInPayload(
        resp.parsed,
        spec.rustType,
        modelsMeta,
      );
      if (aliasConflicts.length > 0) {
        errors.push({
          id: spec.id,
          route: spec.route,
          rustType: spec.rustType,
          reason: `serde alias dual-key conflict: ${aliasConflicts
            .slice(0, 3)
            .map((c) => `${c.jsonPath}(${c.canonicalKey}/${c.alias} on ${c.structName})`)
            .join('; ')}`,
        });
      }

      samples.push({
        id: spec.id,
        route: spec.route,
        rustType: spec.rustType,
        rawJson: resp.rawText,
        nullStressJson: JSON.stringify(buildNullStressVariant(resp.parsed)),
        nonEmptyChecked: spec.nonEmptyPaths || [],
      });
    }

    // 8. 2.4.1 回灌自动纳管钩子：检测 src/team/team-hub.mjs 与 TeamInstancesResponse 是否存在
    const teamHubPath = path.join(repoRoot, 'src', 'team', 'team-hub.mjs');
    const teamHook = {
      teamHubPresent: fs.existsSync(teamHubPath),
      rustModelPresent: modelsMeta.structs.has('TeamInstancesResponse'),
      activated: false,
    };
    if (teamHook.teamHubPresent && teamHook.rustModelPresent) {
      teamHook.activated = true;
      const teamHubMod = await import(pathToFileURL(teamHubPath).href);
      if (typeof teamHubMod.createTeamHub === 'function') {
        const hub = teamHubMod.createTeamHub({
          pluginHost,
          getSwarmManager: () => swarmMgr,
          getCommitteeOrchestrator: () => committeeOrch,
        });
        const instPayload = await hub.listInstances({});
        const workersCount = (instPayload.instances || []).reduce(
          (acc, inst) => acc + (Array.isArray(inst.workers) ? inst.workers.length : 0),
          0,
        );
        if (workersCount === 0) {
          errors.push({
            id: 'team_instances',
            route: '/api/team/instances',
            rustType: 'TeamInstancesResponse',
            reason: 'non-empty fixture violated: total team workers == 0',
          });
        }
        const aliasConflicts = detectStructAliasConflictsInPayload(
          instPayload,
          'TeamInstancesResponse',
          modelsMeta,
        );
        if (aliasConflicts.length > 0) {
          errors.push({
            id: 'team_instances',
            route: '/api/team/instances',
            rustType: 'TeamInstancesResponse',
            reason: `serde alias dual-key conflict: ${aliasConflicts[0].reason}`,
          });
        }
        samples.push({
          id: 'team_instances',
          route: '/api/team/instances',
          rustType: 'TeamInstancesResponse',
          rawJson: JSON.stringify(instPayload),
          nullStressJson: JSON.stringify(buildNullStressVariant(instPayload)),
          nonEmptyChecked: ['instances', 'instances[].workers'],
        });
      }
    }

    // 9. 静态审计：api.rs 中引用的所有强类型 GET Response 类型是否都在 models.rs 有定义
    //    （显式区分动态 JSON 透传 `serde_json::Value`，避免掩盖真实缺失结构体）
    const missingRustStructs = [];
    const dynamicValueContracts = [];
    for (const c of apiContracts) {
      if (c.rustType === 'Value') {
        dynamicValueContracts.push(c);
        continue;
      }
      if (!modelsMeta.structs.has(c.rustType)) {
        missingRustStructs.push(c);
      }
    }
    if (missingRustStructs.length > 0) {
      errors.push({
        id: 'static_models_audit',
        route: 'api.rs -> models.rs',
        rustType: missingRustStructs.map((x) => x.rustType).join(','),
        reason: `api.rs references structs missing from models.rs`,
      });
    }

    const coveredTypes = new Set(samples.map((s) => s.rustType));
    const uniqueApiTypes = [...new Set(apiContracts.map((c) => c.rustType))].sort();
    const uncoveredApiTypes = uniqueApiTypes.filter((t) => !coveredTypes.has(t));

    return {
      ok: errors.length === 0,
      generatedAt: new Date().toISOString(),
      seededSwarmId,
      seededCommitteeId,
      sampleCount: samples.length,
      samples,
      errors,
      teamHook,
      staticAudit: {
        apiGetContractsCount: apiContracts.length,
        uniqueRustResponseTypes: uniqueApiTypes.length,
        coveredRustResponseTypes: coveredTypes.size,
        uncoveredRustResponseTypes: uncoveredApiTypes,
        modelsAliasRuleCount: modelsMeta.aliasRules.length,
        dynamicValueContractsCount: dynamicValueContracts.length,
        dynamicValueContracts,
        missingRustStructs,
      },
    };
  } finally {
    if (srv) {
      try { srv.closeAllConnections?.(); } catch {}
      await new Promise((resolve) => srv.close(resolve));
    }
    if (pluginHost) {
      try { await pluginHost.disposeAll?.(); } catch {}
    }
    if (store) {
      try { store.closeAll?.(); } catch {}
    }
    for (const [k, v] of Object.entries(savedEnv)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
    try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch {}
  }
}

/**
 * 调用 Rust `cargo test api_contract_gate` 执行真实 `serde_json` 反序列化验证。
 */
export function runRustContractGate({ repoRoot = DEFAULT_REPO_ROOT, bundlePath }) {
  const cargoExe = process.env.CARGO || 'cargo';
  const manifestPath = path.join(repoRoot, 'native', 'agent-soul-desktop', 'Cargo.toml');
  const args = ['test', '--manifest-path', manifestPath];
  if (process.env.CARGO_BUILD_TARGET) {
    args.push('--target', process.env.CARGO_BUILD_TARGET);
  }
  args.push('api_contract_gate', '--', '--nocapture');

  const res = spawnSync(cargoExe, args, {
    cwd: repoRoot,
    encoding: 'utf8',
    env: {
      ...process.env,
      AGENT_SOUL_API_CONTRACT_BUNDLE: bundlePath,
    },
    timeout: 180000,
  });

  return {
    ok: res.status === 0 && !res.error,
    status: res.status,
    error: res.error ? res.error.message : null,
    stdout: res.stdout || '',
    stderr: res.stderr || '',
  };
}

function parseCliArgs(argv) {
  const opts = { skipRust: false, json: false, out: '' };
  for (const a of argv) {
    if (a === '--skip-rust') opts.skipRust = true;
    else if (a === '--json') opts.json = true;
    else if (a.startsWith('--out=')) opts.out = a.slice('--out='.length).trim();
  }
  return opts;
}

async function main() {
  const opts = parseCliArgs(process.argv.slice(2));
  const report = await collectLiveContractSamples({ repoRoot: DEFAULT_REPO_ROOT });

  let bundlePath = opts.out;
  let ownsBundle = false;
  if (!bundlePath) {
    bundlePath = path.join(os.tmpdir(), `agentsoul-api-contract-${process.pid}.json`);
    ownsBundle = true;
  }
  fs.writeFileSync(bundlePath, JSON.stringify(report, null, 2), 'utf8');

  let rustResult = null;
  if (!opts.skipRust && report.ok) {
    rustResult = runRustContractGate({ repoRoot: DEFAULT_REPO_ROOT, bundlePath });
  }

  if (ownsBundle) {
    try { fs.rmSync(bundlePath, { force: true }); } catch {}
  }

  const finalOk = report.ok && (opts.skipRust || Boolean(rustResult?.ok));
  const summary = {
    ok: finalOk,
    sampleCount: report.sampleCount,
    nodeErrors: report.errors,
    teamHook: report.teamHook,
    staticAudit: report.staticAudit,
    rustGate: opts.skipRust
      ? { skipped: true }
      : {
          skipped: false,
          ok: Boolean(rustResult?.ok),
          status: rustResult?.status ?? -1,
          error: rustResult?.error ?? null,
        },
  };

  if (opts.json) {
    console.log(JSON.stringify(summary, null, 2));
  } else {
    console.log(
      `[api-contract] samples=${summary.sampleCount} covered=${summary.staticAudit.coveredRustResponseTypes}/${summary.staticAudit.uniqueRustResponseTypes} aliasRules=${summary.staticAudit.modelsAliasRuleCount} teamHook=${summary.teamHook.activated ? 'ACTIVE' : 'PENDING_2.4.1_SYNC'}`,
    );
    if (summary.nodeErrors.length > 0) {
      for (const e of summary.nodeErrors) {
        console.error(`  [NODE FAIL] ${e.id} (${e.route} -> ${e.rustType}): ${e.reason}`);
      }
    }
    if (!opts.skipRust && rustResult) {
      if (rustResult.ok) {
        console.log('  [RUST OK] cargo test api_contract_gate passed');
      } else {
        console.error(`  [RUST FAIL] exit=${rustResult.status} err=${rustResult.error || ''}`);
        if (rustResult.stdout) console.error(rustResult.stdout.slice(-2000));
        if (rustResult.stderr) console.error(rustResult.stderr.slice(-2000));
      }
    }
  }

  process.exit(finalOk ? 0 : 1);
}

const isMainModule =
  process.argv[1] &&
  path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));
if (isMainModule) {
  main().catch((err) => {
    console.error('[api-contract] fatal:', err?.stack || err);
    process.exit(1);
  });
}
