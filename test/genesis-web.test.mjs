import test from 'node:test';
import assert from 'node:assert/strict';
import { bindGenesisResearch } from '../src/web/shared/echo-v3-observatory.js';

function fixture(initial) {
  const calls = [];
  const fields = {};
  const buttons = {};
  function element(action) {
    return {
      dataset: { action }, value: '', style: {}, focus() {},
      addEventListener(type, fn) { this[type] = fn; },
      set innerHTML(_) { assert.fail('Untrusted data must never be rendered as markup'); },
    };
  }
  for (const action of ['refresh','enable','pause','resume','revoke','confirm','dismiss','use','apply','rollback']) {
    buttons[action] = element(action);
  }
  fields.Enable = buttons.enable;
  const root = {
    querySelector(id) { return fields[id.slice(3)] ??= element(); },
    querySelectorAll() { return Object.values(buttons); },
  };
  const server = { next: initial };
  const refresh = bindGenesisResearch(root, {
    async apiGet(url) {
      assert.equal(url, '/api/echo/genesis/state');
      return { ok: true, state: server.next };
    },
    async apiPost(url, body) {
      assert.equal(url, '/api/echo/genesis/action');
      calls.push(body);
      return { data: server.error ? { ok: false, error: server.error } : { ok: true, state: server.next } };
    },
  });
  return { calls, fields, buttons, refresh, server };
}

const active = { enabled: true, revision: 4, sessionId: 'abc', mode: 'tray',
  summary: '<img src=x onerror=alert(1)>', clue: 'echo vector stale 怎么办' };

test('G2 requires explicit actions, binds each change to the shown session and revision', async () => {
  const { calls, fields, buttons, refresh, server } = fixture({ enabled: false, revision: 0 });
  await refresh();
  await buttons.enable.click();
  assert.equal(calls.length, 0);
  fields.Session.value = ' abc ';
  fields.Mode.value = 'tray';
  server.next = active;
  await buttons.enable.click();
  assert.deepEqual(calls.shift(), { action: 'enable', sessionId: 'abc', mode: 'tray', revision: 0 });
  assert.equal(fields.Summary.textContent, active.summary);
  assert.equal(fields.Session.disabled, true);
  assert.equal(buttons.apply.style.display, 'none');
  await buttons.use.click();
  assert.equal(fields.Query.value, active.clue);
  await buttons.confirm.click();
  assert.equal(calls.length, 0);
  fields.Correction.value = 'ECHO_VECTOR_STALE';
  server.next = { ...active, ready: true, revision: 5 };
  await Promise.all([buttons.confirm.click(), buttons.confirm.click()]);
  assert.deepEqual(calls, [{ action: 'confirm', query: active.clue, correction: 'ECHO_VECTOR_STALE',
    sessionId: 'abc', revision: 4 }]);
  assert.equal(buttons.apply.disabled, false);
  assert.equal(fields.Query.value, '');
  server.next = { ...active, active: true, revision: 6 };
  await buttons.apply.click();
  assert.deepEqual(calls.at(-1), { action: 'apply', sessionId: 'abc', revision: 5 });
  assert.equal(buttons.rollback.disabled, false);
  await buttons.rollback.click();
  assert.deepEqual(calls.at(-1), { action: 'rollback', sessionId: 'abc', revision: 6 });
});

test('G2 clears stale private content on scope change or conflict and can refresh after failure', async () => {
  const { fields, buttons, refresh, server } = fixture(active);
  await refresh();
  fields.Mode.value = 'independent';
  fields.Mode.change();
  assert.equal(fields.Independent.hidden, false);
  await buttons.use.click();
  server.next = { ...active, sessionId: 'other', paused: true, clue: '', summary: '' };
  await refresh();
  assert.equal(fields.Query.value, '');
  assert.equal(fields.Clue.textContent, '');
  assert.equal(fields.Editor.disabled, true);
  assert.equal(buttons.resume.disabled, false);
  server.error = '<stale>';
  await buttons.resume.click();
  assert.match(fields.Status.textContent, /<stale>/);
  assert.equal(fields.Session.value, '');
  assert.equal(fields.Summary.textContent, '');
  assert.equal(buttons.enable.disabled, true);
  assert.equal(buttons.refresh.disabled, false);
  await refresh();
  assert.equal(fields.Session.value, 'other');
});
