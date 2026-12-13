// test/v4-w10-live2d-pet.test.mjs
// AgentSoul v4 Wave 10-B (R2 Final) — Live2D 统一 HTTP API、资产提交与 CAS 校验、设置面板与 Rust 桌宠引擎单测

import test from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { EventEmitter } from 'node:events';
import { fileURLToPath } from 'node:url';

import {
  LIVE2D_PET_CONFIG_SCHEMA,
  LIVE2D_PET_READ_ROUTES,
  LIVE2D_PET_WRITE_ROUTES,
  REQUIRED_QA_GATES,
  IMPORT_ERROR_CODES,
  isLive2dPetApiPath,
  isValidAssetHandle,
  handleLive2dPetApi,
  createLive2dPetController,
  sanitizeLive2dPayload,
} from '../src/web/live2d-pet-http.mjs';

import {
  LIVE2D_PET_SECTIONS,
  normalizeLive2dConfig,
  describePowerProfile,
  mountLive2dPetPanel,
} from '../src/web/shared/live2d-pet-panel.js';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');
const AUTH_HEADERS = { 'x-soul-token': 'mock-live2d-token-valid' };
const OTHER_AUTH_HEADERS = { 'x-soul-token': 'mock-live2d-token-other-owner' };

function makeValidStagedEvidence(payloadText = 'SOULRIG5_VALID_MODEL_PAYLOAD_BYTES', modelId = null) {
  const buf = Buffer.from(payloadText, 'utf8');
  const digest = crypto.createHash('sha256').update(buf).digest('hex');
  const gates = {};
  for (const name of REQUIRED_QA_GATES) {
    gates[name] = { passed: true };
  }
  return {
    ...(modelId ? { modelId } : {}),
    stagedBytes: buf,
    assetDigest: digest,
    verifiedBytes: buf.byteLength,
    estimatedVramMb: 120,
    qaSummary: {
      passed: true,
      publishable: true,
      hardFailures: 0,
      warnings: 0,
      failedGates: [],
      assetDigest: digest,
      gates,
      checkedAt: '2026-12-13T05:00:00Z',
    },
  };
}

// ============================================================================
// HTTP 请求/响应轻量桩
// ============================================================================

function makeReq({ method = 'GET', url = '/', body = null, headers = {}, remoteAddress = '127.0.0.1' } = {}) {
  const req = new EventEmitter();
  req.method = method;
  req.url = url;
  req.headers = { ...headers };
  req.socket = { remoteAddress };
  req.destroy = () => {};
  process.nextTick(() => {
    if (body !== null && body !== undefined) {
      const raw = typeof body === 'string' ? body : JSON.stringify(body);
      req.emit('data', Buffer.from(raw, 'utf8'));
    }
    req.emit('end');
  });
  return req;
}

function makeRes() {
  let statusCode = 0;
  let headers = {};
  let rawBody = '';
  return {
    writableEnded: false,
    headersSent: false,
    writeHead(code, hdrs = {}) {
      statusCode = code;
      headers = hdrs;
      this.headersSent = true;
    },
    end(chunk = '') {
      rawBody += Buffer.isBuffer(chunk) ? chunk.toString('utf8') : String(chunk || '');
      this.writableEnded = true;
    },
    get status() { return statusCode; },
    get headers() { return headers; },
    get text() { return rawBody; },
    json() { return rawBody ? JSON.parse(rawBody) : null; },
  };
}

const VALID_TOKENS = new Set(['mock-live2d-token-valid', 'mock-live2d-token-other-owner']);

