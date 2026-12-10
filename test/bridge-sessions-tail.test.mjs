import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readAllSessionViaBridge, readSessionViaBridge } from '../src/adapters/bridge-sessions.mjs';

test('readSessionViaBridge preserves host tail completeness metadata', async () => {
  let received;
  const control = {
    whoHas: (cap) => [{ id: 'dsh-1', host: 'dsh', caps: { has: (name) => name === cap } }],
    exec: async (hostId, cap, action, args) => {
      received = { hostId, cap, action, args };
      return { ok: true, sessionId: args.sessionId, frames: [], count: 0, total: 9000, nextFromSeq: null, badLines: 0, truncated: true, tailBytesUsed: 4 * 1024 * 1024, tailFrames: 8000, fromEnd: true };
    },
  };
  const receipt = await readSessionViaBridge(control, 'session-9', { limit: 8000, tailFrames: 8000 });
  assert.deepEqual(received, { hostId: 'dsh-1', cap: 'sessions', action: 'read', args: { sessionId: 'session-9', limit: 8000, tailFrames: 8000 } });
  assert.equal(receipt.fromEnd, true);
  assert.equal(receipt.truncated, true);
  assert.equal(receipt.total, 9000);
  assert.equal(receipt.tailBytesUsed, 4 * 1024 * 1024);
});

test('readAllSessionViaBridge validates the complete host tail receipt before normalization', async () => {
  const valid = { ok: true, sessionId: 'session-9', frames: [{ seq: 1 }], count: 1, total: 1, nextFromSeq: null, badLines: 0, truncated: false, tailBytesUsed: 0, tailFrames: 8000, fromEnd: true };
  const makeControl = (data) => ({
    whoHas: (cap) => [{ id: 'dsh-1', host: 'dsh', caps: { has: (name) => name === cap } }],
    exec: async () => data,
  });
  const receipt = await readAllSessionViaBridge(makeControl(valid), 'session-9', { tailFrames: 8000 });
  assert.equal(receipt.count, receipt.frames.length);
  assert.equal(receipt.total, 1);
  assert.equal(receipt.truncated, false);
  for (const [name, patch] of [
    ['count/frame mismatch', { count: 2 }],
    ['total below count', { total: 0 }],
    ['requested tail mismatch', { tailFrames: 7999 }],
    ['missing fromEnd proof', { fromEnd: undefined }],
    ['missing truncated flag', { truncated: undefined }],
  ]) {
    await assert.rejects(readAllSessionViaBridge(makeControl({ ...valid, ...patch }), 'session-9', { tailFrames: 8000 }), /尾读回执字段不一致或缺失/, name);
  }
});
