import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';

import { LlmClient } from '../src/llm/client.mjs';
import { resolveAurabotDataDir } from '../src/native/kernel-client.mjs';
import { openDatabase, configureConnection } from '../src/db/engine.mjs';
import { migrate } from '../src/db/migrate.mjs';
import { syncFromSessionTail } from '../tools/echo-source-build.mjs';
import { runLiveSync } from '../tools/echo-live-sync.mjs';

test('LlmClient.reconfigure preserves top-level active baseUrl/protocol/apiKeyRef when providers[activeId] only has models', () => {
  const client = new LlmClient({
    provider: 'deepseek-exclusive',
    protocol: 'openai',
    baseUrl: 'https://relay.example.test/v1',
    model: 'deepseek-v4.1-flash',
    apiKey: 'sk-test-relay-key',
    providers: {
      'deepseek-exclusive': {
        models: ['deepseek-v4.1-flash'],
      },
    },
  });

  const active = client.resolveProfile({ provider: 'deepseek-exclusive' });
  assert.equal(active.baseUrl, 'https://relay.example.test/v1');
  assert.equal(active.protocol, 'openai');
  assert.equal(active.model, 'deepseek-v4.1-flash');
  assert.equal(active.apiKey, 'sk-test-relay-key');

  // Reconfigure should also keep relay baseUrl instead of falling back to https://api.deepseek.com
  client.reconfigure({
    provider: 'deepseek-exclusive',
    protocol: 'openai',
    baseUrl: 'https://relay2.example.test/v1',
    model: 'deepseek-v4.1-flash',
    apiKey: 'sk-test-relay-key-2',
    providers: {
      'deepseek-exclusive': {
        models: ['deepseek-v4.1-flash', 'deepseek-reasoner'],
      },
    },
  });
  const active2 = client.resolveProfile({ provider: 'deepseek-exclusive' });
  assert.equal(active2.baseUrl, 'https://relay2.example.test/v1');
  assert.equal(active2.apiKey, 'sk-test-relay-key-2');
});

test('resolveAurabotDataDir prioritizes explicit AURABOT_DATA_DIR, then DSH_HOME config, then <dataDir>/aurabot', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-ab-dir-'));
  const prevExplicit = process.env.AURABOT_DATA_DIR;
  const prevDsh = process.env.DSH_HOME;
  try {
    const fallbackData = path.join(tmp, 'soul-data');
    const fakeDsh = path.join(tmp, 'dsh-home');
    const dshAbDir = path.join(fakeDsh, 'plugins-data', 'aurabot');

    delete process.env.AURABOT_DATA_DIR;
    process.env.DSH_HOME = fakeDsh;
    assert.equal(resolveAurabotDataDir(fallbackData), path.join(fallbackData, 'aurabot'));

    fs.mkdirSync(dshAbDir, { recursive: true });
    fs.writeFileSync(path.join(dshAbDir, 'config.json'), '{}', 'utf8');
    assert.equal(resolveAurabotDataDir(fallbackData), dshAbDir);

    const explicitDir = path.join(tmp, 'explicit-ab');
    process.env.AURABOT_DATA_DIR = explicitDir;
    assert.equal(resolveAurabotDataDir(fallbackData), explicitDir);
  } finally {
    if (prevExplicit === undefined) delete process.env.AURABOT_DATA_DIR;
    else process.env.AURABOT_DATA_DIR = prevExplicit;
    if (prevDsh === undefined) delete process.env.DSH_HOME;
    else process.env.DSH_HOME = prevDsh;
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('echo-live deltaOnly sync succeeds when updated session file only appends non-dialogue frames (0 new words)', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-echo-delta-'));
  try {
    const dbPath = path.join(tmp, 'meta.sqlite');
    const db = openDatabase(dbPath);
    configureConnection(db);
    migrate(db);
    db.close();

    const sessRoot = path.join(tmp, 'sessions');
    const sessDir = path.join(sessRoot, 's-delta-test');
    fs.mkdirSync(sessDir, { recursive: true });
    const sessFile = path.join(sessDir, 'session.v4.jsonl.zstd');

    const frame1 = JSON.stringify({
      type: 'user/message',
      seq: 1,
      time: '2026-12-09T01:00:00.000Z',
      data: { content: 'hello world' },
    }) + '\n';
    fs.writeFileSync(sessFile, zlib.zstdCompressSync(Buffer.from(frame1, 'utf8')));

    // Generation 1: initial full sync
    const r1 = runLiveSync({ db: dbPath, sourceRoot: sessRoot, namespace: 'log' });
    assert.equal(r1.ok, true);
    assert.equal(r1.counts.words, 1);

    // Append ONLY a non-dialogue frame as a second concatenated zstd frame so prefix hash
    // stays identical, mtime/size changes, deltaOnly=true runs, and 0 new user/assistant rows are produced.
    const frame2Only = JSON.stringify({
      type: 'tool/result',
      seq: 2,
      time: '2026-12-09T01:05:00.000Z',
      data: { output: 'non-dialogue update' },
    }) + '\n';
    fs.appendFileSync(sessFile, zlib.zstdCompressSync(Buffer.from(frame2Only, 'utf8')));

    // Bump mtime explicitly to ensure stat key changes even within same tick
    const later = new Date(Date.now() + 5000);
    fs.utimesSync(sessFile, later, later);

    const r2 = runLiveSync({ db: dbPath, sourceRoot: sessRoot, namespace: 'log' });
    assert.equal(r2.ok, true);
    assert.equal(r2.mode, 'append');
    assert.equal(r2.delta.words, 0);
    assert.equal(r2.counts.words, 1);

    // Ensure syncFromSessionTail itself also returns valid integer cursor.seq
    const outDir = path.join(tmp, 'out-direct');
    const manifestPath = path.join(tmp, 'files.jsonl');
    fs.writeFileSync(manifestPath, JSON.stringify({
      file: sessFile.replace(/\\/g, '/'),
      sid: 's-delta-test',
      ws: null,
    }) + '\n', 'utf8');
    const built = syncFromSessionTail({
      sourceRoot: sessRoot,
      manifestPath,
      outDir,
      dbPath,
      builtAt: new Date().toISOString(),
      namespace: 'log',
      deltaOnly: true,
      allowExternalSourceRoot: true,
      allowExternalDb: true,
    });
    assert.equal(Number.isSafeInteger(built.manifest.cursor.seq), true);
    assert.equal(built.manifest.cursor.seq >= 1, true);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