async function invokeLive2d(controller, opts = {}, deps = {}) {
  const req = makeReq(opts);
  const res = makeRes();
  const url = new URL(opts.url || '/', 'http://127.0.0.1');
  const handled = await handleLive2dPetApi(req, res, url, {
    controller,
    checkAuth: (r) => VALID_TOKENS.has(String(r.headers['x-soul-token'] || '')),
    isReadonly: () => false,
    ...deps,
  });
  return { handled, status: res.status, body: res.json(), text: res.text };
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

// ============================================================================
// 极简纯内存 DOM 桩（用于安全 DOM 渲染与交互测试）
// ============================================================================

class FakeTextNode {
  constructor(text) {
    this.nodeType = 3;
    this.textContent = String(text);
    this.parentNode = null;
  }
}

class FakeElement {
  constructor(tagName, ownerDocument) {
    this.nodeType = 1;
    this.tagName = String(tagName).toUpperCase();
    this.ownerDocument = ownerDocument;
    this.attributes = new Map();
    this.children = [];
    this.childNodes = [];
    this.parentNode = null;
    this.listeners = new Map();
    this.disabled = false;
    this.checked = false;
    this.value = '';
    this.id = '';
    this.className = '';
    this._text = '';
  }

  get firstChild() { return this.childNodes[0] || null; }

  get textContent() {
    if (this.childNodes.length === 0) return this._text;
    return this.childNodes.map((c) => c.textContent).join('');
  }

  set textContent(val) {
    this.childNodes = [];
    this.children = [];
    this._text = String(val == null ? '' : val);
  }

  setAttribute(name, value) {
    const k = String(name).toLowerCase();
    const v = String(value);
    this.attributes.set(k, v);
    if (k === 'id') this.id = v;
    if (k === 'class') this.className = v;
    if (k === 'value') this.value = v;
  }

  getAttribute(name) {
    const k = String(name).toLowerCase();
    if (k === 'id' && this.id) return this.id;
    if (k === 'class' && this.className) return this.className;
    return this.attributes.has(k) ? this.attributes.get(k) : null;
  }

  appendChild(node) {
    node.parentNode = this;
    this.childNodes.push(node);
    if (node.nodeType === 1) this.children.push(node);
    return node;
  }

  removeChild(node) {
    const i = this.childNodes.indexOf(node);
    if (i >= 0) this.childNodes.splice(i, 1);
    const j = this.children.indexOf(node);
    if (j >= 0) this.children.splice(j, 1);
    node.parentNode = null;
    return node;
  }

  replaceChildren(...nodes) {
    this.childNodes = [];
    this.children = [];
    this._text = '';
    for (const n of nodes) this.appendChild(n);
  }

  addEventListener(type, fn) {
    if (!this.listeners.has(type)) this.listeners.set(type, []);
    this.listeners.get(type).push(fn);
  }

  async click() {
    if (this.disabled) return;
    for (const fn of (this.listeners.get('click') || [])) {
      await fn({ target: this, currentTarget: this, preventDefault() {} });
    }
  }

  async changeValue(nextVal) {
    this.value = String(nextVal);
    for (const fn of (this.listeners.get('change') || [])) {
      await fn({ target: this, currentTarget: this });
    }
  }

  findAll(pred, out = []) {
    if (pred(this)) out.push(this);
    for (const c of this.children) c.findAll(pred, out);
    return out;
  }
}

function createFakeDocument() {
  const doc = {
    head: null,
    createElement(tag) { return new FakeElement(tag, doc); },
    createTextNode(text) { return new FakeTextNode(text); },
    getElementById(id) {
      const found = doc.head.findAll((el) => el.id === id);
      return found[0] || null;
    },
  };
  doc.head = new FakeElement('head', doc);
  return doc;
}

// ============================================================================
// 1. P1 #3 & P2 #6：回环、Origin、拒绝 query token、异步 checkAuth、畸形编码 400、敏感读鉴权
// ============================================================================

test('Live2D HTTP: 鉴权收紧（拒绝 query token / 异步 checkAuth / 敏感读鉴权 / 畸形编码 400 / 尾斜杠）', async () => {
  assert.ok(LIVE2D_PET_READ_ROUTES.includes('/api/live2d/config'));
  assert.ok(LIVE2D_PET_WRITE_ROUTES['PUT /api/live2d/config']);
  assert.equal(isLive2dPetApiPath('/api/live2d/config/'), true);
  assert.equal(isLive2dPetApiPath('/api/live2d/import/imp-1/cancel/'), true);
  assert.equal(isLive2dPetApiPath('/api/other'), false);

  const ctrl = createLive2dPetController();
  try {
    const nonLoopback = await invokeLive2d(ctrl, {
      method: 'GET',
      url: '/api/live2d/config',
      remoteAddress: '192.168.10.22',
    });
    assert.equal(nonLoopback.status, 403);
    assert.equal(nonLoopback.body.code, 'LOOPBACK_ONLY');

    const badOrigin = await invokeLive2d(ctrl, {
      method: 'GET',
      url: '/api/live2d/config',
      headers: { origin: 'https://evil.example' },
    });
    assert.equal(badOrigin.status, 403);
    assert.equal(badOrigin.body.code, 'FORBIDDEN_ORIGIN');

    const queryTokenRes = await invokeLive2d(ctrl, {
      method: 'PUT',
      url: '/api/live2d/config?token=mock-live2d-token-valid',
      body: { power: { tier: 'eco_15' } },
    });
    assert.equal(queryTokenRes.status, 401);
    assert.equal(queryTokenRes.body.code, 'QUERY_TOKEN_FORBIDDEN');

    const asyncDeny = await invokeLive2d(
      ctrl,
      { method: 'PUT', url: '/api/live2d/config', headers: AUTH_HEADERS, body: { power: { tier: 'eco_15' } } },
      { checkAuth: async () => false },
    );
    assert.equal(asyncDeny.status, 401);
    assert.equal(asyncDeny.body.code, 'AUTH_REQUIRED');

    const asyncAllow = await invokeLive2d(
      ctrl,
      { method: 'PUT', url: '/api/live2d/config/', headers: AUTH_HEADERS, body: { power: { tier: 'eco_15' } } },
      { checkAuth: async () => true },
    );
    assert.equal(asyncAllow.status, 200);
    assert.equal(asyncAllow.body.config.power.tier, 'eco_15');

    const unauthRt = await invokeLive2d(ctrl, { method: 'GET', url: '/api/live2d/runtime-status' });
    assert.equal(unauthRt.status, 401);
    const unauthJob = await invokeLive2d(ctrl, { method: 'GET', url: '/api/live2d/import/imp-123456' });
    assert.equal(unauthJob.status, 401);

    const authRt = await invokeLive2d(ctrl, {
      method: 'GET',
      url: '/api/live2d/runtime-status',
      headers: AUTH_HEADERS,
    });
    assert.equal(authRt.status, 200);
    assert.equal(authRt.body.actualFps, null);
    assert.equal(authRt.body.estimatedVramMb, null);
    assert.equal(authRt.body.telemetrySource, 'unavailable');

    const badPct = await invokeLive2d(ctrl, {
      method: 'GET',
      url: '/api/live2d/import/%E0%A4%A',
      headers: AUTH_HEADERS,
    });
    assert.equal(badPct.status, 400);
    assert.equal(badPct.body.code, 'INVALID_JOB_ID');

    const ro = await invokeLive2d(
      ctrl,
      { method: 'PUT', url: '/api/live2d/config', headers: AUTH_HEADERS, body: { power: { tier: 'balanced_30' } } },
      { isReadonly: () => true },
    );
    assert.equal(ro.status, 403);
    assert.equal(ro.body.code, 'SOUL_READONLY');
  } finally {
    ctrl.dispose();
  }
});

// ============================================================================
// 2. P1 #1（R2）：staged 资产真实原子落盘 + catalog.json 持久化 + 激活前核验文件存在与 SHA-256
// ============================================================================

test('Live2D HTTP (R2 P1 #1): staged 资产真实落盘、catalog.json 持久化，资产篡改或缺失拒绝激活 422', async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-w10-r2-asset-'));
  const cfgPath = path.join(tmpDir, 'live2d-pet-config.json');

  // 2.1 无执行器返回 503
  const bareCtrl = createLive2dPetController({ dataDir: tmpDir, configPath: cfgPath });
  try {
    const noExec = await invokeLive2d(bareCtrl, {
      method: 'POST',
      url: '/api/live2d/import',
      headers: AUTH_HEADERS,
      body: { assetHandle: 'studio-avatar-01', modelName: 'NoExec' },
    });
    assert.equal(noExec.status, 503);
    assert.equal(noExec.body.code, IMPORT_ERROR_CODES.EXECUTOR_UNAVAILABLE);

    const disableQa = await invokeLive2d(bareCtrl, {
      method: 'PUT',
      url: '/api/live2d/config',
      headers: AUTH_HEADERS,
      body: { decomposer: { strictQaGate: false } },
    });
    assert.equal(disableQa.status, 400);
    assert.equal(disableQa.body.code, 'QA_GATE_CANNOT_BE_DISABLED');
  } finally {
    bareCtrl.dispose();
  }

  // 2.2 真实 stagedBytes 落盘提交 + catalog.json + 激活前篡改/缺失拦截
  let execMode = 'valid';
  const ctrl = createLive2dPetController({
    dataDir: tmpDir,
    configPath: cfgPath,
    importExecutor: async () => {
      if (execMode === 'no_bytes') {
        const ev = makeValidStagedEvidence('ONLY_CLAIM_NO_BYTES', 'ghost-model');
        delete ev.stagedBytes; // 未提交真实资产字节
        return ev;
      }
      if (execMode === 'unpublishable') {
        const ev = makeValidStagedEvidence('BAD_QA_BYTES', 'bad-qa-model');
        ev.qaSummary.publishable = false;
        ev.qaSummary.passed = false;
        ev.qaSummary.hardFailures = 1;
        ev.qaSummary.gates.alphaSeam = { passed: false };
        return ev;
      }
      return makeValidStagedEvidence('SOULRIG5_REAL_PERSISTED_PAYLOAD_2026', 'persisted-v5-avatar');
    },
  });

  try {
    // 无 stagedBytes 必须拒签 IMPORT_MISSING_EVIDENCE
    execMode = 'no_bytes';
    const rNoBytes = await invokeLive2d(ctrl, {
      method: 'POST',
      url: '/api/live2d/import',
      headers: AUTH_HEADERS,
      body: { assetHandle: 'studio-no-bytes' },
    });
    assert.equal(rNoBytes.status, 202);
    await sleep(25);
    const pNoBytes = await invokeLive2d(ctrl, {
      method: 'GET',
      url: `/api/live2d/import/${rNoBytes.body.jobId}`,
      headers: AUTH_HEADERS,
    });
    assert.equal(pNoBytes.body.job.status, 'failed');
    assert.equal(pNoBytes.body.job.errorCode, IMPORT_ERROR_CODES.MISSING_EVIDENCE);

    // QA 未 publishable 阻断 qa_blocked
    execMode = 'unpublishable';
    const rBadQa = await invokeLive2d(ctrl, {
      method: 'POST',
      url: '/api/live2d/import',
      headers: AUTH_HEADERS,
      body: { assetHandle: 'studio-qa-fail' },
    });
    await sleep(25);
    const pBadQa = await invokeLive2d(ctrl, {
      method: 'GET',
      url: `/api/live2d/import/${rBadQa.body.jobId}`,
      headers: AUTH_HEADERS,
    });
    assert.equal(pBadQa.body.job.status, 'failed');
    assert.equal(pBadQa.body.job.stage, 'qa_blocked');
    assert.equal(pBadQa.body.job.errorCode, IMPORT_ERROR_CODES.QA_BLOCKED);

    // 真实资产提交落盘 -> 验证文件存在与 catalog.json 持久化
    execMode = 'valid';
    const rValid = await invokeLive2d(ctrl, {
      method: 'POST',
      url: '/api/live2d/import',
      headers: AUTH_HEADERS,
      body: { assetHandle: 'studio-secret-handle-xyz', modelName: 'Persisted Studio Avatar' },
    });
    assert.equal(rValid.status, 202);
    await sleep(30);

    const pValid = await invokeLive2d(ctrl, {
      method: 'GET',
      url: `/api/live2d/import/${rValid.body.jobId}`,
      headers: AUTH_HEADERS,
    });
    assert.equal(pValid.status, 200);
    assert.equal(pValid.body.job.status, 'completed');
    assert.equal(pValid.body.job.resultModelId, 'persisted-v5-avatar');

    const assetFile = path.join(tmpDir, 'live2d-models', 'persisted-v5-avatar', 'avatar.soulrig');
    const catalogFile = path.join(tmpDir, 'live2d-models', 'catalog.json');
    assert.equal(fs.existsSync(assetFile), true, 'staged 资产必须真实原子落盘到 <dataDir>/live2d-models/<modelId>/');
    assert.equal(fs.existsSync(catalogFile), true, 'catalog.json 必须持久化到 <dataDir>/live2d-models/catalog.json');
    const catalogRaw = fs.readFileSync(catalogFile, 'utf8');
    assert.equal(catalogRaw.includes(tmpDir), false, 'catalog.json 绝不回显或保存本机绝对路径');

    // 1) 正常激活已落盘且摘要匹配的模型 -> 成功
    const actOk = await invokeLive2d(ctrl, {
      method: 'POST',
      url: '/api/live2d/active',
      headers: AUTH_HEADERS,
      body: { modelId: 'persisted-v5-avatar' },
    });
    assert.equal(actOk.status, 200);
    assert.equal(actOk.body.activeModelId, 'persisted-v5-avatar');

    // 切回默认内置模型
    const backDefault = await invokeLive2d(ctrl, {
      method: 'POST',
      url: '/api/live2d/active',
      headers: AUTH_HEADERS,
      body: { modelId: 'soulrig-default-v5' },
    });
    assert.equal(backDefault.status, 200);

    // 2) 篡改落盘资产文件字节 -> 激活必须被拒 422 MODEL_ASSET_MISSING_OR_CORRUPT 且保持原活跃模型不变
    fs.writeFileSync(assetFile, Buffer.from('TAMPERED_CORRUPTED_BYTES', 'utf8'));
    const actTampered = await invokeLive2d(ctrl, {
      method: 'POST',
      url: '/api/live2d/active',
      headers: AUTH_HEADERS,
      body: { modelId: 'persisted-v5-avatar' },
    });
    assert.equal(actTampered.status, 422);
    assert.equal(actTampered.body.code, 'MODEL_ASSET_MISSING_OR_CORRUPT');
    assert.equal(ctrl.getConfig().activeModelId, 'soulrig-default-v5');

    // 3) 删除落盘资产文件 -> 激活必须被拒 422 MODEL_ASSET_MISSING_OR_CORRUPT
    fs.unlinkSync(assetFile);
    const actMissing = await invokeLive2d(ctrl, {
      method: 'POST',
      url: '/api/live2d/active',
      headers: AUTH_HEADERS,
      body: { modelId: 'persisted-v5-avatar' },
    });
    assert.equal(actMissing.status, 422);
    assert.equal(actMissing.body.code, 'MODEL_ASSET_MISSING_OR_CORRUPT');
    assert.equal(ctrl.getConfig().activeModelId, 'soulrig-default-v5');

    // 4) 冷启动新控制器能从 catalog.json 恢复模型清单，且缺失文件即便注入返回 true 的 verifyModelAsset 也绝不可绕过
    let verifyHookCalledOnMissing = false;
    const coldCtrl = createLive2dPetController({
      dataDir: tmpDir,
      configPath: cfgPath,
      verifyModelAsset: async () => {
        verifyHookCalledOnMissing = true;
        return true;
      },
    });
    try {
      assert.equal(coldCtrl.listModels().models.some((m) => m.id === 'persisted-v5-avatar'), true);
      const coldAct = await invokeLive2d(coldCtrl, {
        method: 'POST',
        url: '/api/live2d/active',
        headers: AUTH_HEADERS,
        body: { modelId: 'persisted-v5-avatar' },
      });
      assert.equal(coldAct.status, 422);
      assert.equal(coldAct.body.code, 'MODEL_ASSET_MISSING_OR_CORRUPT');
      assert.equal(verifyHookCalledOnMissing, false, '物理磁盘/SHA-256 校验失败后绝不可经 verifyModelAsset 短路绕过');

      // 5) 恢复完好文件但篡改 catalog.json 去掉 verifiedBytes（或置 0）-> 仍必拒 422 MODEL_ASSET_MISSING_OR_CORRUPT
      fs.writeFileSync(assetFile, Buffer.from('SOULRIG5_REAL_PERSISTED_PAYLOAD_2026', 'utf8'));
      const parsedCat = JSON.parse(fs.readFileSync(catalogFile, 'utf8'));
      const entry = parsedCat.models.find((m) => m.id === 'persisted-v5-avatar');
      entry.verifiedBytes = 0;
      fs.writeFileSync(catalogFile, JSON.stringify(parsedCat, null, 2), 'utf8');
      const zeroLenCtrl = createLive2dPetController({ dataDir: tmpDir, configPath: cfgPath });
      try {
        const zeroLenAct = await invokeLive2d(zeroLenCtrl, {
          method: 'POST',
          url: '/api/live2d/active',
          headers: AUTH_HEADERS,
          body: { modelId: 'persisted-v5-avatar' },
        });
        assert.equal(zeroLenAct.status, 422);
        assert.equal(zeroLenAct.body.code, 'MODEL_ASSET_MISSING_OR_CORRUPT');
      } finally {
        zeroLenCtrl.dispose();
      }
    } finally {
      coldCtrl.dispose();
    }
  } finally {
    ctrl.dispose();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

// ============================================================================
// 3. P1 #2（R2）：严格 CAS（激活等待期间并发 updateConfig 触发 409 CONFIG_REVISION_CONFLICT）
// ============================================================================

test('Live2D HTTP (R2 P1 #2): 通用 config 禁改活动模型；激活期间并发 updateConfig 触发严格 CAS 409', async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-w10-r2-cas-'));
  const cfgPath = path.join(tmpDir, 'live2d-pet-config.json');

  let releaseActivator = null;
  let holdActivator = true;
  const ctrl = createLive2dPetController({
    dataDir: tmpDir,
    configPath: cfgPath,
    validateActivator: async () => {
      if (holdActivator) {
        await new Promise((resolve) => {
          releaseActivator = resolve;
        });
      }
      return { ok: true };
    },
  });

  try {
    // 1) 通用配置接口禁止修改 activeModelId 或 carrier
    const bypassModel = await invokeLive2d(ctrl, {
      method: 'PUT',
      url: '/api/live2d/config',
      headers: AUTH_HEADERS,
      body: { activeModelId: 'legacy-live2d-sample' },
    });
    assert.equal(bypassModel.status, 400);
    assert.equal(bypassModel.body.code, 'ACTIVE_MODEL_USE_DEDICATED_ENDPOINT');

    const bypassCarrier = await invokeLive2d(ctrl, {
      method: 'PUT',
      url: '/api/live2d/config',
      headers: AUTH_HEADERS,
      body: { carrier: 'legacy_live2d' },
    });
    assert.equal(bypassCarrier.status, 400);
    assert.equal(bypassCarrier.body.code, 'ACTIVE_MODEL_USE_DEDICATED_ENDPOINT');

    // 2) 发起激活 microrig-light-v4（锁定 baseRevision = 1），在异步校验等待期间并发更新 config -> revision = 2
    const activatePromise = invokeLive2d(ctrl, {
      method: 'POST',
      url: '/api/live2d/active',
      headers: AUTH_HEADERS,
      body: { modelId: 'microrig-light-v4' },
    });
    await sleep(15);

    const concurrentCfg = await invokeLive2d(ctrl, {
      method: 'PUT',
      url: '/api/live2d/config',
      headers: AUTH_HEADERS,
      body: { power: { tier: 'eco_15' }, interaction: { bossKey: 'Ctrl+Alt+Z' } },
    });
    assert.equal(concurrentCfg.status, 200);
    assert.equal(concurrentCfg.body.config.revision, 2);

    // 放行激活校验器：严格 CAS 检测到 config.revision (2) !== baseRevision (1) -> 409 CONFIG_REVISION_CONFLICT！
    releaseActivator();
    const casConflict = await activatePromise;
    assert.equal(casConflict.status, 409);
    assert.equal(casConflict.body.code, 'CONFIG_REVISION_CONFLICT');
    assert.equal(casConflict.body.expectedRevision, 1);
    assert.equal(casConflict.body.currentRevision, 2);

    // 并发更新配置与磁盘 100% 保留，未被覆盖
    assert.equal(ctrl.getConfig().activeModelId, 'soulrig-default-v5');
    assert.equal(ctrl.getConfig().power.tier, 'eco_15');
    assert.equal(ctrl.getConfig().interaction.bossKey, 'Ctrl+Alt+Z');
    const onDisk1 = JSON.parse(fs.readFileSync(cfgPath, 'utf8'));
    assert.equal(onDisk1.revision, 2);
    assert.equal(onDisk1.activeModelId, 'soulrig-default-v5');
    assert.equal(onDisk1.power.tier, 'eco_15');

    // 3) 无并发冲突时以最新 revision 激活成功，revision 原子递增至 3
    holdActivator = false;
    const actClean = await invokeLive2d(ctrl, {
      method: 'POST',
      url: '/api/live2d/active',
      headers: AUTH_HEADERS,
      body: { modelId: 'microrig-light-v4', expectedRevision: 2 },
    });
    assert.equal(actClean.status, 200);
    assert.equal(actClean.body.activeModelId, 'microrig-light-v4');
    assert.equal(actClean.body.config.revision, 3);
    assert.equal(actClean.body.config.power.tier, 'eco_15');

    const onDisk2 = JSON.parse(fs.readFileSync(cfgPath, 'utf8'));
    assert.equal(onDisk2.revision, 3);
    assert.equal(onDisk2.activeModelId, 'microrig-light-v4');
  } finally {
    ctrl.dispose();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

// ============================================================================
// 4. P1 #4 & #5（R2）：不回显 assetHandle、跨主体 403 归属核验、finally 唯一清理 AbortController
// ============================================================================

test('Live2D HTTP (R2 P1 #4 & #5): 不回显原始 assetHandle、跨主体查询/取消返回 403、finally 唯一清理', async () => {
  let releaseCancelledExec = null;
  let cleanupCalled = 0;
  let throwRawError = false;

  const ctrl = createLive2dPetController({
    maxConcurrentImports: 1,
    maxJobs: 2,
    maxModels: 5,
    importExecutor: async (_req, { signal }) => {
      if (throwRawError) {
        const leakedUnc = ['\\\\fileserver', 'private', 'secret_token_999'].join('\\');
        throw new Error(`crash at /var/private/internal and ${leakedUnc}`);
      }
      return await new Promise((resolve) => {
        releaseCancelledExec = () => {
          resolve({
            ...makeValidStagedEvidence('SHOULD_NOT_COMMIT', 'should-never-commit-after-cancel'),
            cleanup: () => { cleanupCalled += 1; },
          });
        };
        signal.addEventListener('abort', () => {
          // 保持协程在 abort 后由测试显式放行，验证 cancelImportJob 绝不提前 delete AbortController
        }, { once: true });
      });
    },
  });

  try {
    // 1) 路径句柄校验
    assert.equal(isValidAssetHandle('studio-project-v5:char_01'), true);
    for (const bad of [['C:', 'Users', 'example', 'a.psd'].join('\\'), '/var/tmp/avatar.psd', '\\\\server\\share\\a.psd', '../escape', 'file:///tmp/x.psd']) {
      const r = await invokeLive2d(ctrl, {
        method: 'POST',
        url: '/api/live2d/import',
        headers: AUTH_HEADERS,
        body: { assetHandle: bad },
      });
      assert.equal(r.status, 400);
      assert.equal(r.body.code, 'INVALID_ASSET_HANDLE');
    }

    // 2) 主体 A 提交导入任务：响应绝不包含原始 assetHandle，仅返回 sha256:... assetFingerprint
    const secretHandle = 'opaque-owner-handle-9981';
    const first = await invokeLive2d(ctrl, {
      method: 'POST',
      url: '/api/live2d/import',
      headers: AUTH_HEADERS,
      body: { assetHandle: secretHandle },
    });
    assert.equal(first.status, 202);
    assert.equal('assetHandle' in first.body.job, false, '任务快照绝不允许回显 assetHandle 字段');
    assert.equal(first.text.includes(secretHandle), false, '响应文本绝不能泄露原始 assetHandle');
    assert.match(first.body.job.assetFingerprint, /^sha256:[0-9a-f]{16}$/);

    // 3) 跨主体查询与取消均必须返回 403 JOB_OWNERSHIP_MISMATCH
    const crossGet = await invokeLive2d(ctrl, {
      method: 'GET',
      url: `/api/live2d/import/${first.body.jobId}`,
      headers: OTHER_AUTH_HEADERS,
    });
    assert.equal(crossGet.status, 403);
    assert.equal(crossGet.body.code, 'JOB_OWNERSHIP_MISMATCH');

    const crossCancel = await invokeLive2d(ctrl, {
      method: 'POST',
      url: `/api/live2d/import/${first.body.jobId}/cancel`,
      headers: OTHER_AUTH_HEADERS,
    });
    assert.equal(crossCancel.status, 403);
    assert.equal(crossCancel.body.code, 'JOB_OWNERSHIP_MISMATCH');

    // 4) 同主体查询正常且同样不含 assetHandle
    const ownerGet = await invokeLive2d(ctrl, {
      method: 'GET',
      url: `/api/live2d/import/${first.body.jobId}`,
      headers: AUTH_HEADERS,
    });
    assert.equal(ownerGet.status, 200);
    assert.equal('assetHandle' in ownerGet.body.job, false);
    assert.equal(ownerGet.text.includes(secretHandle), false);

    // 5) 并发上限=1：第二个并发请求被拒 429
    const second = await invokeLive2d(ctrl, {
      method: 'POST',
      url: '/api/live2d/import',
      headers: AUTH_HEADERS,
      body: { assetHandle: 'studio-second' },
    });
    assert.equal(second.status, 429);
    assert.equal(second.body.code, 'TOO_MANY_CONCURRENT_IMPORTS');

    // 6) 主体 A 取消任务：cancelImportJob 只 abort 不提前 delete AbortController，由协程 finally 唯一清理
    const cancelRes = await invokeLive2d(ctrl, {
      method: 'POST',
      url: `/api/live2d/import/${first.body.jobId}/cancel`,
      headers: AUTH_HEADERS,
    });
    assert.equal(cancelRes.status, 200);
    assert.equal(cancelRes.body.cancelled, true);
    assert.equal(ctrl._getInternalStatsForTest().abortControllerCount, 1, '协程退出 finally 前不得提前删除 AbortController');

    // 放行执行器返回暂存结果 -> 二次检查取消态 -> 调用 cleanup、绝不提交模型、并在 finally 唯一删除 AbortController 与计数
    releaseCancelledExec();
    await sleep(30);
    assert.equal(cleanupCalled, 1);
    assert.equal(ctrl.listModels().models.some((m) => m.id === 'should-never-commit-after-cancel'), false);
    assert.equal(ctrl._getInternalStatsForTest().abortControllerCount, 0);
    assert.equal(ctrl._getInternalStatsForTest().activeImportCount, 0);

    // 7) 执行器抛出含敏感路径与密钥文本的异常 -> 仅返回枚举 errorCode，零自由文本泄露
    throwRawError = true;
    const errJob = await invokeLive2d(ctrl, {
      method: 'POST',
      url: '/api/live2d/import',
      headers: AUTH_HEADERS,
      body: { assetHandle: 'studio-crash-test' },
    });
    assert.equal(errJob.status, 202);
    await sleep(25);
    const errPoll = await invokeLive2d(ctrl, {
      method: 'GET',
      url: `/api/live2d/import/${errJob.body.jobId}`,
      headers: AUTH_HEADERS,
    });
    assert.equal(errPoll.status, 200);
    assert.equal(errPoll.body.job.status, 'failed');
    assert.equal(errPoll.body.job.errorCode, IMPORT_ERROR_CODES.FAILED);
    assert.equal(errPoll.text.includes('/var/private'), false);
    assert.equal(errPoll.text.includes('secret_token_999'), false);
    assert.equal(errPoll.text.includes('fileserver'), false);

    // 8) sanitizeLive2dPayload 直接剥离密钥键
    const sanitized = sanitizeLive2dPayload({ ok: true, apiKey: 'mock-stripped-value', nested: { secretToken: 'mock-nested' } });
    assert.equal('apiKey' in sanitized, false);
    assert.equal('secretToken' in sanitized.nested, false);
  } finally {
    ctrl.dispose();
  }
});

// ============================================================================
// 5. 前端设置面板静态卫生守卫（零硬编码色值 / 零 innerHTML / 零 localStorage）
// ============================================================================

test('Live2D Panel: 静态安全与视觉卫生守卫（零硬编码颜色、零 innerHTML、零 localStorage）', () => {
  const panelPath = path.join(REPO_ROOT, 'src', 'web', 'shared', 'live2d-pet-panel.js');
  const rawBuf = fs.readFileSync(panelPath);
  assert.notEqual(rawBuf[0] === 0xef && rawBuf[1] === 0xbb && rawBuf[2] === 0xbf, true, '禁止 UTF-8 BOM');

  const source = rawBuf.toString('utf8');
  assert.equal(/#[0-9a-fA-F]{3,8}\b/.test(source), false, '禁止硬编码十六进制色值');
  assert.equal(/\brgba?\s*\(/i.test(source), false, '禁止硬编码 rgb()/rgba()');
  assert.equal(/\bhsla?\s*\(/i.test(source), false, '禁止硬编码 hsl()/hsla()');
  assert.equal(/\.innerHTML\b|\.outerHTML\b|insertAdjacentHTML\b/.test(source), false, '禁止任何原始 HTML 字符串注入');
  assert.equal(/\blocalStorage\b|\bsessionStorage\b/.test(source), false, '禁止浏览器持久化存储凭据');
});

// ============================================================================
// 6. P2 #9：前端面板防乱序覆盖、alreadyFinished 如实提示与 7 区段完整渲染
// ============================================================================

test('Live2D Panel: 7 区段渲染、pollSeq 防乱序倒退与 alreadyFinished 如实提示', async () => {
  const norm = normalizeLive2dConfig({
    carrier: 'invalid_carrier',
    decomposer: { backend: 'nano_banana_3', strictQaGate: false },
    lipSync: { amplitudeSensitivity: 99, smoothingMs: 2 },
    power: { tier: 'eco_15', idleSleepSec: 1, vramBudgetMb: 9999 },
  });
  assert.equal(norm.carrier, 'soulrig_v5');
  assert.equal(norm.decomposer.strictQaGate, true);
  assert.equal(norm.power.tier, 'eco_15');

  const profile = describePowerProfile({ tier: 'balanced_30', idleSleepSec: 45, vramBudgetMb: 256 });
  assert.equal(profile.activeFps, 30);

  const doc = createFakeDocument();
  const container = doc.createElement('div');
  let resolveSlowPoll = null;

  const apiGet = async (url) => {
    if (url === '/api/live2d/config') return { ok: true, data: { config: normalizeLive2dConfig({}) } };
    if (url === '/api/live2d/models') return { ok: true, data: { models: [] } };
    if (url === '/api/live2d/runtime-status') {
      return { ok: true, data: { ok: true, actualFps: null, estimatedVramMb: null, vramBudgetMb: 256, degradationCodes: [] } };
    }
    if (url === '/api/live2d/import/imp-race-1') {
      return await new Promise((resolve) => {
        resolveSlowPoll = () => resolve({
          ok: true,
          data: { job: { jobId: 'imp-race-1', status: 'running', progress: 40 } },
        });
      });
    }
    return { ok: true, data: {} };
  };

  let cancelMode = 'cancelled';
  const apiPost = async (url) => {
    if (url === '/api/live2d/import') {
      return { ok: true, data: { job: { jobId: 'imp-race-1', status: 'queued', progress: 5 } } };
    }
    if (url === '/api/live2d/import/imp-race-1/cancel') {
      if (cancelMode === 'alreadyFinished') {
        return {
          ok: true,
          data: { cancelled: false, alreadyFinished: true, job: { jobId: 'imp-race-1', status: 'completed', progress: 100 } },
        };
      }
      return {
        ok: true,
        data: { cancelled: true, alreadyFinished: false, job: { jobId: 'imp-race-1', status: 'cancelled', progress: 5 } },
      };
    }
    return { ok: true, data: {} };
  };

  const apiPut = async (_url, body) => ({
    ok: true,
    data: { config: normalizeLive2dConfig({ ...body, revision: 2 }) },
  });

  const panel = mountLive2dPetPanel(container, {
    document: doc,
    apiGet,
    apiPost,
    apiPut,
    autoLoad: false,
  });

  await panel.refresh();
  const renderedIds = container
    .findAll((el) => el.getAttribute('data-section') !== null)
    .map((el) => el.getAttribute('data-section'));
  assert.deepEqual(renderedIds, LIVE2D_PET_SECTIONS.map((s) => s.id));

  await panel.triggerStudioImport('studio-race');
  const slowPollPromise = panel.pollImportJob();
  await panel.cancelImportJob();
  assert.equal(panel.getState().activeImportJob.status, 'cancelled');

  resolveSlowPoll();
  await slowPollPromise;
  assert.equal(panel.getState().activeImportJob.status, 'cancelled', '过时 poll 响应绝不能把已取消状态倒退回 running');

  cancelMode = 'alreadyFinished';
  await panel.triggerStudioImport('studio-finished');
  await panel.cancelImportJob();
  assert.equal(panel.getState().activeImportJob.status, 'completed');
  assert.ok(panel.getState().notice.text.includes('未执行取消'));

  panel.destroy();
});

// ============================================================================
// 7. P2 #7 & #8：Rust pet_hit_mask.rs 结构、先校验后分配与有界常量校验
// ============================================================================

test('Rust pet_hit_mask.rs: 先校验后分配、hit_test_in_rect、正文上限、256 缓存上限与无 BOM', () => {
  const rsPath = path.join(REPO_ROOT, 'native', 'agent-soul-desktop', 'src', 'pet_hit_mask.rs');
  const rawBuf = fs.readFileSync(rsPath);
  assert.notEqual(rawBuf[0] === 0xef && rawBuf[1] === 0xbb && rawBuf[2] === 0xbf, true, '禁止 UTF-8 BOM');

  const src = rawBuf.toString('utf8');
  assert.ok(src.includes('pub const MAX_MASK_DIM: u32 = 4096'));
  assert.ok(src.includes('pub enum HitMaskError'));
  assert.ok(src.includes('pub fn rebuild_from_rgba('));
  assert.ok(src.includes('pub fn hit_test_in_rect('));
  assert.ok(src.includes('pub const MAX_CACHED_TEXTURES: usize = 256'));
  assert.ok(src.includes('pub const MAX_BUBBLE_TEXT_BYTES: usize = 512'));
  assert.ok(src.includes('pub fn pop_next_active('));
  assert.ok(src.includes('#[cfg(test)]'));

  const fnStart = src.indexOf('pub fn rebuild_from_rgba(');
  const fnSlice = src.slice(fnStart, fnStart + 1600);
  const checkIdx = fnSlice.indexOf('rgba.len() != expected_len');
  const allocIdx = fnSlice.indexOf('let mut next_grid = vec!');
  assert.ok(checkIdx > 0 && allocIdx > checkIdx, 'rgba 长度校验必须严格早于任何 Vec 分配');
});
