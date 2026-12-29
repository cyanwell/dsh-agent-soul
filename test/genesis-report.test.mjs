import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import fs from 'node:fs';
import promises from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { once } from 'node:events';
import { handleEchoQueryHttp } from '../src/web/echo-query-http.mjs';
import { runGenesisReport, readGenesisReport } from '../src/memory/genesis-report.mjs';

test('packaged Genesis questions mirror only the development partition', () => {
  const read = rel => JSON.parse(fs.readFileSync(new URL(rel, import.meta.url), 'utf8'));
  const source = read('./fixtures/echo-golden-benchmark.json');
  const shipped = read('../src/memory/genesis-dev.json');
  const dev = Object.values(Object.groupBy(source.queries, q => q.category))
    .flatMap(list => list.slice(0, list.length - Math.round(list.length * 0.3)))
    .map(({ id, query, category, shouldAbstain, expectedIds }) => ({ id, query, category, shouldAbstain, expectedIds }));
  assert.deepEqual(shipped.queries, dev);
  const { words, moLedger, supersedes } = source.corpus;
  assert.deepEqual(shipped.corpus, { words, moLedger, supersedes });
});

test('manual experiment requires authorization, preserves report and supports read-only reload', async t => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'genesis-api-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  async function serve(readonly) {
    const deps = { config: { dataDir: dir }, readonly, auth: { ok: req => req.headers['x-soul-token'] === 'test' },
      liveSession:id => id === 'demo', isLoopbackReq:req => req.socket.remoteAddress === '127.0.0.1' };
    const server = http.createServer((req, res) => handleEchoQueryHttp(req, res, deps));
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    t.after(() => server.close());
    return (route, method = 'GET', body, token = 'test') =>
      fetch('http://127.0.0.1:' + server.address().port + '/api/echo/genesis/' + route,
        { method, body, headers: { 'x-soul-token': token } });
  }
  const request = await serve(false);
  assert.equal((await request('report', 'GET', undefined, 'bad')).status, 401);
  assert.equal((await request('run', 'POST', '{}', 'bad')).status, 401);
  assert.equal((await request('run')).status, 405);
  assert.equal((await request('run', 'POST', '{"unlockHoldout":true}')).status, 400);
  assert.deepEqual(await (await request('report')).json(), { ok: true, report: null });
  assert.deepEqual(fs.readdirSync(dir), []);
  const response = await request('run', 'POST', '{}');
  assert.equal(response.status, 200);
  const { report } = await response.json();
  assert.equal(report.promoted, false);
  assert.equal(report.sources, 55);
  assert.ok(report.rows.every(row => row.query && Array.isArray(row.expectedIds)));
  assert.equal(report.rows.length, 61);
  const reload = await serve(true);
  assert.equal((await reload('run', 'POST', '{}')).status, 403);
  assert.deepEqual(await (await reload('report')).json(), { ok: true, report });
  assert.deepEqual(fs.readdirSync(path.join(dir, 'genesis')), ['latest.json']);
  const pending = runGenesisReport(dir);
  await assert.rejects(runGenesisReport(dir), { code: 'GENESIS_BUSY' });
  assert.deepEqual(await readGenesisReport(dir), report);
  const next = await pending;
  assert.deepEqual(await readGenesisReport(dir), next);
  const rename = t.mock.method(promises, 'rename', async () => { throw new Error('write interrupted'); });
  try {
    assert.equal((await request('run', 'POST', '{}')).status, 500);
  } finally {
    rename.mock.restore();
  }
  assert.deepEqual(await readGenesisReport(dir), next);
  assert.deepEqual(fs.readdirSync(path.join(dir, 'genesis')), ['latest.json']);
  fs.writeFileSync(path.join(dir, 'genesis', 'latest.json'), 'bad');
  assert.equal((await reload('report')).status, 500);
  assert.equal((await request('state','GET',undefined,'bad')).status,401);
  const enable = JSON.stringify({ action:'enable', sessionId:'demo', mode:'tray', revision:0 });
  assert.equal((await reload('action','POST',enable)).status,403);
  assert.equal((await request('action','POST',enable,'bad')).status,401);
  assert.equal((await request('action','POST',enable)).status,200);
  assert.equal((await request('action','POST',enable)).status,400);
  assert.equal((await request('presence','POST','{"tray":true,"onBattery":false}')).status,200);
  const state = (await (await request('state')).json()).state;
  assert.equal(state.mode,'tray');
  assert.equal(state.sessionId,'demo');
  assert.equal((await request('action','POST',JSON.stringify({
    sessionId:state.sessionId, revision:state.revision, action:'revoke',
  }))).status,200);
});
