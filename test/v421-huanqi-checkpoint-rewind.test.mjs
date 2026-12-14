import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { handleHuanqiRoutes } from '../src/web/routes/huanqi-routes.mjs';
import { listCheckpoints } from '../src/agent/checkpoint-timeline.mjs';

function fixture() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v421-cp-'));
  const store = new SessionStore(dir);
  const sessionId = store.create({ id: 'checkpoint-test', title: 'checkpoint test' }).id;
  const requests = [];
  const invoke = async (method, pathname, body = {}) => {
    const url = new URL(pathname, 'http://127.0.0.1');
    const req = { method };
    const res = {};
    const result = await handleHuanqiRoutes(req, res, url, {
      store,
      json: (_res, status, payload) => requests.push({ status, payload }),
      readBody: async () => body,
      readonlyEnabled: () => process.env.AGENT_SOUL_READONLY === '1',
      rejection: () => ({ ok: false, code: 'SOUL_READONLY' }),
      isLoopbackReq: () => true,
    });
    assert.equal(result, true);
    return requests.pop();
  };
  return { dir, store, sessionId, invoke, close() { store.closeAll(); fs.rmSync(dir, { recursive: true, force: true }); } };
}

test('checkpoint create, list and diff expose stable counts and redact secrets', async (t) => {
  const f = fixture(); t.after(() => f.close());
  f.store.append(f.sessionId, FRAME.USER, { text: 'Remember this opening line' });
  f.store.append(f.sessionId, FRAME.ASSISTANT, { text: 'Acknowledged' });
  const first = await f.invoke('POST', `/api/sessions/${f.sessionId}/checkpoints`, { label: 'opening', reason: 'manual' });
  assert.equal(first.status, 201);
  const firstId = first.payload.checkpoint.checkpointId;
  f.store.append(f.sessionId, FRAME.USER, { text: 'My key is api_key=supersecretvalue' });
  f.store.append(f.sessionId, FRAME.ASSISTANT, { text: 'I will keep it private' });
  const second = await f.invoke('POST', `/api/sessions/${f.sessionId}/checkpoints`, { label: 'later' });
  assert.equal(second.status, 201);
  const listing = await f.invoke('GET', `/api/sessions/${f.sessionId}/checkpoints`);
  assert.equal(listing.status, 200);
  assert.equal(listing.payload.checkpoints.length, 2);
  assert.equal(listing.payload.currentFrameCount, 4);
  const diff = await f.invoke('GET', `/api/sessions/${f.sessionId}/checkpoints/diff?from=${firstId}&to=current`);
  assert.equal(diff.status, 200);
  assert.equal(diff.payload.diff.deltaFrames, 2);
  assert.equal(diff.payload.diff.addedKinds.user, 1);
  assert.equal(diff.payload.diff.addedKinds.assistant, 1);
  assert.equal(diff.payload.diff.deltaTokens, diff.payload.diff.to.estimatedTokens - diff.payload.diff.from.estimatedTokens);
  assert.doesNotMatch(JSON.stringify(diff.payload), /supersecretvalue/);
  const cpList = listCheckpoints(f.store, f.sessionId);
  const between = await f.invoke('GET', `/api/sessions/${f.sessionId}/checkpoints/diff?from=${firstId}&to=${cpList[1].checkpointId}`);
  assert.equal(between.payload.diff.deltaFrames, 2);
});

test('rewind appends a safety point, preserves source frames and supports undo rewind', async (t) => {
  const f = fixture(); t.after(() => f.close());
  f.store.append(f.sessionId, FRAME.USER, { text: 'first user' });
  f.store.append(f.sessionId, FRAME.ASSISTANT, { text: 'first answer' });
  const first = (await f.invoke('POST', `/api/sessions/${f.sessionId}/checkpoints`, { label: 'first turn' })).payload.checkpoint;
  f.store.append(f.sessionId, FRAME.USER, { text: 'second user' });
  f.store.append(f.sessionId, FRAME.ASSISTANT, { text: 'second answer' });
  const originalCount = f.store.load(f.sessionId).frames.filter((x) => [FRAME.USER, FRAME.ASSISTANT].includes(x.type)).length;
  const rewind = await f.invoke('POST', `/api/sessions/${f.sessionId}/checkpoints/${first.checkpointId}/rewind`);
  assert.equal(rewind.status, 200);
  assert.equal(rewind.payload.preservedOriginalFrames, true);
  assert.equal(rewind.payload.activeFrameCount, 2);
  const safety = listCheckpoints(f.store, f.sessionId).find((cp) => cp.checkpointId === rewind.payload.safetyCheckpointId);
  assert.equal(safety.reason, 'pre-rewind-safety');
  assert.equal(safety.isAutoSafetySnapshot, true);
  const undo = await f.invoke('POST', `/api/sessions/${f.sessionId}/checkpoints/${safety.checkpointId}/rewind`);
  assert.equal(undo.status, 200);
  assert.equal(undo.payload.activeFrameCount, 4);
  assert.equal(f.store.load(f.sessionId).frames.filter((x) => [FRAME.USER, FRAME.ASSISTANT].includes(x.type)).length, originalCount);
  const diff = await f.invoke('GET', `/api/sessions/${f.sessionId}/checkpoints/diff?from=${first.checkpointId}&to=current`);
  assert.equal(diff.payload.diff.deltaFrames, 2);
});

test('readonly writes fail closed and missing or unsafe IDs are rejected', async (t) => {
  const f = fixture(); t.after(() => f.close());
  f.store.append(f.sessionId, FRAME.USER, { text: 'a frame' });
  const cp = (await f.invoke('POST', `/api/sessions/${f.sessionId}/checkpoints`)).payload.checkpoint;
  const old = process.env.AGENT_SOUL_READONLY;
  process.env.AGENT_SOUL_READONLY = '1';
  try {
    assert.equal((await f.invoke('POST', `/api/sessions/${f.sessionId}/checkpoints/${cp.checkpointId}/rewind`)).status, 403);
    assert.equal((await f.invoke('POST', `/api/sessions/${f.sessionId}/checkpoints`)).status, 403);
  } finally { if (old === undefined) delete process.env.AGENT_SOUL_READONLY; else process.env.AGENT_SOUL_READONLY = old; }
  assert.equal((await f.invoke('GET', '/api/sessions/not-a-session/checkpoints')).status, 404);
  assert.equal((await f.invoke('POST', `/api/sessions/${f.sessionId}/checkpoints/not-found/rewind`)).status, 404);
  assert.equal((await f.invoke('GET', '/api/sessions/%252e%252e/checkpoints')).status, 400);
});
