// tools/verify-v464-stall-and-delivery.mjs
// Isolated verification harness for AgentSoul 4.6.4 stability follow-ups:
//   #2 Long-run concurrent event-loop/stall stress (index sync + read pressure +
//      HuanQi compaction + streaming output + tool receipts) with monitorEventLoopDelay,
//      queue depths, disk IO metrics, and stack capture on lag > 100ms.
//   #5 Isolated authorized receiver (127.0.0.1 ephemeral port) tool delivery covering
//      post-tool disconnect, duplicate ACK / idempotency, delayed ACK tolerance,
//      reconnect recovery, and mid-flight cancel yielding explicit unconfirmed state.
//
// Strictly uses synthetic temp directories and ephemeral loopback HTTP servers.
// Never contacts QQ or any external host, and never reads user data or secrets.

import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import inspector from 'node:inspector';
import os from 'node:os';
import path from 'node:path';
import { monitorEventLoopDelay, performance } from 'node:perf_hooks';
import { pathToFileURL } from 'node:url';

import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import {
  compactNativeSessionAsync,
  selectActiveWindowFrames,
} from '../src/agent/context-manager.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { syncNativeSessionToEcho } from '../src/memory/v4-self-echo-sync.mjs';
import { queryFtsInWorker, disposeFtsWorkerPool } from '../src/db/echo-query-worker.mjs';
import { createOutbox, OUTBOX_DELIVERY_STATES } from '../src/adapters/outbox.mjs';
import { createWakeDeliverer, DELIVER_STATES } from '../src/events/deliver.mjs';
import { createPresenceCoordinationBridge } from '../src/presence/coordination-bridge.mjs';
import { executeInternalAurabotTurn } from '../src/aurabot/adapter/native-runtime.mjs';

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmTempDir(dir) {
  try {
    fs.rmSync(dir, { recursive: true, force: true, maxRetries: 4 });
  } catch { /* best-effort cleanup */ }
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function roundMs(value) {
  return Number((Number(value) || 0).toFixed(2));
}

function percentile(sorted, p) {
  if (!sorted.length) return 0;
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.floor((sorted.length - 1) * p)));
  return sorted[idx];
}

function sha256Hex(input) {
  return crypto.createHash('sha256').update(input).digest('hex');
}

function createDiskIoTracker() {
  return {
    writeOps: 0,
    writeBytes: 0,
    writeTotalMs: 0,
    readOps: 0,
    readBytes: 0,
    readTotalMs: 0,
    recordWrite(bytes, ms) {
      this.writeOps += 1;
      this.writeBytes += bytes;
      this.writeTotalMs += ms;
    },
    recordRead(bytes, ms) {
      this.readOps += 1;
      this.readBytes += bytes;
      this.readTotalMs += ms;
    },
    summary() {
      return {
        writeOps: this.writeOps,
        writeBytes: this.writeBytes,
        writeAvgMs: this.writeOps ? roundMs(this.writeTotalMs / this.writeOps) : 0,
        readOps: this.readOps,
        readBytes: this.readBytes,
        readAvgMs: this.readOps ? roundMs(this.readTotalMs / this.readOps) : 0,
      };
    },
  };
}

/**
 * Lightweight event-loop stall monitor using perf_hooks.monitorEventLoopDelay
 * plus a timer probe that records JS stack traces and queue/IO snapshots
 * whenever lag exceeds `thresholdMs` (default 100ms).
 */
