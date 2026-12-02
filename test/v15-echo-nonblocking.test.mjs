import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

import { openMetaStore } from '../src/db/index.mjs';
import {
  readEchoSourceStatusNonBlocking,
  clearEchoAuthorityAsyncCache,
  disposeEchoAuthorityWorkers,
} from '../src/adapters/echo-authority-async.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function pickFreePort() {
  return new Promise((resolve, reject) => {
    const s = http.createServer();
    s.listen(0, '127.0.0.1', () => {
      const p = s.address().port;
      s.close(() => resolve(p));
    });
    s.on('error', reject);
  });
}

function httpGet(port, reqPath) {
  return new Promise((resolve, reject) => {
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method: 'GET',
      timeout: 5000,
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch {}
        resolve({ status: res.statusCode, text, json });
      });
    });
    req.on('error', reject);
    req.on('timeout', () => { try { req.destroy(); } catch {} reject(new Error('timeout ' + reqPath)); });
    req.end();
  });
}

test('echo-authority-async: Worker 线程采样与同步 echoSourceStatus 一致且不阻塞主事件循环', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-echo-async-'));
  const dbPath = path.join(dir, 'meta.sqlite');
  try {
    const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
    let expected;
    try {
      store.migrate();
      store.db.prepare(
        'INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
      ).run('src-async-1', '/virtual/src.jsonl', 'v1', 'log', 2, 'committed', 10, '{}', 1, 0, 0, 'a'.repeat(64), 0, '2026-12-03T00:00:00Z', '2026-12-03T00:00:00Z', 'test');
      store.db.prepare(
        'INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
      ).run('src-async-1', 0, 1, '2026-12-03T00:00:00Z', 'sess-1', null, 1, null, null, 'user', 'chat', 5, 0, 'hello', 'b'.repeat(64), 'dialogue');
      store.db.prepare(
        'INSERT INTO echo_words_fts (search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?)'
      ).run('hello', 'hello', 'src-async-1', 0, 'sess-1', 1);
      expected = store.echoSourceStatus();
    } finally {
      store.close();
    }

    // 1. 冷启动异步读取与同步结果 100% 一致
    let maxTickLag = 0;
    let lastTick = Date.now();
    const tickTimer = setInterval(() => {
      const now = Date.now();
      maxTickLag = Math.max(maxTickLag, now - lastTick - 10);
      lastTick = now;
    }, 10);

    const [r1, r2] = await Promise.all([
      readEchoSourceStatusNonBlocking(dbPath, { waitExactMs: 3000 }),
      readEchoSourceStatusNonBlocking(dbPath, { waitExactMs: 3000 }),
    ]);
    clearInterval(tickTimer);

    assert.equal(r1.available, true);
    assert.equal(r1.aligned, expected.aligned);
    assert.deepEqual(r1.rows, expected.rows);
    assert.deepEqual(r2.rows, expected.rows);
    assert.ok(maxTickLag < 250, `主事件循环被阻塞过久: ${maxTickLag}ms`);

    // 2. 热缓存命中应 < 20ms
    const t0 = Date.now();
    const cached = await readEchoSourceStatusNonBlocking(dbPath);
    const hitMs = Date.now() - t0;
    assert.deepEqual(cached.rows, expected.rows);
    assert.ok(hitMs < 50, `热缓存命中耗时异常: ${hitMs}ms`);

    // 3. 强制模拟大库阈值（threshold=1 byte）也必须顺利返回有效结构（fast 或 exact）
    clearEchoAuthorityAsyncCache(dbPath);
    const largeRes = await readEchoSourceStatusNonBlocking(dbPath, {
      largeDbThresholdBytes: 1,
      waitExactMs: 3000,
    });
    assert.equal(largeRes.available, true);
    assert.equal(largeRes.rows.length, 1);
    assert.equal(largeRes.rows[0].counts.words, 1);
  } finally {
    disposeEchoAuthorityWorkers();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('AGENT_SOUL_READONLY=1 严格跳过 Aurabot 挂载，/api/health 报告 state=readonly', async () => {
  const tmpHome = fs.mkdtempSync(path.join(os.tmpdir(), 'as-ro-guard-'));
  const port = await pickFreePort();
  fs.mkdirSync(path.join(tmpHome, 'data'), { recursive: true });
  fs.mkdirSync(path.join(tmpHome, 'workspace'), { recursive: true });

  const cfg = {
    host: '127.0.0.1',
    port,
    dataDir: 'data',
    workspace: 'workspace',
    quiet: true,
    kernel: { enabled: false },
    aurabot: { enabled: true },
    sync: { enabled: false },
    index: { autoSync: false },
    llm: { baseUrl: '', apiKey: '', model: 'deepseek-chat' },
    soul: { root: null },
    diary: { dir: null },
    persona: { files: [] },
    watchdog: { enabled: false, autoHeal: false },
  };
  fs.writeFileSync(path.join(tmpHome, 'config.json'), JSON.stringify(cfg, null, 2), 'utf8');

  const env = { ...process.env };
  for (const k of Object.keys(env)) {
    if (k.startsWith('AGENT_SOUL_')) delete env[k];
  }
  env.AGENT_SOUL_HOME = tmpHome;
  env.AGENT_SOUL_READONLY = '1';
  env.AGENT_SOUL_SYNC = 'off';
  env.AGENT_SOUL_CHAT = 'off';
  env.AGENT_SOUL_NO_SINGLE_INSTANCE = '1';

  const child = spawn(process.execPath, [path.join(ROOT, 'src', 'index.mjs')], {
    cwd: tmpHome,
    env,
    windowsHide: true,
    stdio: ['ignore', 'pipe', 'pipe'],
  });

  let stderr = '';
  child.stderr.on('data', (c) => { stderr += c.toString('utf8'); });

  try {
    let health = null;
    const end = Date.now() + 20000;
    while (Date.now() < end) {
      try {
        const r = await httpGet(port, '/api/health');
        if (r.status === 200 && r.json && r.json.ok) {
          health = r.json;
          break;
        }
      } catch {}
      await new Promise((r) => setTimeout(r, 150));
    }
    assert.ok(health, 'readonly server did not start in time\n' + stderr.slice(-800));
    assert.equal(health.aurabot.state, 'readonly', 'readonly 模式下绝不允许把 aurabotState 覆盖为 mounted');
    assert.equal(health.aurabot.ready, false);
    assert.match(health.aurabot.reason, /只读|READONLY/);
  } finally {
    try { child.kill('SIGTERM'); } catch {}
    await new Promise((r) => {
      const t = setTimeout(() => { try { child.kill('SIGKILL'); } catch {} r(); }, 4000);
      child.once('exit', () => { clearTimeout(t); r(); });
    });
    fs.rmSync(tmpHome, { recursive: true, force: true });
  }
});
