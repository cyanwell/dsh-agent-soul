// test/v4-w7-host-onboarding-ui.test.mjs
// AgentSoul v4 Wave 7-C — 多宿主自接入 UI 组件、跨宿主协调队列与文档对齐单测

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import {
  PRIMARY_HOST_IDS,
  LEGACY_HOST_IDS,
  ALL_HOST_IDS,
  EVIDENCE_KEYS,
  sanitizeMcpSnippet,
  normalizeHarnessesPayload,
  normalizeCoordinationJob,
  evaluateDecisionGate,
  mountHostOnboardingCenter,
  mountCoordinationQueue,
} from '../src/web/shared/host-onboarding.js';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

// ============================================================================
// 极简纯内存 DOM 桩（零依赖，严格区分 textContent 与子元素节点，用于安全渲染与交互验真）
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
    this.id = '';
    this.className = '';
    this._text = '';
  }

  get firstChild() {
    return this.childNodes[0] || null;
  }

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
    const key = String(name).toLowerCase();
    const strVal = String(value);
    this.attributes.set(key, strVal);
    if (key === 'id') this.id = strVal;
    if (key === 'class') this.className = strVal;
    if (key === 'disabled') this.disabled = true;
    if (key === 'checked') this.checked = true;
  }

  getAttribute(name) {
    const key = String(name).toLowerCase();
    if (key === 'id' && this.id) return this.id;
    if (key === 'class' && this.className) return this.className;
    return this.attributes.has(key) ? this.attributes.get(key) : null;
  }

  appendChild(node) {
    node.parentNode = this;
    this.childNodes.push(node);
    if (node.nodeType === 1) this.children.push(node);
    return node;
  }

  removeChild(node) {
    const idx = this.childNodes.indexOf(node);
    if (idx >= 0) this.childNodes.splice(idx, 1);
    const cidx = this.children.indexOf(node);
    if (cidx >= 0) this.children.splice(cidx, 1);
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

  removeEventListener(type, fn) {
    const arr = this.listeners.get(type);
    if (!arr) return;
    const idx = arr.indexOf(fn);
    if (idx >= 0) arr.splice(idx, 1);
  }

  async click() {
    if (this.disabled) return;
    const arr = this.listeners.get('click') || [];
    for (const fn of arr) {
      await fn({ target: this, currentTarget: this, preventDefault() {} });
    }
  }

  async setChecked(nextChecked) {
    if (this.disabled) return;
    this.checked = Boolean(nextChecked);
    const arr = this.listeners.get('change') || [];
    for (const fn of arr) {
      await fn({ target: this, currentTarget: this });
    }
  }

  walk(fn) {
    for (const ch of this.children) {
      fn(ch);
      ch.walk(fn);
    }
  }

  findAll(predicate) {
    const out = [];
    this.walk((n) => {
      if (predicate(n)) out.push(n);
    });
    return out;
  }

  findOne(predicate) {
    return this.findAll(predicate)[0] || null;
  }
}

function createFakeDocument() {
  const doc = {
    head: null,
    body: null,
    createElement(tag) {
      return new FakeElement(tag, doc);
    },
    createTextNode(text) {
      return new FakeTextNode(text);
    },
    getElementById(id) {
      const roots = [doc.head, doc.body].filter(Boolean);
      for (const r of roots) {
        if (r.id === id) return r;
        const found = r.findOne((n) => n.id === id);
        if (found) return found;
      }
      return null;
    },
  };
  doc.head = new FakeElement('head', doc);
  doc.body = new FakeElement('body', doc);
  return doc;
}

const flush = () => new Promise((r) => setTimeout(r, 15));

// ============================================================================
// 1. 静态审计：零硬编码色值、零不安全 innerHTML、零浏览器凭据存储、零 BOM
// ============================================================================