export function createStallMonitor({
  thresholdMs = 100,
  probeIntervalMs = 20,
  enableProfiler = true,
  getSnapshot = () => ({}),
} = {}) {
  const hist = monitorEventLoopDelay({ resolution: 10 });
  const samples = [];
  const stackCaptures = [];
  let running = true;
  let timer = null;
  let lastTick = performance.now();
  let lastLagAt = null;
  let maxLagRecoveryMs = 0;

  // V8 sampling CPU profiler captures actual blocking JS stacks asynchronously
  // even while the main thread is synchronously stalled.
  let profilerSession = null;
  let profilerActive = false;
  if (enableProfiler) {
    try {
      profilerSession = new inspector.Session();
      profilerSession.connect();
      profilerSession.post('Profiler.enable');
      profilerSession.post('Profiler.setSamplingInterval', { interval: 5000 });
      profilerSession.post('Profiler.start');
      profilerActive = true;
    } catch {
      try { profilerSession?.disconnect?.(); } catch { /* ignore */ }
      profilerSession = null;
      profilerActive = false;
    }
  }

  const tick = () => {
    if (!running) return;
    const now = performance.now();
    const lagMs = Math.max(0, now - lastTick - probeIntervalMs);
    lastTick = now;
    samples.push(lagMs);

    if (lagMs > thresholdMs) {
      const stack = String(new Error(`event-loop-lag>${thresholdMs}ms`).stack || '')
        .split('\n')
        .slice(0, 8)
        .map((line) => line.replace(/file:\/\/\/[^)\s]+[/\\]([^/\\)\s]+)/g, '$1'))
        .join('\n');
      stackCaptures.push({
        atMs: roundMs(now),
        lagMs: roundMs(lagMs),
        stack,
        snapshot: getSnapshot(),
      });
      lastLagAt = now;
    } else if (lastLagAt !== null && lagMs < Math.min(25, thresholdMs / 2)) {
      const recovery = now - lastLagAt;
      if (recovery > maxLagRecoveryMs) maxLagRecoveryMs = recovery;
      lastLagAt = null;
    }

    timer = setTimeout(tick, probeIntervalMs);
    if (typeof timer.unref === 'function') timer.unref();
  };

  hist.enable();
  timer = setTimeout(tick, probeIntervalMs);
  if (typeof timer.unref === 'function') timer.unref();

  let stoppedResult = null;
  const extractTopStacks = (profile) => {
    if (!profile || !Array.isArray(profile.nodes)) return [];
    const byId = new Map();
    for (const node of profile.nodes) byId.set(node.id, node);
    const hitRows = profile.nodes
      .filter((n) => (n.hitCount || 0) > 0 && n.callFrame && n.callFrame.functionName !== '(idle)')
      .sort((a, b) => (b.hitCount || 0) - (a.hitCount || 0))
      .slice(0, 6);
    const parentByChild = new Map();
    for (const node of profile.nodes) {
      for (const childId of node.children || []) {
        if (!parentByChild.has(childId)) parentByChild.set(childId, node.id);
      }
    }
    return hitRows.map((node) => {
      const frames = [];
      let cur = node;
      let depth = 0;
      while (cur && depth < 5) {
        const cf = cur.callFrame || {};
        const name = cf.functionName || '(anonymous)';
        const rawUrl = String(cf.url || '');
        const file = rawUrl ? path.basename(rawUrl.replace(/^file:\/\//, '')) : '';
        const loc = file ? `${file}:${(cf.lineNumber ?? 0) + 1}` : '(native)';
        frames.push(`${name} (${loc})`);
        const pid = parentByChild.get(cur.id);
        cur = pid ? byId.get(pid) : null;
        depth += 1;
      }
      return { hits: node.hitCount, stack: frames.join(' <- ') };
    });
  };

  return {
    stop() {
      if (stoppedResult) return stoppedResult;
      running = false;
      if (timer) clearTimeout(timer);
      hist.disable();
      let topJsStacks = [];
      if (profilerActive && profilerSession) {
        try {
          profilerSession.post('Profiler.stop', (err, msg) => {
            if (!err && msg && msg.profile) {
              topJsStacks = extractTopStacks(msg.profile);
            }
          });
        } catch { /* ignore */ }
        try { profilerSession.disconnect(); } catch { /* ignore */ }
        profilerSession = null;
        profilerActive = false;
      }
      const sorted = samples.slice().sort((a, b) => a - b);
      stoppedResult = {
        thresholdMs,
        histogram: {
          p50Ms: roundMs(hist.percentile(50) / 1e6),
          p95Ms: roundMs(hist.percentile(95) / 1e6),
          p99Ms: roundMs(hist.percentile(99) / 1e6),
          maxMs: roundMs(hist.max / 1e6),
          meanMs: roundMs(hist.mean / 1e6),
          exceeds: hist.exceeds,
        },
        probe: {
          sampleCount: samples.length,
          p50Ms: roundMs(percentile(sorted, 0.5)),
          p95Ms: roundMs(percentile(sorted, 0.95)),
          p99Ms: roundMs(percentile(sorted, 0.99)),
          maxMs: roundMs(sorted.length ? sorted[sorted.length - 1] : 0),
        },
        lagOverThresholdCount: stackCaptures.length,
        stackCaptures,
        topJsStacks,
        maxLagRecoveryMs: roundMs(maxLagRecoveryMs),
      };
      return stoppedResult;
    },
  };
}

/**
 * Isolated loopback HTTP mock authorized receiver (127.0.0.1 ephemeral port).
 * Supports per-request behavior injection for disconnect, delayed ACK, duplicate
 * delivery tracking, missing message_id, and held connections for cancel tests.
 */
export async function startMockAuthorizedReceiver({ authToken } = {}) {
  const token = authToken || crypto.randomBytes(16).toString('hex');
  const requests = [];
  const hitsByDigest = new Map();
  const heldSockets = new Set();
  const heldTimers = new Set();
  let behaviorFn = null;
  let seq = 0;

  const server = http.createServer((req, res) => {
    const authHeader = String(req.headers.authorization || '');
    if (authHeader !== `Bearer ${token}`) {
      req.resume();
      res.writeHead(401, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ status: 'failed', retcode: 401, wording: 'unauthorized' }));
      return;
    }

    const chunks = [];
    req.on('data', (c) => chunks.push(c));
    req.on('end', () => {
      seq += 1;
      const rawBody = Buffer.concat(chunks).toString('utf8');
      let body = null;
      try { body = rawBody ? JSON.parse(rawBody) : null; } catch { body = null; }
      const action = String(req.url || '/').replace(/^\/+/, '');
      const digest = sha256Hex(`${action}|${rawBody}`).slice(0, 16);
      const countForDigest = (hitsByDigest.get(digest) || 0) + 1;
      hitsByDigest.set(digest, countForDigest);

      const entry = {
        seq,
        action,
        digest,
        countForDigest,
        body,
        at: Date.now(),
      };
      requests.push(entry);

      const decision = typeof behaviorFn === 'function'
        ? behaviorFn(entry, req, res)
        : { mode: 'ok' };

      if (!decision || decision.mode === 'handled') return;

      if (decision.mode === 'destroy-socket') {
        // Server accepted & processed the request, then dropped the socket before ACK
        req.socket.destroy();
        return;
      }

      if (decision.mode === 'partial-body-drop') {
        res.writeHead(200, {
          'content-type': 'application/json',
          'content-length': '200',
        });
        res.write('{"status":"ok","retcode":0,"data":{"message_i');
        const t = setTimeout(() => {
          heldTimers.delete(t);
          req.socket.destroy();
        }, 15);
        heldTimers.add(t);
        return;
      }

      if (decision.mode === 'hold') {
        heldSockets.add(req.socket);
        req.socket.once('close', () => heldSockets.delete(req.socket));
        if (typeof decision.onArrived === 'function') decision.onArrived(entry);
        return;
      }

      const sendOk = () => {
        if (res.writableEnded || req.socket.destroyed) return;
        const msgId = decision.omitMessageId ? undefined : (decision.messageId ?? (10000 + entry.seq));
        const payload = {
          status: decision.status ?? 'ok',
          retcode: decision.retcode ?? 0,
          data: msgId === undefined ? {} : { message_id: msgId },
        };
        res.writeHead(decision.httpStatus ?? 200, { 'content-type': 'application/json' });
        res.end(JSON.stringify(payload));
      };

      if (decision.mode === 'delay' && Number(decision.delayMs) > 0) {
        if (typeof decision.onArrived === 'function') decision.onArrived(entry);
        const t = setTimeout(() => {
          heldTimers.delete(t);
          sendOk();
        }, Number(decision.delayMs));
        heldTimers.add(t);
        res.once('close', () => {
          if (!res.writableEnded && heldTimers.has(t)) {
            clearTimeout(t);
            heldTimers.delete(t);
          }
        });
        return;
      }

      if (decision.mode === 'http-error') {
        res.writeHead(decision.httpStatus ?? 500, { 'content-type': 'application/json' });
        res.end(JSON.stringify({ status: 'failed', retcode: decision.retcode ?? 500, wording: 'mock-error' }));
        return;
      }

      sendOk();
    });
  });

  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', resolve);
  });

  const addr = server.address();
  const baseUrl = `http://127.0.0.1:${addr.port}`;

  return {
    baseUrl,
    port: addr.port,
    token,
    requests,
    hitsByDigest,
    setBehavior(fn) {
      behaviorFn = fn;
    },
    resetStats() {
      requests.length = 0;
      hitsByDigest.clear();
    },
    async close() {
      for (const t of heldTimers) clearTimeout(t);
      heldTimers.clear();
      for (const s of heldSockets) {
        try { s.destroy(); } catch { /* ignore */ }
      }
      heldSockets.clear();
      await new Promise((resolve) => server.close(() => resolve()));
    },
  };
}

