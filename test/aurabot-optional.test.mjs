import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { listPayloadFiles, referencedFiles, isAurabotFile } from '../tools/payload-policy.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

test('the import scanner sees multi-line and side-effect imports (otherwise the next test proves nothing)', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-imports-'));
  try {
    fs.mkdirSync(path.join(dir, 'src', 'aurabot'), { recursive: true });
    for (const f of ['a.mjs', 'b.mjs', 'c.mjs']) fs.writeFileSync(path.join(dir, 'src', 'aurabot', f), 'export const x = 1;\n');
    fs.writeFileSync(path.join(dir, 'src', 'x.mjs'), [
      'import {',
      '  x as one,',
      '} from \'./aurabot/a.mjs\';',
      'import \'./aurabot/b.mjs\';',
      'export { x } from "./aurabot/c.mjs";',
      '',
    ].join('\n'));
    const deps = referencedFiles(dir, 'src/x.mjs').sort();
    assert.deepEqual(deps, ['src/aurabot/a.mjs', 'src/aurabot/b.mjs', 'src/aurabot/c.mjs']);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('nothing outside src/aurabot/ statically imports it — the core payload works without the add-on', () => {
  const offenders = [];
  for (const rel of listPayloadFiles(ROOT)) {
    if (isAurabotFile(rel) || !/\.(mjs|cjs|js)$/.test(rel)) continue;
    for (const dep of referencedFiles(ROOT, rel)) {
      if (!isAurabotFile(dep)) continue;
      // 唯一允许的入口：core-entry 里受 existsSync + enabled 保护的动态 import
      if (rel === 'src/core-entry.mjs' && dep === 'src/aurabot/adapter/mount.mjs') continue;
      offenders.push(rel + ' -> ' + dep);
    }
  }
  assert.deepEqual(offenders, []);
});

const core = () => fs.readFileSync(path.join(ROOT, 'src/core-entry.mjs'), 'utf8');
const mount = () => fs.readFileSync(path.join(ROOT, 'src/aurabot/adapter/mount.mjs'), 'utf8');

test('core loads mount.mjs only when Aurabot is enabled AND installed (installed is decided once)', () => {
  const c = core();
  const guardAt = c.indexOf('} else if (!aurabotInstalled) {');
  const enabledAt = c.indexOf('} else if (!aurabotEnabled) {');
  const importAt = c.indexOf("await import('./aurabot/adapter/mount.mjs')");
  assert.ok(enabledAt > 0 && guardAt > enabledAt && importAt > guardAt, 'enabled check → installed check → dynamic import');
  assert.equal((c.match(/fs\.existsSync\(AURABOT_MOUNT\)/g) || []).length, 1, '「装没装」只判断一次');
});

test('the outbox reaches Aurabot only through selectAurabotOutbox (never the raw outbox)', () => {
  assert.match(core(), /mountAurabot\(\{[^}]*\boutbox\b[^}]*egressMode: _egress\.mode/);
  const m = mount();
  assert.ok(m.includes('const aurabotOutbox = selectAurabotOutbox(egressMode, outbox);'));
  const services = m.match(/outbox:\s*([A-Za-z_$][\w$]*)/g) || [];
  assert.ok(services.length >= 2 && services.every((s) => /aurabotOutbox$/.test(s)), services.join(', '));
});

test('a half-mounted Aurabot is really disposed when mounting throws (behaviour, not source text)', async () => {
  // 第二轮复核修：上一版只比对源码文本，于是 `ab.dispose`（根本不存在）这个 bug 照样通过
  const { disposeHalfMounted } = await import('../src/aurabot/adapter/mount.mjs');
  const { createAurabotCtx } = await import('../src/aurabot/adapter/ctx.mjs');
  const ab = createAurabotCtx({ onebotConnect: false, log: () => {}, logLevel: 'error', services: {} });
  let ticks = 0, cleaned = 0;
  ab.ctx.interval(() => { ticks++; }, 5);
  ab.ctx.effect(() => () => { cleaned++; }, 'test');
  assert.equal(ab.view().intervals, 1);
  let controllerDisposed = 0;
  disposeHalfMounted({ ab, sessionController: { dispose() { controllerDisposed++; } } });
  assert.equal(ab.view().intervals, 0, '定时器收掉了');
  assert.equal(cleaned, 1, 'effect 的收尾跑了');
  assert.equal(controllerDisposed, 1);
  const before = ticks;
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(ticks, before, '收尾之后不再 tick');
  const m = mount();
  const at = m.indexOf('return await mountInner();');
  assert.ok(at > 0 && m.indexOf('disposeHalfMounted({ ab, sessionController });', at) > at);
});

test('event wake delivery is blocked for Aurabot only while Aurabot will mount and has not failed', () => {
  const c = core();
  assert.ok(c.includes('const aurabotWillMount = !managedPreflight && aurabotEnabled && aurabotInstalled;'));
  assert.ok(c.indexOf('const aurabotWillMount') < c.indexOf('const eventsIngress = createEventsIngress('), '判据要在事件层建之前');
  assert.ok(c.includes("wakeDeliveryBlockedReason: () => (aurabotWillMount && aurabotState !== 'failed' ? 'QQ社交回复由Aurabot处理；leadRelay的跨会话宪章链独立运行' : ''),"));
  assert.ok(c.includes('onAurabotEvent: aurabotWillMount ?'), '不会有 Aurabot 时不传转发回调（不再把每条入站消息计成转发失败）');
  // 状态先判「没装」：核心包里关掉 Aurabot 不说成「已安装但未启用」
  assert.ok(c.indexOf("!aurabotInstalled ? 'not-installed'") < c.indexOf("!aurabotEnabled ? (config.mode === 'memory'"));
});

test('the wake deliverer accepts a function for the blocked reason and re-evaluates it', async () => {
  const { createWakeDeliverer } = await import('../src/events/deliver.mjs');
  let reason = 'blocked for now';
  const d = createWakeDeliverer({ enabled: () => !reason, disabledReason: () => reason, dispatch: null });
  assert.equal(d.view().disabledReason, 'blocked for now');
  reason = '';
  assert.equal(d.view().enabled, true);
  assert.equal(d.view().disabledReason, '');
});

test('/aurabot explains the real reason (memory mode, mount failure, managed) instead of a dead panel', () => {
  const s = fs.readFileSync(path.join(ROOT, 'src/web/server.mjs'), 'utf8');
  for (const k of ["'not-installed'", "'disabled'", "'memory-mode'", "'managed'", "'failed'", "'loading'"]) assert.ok(s.includes(k + ':'), k);
  const c = core();
  assert.ok(c.includes("aurabotStatus: () => ({ state: aurabotState, error: aurabotError })"));
  assert.ok(c.includes("aurabotState = 'mounted';") && c.includes("aurabotState = 'failed';"));
});

test('/vendor/*.js is served by the core router itself (no Aurabot dependency, no duplicate handler)', () => {
  const s = fs.readFileSync(path.join(ROOT, 'src/web/server.mjs'), 'utf8');
  assert.ok(s.includes("p.startsWith('/vendor/') && p.endsWith('.js') && p.indexOf('..') < 0"));
  assert.equal(fs.existsSync(path.join(ROOT, 'src/web/vendor-static.mjs')), false);
});