test('1. 静态守卫: host-onboarding.js 零硬编码色值、零 innerHTML、零 localStorage、三系主题与降低动效完备', () => {
  const fp = path.join(REPO_ROOT, 'src', 'web', 'shared', 'host-onboarding.js');
  const buf = fs.readFileSync(fp);
  assert.equal(buf[0] === 0xef && buf[1] === 0xbb && buf[2] === 0xbf, false, 'host-onboarding.js 不得包含 UTF-8 BOM');

  const src = buf.toString('utf8');
  const hexColorRe = /#(?:[0-9a-fA-F]{3,4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})\b/g;
  const funcColorRe = /\b(?:rgba?|hsla?)\s*\(/gi;

  assert.deepEqual(src.match(hexColorRe) || [], [], '发现硬编码十六进制色值');
  assert.deepEqual(src.match(funcColorRe) || [], [], '发现硬编码 rgb/rgba/hsl/hsla 色值');

  // 零不安全 HTML 注入 API
  assert.equal(/\binnerHTML\b/.test(src), false, '禁止使用 innerHTML');
  assert.equal(/\bouterHTML\b/.test(src), false, '禁止使用 outerHTML');
  assert.equal(/\binsertAdjacentHTML\b/.test(src), false, '禁止使用 insertAdjacentHTML');
  assert.equal(/\bdocument\.write\b/.test(src), false, '禁止使用 document.write');

  // 零浏览器凭据本地存储
  assert.equal(/\blocalStorage\b/.test(src), false, '禁止使用 localStorage');
  assert.equal(/\bsessionStorage\b/.test(src), false, '禁止使用 sessionStorage');

  // 主题令牌、三系主题、窄屏、键盘焦点与降低动效
  for (const token of [
    'var(--text-primary)',
    'var(--text-secondary)',
    'var(--text-muted)',
    'var(--bg-surface)',
    'var(--bg-elevated)',
    'var(--border-subtle)',
    'var(--accent',
    'var(--status-ok)',
    'var(--status-warn)',
    'var(--status-err',
  ]) {
    assert.ok(src.includes(token), `缺少主题 CSS 变量令牌: ${token}`);
  }
  assert.match(src, /\[data-surface-style="paper"\]/, '需适配 Porcelain 纸质主题');
  assert.match(src, /\[data-surface-style="liquid-glass"\]/, '需适配 Liquid Glass 主题');
  assert.match(src, /\[data-theme\^="p3r-"\]/, '需适配 P3R 主题');
  assert.match(src, /prefers-reduced-motion:\s*reduce/, '需支持 prefers-reduced-motion');
  assert.match(src, /\[data-motion="reduced"\]/, '需支持 data-motion="reduced"');
  assert.match(src, /\[data-motion="zen"\]/, '需支持 data-motion="zen"');
  assert.match(src, /:focus-visible/, '需支持键盘焦点样式');
  assert.match(src, /@media \(max-width:/, '需支持窄屏响应式断点');
});

// ============================================================================
// 2. 多宿主接入中心：7 宿主分组、4 态渲染、旧 Core 回退、实例证据抽屉、4 动作闭环
// ============================================================================

test('2. mountHostOnboardingCenter: 渲染 5 主平台 + 2 兼容宿主、四态与实例证据抽屉', async () => {
  assert.deepEqual(PRIMARY_HOST_IDS, ['codex', 'claude-code', 'antigravity', 'opencode', 'generic-mcp']);
  assert.deepEqual(LEGACY_HOST_IDS, ['dsh', 'zcode']);
  assert.equal(ALL_HOST_IDS.length, 7);
  assert.equal(EVIDENCE_KEYS.length, 8);

  const doc = createFakeDocument();
  const container = doc.createElement('div');
  doc.body.appendChild(container);

  const v2Payload = {
    apiVersion: 2,
    coreInstanceId: 'core-local-01',
    primary: [
      {
        platformId: 'codex',
        linkState: 'full_linked',
        verifiedCapabilities: {
          mcp: true,
          control: true,
          echo: true,
          pairing: true,
          isolatedDraft: true,
          scopedExecute: true,
          targetedCancel: true,
          receiptVerified: true,
        },
        instances: [
          {
            hostInstanceId: 'codex-desktop-inst-1',
            protocolVersion: '2025-03-26',
            connectionEpoch: 7,
            linkState: 'full_linked',
            updatedAt: '2026-12-13T03:00:00Z',
            verifiedCapabilities: {
              mcp: true,
              control: true,
              echo: true,
              pairing: true,
              isolatedDraft: true,
              scopedExecute: true,
              targetedCancel: true,
              receiptVerified: true,
            },
            reasonCodes: [],
          },
        ],
        pairing: {
          status: 'active',
          keyId: 'key-codex-01',
          fingerprint: 'ed25519:ab12cd34ef56',
          expiresAt: '2027-01-01T00:00:00Z',
        },
        mcpConfig: {
          format: 'toml',
          targetFile: 'config.toml',
          snippet: 'url = "http://127.0.0.1:7310/mcp"\nX-Soul-Token = "${AGENT_SOUL_TOKEN}"',
        },
      },
      {
        platformId: 'claude-code',
        linkState: 'mcp_only',
        verifiedCapabilities: { mcp: true, control: false, echo: false, pairing: false },
        instances: [
          {
            hostInstanceId: 'claude-cli-inst-2',
            protocolVersion: '2025-03-26',
            connectionEpoch: 2,
            linkState: 'mcp_only',
            updatedAt: '2026-12-13T03:10:00Z',
            verifiedCapabilities: { mcp: true, control: false, echo: false, pairing: false },
            reasonCodes: ['CONTROL_BRIDGE_NOT_CONNECTED', 'PAIRING_REQUIRED'],
          },
        ],
        reasonCodes: ['CONTROL_BRIDGE_NOT_CONNECTED'],
      },
      {
        platformId: 'antigravity',
        linkState: 'installed_unlinked',
        reasonCodes: ['MCP_PROBE_NOT_RUN'],
      },
      {
        platformId: 'opencode',
        linkState: 'not_installed',
        reasonCodes: ['BINARY_NOT_FOUND'],
      },
      {
        platformId: 'generic-mcp',
        linkState: 'not_installed',
        reasonCodes: ['CLIENT_NOT_REGISTERED'],
      },
    ],
    legacy: [
      { platformId: 'dsh', linkState: 'installed_unlinked', reasonCodes: ['LEGACY_BRIDGE_ONLY'] },
      { platformId: 'zcode', linkState: 'not_installed', reasonCodes: ['NOT_DETECTED'] },
    ],
  };

  const ctrl = mountHostOnboardingCenter(container, {
    document: doc,
    apiGet: async (url) => {
      assert.equal(url, '/api/harnesses?apiVersion=2');
      return v2Payload;
    },
    apiPost: async () => ({ ok: true }),
  });
  await flush();

  const primaryCards = container.findAll((n) => n.getAttribute('data-host-group') === 'primary');
  const legacyCards = container.findAll((n) => n.getAttribute('data-host-group') === 'legacy');
  assert.equal(primaryCards.length, 5, '应渲染 5 个主平台宿主卡片');
  assert.equal(legacyCards.length, 2, '应渲染 2 个兼容旧宿主卡片');

  // 校验四态标签与 Generic MCP 未登记文案
  const codexBadge = container.findOne((n) => n.getAttribute('data-host-id') === 'codex')
    .findOne((n) => n.getAttribute('data-link-state') === 'full_linked');
  assert.match(codexBadge.textContent, /全链路已接入/);

  const claudeBadge = container.findOne((n) => n.getAttribute('data-host-id') === 'claude-code')
    .findOne((n) => n.getAttribute('data-link-state') === 'mcp_only');
  assert.match(claudeBadge.textContent, /仅 MCP 已验真/);

  const agyBadge = container.findOne((n) => n.getAttribute('data-host-id') === 'antigravity')
    .findOne((n) => n.getAttribute('data-link-state') === 'installed_unlinked');
  assert.match(agyBadge.textContent, /已安装待接入/);

  const genericBadge = container.findOne((n) => n.getAttribute('data-host-id') === 'generic-mcp')
    .findOne((n) => n.getAttribute('data-link-state') === 'not_installed');
  assert.match(genericBadge.textContent, /尚未登记客户端/);

  // 每卡必须具备全部 4 个主动作按钮
  for (const pid of ALL_HOST_IDS) {
    const card = container.findOne((n) => n.tagName === 'ARTICLE' && n.getAttribute('data-host-id') === pid);
    assert.ok(card, `缺少宿主卡片: ${pid}`);
    assert.ok(card.findOne((n) => n.getAttribute('data-action') === 'onboarding-prompt'), `${pid} 缺少自接入提示词按钮`);
    assert.ok(card.findOne((n) => n.getAttribute('data-action') === 'copy-mcp'), `${pid} 缺少复制 MCP 配置按钮`);
    assert.ok(card.findOne((n) => n.getAttribute('data-action') === 'pairing'), `${pid} 缺少配对密钥/状态按钮`);
    assert.ok(card.findOne((n) => n.getAttribute('data-action') === 'verify-loop'), `${pid} 缺少实测闭环验收按钮`);
  }

  // 展开 Claude Code 实例证据抽屉，校验 instanceId / protocolVersion / 8 项证据 / reasonCodes
  const claudeToggle = container.findOne(
    (n) => n.getAttribute('data-action') === 'toggle-evidence' && n.getAttribute('data-host-id') === 'claude-code',
  );
  await claudeToggle.click();
  const drawer = container.findOne((n) => n.getAttribute('data-drawer') === 'evidence');
  assert.ok(drawer, '点击展开后应渲染实例证据抽屉');
  assert.match(drawer.textContent, /claude-cli-inst-2/);
  assert.match(drawer.textContent, /2025-03-26/);
  assert.match(drawer.textContent, /CONTROL_BRIDGE_NOT_CONNECTED/);
  assert.match(drawer.textContent, /PAIRING_REQUIRED/);
  assert.match(drawer.textContent, /receipt\.txt 9B/);

  ctrl.destroy();
});

test('3. 旧版 Core 回退守卫: 缺少 apiVersion=2 时严格显示「旧版状态，待验真」，绝不把 connected=true 变成全链路绿灯', async () => {
  const legacyRaw = {
    harnesses: [
      { id: 'dsh', name: 'DSH Desktop', installed: true, connected: true },
      { id: 'codex', name: 'Codex', installed: true, connected: true },
    ],
  };

  const normalized = normalizeHarnessesPayload(legacyRaw);
  assert.equal(normalized.isLegacyCore, true);
  assert.equal(normalized.counts.full_linked, 0, '旧版回退下 full_linked 必须为 0');
  assert.equal(normalized.counts.legacy_unverified, 7);

  const doc = createFakeDocument();
  const container = doc.createElement('div');
  doc.body.appendChild(container);

  const ctrl = mountHostOnboardingCenter(container, {
    document: doc,
    apiGet: async () => legacyRaw,
  });
  await flush();

  const banner = container.findOne((n) => n.getAttribute('data-legacy-fallback') === 'true');
  assert.ok(banner, '旧版 Core 回退时必须展示醒目警示横幅');
  assert.match(banner.textContent, /旧版状态，待验真/);

  const okBadges = container.findAll((n) => n.getAttribute('data-link-state') === 'full_linked');
  assert.equal(okBadges.length, 0, '严禁将旧 connected=true 升级为 full_linked');

  const codexCard = container.findOne((n) => n.tagName === 'ARTICLE' && n.getAttribute('data-host-id') === 'codex');
  assert.equal(codexCard.getAttribute('data-link-state'), 'legacy_unverified');
  assert.match(codexCard.textContent, /旧版状态，待验真/);

  ctrl.destroy();
});

test('4. 宿主卡四项动作交互: 自接入提示词预览、MCP 零明文令牌脱敏、配对操作与 receipt.txt 9 字节闭环轮询', async () => {
  // 校验明文令牌清洗守卫
  const leaked = 'X-Soul-Token: raw-literal-secret-99887766';
  const cleaned = sanitizeMcpSnippet(leaked);
  assert.equal(cleaned.includes('raw-literal-secret-99887766'), false, '明文令牌必须被脱敏');
  assert.match(cleaned, /<credential-ref:env:AGENT_SOUL_TOKEN>/);

  const safeRef = 'X-Soul-Token: env:AGENT_SOUL_TOKEN';
  assert.equal(sanitizeMcpSnippet(safeRef), safeRef, '合法凭据引用应原样保留');

  const doc = createFakeDocument();
  const container = doc.createElement('div');
  doc.body.appendChild(container);

  const copied = [];
  const postLog = [];
  let verifyPollCount = 0;

  const ctrl = mountHostOnboardingCenter(container, {
    document: doc,
    pollIntervalMs: 100,
    copyText: async (text) => {
      copied.push(text);
      return true;
    },
    apiGet: async (url) => {
      if (url === '/api/harnesses?apiVersion=2') {
        return {
          apiVersion: 2,
          primary: [
            {
              platformId: 'codex',
              linkState: 'mcp_only',
              pairing: { status: 'unpaired', keyId: '—', fingerprint: '—' },
              mcpConfig: {
                format: 'toml',
                targetFile: 'config.toml',
                snippet: 'X-Soul-Token = "env:AGENT_SOUL_TOKEN"',
              },
            },
          ],
          legacy: [],
        };
      }
      if (url === '/api/harnesses/codex/onboarding-prompt') {
        return {
          ok: true,
          promptVersion: 'w7-prompt-1',
          bundleVersion: '2026.12',
          endpoint: 'http://127.0.0.1:7310/mcp',
          credentialMode: 'header-helper',
          markdown: '# 让 Codex 接入 AgentSoul\n1. 探测版本\n2. 仅使用凭据引用',
        };
      }
      if (url === '/api/harnesses/codex/verify-loop/ver-001') {
        verifyPollCount += 1;
        if (verifyPollCount === 1) {
          return {
            ok: true,
            verificationId: 'ver-001',
            status: 'running',
            stages: [{ name: 'mcp_probe', status: 'passed', at: '2026-12-13T03:20:00Z' }],
          };
        }
        return {
          ok: true,
          verificationId: 'ver-001',
          status: 'passed',
          stages: [
            { name: 'mcp_probe', status: 'passed', at: '2026-12-13T03:20:00Z' },
            { name: 'receipt_verify', status: 'passed', at: '2026-12-13T03:20:02Z', detail: '9 bytes exact BRIDGE_OK' },
          ],
          receipt: {
            exactContent: 'BRIDGE_OK',
            byteLength: 9,
            hasBom: false,
            hasNewline: false,
            fileSha256: 'e3b0c44298fc1c14',
            approvalId: 'apr-001',
            runId: 'run-001',
            revisionHash: 'rev-hash-full-001',
          },
        };
      }
      return { ok: true };
    },
    apiPost: async (url, body) => {
      postLog.push({ url, body });
      if (url === '/api/harnesses/codex/pair') {
        return {
          ok: true,
          pairing: {
            status: body.action === 'revoke' ? 'revoked' : 'active',
            keyId: 'key-ed-99',
            fingerprint: 'ed25519:112233445566',
          },
        };
      }
      if (url === '/api/harnesses/codex/verify-loop') {
        return { ok: true, verificationId: 'ver-001', status: 'accepted' };
      }
      return { ok: true };
    },
  });
  await flush();

  // 1) 复制 AI 自动接入提示词
  const promptBtn = container.findOne(
    (n) => n.getAttribute('data-action') === 'onboarding-prompt' && n.getAttribute('data-host-id') === 'codex',
  );
  await promptBtn.click();
  await flush();
  const promptPre = container.findOne((n) => n.getAttribute('data-preview') === 'prompt-markdown');
  assert.ok(promptPre, '应展示提示词预览');
  assert.match(promptPre.textContent, /让 Codex 接入 AgentSoul/);
  const copyPromptBtn = container.findOne((n) => n.getAttribute('data-action') === 'copy-prompt-markdown');
  await copyPromptBtn.click();
  assert.ok(copied.some((c) => c.includes('让 Codex 接入 AgentSoul')));

  // 2) 配对密钥 / 状态（仅公钥指纹，不含私钥，可调用 begin / confirm / rotate / revoke）
  const pairBtn = container.findOne(
    (n) => n.getAttribute('data-action') === 'pairing' && n.getAttribute('data-host-id') === 'codex',
  );
  await pairBtn.click();
  const pairPanel = container.findOne((n) => n.getAttribute('data-panel') === 'pairing');
  assert.ok(pairPanel, '应展开配对面板');
  assert.match(pairPanel.textContent, /永不回传或展示/);
  for (const act of ['begin', 'confirm', 'rotate', 'revoke']) {
    assert.ok(pairPanel.findOne((n) => n.getAttribute('data-pair-action') === act), `缺少配对操作按钮 ${act}`);
  }
  await pairPanel.findOne((n) => n.getAttribute('data-pair-action') === 'begin').click();
  await flush();
  assert.ok(postLog.some((p) => p.url === '/api/harnesses/codex/pair' && p.body.action === 'begin'));

  // 3) 实测闭环验收（POST -> 轮询 GET -> 展示 receipt.txt 9B 证据）
  const verifyBtn = container.findOne(
    (n) => n.getAttribute('data-action') === 'verify-loop' && n.getAttribute('data-host-id') === 'codex',
  );
  await verifyBtn.click();
  await new Promise((r) => setTimeout(r, 150));
  const verifyPanel = container.findOne((n) => n.getAttribute('data-panel') === 'verify');
  assert.ok(verifyPanel, '应展示实测闭环验收面板');
  assert.match(verifyPanel.textContent, /BRIDGE_OK/);
  assert.match(verifyPanel.textContent, /9 字节精确验真通过/);
  assert.match(verifyPanel.textContent, /apr-001 \/ run-001/);

  ctrl.destroy();
});

// ============================================================================
// 3. 跨宿主协调队列：XSS 纯文本免疫、修订漂移锁定 Approve、紧急暂停区分作业状态
// ============================================================================

test('5. mountCoordinationQueue: 纯文本草稿防 HTML 注入、revisionHash 漂移锁定签署、紧急暂停切换', async () => {
  const doc = createFakeDocument();
  const container = doc.createElement('div');
  doc.body.appendChild(container);

  let currentRevision = 'sha256-rev-v1-aaaa1111bbbb2222';
  let paused = false;
  const postCalls = [];
  const maliciousDraft = '<script>window.__xss=1</script><img src=x onerror="alert(1)">\n仅创建 receipt.txt';

  const makeJobsPayload = () => ({
    ok: true,
    paused,
    jobs: [
      {
        jobId: 'job-001',
        title: '创建 receipt.txt 验收作业',
        status: 'awaiting_origin',
        originInstanceId: 'native-local-1',
        targetInstanceId: 'codex-desktop-1',
        workspaceAlias: 'verify-sandbox-01',
        operations: ['create_file'],
        scope: { paths: ['receipt.txt'], maxWriteBytes: 16, timeoutSec: 30 },
        revisionHash: currentRevision,
        ref: currentRevision.slice(0, 16),
        approvalId: 'apr-job-001',
        expiresAt: new Date(Date.now() + 3600 * 1000).toISOString(),
        isLocalOrigin: true,
        redactedDraft: maliciousDraft,
        auditTimeline: [
          { at: '2026-12-13T03:00:00Z', event: 'draft_ready', actor: 'codex-desktop-1', auditId: 'aud-1' },
        ],
      },
      {
        jobId: 'job-002',
        title: '其他源宿主待审作业',
        status: 'awaiting_origin',
        originInstanceId: 'claude-remote-2',
        targetInstanceId: 'codex-desktop-1',
        workspaceAlias: 'repo-b',
        operations: ['edit_file'],
        scope: { paths: ['README.md'] },
        revisionHash: 'sha256-rev-other-9999',
        isLocalOrigin: false,
        redactedDraft: '只读预览草稿',
      },
      {
        jobId: 'job-003',
        title: '排队中的作业',
        status: 'execution_queued',
        originInstanceId: 'native-local-1',
        targetInstanceId: 'codex-desktop-1',
        workspaceAlias: 'repo-c',
        operations: ['create_file'],
        scope: { paths: ['out.txt'] },
        revisionHash: 'sha256-rev-q3',
      },
      {
        jobId: 'job-004',
        title: '已中断待对账作业',
        status: 'interrupted',
        originInstanceId: 'native-local-1',
        targetInstanceId: 'codex-desktop-1',
        workspaceAlias: 'repo-d',
        operations: ['create_file'],
        scope: { paths: ['out.txt'] },
        revisionHash: 'sha256-rev-i4',
      },
    ],
  });

  const ctrl = mountCoordinationQueue(container, {
    document: doc,
    currentOriginInstanceId: 'native-local-1',
    apiGet: async (url) => {
      assert.equal(url, '/api/federation/jobs');
      return makeJobsPayload();
    },
    apiPost: async (url, body) => {
      postCalls.push({ url, body });
      if (url === '/api/federation/coordination/pause') {
        paused = Boolean(body.paused);
        return { ok: true, paused };
      }
      return { ok: true, auditId: 'aud-decision-1' };
    },
  });
  await flush();

  // 1) 草稿纯文本安全校验：绝不产生 <script> 或 <img> 子节点
  const draftPre = container.findOne((n) => n.getAttribute('data-field') === 'draft-text');
  assert.ok(draftPre, '应渲染脱敏草稿预览');
  assert.equal(draftPre.textContent, maliciousDraft);
  assert.equal(container.findAll((n) => n.tagName === 'SCRIPT').length, 0, '草稿绝不可注入 script 标签');
  assert.equal(container.findAll((n) => n.tagName === 'IMG').length, 0, '草稿绝不可注入 img 标签');

  // 2) 未勾选本地确认前，Approve / Reject 禁用
  let approveBtn = container.findOne((n) => n.getAttribute('data-action') === 'approve');
  let rejectBtn = container.findOne((n) => n.getAttribute('data-action') === 'reject');
  assert.equal(approveBtn.disabled, true, '未确认本地审阅前 Approve 必须禁用');
  assert.equal(rejectBtn.disabled, true, '未确认本地审阅前 Reject 必须禁用');

  // 勾选本地确认后启用
  const checkbox = container.findOne((n) => n.getAttribute('data-action') === 'confirm-review');
  await checkbox.setChecked(true);
  approveBtn = container.findOne((n) => n.getAttribute('data-action') === 'approve');
  rejectBtn = container.findOne((n) => n.getAttribute('data-action') === 'reject');
  assert.equal(approveBtn.disabled, false, '匹配来源且勾选确认后 Approve 应启用');
  assert.equal(rejectBtn.disabled, false, '匹配来源且勾选确认后 Reject 应启用');

  // 3) 审阅期间 revisionHash 发生漂移 -> 自动禁用 Approve/Reject 并提示重新审阅
  currentRevision = 'sha256-rev-v2-cccc3333dddd4444';
  await ctrl.refresh();
  approveBtn = container.findOne((n) => n.getAttribute('data-action') === 'approve');
  rejectBtn = container.findOne((n) => n.getAttribute('data-action') === 'reject');
  const driftBanner = container.findOne((n) => n.getAttribute('data-revision-drift') === 'true');
  assert.ok(driftBanner, 'revisionHash 漂移时必须出现警示横幅');
  assert.equal(approveBtn.disabled, true, 'revisionHash 漂移后 Approve 必须自动锁定');
  assert.equal(rejectBtn.disabled, true, 'revisionHash 漂移后 Reject 必须自动锁定');

  // 点击「重新审阅此版本」并重新勾选确认 -> 解除漂移锁定
  const ackBtn = container.findOne((n) => n.getAttribute('data-action') === 'ack-revision');
  await ackBtn.click();
  await container.findOne((n) => n.getAttribute('data-action') === 'confirm-review').setChecked(true);
  assert.equal(container.findOne((n) => n.getAttribute('data-action') === 'approve').disabled, false);

  // 4) 紧急暂停开关始终可见，区分 queued / interrupted / awaiting_origin，并阻止批准执行
  const pauseBtn = container.findOne((n) => n.getAttribute('data-action') === 'toggle-pause');
  assert.ok(pauseBtn, '紧急暂停按钮必须始终可见');
  await pauseBtn.click();
  await flush();
  assert.ok(postCalls.some((c) => c.url === '/api/federation/coordination/pause' && c.body.paused === true));
  assert.equal(ctrl.getState().paused, true);
  assert.match(container.textContent, /已排队 1/);
  assert.match(container.textContent, /已中断 1/);
  assert.match(container.textContent, /待源宿主确认 2/);
  assert.equal(
    container.findOne((n) => n.getAttribute('data-action') === 'approve').disabled,
    true,
    '紧急暂停期间 Approve 必须禁用',
  );

  // 5) 非本源宿主作业（job-002）始终禁用 Approve/Reject
  const gateOther = evaluateDecisionGate(
    normalizeCoordinationJob(makeJobsPayload().jobs[1]),
    { reviewedRevisionHash: 'sha256-rev-other-9999', confirmed: true },
    { currentOriginInstanceId: 'native-local-1', paused: false },
  );
  assert.equal(gateOther.canApprove, false);
  assert.equal(gateOther.canReject, false);

  ctrl.destroy();
});

// ============================================================================
// 4. 文档对齐审计：三份文档覆盖 5 主平台、四态、9 字节验收，零明文令牌复制指引、零本地私密路径
// ============================================================================

test('6. 文档对齐审计: 三份接入与控制协议文档符合 Wave 7 规范且零明文令牌复制/本地路径泄露', () => {
  const docPaths = [
    'docs/接入-各个harness.md',
    'docs/新用户接入.md',
    'docs/控制通道协议.md',
  ];

  const contents = new Map();
  for (const rel of docPaths) {
    const full = path.join(REPO_ROOT, rel);
    assert.ok(fs.existsSync(full), `缺失文档: ${rel}`);
    const buf = fs.readFileSync(full);
    assert.equal(buf[0] === 0xef && buf[1] === 0xbb && buf[2] === 0xbf, false, `${rel} 不得包含 UTF-8 BOM`);
    const text = buf.toString('utf8');
    contents.set(rel, text);

    // 零本地绝对用户路径与零明文密钥字面量
    assert.doesNotMatch(text, /[A-Za-z]:\\Users\\[^\\\s]+/i, `${rel} 不得包含 Windows 用户绝对路径`);
    assert.doesNotMatch(text, /[A-Za-z]:\\AI\\/i, `${rel} 不得包含本地工作区绝对路径`);
    assert.doesNotMatch(text, /\bsk-[A-Za-z0-9_-]{20,}/, `${rel} 不得包含真实 API Key`);

    // 覆盖 5 主平台、receipt.txt 9 字节验收与回滚
    for (const host of ['Codex', 'Claude Code', 'Antigravity', 'OpenCode', 'Generic MCP']) {
      assert.ok(text.includes(host), `${rel} 应包含主平台宿主 ${host}`);
    }
    assert.ok(text.includes('receipt.txt'), `${rel} 应说明 receipt.txt 闭环验收`);
    assert.ok(text.includes('BRIDGE_OK'), `${rel} 应说明 9 字节 BRIDGE_OK 验真`);
    assert.ok(text.includes('回滚'), `${rel} 应包含回滚步骤`);
    assert.ok(text.includes('Ed25519'), `${rel} 应包含 Ed25519 配对/验签说明`);
  }

  // 检查四态模型与零明文令牌原则
  const harnessDoc = contents.get('docs/接入-各个harness.md');
  assert.ok(harnessDoc.includes('not_installed'));
  assert.ok(harnessDoc.includes('installed_unlinked'));
  assert.ok(harnessDoc.includes('mcp_only'));
  assert.ok(harnessDoc.includes('full_linked'));
  assert.ok(harnessDoc.includes('旧版状态，待验真'));
  assert.ok(harnessDoc.includes('严禁'));
  assert.doesNotMatch(harnessDoc, /复制.*token\.txt|读取.*token\.txt.*贴/, '不得指导用户复制明文令牌');

  const newUserDoc = contents.get('docs/新用户接入.md');
  assert.ok(newUserDoc.includes('让你的 Agent 接入 AgentSoul'));
  assert.ok(newUserDoc.includes('严禁复制明文令牌'));
  assert.doesNotMatch(newUserDoc, /"apiKey"\s*:\s*"sk-/, '新用户接入文档不得指导写明文 sk- apiKey');

  const controlDoc = contents.get('docs/控制通道协议.md');
  assert.ok(controlDoc.includes('RFC 8785'));
  assert.ok(controlDoc.includes('revisionHash'));
  assert.ok(controlDoc.includes('stampedBy'));
  assert.doesNotMatch(controlDoc, /\|\s*Codex\s*\|\s*待做/, '控制通道协议文档应更新 Codex 旧待做行');
  assert.doesNotMatch(controlDoc, /\|\s*Claude Code\s*\|\s*待做/, '控制通道协议文档应更新 Claude Code 旧待做行');
});
