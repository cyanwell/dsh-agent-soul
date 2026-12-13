// test/v4-w8-presence-ui.test.mjs
// AgentSoul v4 Wave 8-B — 灵犀（Presence）Web UI 组件静态安全审计、纯函数与极简 DOM 验真

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import {
  PRESENCE_BRAND_TITLE,
  LEGACY_FALLBACK_LABEL,
  PRESENCE_STATES,
  SIX_LAYERS,
  normalizePresenceStatus,
  summarizeSixLayerHealth,
  formatOutboxState,
  mountPresenceCenter,
} from '../src/web/shared/presence-studio.js';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

// ============================================================================
// 极简纯内存 DOM 桩（零依赖，严格区分 textContent 与子元素节点）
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

  async click() {
    if (this.disabled) return;
    const arr = this.listeners.get('click') || [];
    for (const fn of arr) {
      await fn({ target: this, currentTarget: this, preventDefault() {} });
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
// 1. 静态审计：零硬编码色值、零不安全 HTML 注入、零本地凭据存储、零 BOM、三系主题完备
// ============================================================================

test('1. 静态守卫: presence-studio.js 零硬编码色值、零 innerHTML、零 localStorage、三系主题与降低动效完备', () => {
  const fp = path.join(REPO_ROOT, 'src', 'web', 'shared', 'presence-studio.js');
  const buf = fs.readFileSync(fp);
  assert.equal(
    buf[0] === 0xef && buf[1] === 0xbb && buf[2] === 0xbf,
    false,
    'presence-studio.js 不得包含 UTF-8 BOM',
  );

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

  // 主题变量、三系主题、降低动效、焦点样式与窄屏断点
  for (const token of [
    'var(--text-primary)',
    'var(--text-secondary)',
    'var(--text-muted)',
    'var(--bg-surface)',
    'var(--bg-elevated)',
    'var(--border-subtle)',
    'var(--status-ok)',
    'var(--status-warn)',
    'var(--status-err',
    'var(--layer-echo)',
    'var(--layer-events)',
  ]) {
    assert.ok(src.includes(token), `缺少 CSS 变量令牌: ${token}`);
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
// 2. 纯函数测试：6 态归一化、诚实 Outbox 状态、6 层联动健康条
// ============================================================================

test('2. 纯函数: normalizePresenceStatus 覆盖全部 6 态与陈旧/租约冲突降级', () => {
  assert.deepEqual(PRESENCE_STATES, ['unconfigured', 'offline', 'disabled', 'running', 'stale', 'error']);
  const nowMs = 1_700_000_200_000;

  assert.equal(normalizePresenceStatus({ unconfigured: true }, { nowMs }).state, 'unconfigured');
  assert.equal(normalizePresenceStatus({ enabled: true, online: false }, { nowMs }).state, 'offline');
  assert.equal(normalizePresenceStatus({ enabled: false, online: false }, { nowMs }).state, 'disabled');
  assert.equal(
    normalizePresenceStatus(
      {
        state: 'running',
        enabled: true,
        online: true,
        updatedAt: nowMs - 5_000,
        presenceLease: {
          channelId: 'onebot:snowluma',
          owner: 'core',
          leaseEpoch: 3,
          expiresAtMs: nowMs + 60_000,
          active: true,
        },
      },
      { nowMs },
    ).state,
    'running',
  );

  // 快照陈旧或租约过期时绝不标为 running
  assert.equal(
    normalizePresenceStatus(
      {
        state: 'running',
        enabled: true,
        online: true,
        updatedAt: nowMs - 300_000,
      },
      { nowMs },
    ).state,
    'stale',
  );

  // 双消费者租约冲突强制提升为 error
  assert.equal(
    normalizePresenceStatus(
      {
        state: 'running',
        enabled: true,
        online: true,
        leases: [{ channelId: 'onebot:snowluma', owner: 'conflict', conflict: true, active: true }],
      },
      { nowMs },
    ).state,
    'error',
  );
});

test('3. 纯函数: formatOutboxState 严格区分 queued / sent / unconfirmed / failed 且 queued != delivered', () => {
  const queued = formatOutboxState('queued');
  assert.equal(queued.code, 'queued');
  assert.equal(queued.delivered, false);
  assert.match(queued.label, /未送达/);

  const pending = formatOutboxState('pending');
  assert.equal(pending.code, 'queued');
  assert.equal(pending.delivered, false);

  const sent = formatOutboxState('sent');
  assert.equal(sent.code, 'sent');
  assert.equal(sent.delivered, true);

  const unconfirmed = formatOutboxState('unconfirmed');
  assert.equal(unconfirmed.code, 'unconfirmed');
  assert.equal(unconfirmed.delivered, false);
  assert.equal(unconfirmed.needsReconcile, true);
  assert.match(unconfirmed.label, /禁止自动重试/);

  const failed = formatOutboxState('failed');
  assert.equal(failed.code, 'failed');
  assert.equal(failed.delivered, false);

  // 未知状态按 fail-closed 视作未确认
  const unknown = formatOutboxState('mystery-state');
  assert.equal(unknown.delivered, false);
  assert.equal(unknown.needsReconcile, true);
});

test('4. 纯函数: summarizeSixLayerHealth 输出全部 6 层联动状态', () => {
  assert.equal(SIX_LAYERS.length, 6);
  const summary = summarizeSixLayerHealth({
    state: 'running',
    enabled: true,
    online: true,
    layers: {
      echo: { status: 'ok', label: '只读 track=false', detail: 'ECHO 脱敏就绪' },
      federation: { status: 'ok', label: '2 宿主已配对', detail: '联邦在线' },
    },
  });
  assert.equal(summary.length, 6);
  assert.deepEqual(
    summary.map((x) => x.id),
    ['echo', 'cognitive', 'presence', 'harness', 'federation', 'ui'],
  );
  assert.equal(summary[0].tone, 'ok');
  assert.equal(summary[4].badgeLabel, '2 宿主已配对');
});

// ============================================================================
// 3. Minimal DOM 集成测试：6 态渲染、旧版回退、诚实 Outbox、XSS 转义与 6 层健康条
// ============================================================================

test('5. mountPresenceCenter: 渲染灵犀标题、6 态切换、单租约徽章、诚实 Outbox、Waker/Ask 与 6 层健康条', async () => {
  const doc = createFakeDocument();
  const container = doc.createElement('div');
  doc.body.appendChild(container);
  const nowMs = 1_700_000_500_000;
  const decisions = [];

  const ctrl = mountPresenceCenter(container, {
    document: doc,
    now: () => nowMs,
    apiGet: async (url) => {
      if (url === '/api/presence/status') {
        return {
          ok: true,
          state: 'running',
          enabled: true,
          online: true,
          gateway: 'snowluma',
          updatedAt: nowMs - 2_000,
          leases: [
            {
              channelId: 'onebot:snowluma',
              owner: 'rust_connector',
              leaseEpoch: 9,
              expiresAtMs: nowMs + 45_000,
              active: true,
            },
          ],
          waker: {
            pending: [
              {
                key: 'wk-001',
                title: '紧急任务审批候选',
                from: 'onebot:snowluma',
                stage: 'woken',
                charter: 'unchecked',
                note: '需主人拍板后方可唤醒',
              },
            ],
          },
          ask: {
            pending: [
              {
                id: 'ask-001',
                question: '是否开启夜间静音窗口？',
                from: 'cognitive',
                createdAt: nowMs - 10_000,
              },
            ],
          },
          outbox: {
            items: [
              { id: 'ob-1', chatId: 'group:10001', action: 'send_group_msg', state: 'queued', at: nowMs - 1_000 },
              { id: 'ob-2', chatId: 'private:10002', action: 'send_private_msg', state: 'sent', at: nowMs - 2_000 },
              { id: 'ob-3', chatId: 'group:10001', action: 'send_group_msg', state: 'unconfirmed', at: nowMs - 3_000 },
              { id: 'ob-4', chatId: 'group:10001', action: 'send_poke', state: 'failed', at: nowMs - 4_000 },
            ],
          },
        };
      }
      return { ok: true };
    },
    onWakerDecision: async (payload) => {
      decisions.push(payload);
    },
  });

  await flush();

  // 品牌名与 6 态徽章
  assert.ok(container.textContent.includes(PRESENCE_BRAND_TITLE));
  const stateBadge = container.findOne((n) => n.getAttribute('data-role') === 'presence-state');
  assert.equal(stateBadge.getAttribute('data-state'), 'running');

  // 通道租约所有者徽章
  const leaseBadge = container.findOne((n) => n.getAttribute('data-role') === 'lease-badge');
  assert.equal(leaseBadge.getAttribute('data-lease-owner'), 'rust_connector');
  assert.ok(leaseBadge.textContent.includes('onebot:snowluma'));

  // 6 层联动健康条
  const strip = container.findOne((n) => n.getAttribute('data-role') === 'six-layer-strip');
  const layerCards = strip.findAll((n) => Boolean(n.getAttribute('data-layer')));
  assert.equal(layerCards.length, 6);

  // Outbox 严格区分 queued != delivered
  const queuedItem = container.findOne((n) => n.getAttribute('data-outbox-state') === 'queued' && n.getAttribute('data-role') === 'outbox-item');
  assert.equal(queuedItem.getAttribute('data-delivered'), 'false');
  assert.ok(queuedItem.textContent.includes('已排队（未送达）'));
  assert.ok(!queuedItem.textContent.includes('已送达（回执确认）'));

  const sentItem = container.findOne((n) => n.getAttribute('data-outbox-state') === 'sent' && n.getAttribute('data-role') === 'outbox-item');
  assert.equal(sentItem.getAttribute('data-delivered'), 'true');

  const unconfirmedItem = container.findOne((n) => n.getAttribute('data-outbox-state') === 'unconfirmed' && n.getAttribute('data-role') === 'outbox-item');
  assert.equal(unconfirmedItem.getAttribute('data-delivered'), 'false');
  assert.ok(unconfirmedItem.textContent.includes('禁止自动重试'));

  const failedItem = container.findOne((n) => n.getAttribute('data-outbox-state') === 'failed' && n.getAttribute('data-role') === 'outbox-item');
  assert.equal(failedItem.getAttribute('data-delivered'), 'false');

  // Waker 与 Ask 分开渲染，并验证 Waker 审批按钮回调
  assert.equal(container.findAll((n) => n.getAttribute('data-role') === 'waker-item').length, 1);
  assert.equal(container.findAll((n) => n.getAttribute('data-role') === 'ask-item').length, 1);
  const approveBtn = container.findOne((n) => n.getAttribute('data-action') === 'waker-approve');
  await approveBtn.click();
  await flush();
  assert.deepEqual(decisions, [{ key: 'wk-001', decision: 'approve' }]);

  // 验证 6 态动态切换渲染
  for (const st of PRESENCE_STATES) {
    ctrl.setData({ state: st, enabled: st !== 'disabled', online: st === 'running', updatedAt: nowMs });
    const badge = container.findOne((n) => n.getAttribute('data-role') === 'presence-state');
    assert.equal(badge.getAttribute('data-state'), st);
  }
});

test('6. mountPresenceCenter: 旧版 Core 404 时优雅回退 /api/aurabot 并明确标注旧版 AuraBot 兼容视图', async () => {
  const doc = createFakeDocument();
  const container = doc.createElement('div');
  doc.body.appendChild(container);
  const requestedUrls = [];

  mountPresenceCenter(container, {
    document: doc,
    apiGet: async (url) => {
      requestedUrls.push(url);
      if (url === '/api/presence/status') {
        return { ok: false, status: 404, error: 'Not Found' };
      }
      if (url === '/api/aurabot') {
        return {
          ok: true,
          configExists: true,
          config: { enabled: true, dryRun: true, gateway: 'snowluma' },
          counts: { stickers: 12, personas: 2 },
        };
      }
      if (url === '/api/waker') {
        return { ok: true, views: { act: [] }, counts: { act: 0 } };
      }
      return { ok: false, status: 404 };
    },
  });

  await flush();

  assert.ok(requestedUrls.includes('/api/presence/status'));
  assert.ok(requestedUrls.includes('/api/aurabot'));
  assert.ok(container.textContent.includes(LEGACY_FALLBACK_LABEL));

  const legacyBanner = container.findOne((n) => n.getAttribute('data-role') === 'legacy-banner');
  assert.ok(legacyBanner, '必须渲染旧版兼容提示横幅');

  // 旧版静态快照不得伪造 running 绿灯
  const stateBadge = container.findOne((n) => n.getAttribute('data-role') === 'presence-state');
  assert.notEqual(stateBadge.getAttribute('data-state'), 'running');
});

test('7. mountPresenceCenter: XSS 载荷全量按纯 textContent 安全逃逸，绝不创建脚本或图片节点', async () => {
  const doc = createFakeDocument();
  const container = doc.createElement('div');
  doc.body.appendChild(container);
  const xss = '<img src=x onerror=alert(1)><script>window.__pwn=1</script>';

  mountPresenceCenter(container, {
    document: doc,
    autoLoad: false,
    initialData: null,
  }).setData({
    state: 'error',
    error: `err:${xss}`,
    leases: [{ channelId: `ch:${xss}`, owner: 'core', leaseEpoch: 1, expiresAtMs: Date.now() + 60_000, active: true }],
    waker: { pending: [{ key: 'k1', title: `wk:${xss}`, from: 'test', charter: 'ask', note: xss }] },
    ask: { pending: [{ id: 'a1', question: `ask:${xss}`, context: xss }] },
    outbox: { items: [{ id: 'o1', chatId: `chat:${xss}`, action: 'send_group_msg', state: 'queued', note: xss }] },
  });

  // 绝不允许通过解析产生任何 IMG / SCRIPT / IFRAME DOM 元素
  const dangerous = container.findAll((n) => ['IMG', 'SCRIPT', 'IFRAME', 'SVG'].includes(n.tagName));
  assert.deepEqual(dangerous, [], 'XSS 文本不得被解析为 HTML 元素');

  // 原始文本应完好作为纯文本保留展示
  assert.ok(container.textContent.includes(xss));
});

test('8. P1-14 真实生产 DTO: 正确解析 leases.items (runtime/state/expiresAt)、checkedAt 陈旧降级与诚实六层健康', () => {
  const nowMs = Date.parse('2026-12-13T06:00:00.000Z');

  // 8A. 真实生产 /api/presence/status 响应结构（leases.items + runtime + state + checkedAt）
  const prodFresh = {
    ok: true,
    schema: 'agentsoul.presence.config/v1',
    brand: 'presence',
    state: 'running',
    reason: '通道租约活跃且心跳正常',
    configExists: true,
    configVersion: 2,
    leases: {
      total: 1,
      active: 1,
      stale: 0,
      items: [
        {
          channelId: 'onebot:snowluma',
          state: 'active',
          runtime: 'core_direct_ws',
          instanceId: 'core-inst-1',
          configVersion: 2,
          leaseEpoch: 6,
          lastHeartbeatAt: '2026-12-13T05:59:50.000Z',
          lastHeartbeatAtMs: nowMs - 10_000,
          expiresAt: '2026-12-13T06:00:30.000Z',
          expiresAtMs: nowMs + 30_000,
        },
      ],
    },
    events: { recentCount: 3 },
    outbox: { total: 2, counts: { queued: 1, sent: 1, unconfirmed: 0, failed: 0 } },
    checkedAt: '2026-12-13T05:59:55.000Z',
  };

  const mFresh = normalizePresenceStatus(prodFresh, { nowMs });
  assert.equal(mFresh.state, 'running');
  assert.equal(mFresh.leases.length, 1);
  assert.equal(mFresh.leases[0].runtime, 'core_direct_ws');
  assert.equal(mFresh.leases[0].state, 'active');
  assert.equal(mFresh.leases[0].leaseEpoch, 6);
  assert.equal(mFresh.leases[0].expired, false);

  // 未提供显式 layers.cognitive 时绝不伪造“协同就绪”绿灯
  const sixLayers = summarizeSixLayerHealth(mFresh);
  const cogLayer = sixLayers.find((l) => l.id === 'cognitive');
  assert.notEqual(cogLayer.tone, 'ok', '缺少认知层探针时严禁伪造绿色协同就绪');
  assert.equal(cogLayer.badgeLabel, '未接入观测');

  // 8B. checkedAt 陈旧（超 120s）即使后端宣称 running 也强制降级 stale
  const prodStaleCheckedAt = {
    ...prodFresh,
    checkedAt: '2026-12-13T05:50:00.000Z',
  };
  const mStaleChecked = normalizePresenceStatus(prodStaleCheckedAt, { nowMs });
  assert.equal(mStaleChecked.state, 'stale');
  assert.match(mStaleChecked.reason, /checkedAt/);

  // 8C. 租约 expiresAt 已到期，即使 checkedAt 新鲜且后端宣称 running 也强制降级 stale
  const prodExpiredLease = {
    ...prodFresh,
    leases: {
      total: 1,
      active: 1,
      stale: 0,
      items: [
        {
          channelId: 'onebot:snowluma',
          state: 'active',
          runtime: 'rust_connector',
          leaseEpoch: 7,
          expiresAt: '2026-12-13T05:59:59.000Z',
          expiresAtMs: nowMs - 1_000,
        },
      ],
    },
  };
  const mExpired = normalizePresenceStatus(prodExpiredLease, { nowMs });
  assert.equal(mExpired.state, 'stale');
  assert.equal(mExpired.leases[0].state, 'stale');
  assert.equal(mExpired.leases[0].expired, true);
});

test('9. P1-14 多源刷新: 同步拉取 events/outbox/waker/ask，区分未接入与读取失败并展示部分失败告警横幅', async () => {
  const doc = createFakeDocument();
  const container = doc.createElement('div');
  doc.body.appendChild(container);
  const nowMs = Date.parse('2026-12-13T06:00:00.000Z');
  const called = [];

  mountPresenceCenter(container, {
    document: doc,
    now: () => nowMs,
    apiGet: async (url) => {
      called.push(url);
      if (url === '/api/presence/status') {
        return {
          ok: true,
          state: 'running',
          configExists: true,
          leases: {
            total: 1,
            active: 1,
            stale: 0,
            items: [
              {
                channelId: 'onebot:snowluma',
                state: 'active',
                runtime: 'rust_connector',
                leaseEpoch: 4,
                expiresAtMs: nowMs + 30_000,
              },
            ],
          },
          events: { recentCount: 1 },
          outbox: { total: 0, counts: { queued: 0, sent: 0, unconfirmed: 0, failed: 0 } },
          checkedAt: new Date(nowMs - 2_000).toISOString(),
        };
      }
      if (url === '/api/presence/events') {
        return {
          ok: true,
          total: 1,
          items: [{ eventId: 'ev-100', channelId: 'onebot:snowluma', eventType: 'message', domain: 'social_isolated', receivedAt: nowMs - 1_500 }],
        };
      }
      if (url === '/api/presence/outbox') {
        return { ok: false, status: 500, error: 'outbox store unavailable' };
      }
      if (url === '/api/waker') {
        return { ok: true, views: { act: [] }, counts: { act: 0 } };
      }
      if (url === '/api/questions') {
        return { ok: false, status: 404, error: 'Not Found' };
      }
      return { ok: false, status: 404 };
    },
  });

  await flush();

  // 验证 5 个端点均被拉取（默认 Ask 端点对齐 /api/questions）
  for (const ep of ['/api/presence/status', '/api/presence/events', '/api/presence/outbox', '/api/waker', '/api/questions']) {
    assert.ok(called.includes(ep), `刷新必须拉取 ${ep}`);
  }

  // 部分失败告警横幅必须显示，且指出 outbox 读取失败
  const partialBanner = container.findOne((n) => n.getAttribute('data-role') === 'partial-failure-banner');
  assert.ok(partialBanner, '子接口失败时必须渲染部分失败告警横幅');
  assert.ok(partialBanner.textContent.includes('Outbox'));
  assert.ok(partialBanner.textContent.includes('outbox store unavailable'));

  // Outbox 面板标注 error（绝不伪装为空队列），Ask 面板标注 unmounted（未接入），Events 面板正常渲染事件
  const outboxPanel = container.findOne((n) => n.getAttribute('data-panel') === 'outbox');
  assert.equal(outboxPanel.getAttribute('data-source-state'), 'error');
  assert.ok(outboxPanel.textContent.includes('读取失败'));

  const askPanel = container.findOne((n) => n.getAttribute('data-panel') === 'ask');
  assert.equal(askPanel.getAttribute('data-source-state'), 'unmounted');
  assert.ok(askPanel.textContent.includes('尚未挂载接入'));

  const eventsPanel = container.findOne((n) => n.getAttribute('data-panel') === 'events');
  assert.equal(eventsPanel.getAttribute('data-source-state'), 'ok');
  assert.equal(eventsPanel.findAll((n) => n.getAttribute('data-role') === 'event-item').length, 1);
});
