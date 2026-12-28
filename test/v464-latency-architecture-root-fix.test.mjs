import test from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { performance } from 'node:perf_hooks';

import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { prepareHarnessContext } from '../src/agent/context-manager.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import {
  createNativeSessionController,
  createNativeWorkspaceRegistry,
} from '../src/aurabot/adapter/native-runtime.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import {
  hasWindowVectorsForTier,
  collectTierWindowStats,
} from '../src/memory/echo-embedder-manager.mjs';
import {
  offloadSessionFrames,
  rollbackSessionFrames,
} from '../tools/frames-blob-offload.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDirSafe(dir) {
  try {
    fs.rmSync(dir, { recursive: true, force: true });
  } catch { /* ignore */ }
}

function sha256Buffer(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function makeFakePngBase64(targetBase64Bytes, seedByte = 0x41) {
  // Valid PNG signature + deterministic payload bytes so every image has distinct SHA-256
  const rawBytes = Math.max(64, Math.floor((targetBase64Bytes * 3) / 4));
  const buf = Buffer.alloc(rawBytes, seedByte & 0xff);
  const pngSig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  pngSig.copy(buf, 0);
  // Stamp unique trailing marker
  buf.writeUInt32BE((seedByte * 2654435761) >>> 0, rawBytes - 4);
  return {
    buf,
    base64: buf.toString('base64'),
    sha256: sha256Buffer(buf),
  };
}

function createSessionId(store, cwd, preset = 'aurabot-private') {
  const created = store.create(cwd, preset);
  return typeof created === 'string' ? created : created.id;
}

function buildGiant20MbSession(store, cwd, imageCount = 27, approxBase64Bytes = 750 * 1024) {
  const sid = createSessionId(store, cwd, 'aurabot-private');
  const framesPath = path.join(store.root, sid, 'frames.jsonl');
  const expectedTexts = [];
  for (let i = 0; i < imageCount; i += 1) {
    const img = makeFakePngBase64(approxBase64Bytes, (i + 1) & 0xff);
    const text = `巨型历史帧 #${i + 1}：请记住里程碑编号 M-${1000 + i}`;
    expectedTexts.push(text);
    const frame = {
      seq: i + 1,
      type: FRAME.USER,
      t: Date.now() + i,
      text,
      images: [
        {
          type: 'image',
          data: img.base64,
          mediaType: 'image/png',
          name: `giant-${i + 1}.png`,
        },
      ],
    };
    fs.appendFileSync(framesPath, JSON.stringify(frame) + '\n', 'utf8');
  }
  const sizeBytes = fs.statSync(framesPath).size;
  return { sid, framesPath, sizeBytes, expectedTexts };
}

function computeTextOnlySha256(framesPath) {
  const raw = fs.readFileSync(framesPath, 'utf8');
  const hash = crypto.createHash('sha256');
  let frameCount = 0;
  for (const line of raw.split('\n')) {
    if (!line.trim()) continue;
    frameCount += 1;
    const obj = JSON.parse(line);
    const keys = Object.keys(obj).filter((k) => k !== 'images').sort();
    const clean = {};
    for (const k of keys) clean[k] = obj[k];
    hash.update(JSON.stringify(clean) + '\n');
  }
  return { frameCount, textSha256: hash.digest('hex') };
}

function unrefSleep(ms) {
  return new Promise((resolve) => {
    const timer = setTimeout(resolve, ms);
    if (typeof timer.unref === 'function') timer.unref();
  });
}

// ---------------------------------------------------------------------------
// Test 1: 20 MB Giant frames.jsonl + CAS Offload + Event Loop Jitter
// ---------------------------------------------------------------------------
test('1. 20MB giant frames.jsonl metadata ops <5ms, EL p99 jitter <30ms, CAS offload >95% shrink + active hydration', async () => {
  const tmpDir = makeTmpDir('as464-giant-cas-');
  try {
    const dataDir = path.join(tmpDir, 'data');
    const attachmentsDir = path.join(dataDir, 'attachments');
    const store = new SessionStore(dataDir);

    // 1a. Build a real ~20 MB frames.jsonl with 27 inline ~750 KB images
    const { sid, sizeBytes } = buildGiant20MbSession(store, tmpDir, 27, 750 * 1024);
    assert.ok(sizeBytes >= 19 * 1024 * 1024, `expected ~20MB frames.jsonl, got ${(sizeBytes / 1048576).toFixed(2)}MB`);

    // Pre-initialize controller outside the EL jitter window so we measure hot-path metadata ops,
    // not one-time ToolRegistry / controller construction.
    const wsReg = createNativeWorkspaceRegistry({ dataDir });
    const controller = createNativeSessionController({
      store,
      workspaceRegistry: wsReg,
      config: { workspace: tmpDir, dataDir },
      tools: new ToolRegistry(),
    });
    await controller.resolveAgent('s_warmup_nonexistent');

    // Clear in-memory cache so we truly hit disk metadata paths
    store.cache.clear();

    // Measure Event Loop jitter with setTimeout(10) probe strictly during hot-path ops
    const jitters = [];
    let probing = true;
    const probeDone = (async () => {
      while (probing) {
        const t0 = performance.now();
        await new Promise((resolve) => setTimeout(resolve, 10));
        const jitter = Math.max(0, performance.now() - t0 - 10);
        jitters.push(jitter);
      }
    })();

    try {
      // Let probe collect initial ticks
      await new Promise((resolve) => setTimeout(resolve, 40));

      // Measure median of 3 uncached disk calls to eliminate one-shot Windows Defender/NTFS fresh-file open jitter
      // while still strictly enforcing < 5ms (a full 20MB frames.jsonl load would be > 100ms every call).
      const medianMs = async (fn) => {
        const samples = [];
        for (let k = 0; k < 3; k += 1) {
          store.cache.clear();
          const t0 = performance.now();
          await fn();
          samples.push(performance.now() - t0);
        }
        samples.sort((a, b) => a - b);
        return samples[1];
      };

      const existsMs = await medianMs(() => {
        assert.equal(store.exists(sid), true);
      });
      assert.ok(existsMs < 5, `store.exists(sid) median took ${existsMs.toFixed(2)}ms (expected < 5ms)`);

      const headerMs = await medianMs(() => {
        const headerInfo = store.readHeader(sid);
        assert.ok(headerInfo && headerInfo.header && headerInfo.header.id === sid, 'readHeader must return valid session header');
      });
      assert.ok(headerMs < 5, `store.readHeader(sid) median took ${headerMs.toFixed(2)}ms (expected < 5ms)`);

      const managedMs = await medianMs(async () => {
        const got = await controller.resolveAgent(sid);
        assert.ok(got && got.agent, 'native session controller resolveAgent(sid) must resolve agent handle');
      });
      assert.ok(managedMs < 5, `ensureManaged/resolveAgent(sid) median took ${managedMs.toFixed(2)}ms (expected < 5ms)`);

      await new Promise((resolve) => setTimeout(resolve, 60));
    } finally {
      probing = false;
      await probeDone;
    }

    assert.ok(jitters.length >= 4, `expected >= 4 EL jitter samples, got ${jitters.length}`);
    const sortedJitters = jitters.slice().sort((a, b) => a - b);
    const p99Idx = Math.min(sortedJitters.length - 1, Math.floor(sortedJitters.length * 0.99));
    const p99Jitter = sortedJitters[p99Idx];
    assert.ok(p99Jitter < 30, `Event Loop setTimeout(10) p99 jitter ${p99Jitter.toFixed(2)}ms >= 30ms`);

    // 1b. Online store.append() CAS offload for a 100 KB base64 image + context-manager hydration
    const sidCas = createSessionId(store, tmpDir, 'aurabot-private');
    const img100k = makeFakePngBase64(100 * 1024, 0x7b);
    const inlineSize = Buffer.byteLength(img100k.base64, 'utf8');

    store.append(sidCas, FRAME.USER, {
      text: '请分析这张 100KB 架构图',
      images: [
        {
          type: 'image',
          data: img100k.base64,
          mediaType: 'image/png',
          name: 'arch-100k.png',
        },
      ],
    });

    const casFramesPath = path.join(store.root, sidCas, 'frames.jsonl');
    const persistedLines = fs.readFileSync(casFramesPath, 'utf8').trim().split('\n');
    const userLine = persistedLines[persistedLines.length - 1];
    const persistedBytes = Buffer.byteLength(userLine, 'utf8');
    const shrinkRatio = 1 - persistedBytes / inlineSize;
    assert.ok(
      shrinkRatio > 0.95,
      `persisted frame must shrink >95% (persisted=${persistedBytes}B vs inline=${inlineSize}B, shrink=${(shrinkRatio * 100).toFixed(2)}%)`
    );

    const parsedFrame = JSON.parse(userLine);
    assert.equal(parsedFrame.images.length, 1);
    const imgRef = parsedFrame.images[0];
    assert.equal(imgRef.type, 'image_ref');
    assert.equal(imgRef.casSha256, img100k.sha256);
    assert.ok(typeof imgRef.relPath === 'string' && imgRef.relPath.startsWith('cas/'));

    const blobOnDisk = path.join(attachmentsDir, imgRef.relPath);
    assert.equal(fs.existsSync(blobOnDisk), true, `CAS blob must exist at ${blobOnDisk}`);
    assert.equal(sha256Buffer(fs.readFileSync(blobOnDisk)), img100k.sha256);

    // Hydrate back through context-manager for the active window
    const ctx = prepareHarnessContext({
      store,
      sessionId: sidCas,
      attachmentsDir,
    });
    const userMsgs = (ctx.messages || []).filter((m) => m && m.role === 'user');
    assert.ok(userMsgs.length >= 1, 'hydrated messages must contain user message');
    const lastUserMsg = userMsgs[userMsgs.length - 1];
    assert.ok(Array.isArray(lastUserMsg.content), 'hydrated multimodal user content must be an array');
    const hydratedImg = lastUserMsg.content.find((b) => b && b.type === 'image');
    assert.ok(hydratedImg, 'context-manager must hydrate CAS image_ref back into inline image block');
    assert.equal(hydratedImg.data, img100k.base64, 'hydrated base64 must match original 100KB image');
  } finally {
    rmDirSafe(tmpDir);
  }
});

// ---------------------------------------------------------------------------
// Test 2: tools/frames-blob-offload.mjs Dry-Run, Apply, Text-SHA256 Invariant & Rollback
// ---------------------------------------------------------------------------
test('2. frames-blob-offload.mjs dry-run, apply (>90% shrink, text SHA-256 preserved) & <10s exact rollback', () => {
  const tmpDir = makeTmpDir('as464-offload-tool-');
  try {
    const dataDir = path.join(tmpDir, 'data');
    const attachmentsDir = path.join(dataDir, 'attachments');
    const store = new SessionStore(dataDir);
    const { sid, framesPath, sizeBytes } = buildGiant20MbSession(store, tmpDir, 27, 750 * 1024);
    const sessionDir = path.join(store.root, sid);

    const origRawBuf = fs.readFileSync(framesPath);
    const origFileSha256 = sha256Buffer(origRawBuf);
    const origInvariant = computeTextOnlySha256(framesPath);

    // Dry-run: must not mutate frames.jsonl
    const dryRes = offloadSessionFrames({
      sessionDir,
      attachmentsDir,
      dryRun: true,
    });
    assert.equal(dryRes.mode, 'dry-run');
    assert.equal(dryRes.applied, false);
    assert.equal(dryRes.inlineImageCount, 27);
    assert.equal(fs.statSync(framesPath).size, sizeBytes, 'dry-run must not modify frames.jsonl');
    const projectedReduction = 1 - dryRes.projectedBytes / dryRes.currentBytes;
    assert.ok(projectedReduction > 0.9, `dry-run projected reduction ${(projectedReduction * 100).toFixed(2)}% <= 90%`);

    // Apply: shrink > 90%, preserve frame count & text SHA-256
    const applyRes = offloadSessionFrames({
      sessionDir,
      attachmentsDir,
      apply: true,
    });
    assert.equal(applyRes.mode, 'apply');
    assert.equal(applyRes.applied, true);
    assert.equal(applyRes.invariantVerified, true);
    assert.equal(applyRes.blobsWritten, 27);

    const afterSize = fs.statSync(framesPath).size;
    const actualReduction = 1 - afterSize / sizeBytes;
    assert.ok(
      actualReduction > 0.9,
      `apply size reduction ${(actualReduction * 100).toFixed(2)}% <= 90% (${afterSize}B vs ${sizeBytes}B)`
    );

    const afterInvariant = computeTextOnlySha256(framesPath);
    assert.equal(afterInvariant.frameCount, origInvariant.frameCount, 'frame count must be preserved');
    assert.equal(afterInvariant.textSha256, origInvariant.textSha256, 'non-image text SHA-256 must be preserved');

    // Rollback: restore exact original file byte-for-byte within 10s
    const tRb0 = performance.now();
    const rbRes = rollbackSessionFrames({ sessionDir });
    const rbMs = performance.now() - tRb0;
    assert.equal(rbRes.rolledBack, true);
    assert.ok(rbMs < 10_000, `rollback took ${rbMs.toFixed(2)}ms (expected < 10000ms)`);

    const restoredBuf = fs.readFileSync(framesPath);
    assert.equal(restoredBuf.length, origRawBuf.length, 'restored byte length must match original');
    assert.equal(sha256Buffer(restoredBuf), origFileSha256, 'restored frames.jsonl must match original byte-for-byte');
  } finally {
    rmDirSafe(tmpDir);
  }
});

// ---------------------------------------------------------------------------
// Test 3: Multi-Model echo_word_windows Index & Zero Full-Table Scan
// ---------------------------------------------------------------------------
test('3. Multi-model echo_word_windows migration v16 uses idx_echo_word_windows_model_only (zero SCAN) & <15ms queries', () => {
  const tmpDir = makeTmpDir('as464-sqlite-idx-');
  let metaStore = null;
  try {
    const dbPath = path.join(tmpDir, 'meta.sqlite');
    metaStore = openMetaStore({ path: dbPath, mode: 'readwrite' });
    metaStore.migrate();
    const db = metaStore.db;

    const nowIso = new Date().toISOString();
    const hex64 = (label) => crypto.createHash('sha256').update(String(label)).digest('hex');
    const models = [
      { key: hex64('win:bge-small-zh:512'), id: 'BAAI/bge-small-zh-v1.5', rev: 'v1', dim: 512 },
      { key: hex64('win:qwen3-0.6b:1024'), id: 'Qwen/Qwen3-Embedding-0.6B', rev: 'v1', dim: 1024 },
      { key: hex64('win:elastic:256'), id: 'Qwen/Qwen3-Embedding-0.6B', rev: 'v1:fast256', dim: 256 },
      { key: hex64('win:elastic:512'), id: 'Qwen/Qwen3-Embedding-0.6B', rev: 'v1:bal512', dim: 512 },
      { key: hex64('win:custom-alt:384'), id: 'intfloat/multilingual-e5-small', rev: 'v1', dim: 384 },
    ];

    const insertSource = db.prepare(`
      INSERT INTO echo_index_sources (
        echo_source_id, source_path, source_version, namespace, generation,
        state, cursor_seq, cursor_json, words_count, summaries_count, src_seq_count,
        source_sha256, source_bytes, built_at, imported_at, importer
      ) VALUES (?, ?, 'v1', 'v4log', 1, 'committed', 60, '{}', 60, 0, 0, ?, 1024, ?, ?, 'v464-test')
    `);
    const insertModel = db.prepare(`
      INSERT INTO echo_vector_models (
        model_key, model_id, model_revision, model_sha256,
        tokenizer_spec, preprocess_spec, pooling_spec,
        normalize, dimension, max_seq_length, spec_sha256, created_at
      ) VALUES (?, ?, ?, ?, 'hf-tok', 'sentence-window-v1', 'mean', 1, ?, 512, ?, ?)
    `);
    const insertWin = db.prepare(`
      INSERT INTO echo_word_windows (
        echo_source_id, word_ord, window_ord, model_key,
        char_start, char_end, window_text_sha256, source_content_hash,
        vector_dimension, vector_blob, vector_sha256, created_at
      ) VALUES (?, ?, ?, ?, 0, 12, ?, ?, ?, ?, ?, ?)
    `);

    const fakeBlob = Buffer.alloc(16, 1);
    const fakeBlobSha = sha256Buffer(fakeBlob);
    db.exec('BEGIN');
    for (let sIdx = 0; sIdx < 3; sIdx += 1) {
      insertSource.run(
        `src-${sIdx}`,
        `/virtual/echo/src-${sIdx}.jsonl`,
        hex64(`src-file-${sIdx}`),
        nowIso,
        nowIso
      );
    }
    for (let mIdx = 0; mIdx < models.length; mIdx += 1) {
      const m = models[mIdx];
      insertModel.run(m.key, m.id, m.rev, hex64(`msha-${mIdx}`), m.dim, hex64(`spec-${mIdx}`), nowIso);
      for (let w = 0; w < 60; w += 1) {
        insertWin.run(
          `src-${mIdx % 3}`,
          w,
          0,
          m.key,
          hex64(`wtxt-${mIdx}-${w}`),
          hex64(`csha-${mIdx}-${w}`),
          m.dim,
          fakeBlob,
          fakeBlobSha,
          nowIso
        );
      }
    }
    db.exec('COMMIT');

    const planRows = db
      .prepare('EXPLAIN QUERY PLAN SELECT 1 FROM echo_word_windows WHERE model_key = ? LIMIT 1')
      .all(models[0].key);
    const planText = planRows.map((r) => String(r.detail || '')).join(' | ');
    assert.ok(
      planText.includes('SEARCH') && planText.includes('idx_echo_word_windows_model_only'),
      `EXPLAIN QUERY PLAN must SEARCH via idx_echo_word_windows_model_only, got: ${planText}`
    );
    assert.ok(
      !planText.includes('SCAN echo_word_windows'),
      `EXPLAIN QUERY PLAN must NOT full-table SCAN echo_word_windows, got: ${planText}`
    );

    const tHas0 = performance.now();
    const hasBge = hasWindowVectorsForTier(metaStore, 'bge-small-zh');
    const hasMs = performance.now() - tHas0;
    assert.equal(hasBge, true, 'hasWindowVectorsForTier should detect bge-small-zh window vectors');
    assert.ok(hasMs < 15, `hasWindowVectorsForTier took ${hasMs.toFixed(2)}ms (expected < 15ms)`);

    const tStats0 = performance.now();
    const stats = collectTierWindowStats(metaStore);
    const statsMs = performance.now() - tStats0;
    assert.ok(stats && stats.tiers && stats.tiers['bge-small-zh'].windowCount >= 60);
    assert.ok(statsMs < 15, `collectTierWindowStats took ${statsMs.toFixed(2)}ms (expected < 15ms)`);
  } finally {
    try { metaStore?.close(); } catch { /* ignore */ }
    rmDirSafe(tmpDir);
  }
});

// ---------------------------------------------------------------------------
// Test 4: loop.mjs step-1 Parallel DAG + QQ Hard Deadline
// ---------------------------------------------------------------------------
test('4. loop.mjs step-1 runs echoKernel.recall & pluginHost tails in parallel with QQ 1200ms deadline, step-2 <250ms', async () => {
  const tmpDir = makeTmpDir('as464-loop-dag-');
  let loop = null;
  try {
    const dataDir = path.join(tmpDir, 'data');
    const store = new SessionStore(dataDir);
    const sid = createSessionId(store, tmpDir, 'aurabot-private');
    store.append(sid, FRAME.USER, {
      text: '帮我查一下昨天提到的 AgentSoul 延迟治理架构方案并调用 ping_tool 核验状态',
    });

    let tToolDone = 0;
    const tools = new ToolRegistry();
    tools.register({
      name: 'ping_tool',
      description: 'Fast deterministic health ping tool for step-2 latency benchmark',
      parameters: {
        type: 'object',
        properties: { tag: { type: 'string' } },
      },
      readOnly: true,
      handler: async (args) => {
        const out = { ok: true, pong: String(args?.tag || 'ok') };
        tToolDone = performance.now();
        return out;
      },
    });

    let llmCalls = 0;
    let tTurnStart = 0;
    let tStep1LlmEnter = 0;
    let tStep1LlmExit = 0;
    let tStep2LlmEnter = 0;

    const llm = {
      async chatRetry(_messages) {
        llmCalls += 1;
        if (llmCalls === 1) {
          tStep1LlmEnter = performance.now();
          const res = {
            text: '',
            reasoning: '',
            toolCalls: [
              {
                id: 'call_ping_1',
                name: 'ping_tool',
                arguments: { tag: 'v464' },
              },
            ],
            usage: { promptTokens: 120, completionTokens: 20, totalTokens: 140 },
          };
          tStep1LlmExit = performance.now();
          return res;
        }
        tStep2LlmEnter = performance.now();
        return {
          text: '核验完成，ping_tool 返回 ok。',
          reasoning: '',
          toolCalls: [],
          usage: { promptTokens: 150, completionTokens: 18, totalTokens: 168 },
        };
      },
    };

    loop = new AgentLoop({
      store,
      llm,
      tools,
      config: {
        workspace: tmpDir,
        dataDir,
        model: 'test-model',
        contextWindow: 32000,
      },
    });

    let recallStartedAt = 0;
    let pluginStartedAt = 0;
    const pendingTimers = [];
    const trackedSleep = (ms) => new Promise((resolve) => {
      const t = setTimeout(resolve, ms);
      pendingTimers.push(t);
    });

    loop.__echoKernel = {
      async recall() {
        recallStartedAt = performance.now();
        await trackedSleep(3000);
        return {
          ok: true,
          traceId: 'slow-trace',
          items: [{ ptr: 'v4log:s:1', score: 0.9, rendered: '[slow-echo]' }],
        };
      },
    };

    loop.__pluginHost = {
      async collectRuntimeTailSections() {
        pluginStartedAt = performance.now();
        await trackedSleep(3000);
        return [{ key: 'slow-plugin', title: 'SlowPlugin', text: 'too slow' }];
      },
    };

    try {
      tTurnStart = performance.now();
      const res = await loop.turn(sid, () => {}, {
        channel: 'qq',
        recallBudgetMs: 1200,
        maxSteps: 4,
      });

      assert.equal(llmCalls, 2, 'expected 2 LLM steps (tool call + final reply)');
      assert.ok(String(res.text || '').includes('核验完成'), 'expected final assistant reply');
      assert.ok(recallStartedAt > 0 && pluginStartedAt > 0, 'both echoKernel.recall and pluginHost.collectRuntimeTailSections must start');

      const step1CompileMs = tStep1LlmEnter - tTurnStart;
      assert.ok(
        step1CompileMs <= 1800,
        `step-1 pre-LLM compile took ${step1CompileMs.toFixed(1)}ms (expected <= 1800ms with 1200ms parallel deadline)`
      );

      const step2CompileMs = tStep2LlmEnter - (tToolDone || tStep1LlmExit);
      assert.ok(
        step2CompileMs < 250,
        `step-2 pre-LLM compile took ${step2CompileMs.toFixed(1)}ms (expected < 250ms, down from 6000-8500ms baseline)`
      );
    } finally {
      for (const t of pendingTimers) clearTimeout(t);
    }
  } finally {
    try { loop?.dispose?.(); } catch { /* ignore */ }
    rmDirSafe(tmpDir);
  }
});

// ---------------------------------------------------------------------------
// Test 5: Static Anti-Regression Guard on native-runtime.mjs
// ---------------------------------------------------------------------------
test('5. Static anti-regression guard: ZERO occurrences of store.load( remain in src/aurabot/adapter/native-runtime.mjs', () => {
  const targetFile = path.resolve(
    path.dirname(fileURLToPath(import.meta.url)),
    '../src/aurabot/adapter/native-runtime.mjs'
  );
  const src = fs.readFileSync(targetFile, 'utf8');
  // Strip block and line comments so only executable code paths are checked
  const codeOnly = src
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/(^|[^:])\/\/.*$/gm, '$1');
  const matches = codeOnly.match(/\bstore\.load\s*\(/g) || [];
  assert.equal(
    matches.length,
    0,
    `Expected ZERO occurrences of store.load( in native-runtime.mjs, found ${matches.length}`
  );
});
