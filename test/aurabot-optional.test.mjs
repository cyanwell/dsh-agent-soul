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

test('core loads mount.mjs only when Aurabot is enabled AND installed', () => {
  const c = core();
  const guardAt = c.indexOf('} else if (!fs.existsSync(AURABOT_MOUNT)) {');
  const enabledAt = c.indexOf('} else if (!aurabotEnabled) {');
  const importAt = c.indexOf("await import('./aurabot/adapter/mount.mjs')");
  assert.ok(enabledAt > 0 && guardAt > enabledAt && importAt > guardAt, 'enabled check → installed check → dynamic import');
});

test('the outbox reaches Aurabot only through selectAurabotOutbox (never the raw outbox)', () => {
  assert.match(core(), /mountAurabot\(\{[^}]*\boutbox\b[^}]*egressMode: _egress\.mode/);
  const m = mount();
  assert.ok(m.includes('const aurabotOutbox = selectAurabotOutbox(egressMode, outbox);'));
  const services = m.match(/outbox:\s*([A-Za-z_$][\w$]*)/g) || [];
  assert.ok(services.length >= 2 && services.every((s) => /aurabotOutbox$/.test(s)), services.join(', '));
});

test('a half-mounted Aurabot is disposed when mounting throws', () => {
  const m = mount();
  const at = m.indexOf('return await mountInner();');
  const catchAt = m.indexOf('} catch (e) {', at);
  const disposeAt = m.indexOf('x.dispose()', catchAt);
  const rethrowAt = m.indexOf('throw e;', disposeAt);
  assert.ok(at > 0 && catchAt > at && disposeAt > catchAt && rethrowAt > disposeAt);
  assert.ok(/for \(const x of \[ab, sessionController\]\)/.test(m));
});

test('event wake delivery is blocked for Aurabot only when Aurabot will actually mount', () => {
  const c = core();
  assert.ok(c.includes("const aurabotWillMount = !managedPreflight && aurabotEnabled && fs.existsSync(AURABOT_MOUNT);"));
  assert.ok(c.indexOf('const aurabotWillMount') < c.indexOf('const eventsIngress = createEventsIngress('), '判据要在事件层建之前');
  assert.ok(c.includes("wakeDeliveryBlockedReason: aurabotWillMount ? 'QQ社交回复由Aurabot处理；leadRelay的跨会话宪章链独立运行' : '',"));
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