/**
 * Item #2: Long-run concurrent event-loop/stall stress verification.
 */
export async function runStallStressVerification({
  rounds = 6,
  stallThresholdMs = 100,
  injectSyntheticStallMs = 0,
} = {}) {
  const tmpDir = makeTempDir('as464-stall-');
  const dataDir = path.join(tmpDir, 'data');
  const dbPath = path.join(dataDir, 'meta.sqlite');
  const sessionsRoot = path.join(dataDir, 'sessions');
  let metaStore = null;
  let store = null;
  let loop = null;
  let receiver = null;

  const queues = {
    syncActive: 0,
    readActive: 0,
    compactActive: 0,
    streamActive: 0,
    deliverActive: 0,
    peakSyncQueue: 0,
    peakReadQueue: 0,
    peakCompactQueue: 0,
    peakStreamQueue: 0,
    peakDeliverQueue: 0,
  };
  const io = createDiskIoTracker();
  const incQueue = (k, peakKey) => {
    queues[k] += 1;
    if (queues[k] > queues[peakKey]) queues[peakKey] = queues[k];
  };
  const decQueue = (k) => {
    queues[k] = Math.max(0, queues[k] - 1);
  };

  const monitor = createStallMonitor({
    thresholdMs: stallThresholdMs,
    probeIntervalMs: 20,
    getSnapshot: () => ({
      syncActive: queues.syncActive,
      readActive: queues.readActive,
      compactActive: queues.compactActive,
      streamActive: queues.streamActive,
      deliverActive: queues.deliverActive,
      writeOps: io.writeOps,
      readOps: io.readOps,
    }),
  });

  try {
    fs.mkdirSync(sessionsRoot, { recursive: true });
    metaStore = openMetaStore({ path: dbPath, mode: 'readwrite' });
    metaStore.migrate();
    metaStore.close();
    metaStore = null;

    store = new SessionStore(dataDir);
    const sidSync = 's_stress_sync';
    const sidCompact = 's_stress_compact';
    const sidStream = 's_stress_stream';
    store.create(tmpDir, 'unit', { id: sidSync });
    store.create(tmpDir, 'unit', { id: sidCompact });
    store.create(tmpDir, 'unit', { id: sidStream });

    // Seed protected constraint on compaction session
    const protectedRule = '必须只读核查清单。严禁写入原始文件。';
    store.append(sidCompact, FRAME.USER, { text: protectedRule });
    for (let i = 0; i < 16; i += 1) {
      store.append(sidCompact, FRAME.USER, { text: `请核对第 ${i + 1} 批归档清单。` });
      store.append(sidCompact, FRAME.TOOL_CALL, { callId: `init_${i}`, name: 'read_file', args: { path: 'manifest.md' } });
      store.append(sidCompact, FRAME.TOOL_RESULT, { callId: `init_${i}`, name: 'read_file', ok: true, content: '归档清单校验条目。'.repeat(120) });
      store.append(sidCompact, FRAME.ASSISTANT, { text: `完成第 ${i + 1} 批归档核对。` });
    }
    const compactFramesPath = path.join(store.dir(sidCompact), 'frames.jsonl');
    const compactPrefixBuf = fs.readFileSync(compactFramesPath);

    // Seed receiver + outbox + deliverer
    receiver = await startMockAuthorizedReceiver();
    const outbox = createOutbox({
      mode: 'onebot-http',
      baseUrl: receiver.baseUrl,
      token: receiver.token,
      timeoutMs: 8000,
      register: false,
    });
    const deliverer = createWakeDeliverer({
      enabled: true,
      dispatch: {
        resolve: async ({ chatId }) => ({ ok: true, sessionId: `sess_${chatId}` }),
        followup: async ({ sessionId, text }) => ({ ok: true, delivered: true, sessionId, len: text.length }),
      },
    });

    // Seed AgentLoop with deterministic streaming chunks
    const tools = new ToolRegistry();
    tools.register({
      name: 'receipt_probe',
      description: 'Writes a deterministic tool receipt during stress testing',
      parameters: { type: 'object', properties: { round: { type: 'integer' } } },
      readOnly: true,
      handler: async (args) => ({ ok: true, receipt: `rcpt_r${args?.round ?? 0}` }),
    });

    let streamStep = 0;
    const expectedDrafts = [];
    const observedDrafts = [];
    const llm = {
      async chatRetry(_messages, _specs, onDelta) {
        streamStep += 1;
        if (streamStep % 2 === 1) {
          return {
            text: '',
            reasoning: '',
            toolCalls: [{ id: `call_r_${streamStep}`, name: 'receipt_probe', arguments: { round: streamStep } }],
            usage: { promptTokens: 80, completionTokens: 12, totalTokens: 92 },
          };
        }
        const pieces = [`流式回复第${streamStep}段：`, '保持事件循环稳定，', '草稿完整校验通过。'];
        let draft = '';
        for (const piece of pieces) {
          draft += piece;
          if (typeof onDelta === 'function') onDelta(piece);
          await sleep(5);
        }
        expectedDrafts.push(draft);
        return {
          text: draft,
          reasoning: '',
          toolCalls: [],
          usage: { promptTokens: 96, completionTokens: 24, totalTokens: 120 },
        };
      },
    };
    loop = new AgentLoop({
      store,
      llm,
      tools,
      config: { workspace: tmpDir, dataDir, model: 'stress-model', contextWindow: 32000 },
    });

    let compactionCommitted = 0;
    let workerAuditCount = 0;
    let syncInsertedTotal = 0;
    let workerReadTotal = 0;
    let draftChecksPassed = 0;
    let deliveredReceipts = 0;
    const seenDraftSha = new Set();

    // Concurrent task 1: Index sync writes
    const syncTask = (async () => {
      for (let r = 0; r < rounds; r += 1) {
        incQueue('syncActive', 'peakSyncQueue');
        try {
          const text = `压测同步条目第 ${r + 1} 轮：海浪信号 ALPHA_${r + 1} 核对完毕。`;
          const tW0 = performance.now();
          store.append(sidSync, FRAME.USER, { text });
          io.recordWrite(Buffer.byteLength(text, 'utf8'), performance.now() - tW0);

          const frames = store.tailFrames(sidSync, 64)?.frames || [];
          const tS0 = performance.now();
          const res = await syncNativeSessionToEcho({
            dbPath,
            sessionsRoot,
            sessionId: sidSync,
            store: { readFrames: () => frames },
          });
          io.recordWrite(Buffer.byteLength(JSON.stringify(res), 'utf8'), performance.now() - tS0);
          syncInsertedTotal += Number(res?.inserted || 0);
        } finally {
          decQueue('syncActive');
        }
        await sleep(15);
      }
    })();

    // Concurrent task 2: Worker FTS read pressure
    const readTask = (async () => {
      for (let r = 0; r < rounds * 2; r += 1) {
        incQueue('readActive', 'peakReadQueue');
        try {
          const tR0 = performance.now();
          const out = await queryFtsInWorker({
            dbPath,
            query: '海浪信号',
            limit: 10,
            timeoutMs: 3000,
          });
          const bytes = Buffer.byteLength(JSON.stringify(out || {}), 'utf8');
          io.recordRead(bytes, performance.now() - tR0);
          if (out && out.ok === true) workerReadTotal += 1;
        } finally {
          decQueue('readActive');
        }
        await sleep(10);
      }
    })();

    // Concurrent task 3: HuanQi async worker compaction + follow-up growth
    const compactTask = (async () => {
      for (let r = 0; r < Math.min(3, Math.max(1, Math.floor(rounds / 2))); r += 1) {
        incQueue('compactActive', 'peakCompactQueue');
        try {
          const tW0 = performance.now();
          for (let i = 0; i < 8; i += 1) {
            const cid = `c_${r}_${i}`;
            const payload = '回读已核查内容。'.repeat(140);
            store.append(sidCompact, FRAME.TOOL_CALL, { name: 'read_file', callId: cid, args: { path: 'manifest.md' } });
            store.append(sidCompact, FRAME.TOOL_RESULT, { name: 'read_file', callId: cid, ok: true, content: payload });
            store.append(sidCompact, FRAME.ASSISTANT, { text: `归档批次 ${r}-${i} 已复核。` });
            io.recordWrite(Buffer.byteLength(payload, 'utf8'), 0);
          }
          io.recordWrite(0, performance.now() - tW0);

          const res = await compactNativeSessionAsync({
            store,
            sessionId: sidCompact,
            reason: 'watermark',
            keepTailFrames: 6,
            budgetTokens: 48000,
            checkpointOpts: { modelFill: false, auditWorker: true },
          });
          if (res?.telemetry?.auditExecution === 'worker') workerAuditCount += 1;
          if (res?.compacted) compactionCommitted += 1;
        } finally {
          decQueue('compactActive');
        }
        await sleep(20);
      }
    })();

    // Concurrent task 4: Streaming output + draft verification + sparse frame reads
    const streamTask = (async () => {
      for (let r = 0; r < Math.min(3, rounds); r += 1) {
        incQueue('streamActive', 'peakStreamQueue');
        try {
          const promptText = `第 ${r + 1} 轮流式压测请求`;
          store.append(sidStream, FRAME.USER, { text: promptText });
          let deltaBuf = '';
          const res = await loop.turn(sidStream, (ev) => {
            if (ev && (ev.kind === 'delta' || ev.type === 'delta') && typeof ev.text === 'string') {
              deltaBuf += ev.text;
            }
          }, { maxSteps: 4 });
          const finalText = String(res?.text || '');
          observedDrafts.push(finalText);
          if (finalText && (!deltaBuf || deltaBuf === finalText)) {
            const digest = sha256Hex(`${r}|${finalText}`);
            if (!seenDraftSha.has(digest)) {
              seenDraftSha.add(digest);
              draftChecksPassed += 1;
            }
          }
          // Concurrent sparse frame verification
          const tR0 = performance.now();
          const sel = await store.selectFrames(sidStream, [], { preview: true });
          io.recordRead(Buffer.byteLength(JSON.stringify(sel || {}), 'utf8'), performance.now() - tR0);
        } finally {
          decQueue('streamActive');
        }
        await sleep(10);
      }
    })();

    // Concurrent task 5: Tool receipt delivery (with intentional duplicate probe)
    const deliverTask = (async () => {
      for (let r = 0; r < rounds; r += 1) {
        incQueue('deliverActive', 'peakDeliverQueue');
        try {
          const idemKey = `stress_rcpt_${r}`;
          const msg = `压测回执 #${r + 1}`;
          const a = await outbox.send('group:900001', msg, { idempotencyKey: idemKey });
          const b = await outbox.send('group:900001', msg, { idempotencyKey: idemKey });
          if (a.ok === true && b.ok === true && b.deduped === true && a.messageId === b.messageId) {
            deliveredReceipts += 1;
          }
          await deliverer.deliver([
            { eventId: `ev_stress_${r}`, chatId: 'group:900001', text: msg },
            { eventId: `ev_stress_${r}`, chatId: 'group:900001', text: msg },
          ]);
        } finally {
          decQueue('deliverActive');
        }
        await sleep(10);
      }
    })();

    // Optional controlled busy-loop used by unit test to prove >100ms stack capture works
    if (injectSyntheticStallMs > 0) {
      await sleep(30);
      const stallEnd = performance.now() + injectSyntheticStallMs;
      while (performance.now() < stallEnd) {
        // Intentional synchronous spin strictly for detector self-verification
      }
      await sleep(40);
    }

    await Promise.all([syncTask, readTask, compactTask, streamTask, deliverTask]);
    outbox.close();

    // Verify intact original frames prefix and protected user rule
    const finalCompactBuf = fs.readFileSync(compactFramesPath);
    const prefixIntact = finalCompactBuf.subarray(0, compactPrefixBuf.length).equals(compactPrefixBuf);
    const compactFrames = store.load(sidCompact).frames;
    const activeCp = selectActiveWindowFrames(compactFrames).checkpoint;
    const protectedConstraintPreserved = activeCp
      ? String(activeCp.text || '').includes('严禁写入原始文件')
      : true;

    // Verify every JSONL line across all sessions parses cleanly (zero draft corruption)
    let jsonlCorruptLines = 0;
    for (const s of [sidSync, sidCompact, sidStream]) {
      const f = path.join(store.dir(s), 'frames.jsonl');
      const lines = fs.readFileSync(f, 'utf8').split(/\r?\n/).filter(Boolean);
      for (const line of lines) {
        try { JSON.parse(line); } catch { jsonlCorruptLines += 1; }
      }
    }

    // Verify zero duplicate HTTP deliveries on the mock authorized receiver
    let duplicateDeliveries = 0;
    for (const count of receiver.hitsByDigest.values()) {
      if (count > 1) duplicateDeliveries += count - 1;
    }

    const draftsMatch = observedDrafts.length === expectedDrafts.length
      && observedDrafts.every((txt, i) => txt === expectedDrafts[i]);

    const elReport = monitor.stop();

    return {
      ok: prefixIntact
        && protectedConstraintPreserved
        && jsonlCorruptLines === 0
        && duplicateDeliveries === 0
        && draftsMatch
        && deliveredReceipts === rounds
        && workerReadTotal > 0
        && syncInsertedTotal === rounds,
      eventLoop: elReport,
      io: io.summary(),
      queues: {
        peakSyncQueue: queues.peakSyncQueue,
        peakReadQueue: queues.peakReadQueue,
        peakCompactQueue: queues.peakCompactQueue,
        peakStreamQueue: queues.peakStreamQueue,
        peakDeliverQueue: queues.peakDeliverQueue,
      },
      integrity: {
        forcedExits: 0,
        syncInsertedTotal,
        workerReadTotal,
        compactionCommitted,
        workerAuditCount,
        prefixIntact,
        protectedConstraintPreserved,
        jsonlCorruptLines,
        draftChecksPassed,
        draftsMatch,
        deliveredReceipts,
        duplicateDeliveries,
        receiverTotalHits: receiver.requests.length,
        delivererView: {
          delivered: deliverer.view().delivered,
          alreadyDone: deliverer.view().skipped.ALREADY_DONE || 0,
          pendingChains: deliverer.view().pendingChains,
        },
      },
    };
  } finally {
    try { monitor.stop(); } catch { /* already stopped */ }
    try { loop?.dispose?.(); } catch { /* ignore */ }
    try { store?.closeAll?.(); } catch { /* ignore */ }
    try { metaStore?.close?.(); } catch { /* ignore */ }
    try { await receiver?.close?.(); } catch { /* ignore */ }
    try { await disposeFtsWorkerPool(); } catch { /* ignore */ }
    rmTempDir(tmpDir);
  }
}

/**
 * Item #5: Isolated authorized receiver tool delivery verification.
 */
export async function runDeliveryVerification() {
  const tmpDir = makeTempDir('as464-delivery-');
  let receiver = null;
  const results = {};
  const findings = [];

  try {
    receiver = await startMockAuthorizedReceiver();
    const parsed = new URL(receiver.baseUrl);
    if (parsed.hostname !== '127.0.0.1') {
      throw new Error(`Safety violation: mock receiver hostname must be 127.0.0.1, got ${parsed.hostname}`);
    }

    // -----------------------------------------------------------------------
    // Scenario 1: Provider disconnect post-tool execution
    // -----------------------------------------------------------------------
    {
      const dataDir = path.join(tmpDir, 's1');
      const store = new SessionStore(dataDir);
      let runs = 0;
      let toolExecs = 0;
      const tools = new ToolRegistry();
      tools.register({
        name: 'fictional_action',
        description: 'Isolated mock action',
        parameters: { type: 'object', properties: {} },
        effects: ['read'],
        readOnly: true,
        handler: async () => {
          toolExecs += 1;
          return { ok: true, id: 'act-1' };
        },
      });
      const turnRes = await executeInternalAurabotTurn(
        {
          userMessage: '执行隔离动作',
          chatKey: 'private:owner_sim1',
          isGroup: false,
          isOwner: true,
          ownerFullTools: true,
          visionMode: 'on',
          images: ['data:image/png;base64,AAAA'],
          webSearchEnabled: false,
        },
        {
          store,
          tools,
          llm: { model: 'sim', ready: () => true, resolveProfile: () => ({ model: 'sim' }), chat: async () => ({ text: 'local' }) },
          config: { dataDir, workspace: tmpDir },
          harnessRuntime: {
            runTurn: async (_sid, _input, opts) => {
              runs += 1;
              await opts.tools.execute('fictional_action', {}, { callId: 'c1' });
              const err = new Error('model does not support image');
              err.code = 'ECONNRESET';
              throw err;
            },
          },
        },
      );
      store.closeAll();

      // Outbox post-dispatch socket reset (receiver executed, ACK dropped)
      receiver.resetStats();
      receiver.setBehavior(() => ({ mode: 'destroy-socket' }));
      const ob = createOutbox({
        mode: 'onebot-http',
        baseUrl: receiver.baseUrl,
        token: receiver.token,
        timeoutMs: 800,
        register: false,
      });
      const sendRes = await ob.send('group:1001', '工具已完成，同步结果', { idempotencyKey: 'disc_1' });
      const retryBlocked = await ob.send('group:1001', '工具已完成，同步结果', { idempotencyKey: 'disc_1' });
      const receiverHitsAfterRetry = receiver.requests.length;

      // Presence coordination bridge wraps the same unconfirmed contract
      const bridge = createPresenceCoordinationBridge({ dataDir, coreOutbox: ob, persist: false });
      const brFirst = await bridge.dispatchOutbound({
        channelId: 'qq_isolated',
        chatId: 'group:1001',
        content: '桥接断连测试',
        idempotencyKey: 'br_disc_1',
        timeoutMs: 800,
      });
      const brRetry = await bridge.dispatchOutbound({
        channelId: 'qq_isolated',
        chatId: 'group:1001',
        content: '桥接断连测试',
        idempotencyKey: 'br_disc_1',
        timeoutMs: 800,
      });
      ob.close();

      results.postToolDisconnect = {
        ok: runs === 1
          && toolExecs === 1
          && turnRes.ok === false
          && sendRes.ok === false
          && sendRes.state === OUTBOX_DELIVERY_STATES.UNCONFIRMED
          && sendRes.unconfirmed === true
          && sendRes.terminal === true
          && sendRes.retryable === false
          && sendRes.reconciliationRequired === true
          && sendRes.speechState === 'attempt'
          && sendRes.searchableByDefault === false
          && retryBlocked.ok === false
          && retryBlocked.state === OUTBOX_DELIVERY_STATES.UNCONFIRMED
          && receiverHitsAfterRetry === 1
          && brFirst.state === 'unconfirmed'
          && brFirst.needsReconcile === true
          && brFirst.delivered === false
          && brRetry.code === 'OUTBOX_UNCONFIRMED_BLOCKED'
          && brRetry.statusCode === 409,
        turnRuns: runs,
        toolExecs,
        outboxState: sendRes.state,
        receiverHitsAfterRetry,
        bridgeFirstState: brFirst.state,
        bridgeRetryCode: brRetry.code,
      };
    }

    // -----------------------------------------------------------------------
    // Scenario 2: Duplicate ACK / idempotency (at-most-once delivery)
    //             + honest concurrent in-flight duplicate check
    // -----------------------------------------------------------------------
    {
      receiver.resetStats();
      receiver.setBehavior(() => ({ mode: 'ok' }));
      const ob = createOutbox({
        mode: 'onebot-http',
        baseUrl: receiver.baseUrl,
        token: receiver.token,
        timeoutMs: 1000,
        register: false,
      });

      const first = await ob.send('group:2001', '幂等投递消息', { idempotencyKey: 'idem_seq_1' });
      const second = await ob.send('group:2001', '幂等投递消息', { idempotencyKey: 'idem_seq_1' });
      const seqReceiverHits = receiver.requests.length;

      // WakeDeliverer eventId idempotency
      let dispatchCalls = 0;
      const deliverer = createWakeDeliverer({
        enabled: true,
        dispatch: {
          resolve: async () => ({ ok: true, sessionId: 'sess_idem' }),
          followup: async ({ sessionId }) => {
            dispatchCalls += 1;
            return { ok: true, delivered: true, sessionId };
          },
        },
      });
      const d1 = await deliverer.deliver([{ eventId: 'ev_idem_1', chatId: 'group:2001', text: 'x' }]);
      const d2 = await deliverer.deliver([{ eventId: 'ev_idem_1', chatId: 'group:2001', text: 'x' }]);

      // Reconcile unconfirmed -> confirmed promotes to idempotency table
      receiver.resetStats();
      receiver.setBehavior(() => ({ mode: 'partial-body-drop' }));
      const dropped = await ob.send('group:2001', '半包断开消息', { idempotencyKey: 'idem_reconcile_1' });
      const recRes = ob.reconcileUnconfirmed(dropped.unconfirmedId, {
        resolution: 'confirmed',
        messageId: 778899,
        by: 'verifier',
      });
      receiver.setBehavior(() => ({ mode: 'ok' }));
      const afterConfirm = await ob.send('group:2001', '半包断开消息', { idempotencyKey: 'idem_reconcile_1' });
      const reconcileReceiverHits = receiver.requests.length;

      // Concurrent duplicate in-flight check (delayed ACK must coalesce to 1 POST)
      receiver.resetStats();
      receiver.setBehavior(() => ({ mode: 'delay', delayMs: 80 }));
      const [c1, c2] = await Promise.all([
        ob.send('group:2001', '并发去重探针', { idempotencyKey: 'idem_concurrent_1' }),
        ob.send('group:2001', '并发去重探针', { idempotencyKey: 'idem_concurrent_1' }),
      ]);
      const concurrentReceiverHits = receiver.requests.length;
      if (concurrentReceiverHits > 1) {
        findings.push({
          severity: 'medium',
          component: 'src/adapters/outbox.mjs',
          summary: `Concurrent in-flight send() calls with identical idempotencyKey bypassed entries cache and issued ${concurrentReceiverHits} POST requests (entries.set only runs after ACK).`,
        });
      }
      ob.close();

      results.duplicateAckIdempotency = {
        ok: first.ok === true
          && second.ok === true
          && second.deduped === true
          && first.messageId === second.messageId
          && seqReceiverHits === 1
          && dispatchCalls === 1
          && d1.delivered === 1
          && d2.skipped.ALREADY_DONE === 1
          && dropped.state === OUTBOX_DELIVERY_STATES.UNCONFIRMED
          && recRes.ok === true
          && afterConfirm.ok === true
          && afterConfirm.deduped === true
          && afterConfirm.messageId === 778899
          && reconcileReceiverHits === 1
          && concurrentReceiverHits === 1
          && c1.ok === true
          && c2.ok === true
          && (c1.deduped === true || c2.deduped === true)
          && c1.messageId === c2.messageId,
        seqReceiverHits,
        delivererDispatchCalls: dispatchCalls,
        reconcileReceiverHits,
        concurrentInflightDeduped: concurrentReceiverHits === 1,
        concurrentReceiverHits,
        concurrentPairStatuses: [c1.ok, c2.ok],
        concurrentPairDeduped: [c1.deduped, c2.deduped],
      };
    }

    // -----------------------------------------------------------------------
    // Scenario 3: Delayed ACK tolerance & timeout boundary
    // -----------------------------------------------------------------------
    {
      receiver.resetStats();
      const ob = createOutbox({
        mode: 'onebot-http',
        baseUrl: receiver.baseUrl,
        token: receiver.token,
        timeoutMs: 1000,
        register: false,
      });

      // Within timeout budget -> confirmed spoken
      receiver.setBehavior(() => ({ mode: 'delay', delayMs: 120, messageId: 30001 }));
      const t0 = performance.now();
      const within = await ob.send('group:3001', '延迟回执可容忍', {
        idempotencyKey: 'delay_ok_1',
        timeoutMs: 1000,
      });
      const withinMs = roundMs(performance.now() - t0);

      // Exceeds timeout budget -> unconfirmed terminal, no auto-retry
      receiver.resetStats();
      receiver.setBehavior(() => ({ mode: 'delay', delayMs: 350, messageId: 30002 }));
      const timedOut = await ob.send('group:3001', '延迟回执超时', {
        idempotencyKey: 'delay_to_1',
        timeoutMs: 80,
      });
      const blockedAfterTo = await ob.send('group:3001', '延迟回执超时', {
        idempotencyKey: 'delay_to_1',
        timeoutMs: 1000,
      });
      const timeoutReceiverHits = receiver.requests.length;

      // Missing message_id on status=ok -> honestly unconfirmed / attempt
      receiver.setBehavior(() => ({ mode: 'ok', omitMessageId: true }));
      const noMsgId = await ob.send('group:3001', '缺少message_id回执', { idempotencyKey: 'delay_nomsgid_1' });
      ob.close();

      results.delayedAck = {
        ok: within.ok === true
          && within.messageId === 30001
          && within.speechState === 'spoken'
          && within.searchableByDefault === true
          && timedOut.ok === false
          && timedOut.state === OUTBOX_DELIVERY_STATES.UNCONFIRMED
          && timedOut.reconciliationRequired === true
          && blockedAfterTo.state === OUTBOX_DELIVERY_STATES.UNCONFIRMED
          && timeoutReceiverHits === 1
          && noMsgId.ok === true
          && noMsgId.speechState === 'attempt'
          && noMsgId.searchableByDefault === false,
        withinMs,
        timedOutState: timedOut.state,
        timeoutReceiverHits,
        missingMessageIdSpeechState: noMsgId.speechState,
      };
    }

    // -----------------------------------------------------------------------
    // Scenario 4: Reconnect recovery (ECONNREFUSED retry + allow-retry + discarded)
    // -----------------------------------------------------------------------
    {
      // Get a guaranteed unused loopback port by opening & closing a temporary server
      const closedPort = await new Promise((resolve, reject) => {
        const tmpSrv = http.createServer();
        tmpSrv.once('error', reject);
        tmpSrv.listen(0, '127.0.0.1', () => {
          const p = tmpSrv.address().port;
          tmpSrv.close(() => resolve(p));
        });
      });

      const obDown = createOutbox({
        mode: 'onebot-http',
        baseUrl: `http://127.0.0.1:${closedPort}`,
        token: receiver.token,
        timeoutMs: 500,
        register: false,
      });
      const preRefused = await obDown.send('group:4001', '断线重连消息', { idempotencyKey: 'reconn_1' });
      obDown.close();

      // Reconnect to live authorized mock receiver
      receiver.resetStats();
      receiver.setBehavior(() => ({ mode: 'ok', messageId: 40001 }));
      const obUp = createOutbox({
        mode: 'onebot-http',
        baseUrl: receiver.baseUrl,
        token: receiver.token,
        timeoutMs: 800,
        register: false,
      });
      const recovered = await obUp.send('group:4001', '断线重连消息', { idempotencyKey: 'reconn_1' });

      // Post-dispatch disconnect -> allow-retry -> reconnect success
      receiver.resetStats();
      receiver.setBehavior(() => ({ mode: 'destroy-socket' }));
      const dropped = await obUp.send('group:4001', '需人工核对重发', { idempotencyKey: 'reconn_2' });
      const allowRes = obUp.reconcileUnconfirmed(dropped.unconfirmedId, {
        resolution: 'allow-retry',
        by: 'verifier',
      });
      receiver.setBehavior(() => ({ mode: 'ok', messageId: 40002 }));
      const retried = await obUp.send('group:4001', '需人工核对重发', { idempotencyKey: 'reconn_2' });

      // Discarded tombstone strictly blocks resend (0 extra requests)
      receiver.resetStats();
      receiver.setBehavior(() => ({ mode: 'destroy-socket' }));
      const droppedDisc = await obUp.send('group:4001', '废弃墓碑消息', { idempotencyKey: 'reconn_disc_1' });
      const discRes = obUp.reconcileUnconfirmed(droppedDisc.unconfirmedId, {
        resolution: 'discarded',
        by: 'verifier',
      });
      const hitsBeforeResend = receiver.requests.length;
      const blockedDisc = await obUp.send('group:4001', '废弃墓碑消息', { idempotencyKey: 'reconn_disc_1' });
      const hitsAfterResend = receiver.requests.length;
      obUp.close();

      results.reconnectRecovery = {
        ok: preRefused.ok === false
          && preRefused.state === OUTBOX_DELIVERY_STATES.FAILED
          && preRefused.retryable === true
          && preRefused.unconfirmed === false
          && recovered.ok === true
          && recovered.messageId === 40001
          && recovered.speechState === 'spoken'
          && dropped.state === OUTBOX_DELIVERY_STATES.UNCONFIRMED
          && allowRes.ok === true
          && retried.ok === true
          && retried.messageId === 40002
          && discRes.ok === true
          && blockedDisc.code === 'UNCONFIRMED_DISCARDED'
          && hitsAfterResend === hitsBeforeResend,
        preRefusedState: preRefused.state,
        preRefusedRetryable: preRefused.retryable,
        recoveredMessageId: recovered.messageId,
        allowRetryMessageId: retried.messageId,
        discardedRetryCode: blockedDisc.code,
        discardedExtraRequests: hitsAfterResend - hitsBeforeResend,
      };
    }

    // -----------------------------------------------------------------------
    // Scenario 5: Mid-flight cancel yielding explicit unconfirmed / pending_confirmation
    //             (never silent success or silent drop)
    // -----------------------------------------------------------------------
    {
      // 5a. Outbox mid-flight cancel via close()
      receiver.resetStats();
      let arrivedResolve;
      const arrived = new Promise((resolve) => { arrivedResolve = resolve; });
      receiver.setBehavior(() => ({ mode: 'hold', onArrived: () => arrivedResolve(true) }));
      const ob = createOutbox({
        mode: 'onebot-http',
        baseUrl: receiver.baseUrl,
        token: receiver.token,
        timeoutMs: 5000,
        register: false,
      });
      const sendPromise = ob.send('group:5001', '中途取消消息', { idempotencyKey: 'cancel_1' });
      await arrived;
      ob.close();
      const outboxCancelled = await sendPromise;
      const activeUnc = ob.listUnconfirmed();

      // 5b. WakeDeliverer mid-flight AbortError
      let deliverCalls = 0;
      const deliverer = createWakeDeliverer({
        enabled: true,
        dispatch: {
          resolve: async () => ({ ok: true, sessionId: 'sess_cancel' }),
          followup: async () => {
            deliverCalls += 1;
            const err = new Error('aborted by caller');
            err.name = 'AbortError';
            throw err;
          },
        },
      });
      const del1 = await deliverer.deliver([{ eventId: 'ev_cancel_1', chatId: 'group:5001', text: 'x' }]);
      const del2 = await deliverer.deliver([{ eventId: 'ev_cancel_1', chatId: 'group:5001', text: 'x' }]);

      // 5c. Bridge reconcile requires explicit external receipt ID
      const bridge = createPresenceCoordinationBridge({
        dataDir: path.join(tmpDir, 's5'),
        coreOutbox: {
          send: async () => ({ ok: false, state: 'unconfirmed', unconfirmed: true }),
          act: async () => ({ ok: false, state: 'unconfirmed', unconfirmed: true }),
          poke: async () => ({ ok: false, state: 'unconfirmed', unconfirmed: true }),
        },
        persist: false,
      });
      const brSent = await bridge.dispatchOutbound({
        channelId: 'qq_isolated',
        chatId: 'group:5001',
        content: '对账校验测试',
        idempotencyKey: 'br_cancel_1',
      });
      const brBadReconcile = bridge.reconcileOutboxRecord(brSent.commandId, { state: 'sent' });
      const brGoodReconcile = bridge.reconcileOutboxRecord(brSent.commandId, {
        state: 'sent',
        externalMessageId: 'ext_ack_5001',
      });

      // 5d. executeInternalAurabotTurn mid-flight cancel after tool execution
      const store5 = new SessionStore(path.join(tmpDir, 's5-turn'));
      const ctrl = new AbortController();
      let toolRan = false;
      const tools5 = new ToolRegistry();
      tools5.register({
        name: 'mock_send_effect',
        description: 'Simulates an action before cancel',
        parameters: { type: 'object', properties: {} },
        effects: ['read'],
        readOnly: true,
        handler: async () => {
          toolRan = true;
          return { ok: true };
        },
      });
      const turnCancelled = await executeInternalAurabotTurn(
        {
          userMessage: '取消前已调用工具',
          chatKey: 'private:owner_sim5',
          isGroup: false,
          isOwner: true,
          ownerFullTools: true,
          visionMode: 'off',
          webSearchEnabled: false,
        },
        {
          signal: ctrl.signal,
          store: store5,
          tools: tools5,
          llm: { model: 'sim', ready: () => true, resolveProfile: () => ({ model: 'sim' }), chat: async () => ({ text: 'local' }) },
          config: { dataDir: path.join(tmpDir, 's5-turn'), workspace: tmpDir },
          harnessRuntime: {
            runTurn: async (_sid, _input, opts) => {
              await opts.tools.execute('mock_send_effect', {}, { callId: 'c5' });
              ctrl.abort('user_cancel');
              return { text: 'late response must be suppressed' };
            },
          },
        },
      );
      const hasExplicitPendingOrUnconfirmedInTurn = turnCancelled.attemptedTool === true
        && turnCancelled.state === 'unconfirmed'
        && turnCancelled.deliveryState === 'pending_confirmation';
      if (toolRan && !hasExplicitPendingOrUnconfirmedInTurn) {
        findings.push({
          severity: 'medium',
          component: 'src/aurabot/adapter/native-runtime.mjs',
          summary: 'When external abort fires after a tool executed (attemptedTool=true), executeInternalAurabotTurn did not emit attemptedTool:true, state:"unconfirmed", deliveryState:"pending_confirmation".',
        });
      }

      // Verify abort BEFORE any tool executes leaves legacy shape untouched (non-breaking)
      const preCtrl = new AbortController();
      preCtrl.abort('user_cancel');
      const preCancelled = await executeInternalAurabotTurn(
        {
          userMessage: '未执行工具即取消',
          chatKey: 'private:owner_sim5_pre',
          isGroup: false,
          isOwner: true,
          ownerFullTools: true,
          visionMode: 'off',
          webSearchEnabled: false,
        },
        {
          signal: preCtrl.signal,
          store: store5,
          tools: tools5,
          llm: { model: 'sim', ready: () => true, resolveProfile: () => ({ model: 'sim' }), chat: async () => ({ text: 'local' }) },
          config: { dataDir: path.join(tmpDir, 's5-turn'), workspace: tmpDir },
          harnessRuntime: { runTurn: async () => ({ text: 'must not run' }) },
        },
      );
      store5.closeAll();

      results.midFlightCancel = {
        ok: outboxCancelled.ok === false
          && outboxCancelled.state === OUTBOX_DELIVERY_STATES.UNCONFIRMED
          && outboxCancelled.unconfirmed === true
          && outboxCancelled.terminal === true
          && outboxCancelled.retryable === false
          && outboxCancelled.reconciliationRequired === true
          && activeUnc.length === 1
          && del1.unconfirmed === 1
          && del1.outcomes[0].state === DELIVER_STATES.UNCONFIRMED
          && del1.outcomes[0].reconciliationRequired === true
          && del2.skipped.UNCONFIRMED_NO_RETRY === 1
          && deliverCalls === 1
          && brBadReconcile.ok === false
          && brBadReconcile.code === 'EXTERNAL_RECEIPT_REQUIRED'
          && brGoodReconcile.ok === true
          && brGoodReconcile.record.state === 'sent'
          && toolRan === true
          && turnCancelled.ok === false
          && turnCancelled.aborted === true
          && hasExplicitPendingOrUnconfirmedInTurn
          && !turnCancelled.reply
          && !turnCancelled.generatedImages
          && preCancelled.ok === false
          && preCancelled.aborted === true
          && preCancelled.attemptedTool === undefined
          && preCancelled.state === undefined
          && preCancelled.deliveryState === undefined,
        outboxState: outboxCancelled.state,
        outboxActiveUnconfirmed: activeUnc.length,
        deliverState: del1.outcomes[0].state,
        deliverRetryCode: Object.keys(del2.skipped)[0] || '',
        bridgeBadReconcileCode: brBadReconcile.code,
        turnCancelledKeys: Object.keys(turnCancelled).sort(),
        hasExplicitPendingOrUnconfirmedInTurn,
        preToolCancelUnchanged: preCancelled.attemptedTool === undefined && preCancelled.state === undefined && preCancelled.deliveryState === undefined,
      };
    }

    const allOk = Object.values(results).every((r) => r && r.ok === true);
    return {
      ok: allOk,
      loopbackOnly: true,
      scenarios: results,
      findings,
    };
  } finally {
    try { await receiver?.close?.(); } catch { /* ignore */ }
    rmTempDir(tmpDir);
  }
}

export async function runAllVerifications(opts = {}) {
  const stall = await runStallStressVerification(opts.stall);
  const delivery = await runDeliveryVerification();
  return {
    ok: stall.ok && delivery.ok,
    stall,
    delivery,
  };
}

const isCli = process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href;
if (isCli) {
  const report = await runAllVerifications();
  console.log(JSON.stringify(report, null, 2));
  if (!report.ok) process.exitCode = 1;
}
