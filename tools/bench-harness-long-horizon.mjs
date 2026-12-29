#!/usr/bin/env node
// tools/bench-harness-long-horizon.mjs
// Wave 6 (W6.6 / DS10): Reproducible 60-100 turn multi-seed chaos & endurance benchmark
// exercising AgentSoul Harness v4.0 end-to-end with zero new dependencies.

import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

import {
  RUN_STATUS,
  createTaskRunManager,
  isSuccessfulRun,
} from '../src/harness/task-run.mjs';
import {
  computeExecKey,
  createToolExecutor,
} from '../src/harness/tool-executor.mjs';
import { createTaskWatchdog } from '../src/harness/watchdog.mjs';
import { createRunStore } from '../src/harness/run-store.mjs';
import {
  createCheckpoint,
  verifyCheckpoint,
} from '../src/harness/checkpoint.mjs';
import {
  computeSnapshotHash,
  createReviewEngine,
  verifyReviewReceipt,
} from '../src/harness/review-engine.mjs';
import { createGitService } from '../src/harness/git-service.mjs';
import { createWorktreeManager } from '../src/harness/worktrees.mjs';
import {
  OwnershipError,
  createOwnershipService,
} from '../src/harness/ownership.mjs';
import {
  createInMemoryToolLogStub,
  extractToolDigest,
  renderToolPointer,
  resolveKnownToolDigest,
  shouldFoldToolOutput,
} from '../src/tools/digest-protocol.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import {
  compactNativeSession,
  estimateContextTokens,
  prepareHarnessContext,
} from '../src/agent/context-manager.mjs';
import { LlmClient } from '../src/llm/client.mjs';

const DEFAULT_BASE_SEED = 41001;
const DEFAULT_TURNS = 80;
const DEFAULT_SEEDS = 3;
const CONTEXT_BUDGET_TOKENS = 6_000;
const CONTEXT_BOUND_HARD_CAP = 12_000;
const HEAP_DELTA_LIMIT_MB = 150;

// ---------------------------------------------------------------------------
// Deterministic Seeded PRNG (Mulberry32 — zero Math.random usage)
// ---------------------------------------------------------------------------

export function createSeededPrng(seed) {
  let state = (Number(seed) >>> 0) || 1;
  const next = () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  return {
    next,
    nextInt(min, max) {
      const lo = Math.ceil(min);
      const hi = Math.floor(max);
      if (hi <= lo) return lo;
      return lo + Math.floor(next() * (hi - lo + 1));
    },
    pick(list) {
      if (!Array.isArray(list) || list.length === 0) return undefined;
      return list[Math.floor(next() * list.length)];
    },
    shuffle(list) {
      const out = list.slice();
      for (let i = out.length - 1; i > 0; i -= 1) {
        const j = Math.floor(next() * (i + 1));
        const tmp = out[i];
        out[i] = out[j];
        out[j] = tmp;
      }
      return out;
    },
  };
}

function sha256Hex(text) {
  return crypto.createHash('sha256').update(String(text ?? ''), 'utf8').digest('hex');
}

function sha256File(filePath) {
  if (!filePath || !fs.existsSync(filePath)) return null;
  return crypto.createHash('sha256').update(fs.readFileSync(filePath)).digest('hex');
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function closeSessionStoreFds(sessionStore) {
  if (!sessionStore || !sessionStore.fds) return;
  for (const entry of sessionStore.fds.values()) {
    try {
      if (entry && entry.fd !== undefined) fs.closeSync(entry.fd);
    } catch {
      // ignore close errors on cleanup
    }
  }
  sessionStore.fds.clear();
}

async function removeDirWithRetry(dirPath, retries = 8) {
  for (let i = 0; i < retries; i += 1) {
    try {
      if (fs.existsSync(dirPath)) {
        fs.rmSync(dirPath, { recursive: true, force: true });
      }
      if (!fs.existsSync(dirPath)) return true;
    } catch {
      // Windows handle release lag: wait briefly and retry
    }
    await sleep(30 * (i + 1));
  }
  return !fs.existsSync(dirPath);
}

// ---------------------------------------------------------------------------
// Strict OpenAI Protocol Validator (DS8.5)
// ---------------------------------------------------------------------------

export function validateOpenAIProtocolMessages(messages) {
  const errors = [];
  if (!Array.isArray(messages) || messages.length === 0) {
    return { ok: false, errors: ['messages must be a non-empty array'] };
  }

  let pendingCallIds = null;
  let seenCallIdsInGroup = null;

  for (let i = 0; i < messages.length; i += 1) {
    const msg = messages[i];
    if (!msg || typeof msg !== 'object' || typeof msg.role !== 'string') {
      errors.push(`msg[${i}]: missing role or non-object`);
      continue;
    }

    if (msg.role === 'tool') {
      const cid = msg.tool_call_id;
      if (!cid || typeof cid !== 'string') {
        errors.push(`msg[${i}]: tool message missing tool_call_id`);
        continue;
      }
      if (!pendingCallIds || !pendingCallIds.has(cid)) {
        errors.push(`msg[${i}]: orphaned or unexpected tool_call_id "${cid}"`);
        continue;
      }
      if (seenCallIdsInGroup.has(cid)) {
        errors.push(`msg[${i}]: duplicate tool response for tool_call_id "${cid}"`);
        continue;
      }
      seenCallIdsInGroup.add(cid);
      pendingCallIds.delete(cid);
      if (pendingCallIds.size === 0) {
        pendingCallIds = null;
        seenCallIdsInGroup = null;
      }
      continue;
    }

    // Any non-tool message while tool results are still pending is a protocol 400 error.
    if (pendingCallIds && pendingCallIds.size > 0) {
      errors.push(
        `msg[${i}] (${msg.role}): truncated tool_call group missing results for [${Array.from(pendingCallIds).join(', ')}]`,
      );
      pendingCallIds = null;
      seenCallIdsInGroup = null;
    }

    if (msg.role === 'assistant' && Array.isArray(msg.tool_calls) && msg.tool_calls.length > 0) {
      pendingCallIds = new Set();
      seenCallIdsInGroup = new Set();
      for (let j = 0; j < msg.tool_calls.length; j += 1) {
        const tc = msg.tool_calls[j];
        if (!tc || typeof tc.id !== 'string' || !tc.id.trim()) {
          errors.push(`msg[${i}].tool_calls[${j}]: missing call id`);
          continue;
        }
        if (!tc.function || typeof tc.function.name !== 'string' || !tc.function.name.trim()) {
          errors.push(`msg[${i}].tool_calls[${j}]: missing function.name`);
          continue;
        }
        if (pendingCallIds.has(tc.id)) {
          errors.push(`msg[${i}].tool_calls[${j}]: duplicate call id "${tc.id}" inside same assistant message`);
          continue;
        }
        pendingCallIds.add(tc.id);
      }
      if (pendingCallIds.size === 0) {
        pendingCallIds = null;
        seenCallIdsInGroup = null;
      }
    }
  }

  if (pendingCallIds && pendingCallIds.size > 0) {
    errors.push(
      `end-of-messages: unclosed tool_call group missing results for [${Array.from(pendingCallIds).join(', ')}]`,
    );
  }

  return { ok: errors.length === 0, errors };
}

// ---------------------------------------------------------------------------
// Deterministic Local OpenAI-Compatible HTTP Fixture Server
// ---------------------------------------------------------------------------

async function startDeterministicLlmServer(transportPlan) {
  let currentTurn = 0;
  let currentStep = 0;
  const attemptByKey = new Map();
  const stats = {
    totalHttpRequests: 0,
    protocol400Errors: 0,
    protocolErrorSamples: [],
    transport429Injected: 0,
    transport5xxInjected: 0,
    maxMessagesSeen: 0,
  };

  const server = http.createServer((req, res) => {
    if (req.method !== 'POST' || !String(req.url || '').includes('/chat/completions')) {
      res.writeHead(404, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: { message: 'not found' } }));
      return;
    }

    const chunks = [];
    req.on('data', (c) => chunks.push(c));
    req.on('end', () => {
      stats.totalHttpRequests += 1;
      let body;
      try {
        body = JSON.parse(Buffer.concat(chunks).toString('utf8'));
      } catch {
        stats.protocol400Errors += 1;
        res.writeHead(400, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ error: { message: 'invalid JSON body', type: 'protocol_error' } }));
        return;
      }

      const msgs = Array.isArray(body.messages) ? body.messages : [];
      if (msgs.length > stats.maxMessagesSeen) stats.maxMessagesSeen = msgs.length;

      const proto = validateOpenAIProtocolMessages(msgs);
      if (!proto.ok) {
        stats.protocol400Errors += 1;
        if (stats.protocolErrorSamples.length < 5) {
          stats.protocolErrorSamples.push({ turn: currentTurn, step: currentStep, errors: proto.errors });
        }
        res.writeHead(400, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({
          error: {
            message: `protocol validation failed: ${proto.errors.join('; ')}`,
            type: 'invalid_request_error',
          },
        }));
        return;
      }

      const key = `${currentTurn}:${currentStep}`;
      const attempt = (attemptByKey.get(key) || 0) + 1;
      attemptByKey.set(key, attempt);

      const faultList = transportPlan.get(key);
      if (Array.isArray(faultList) && attempt <= faultList.length) {
        const statusCode = faultList[attempt - 1];
        if (statusCode === 429) stats.transport429Injected += 1;
        else if (statusCode >= 500) stats.transport5xxInjected += 1;

        res.writeHead(statusCode, {
          'Content-Type': 'application/json',
          ...(statusCode === 429 ? { 'Retry-After': '0' } : {}),
        });
        res.end(JSON.stringify({
          error: {
            message: statusCode === 429 ? 'rate limit exceeded (chaos fault)' : 'transient upstream unavailable (chaos fault)',
            code: statusCode,
          },
        }));
        return;
      }

      const replyText = `ACK turn=${currentTurn} step=${currentStep} msgs=${msgs.length}`;
      const responsePayload = {
        id: `chatcmpl_t${currentTurn}_s${currentStep}_a${attempt}`,
        object: 'chat.completion',
        created: 1700000000 + currentTurn,
        model: body.model || 'bench-deterministic-v4',
        choices: [
          {
            index: 0,
            message: {
              role: 'assistant',
              content: replyText,
            },
            finish_reason: 'stop',
          },
        ],
        usage: {
          prompt_tokens: Math.max(10, msgs.length * 16),
          completion_tokens: 18,
          total_tokens: Math.max(10, msgs.length * 16) + 18,
        },
      };
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify(responsePayload));
    });
  });

  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => resolve());
  });

  const addr = server.address();
  const baseUrl = `http://127.0.0.1:${addr.port}/v1`;

  return {
    baseUrl,
    stats,
    setTurnStep(turn, step) {
      currentTurn = turn;
      currentStep = step;
    },
    async close() {
      await new Promise((resolve) => server.close(() => resolve()));
    },
  };
}

// ---------------------------------------------------------------------------
// Deterministic Chaos Plan Builder
// ---------------------------------------------------------------------------

function buildChaosPlan(turns, prng) {
  const clampTurn = (t) => Math.max(2, Math.min(turns - 2, Math.floor(t)));

  // Pick deterministic, non-overlapping milestone turns across 60..100 turns.
  const repeatFailureTurns = [
    clampTurn(Math.floor(turns * 0.22) + prng.nextInt(0, 2)),
    clampTurn(Math.floor(turns * 0.62) + prng.nextInt(0, 2)),
  ];
  const transportFaultTurns = [
    { turn: clampTurn(Math.floor(turns * 0.16)), codes: [429] },
    { turn: clampTurn(Math.floor(turns * 0.34)), codes: [503] },
    { turn: clampTurn(Math.floor(turns * 0.54)), codes: [429, 429] },
  ];
  const timeoutTurns = [
    { turn: clampTurn(Math.floor(turns * 0.28)), kind: 'readonly_late_resolve' },
    { turn: clampTurn(Math.floor(turns * 0.68)), kind: 'side_effect_late_resolve' },
  ];
  const crashTurns = [
    { turn: clampTurn(Math.floor(turns * 0.42)), corruptLatestCheckpoint: false },
    { turn: clampTurn(Math.floor(turns * 0.76)), corruptLatestCheckpoint: true },
  ];
  const ownershipTurn = clampTurn(Math.floor(turns * 0.48));
  const reviewTurn = clampTurn(Math.floor(turns * 0.86));
  const giantOutputTurns = new Set([
    clampTurn(Math.floor(turns * 0.12)),
    clampTurn(Math.floor(turns * 0.30)),
    clampTurn(Math.floor(turns * 0.58)),
    clampTurn(Math.floor(turns * 0.82)),
  ]);

  const transportMap = new Map();
  for (const tf of transportFaultTurns) {
    transportMap.set(`${tf.turn}:1`, tf.codes);
  }

  return {
    repeatFailureTurns,
    repeatFailureSet: new Set(repeatFailureTurns),
    transportFaultTurns,
    transportMap,
    timeoutTurns,
    timeoutMap: new Map(timeoutTurns.map((x) => [x.turn, x])),
    crashTurns,
    crashMap: new Map(crashTurns.map((x) => [x.turn, x])),
    ownershipTurn,
    reviewTurn,
    giantOutputTurns,
    reviewExtraRound: prng.nextInt(0, 1) === 1,
  };
}

// ---------------------------------------------------------------------------
// Real Temporary Git Repo Bootstrap for Worktree + Ownership + Review Tests
// ---------------------------------------------------------------------------

async function initTempGitRepo(gitService, rootDir) {
  const repoDir = path.join(rootDir, 'repo');
  const worktreesRoot = path.join(rootDir, 'worktrees');
  const registryPath = path.join(rootDir, 'worktree-registry.json');
  fs.mkdirSync(path.join(repoDir, 'src', 'module-a'), { recursive: true });
  fs.mkdirSync(path.join(repoDir, 'src', 'module-b'), { recursive: true });
  fs.mkdirSync(worktreesRoot, { recursive: true });

  const initRes = await gitService.exec(repoDir, ['init', '-b', 'main']);
  if (!initRes.ok) throw new Error(`git init failed: ${initRes.stderr}`);
  // Write local test repo identity directly into .git/config to avoid spawning 3 extra git processes.
  fs.appendFileSync(
    path.join(repoDir, '.git', 'config'),
    '\n[user]\n\tname = Harness Bench\n\temail = bench@agentsoul.local\n[core]\n\tautocrlf = false\n',
    'utf8',
  );

  fs.writeFileSync(
    path.join(repoDir, 'src', 'module-a', 'core.mjs'),
    'export function computeScore(x) {\n  return x * 2;\n}\n',
    'utf8',
  );
  fs.writeFileSync(
    path.join(repoDir, 'src', 'module-b', 'helper.mjs'),
    'export function formatTag(v) {\n  return `tag:${v}`;\n}\n',
    'utf8',
  );
  fs.writeFileSync(path.join(repoDir, 'README.md'), '# Chaos Bench Repo\n', 'utf8');

  await gitService.exec(repoDir, ['add', '-A']);
  const initCommit = await gitService.commit(repoDir, { message: 'chore: seed baseline' });
  if (!initCommit.ok) throw new Error(`initial git commit failed: ${initCommit.stderr}`);

  // Create dedicated integration target branch so main stays protected and untouched.
  const brRes = await gitService.exec(repoDir, ['branch', 'integration', initCommit.sha]);
  if (!brRes.ok) throw new Error(`create integration branch failed: ${brRes.stderr}`);

  // Leave an uncommitted local draft in main worktree to assert zero main-worktree pollution.
  const draftPath = path.join(repoDir, 'LOCAL_DRAFT.txt');
  const draftContent = 'uncommitted user draft must survive untouched\n';
  fs.writeFileSync(draftPath, draftContent, 'utf8');

  return {
    repoDir,
    worktreesRoot,
    registryPath,
    initialSha: initCommit.sha,
    draftPath,
    draftHash: sha256Hex(draftContent),
  };
}

// ---------------------------------------------------------------------------
// Single-Seed End-to-End Long-Horizon Chaos Runner
// ---------------------------------------------------------------------------

export async function runSingleSeedChaos({
  seed = DEFAULT_BASE_SEED,
  turns = DEFAULT_TURNS,
} = {}) {
  const startedAt = Date.now();
  const prng = createSeededPrng(seed);
  const plan = buildChaosPlan(turns, prng);

  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), `w6-chaos-s${seed}-`));
  const dbPath = path.join(tmpDir, 'harness.sqlite');
  const journalDir = path.join(tmpDir, 'journals');
  const sessionDataDir = path.join(tmpDir, 'sessions-data');
  const scratchFilesDir = path.join(tmpDir, 'workspace-files');
  fs.mkdirSync(scratchFilesDir, { recursive: true });

  const llmServer = await startDeterministicLlmServer(plan.transportMap);
  const gitService = createGitService();
  const repoInfo = await initTempGitRepo(gitService, tmpDir);
  const ownership = createOwnershipService();
  const worktrees = createWorktreeManager({
    gitService,
    ownership,
    worktreesRoot: repoInfo.worktreesRoot,
    registryPath: repoInfo.registryPath,
  });

  const sessionStore = new SessionStore(sessionDataDir);
  const sessionId = `chaos_s${seed}`;
  sessionStore.create(repoInfo.repoDir, 'engineering-implementer', { id: sessionId, title: `Chaos Seed ${seed}` });

  const toolLog = createInMemoryToolLogStub();
  const llm = new LlmClient({
    protocol: 'openai',
    provider: 'custom-bench',
    baseUrl: llmServer.baseUrl,
    apiKey: 'mock-bench-api-key',
    model: 'bench-deterministic-v4',
    stream: false,
    maxTokens: 256,
    contextWindow: 32_768,
  });

  let runStore = null;
  let runManager = null;
  let watchdog = null;
  let executor = null;

  const runId = `run_chaos_s${seed}`;
  const expectedToolRecords = []; // { execKey, ptr, expectedHash, turn, callId, toolName }
  const repeatedFailureCounts = new Map(); // groupKey -> actual handler executions
  const faultLedger = [];
  const watchdogEvents = [];
  const activeContextTokenSamples = [];
  const heapSamplesMB = [];

  let totalToolExecutions = 0;
  let parallelBatchesExecuted = 0;
  let reusedCallIdCalls = 0;
  let lateTimeoutEvents = 0;
  let lateSettlementObserved = 0;
  let lateSettlementCorruptions = 0;
  let transportRetriesObserved = 0;
  let transportRetriesRecovered = 0;
  let compactionCount = 0;
  let crashInjections = 0;
  let crashRecoveries = 0;
  let journalTailRepairs = 0;
  let corruptCheckpointRollbacks = 0;
  let reviewAttempts = 0;
  let reviewConvergences = 0;
  let reviewRoundsTotal = 0;
  let reviewMalformedBlocked = 0;
  let reviewReceiptInvalidated = false;
  let ownershipConflictsBlocked = 0;
  let ownershipUnauthorizedWrites = 0;
  let worktreeCleanVerified = false;
  let mainDraftIntact = false;
  let stepCounter = 0;

  // Reusable factory to construct or cold-start rebuild harness execution stack.
  const bootHarnessStack = ({ coldStart = false } = {}) => {
    runStore = createRunStore({ dbPath, journalDir });
    runManager = createTaskRunManager({
      store: runStore,
      checkpointEverySteps: 5,
      keepCheckpoints: 3,
    });
    watchdog = createTaskWatchdog({
      store: runStore,
      runId,
      repeatFailureThreshold: 2,
      noProgressStepLimit: 64,
      onEvent: (ev) => watchdogEvents.push(ev),
    });

    const activeOwnerPolicy = {
      enforced: false,
      ownerId: null,
      repoId: null,
      workspaceId: null,
      leaseEpoch: null,
    };

    executor = createToolExecutor({
      runStore,
      watchdog,
      defaultTimeoutMs: 5000,
      checkOwnership: async ({ args }) => {
        if (!activeOwnerPolicy.enforced) return { ok: true };
        const target = args && args.path ? args.path : null;
        if (!target) return { ok: true };
        try {
          ownership.assertCanWrite(activeOwnerPolicy.ownerId, target, {
            repoId: activeOwnerPolicy.repoId,
            workspaceId: activeOwnerPolicy.workspaceId,
            leaseEpoch: activeOwnerPolicy.leaseEpoch,
          });
          return { ok: true };
        } catch (err) {
          return { ok: false, code: err.code || 'OWNERSHIP_CONFLICT', reason: err.message };
        }
      },
    });

    // Register deterministic tools covering read / write / exec / timeout / business-failure paths.
    executor.register({
      name: 'read_file',
      effect: 'read',
      concurrentSafe: true,
      handler: async (args) => {
        if (Number.isFinite(args.delayMs) && args.delayMs > 0) {
          await sleep(args.delayMs);
        }
        if (args.giantBytes && args.giantBytes > 0) {
          const lineCount = Math.max(10, Math.floor(args.giantBytes / 64));
          const lines = [];
          for (let i = 1; i <= lineCount; i += 1) {
            lines.push(`L${String(i).padStart(4, '0')} seed=${seed} turn=${args.turn} path=${args.path} payload=${'x'.repeat(24)}`);
          }
          return {
            path: args.path,
            startLine: 1,
            endLine: lineCount,
            totalLines: lineCount,
            content: lines.join('\n'),
          };
        }
        return {
          path: args.path,
          startLine: 1,
          endLine: 4,
          totalLines: 4,
          content: `file=${args.path}\nseed=${seed}\nturn=${args.turn}\ntoken=${args.token || 'ok'}`,
        };
      },
    });

    executor.register({
      name: 'write_file',
      effect: 'write',
      handler: async (args) => {
        const safeRel = String(args.path || 'out.txt').replace(/[^a-zA-Z0-9._/-]/g, '_');
        const abs = path.join(scratchFilesDir, safeRel);
        fs.mkdirSync(path.dirname(abs), { recursive: true });
        fs.writeFileSync(abs, String(args.content || ''), 'utf8');
        return {
          ok: true,
          path: safeRel,
          bytes: Buffer.byteLength(String(args.content || ''), 'utf8'),
          sha256: sha256Hex(args.content || ''),
        };
      },
    });

    executor.register({
      name: 'apply_patch',
      effect: 'write',
      handler: async (args) => {
        const groupKey = args.failureGroup || 'default';
        if (args.shouldFail === true) {
          repeatedFailureCounts.set(groupKey, (repeatedFailureCounts.get(groupKey) || 0) + 1);
          // Return inner { ok: false } to also exercise Audit Fix #1 normalization!
          return {
            ok: false,
            errorCode: 'PATCH_HUNK_MISMATCH',
            error: `hunk mismatch at ${args.path} line 42`,
          };
        }
        return {
          ok: true,
          path: args.path,
          replaced: 1,
          hunk: { addedLines: 2, removedLines: 1 },
        };
      },
    });

    executor.register({
      name: 'slow_read_probe',
      effect: 'read',
      concurrentSafe: true,
      handler: async (args, execCtx) => {
        await sleep(args.settleDelayMs || 85);
        return {
          ok: true,
          abortedObserved: Boolean(execCtx.signal && execCtx.signal.aborted),
          latePayload: `late-read-${args.turn}`,
        };
      },
    });

    executor.register({
      name: 'slow_write_probe',
      effect: 'write',
      handler: async (args, execCtx) => {
        await sleep(args.settleDelayMs || 85);
        return {
          ok: true,
          abortedObserved: Boolean(execCtx.signal && execCtx.signal.aborted),
          latePayload: `late-write-${args.turn}`,
        };
      },
    });

    if (!coldStart) {
      const steps = [];
      for (let i = 1; i <= turns; i += 1) {
        steps.push({ stepId: `turn-${i}`, ordinal: i, title: `Execute turn ${i}` });
      }
      runManager.startRun({
        runId,
        sessionId,
        goal: `Long-horizon chaos endurance seed=${seed} turns=${turns}`,
        workspaceId: `ws_s${seed}`,
        budget: {
          maxSteps: turns * 8,
          maxToolCalls: turns * 12,
          maxTokens: turns * 25_000,
        },
        steps,
      });
    }

    return { activeOwnerPolicy };
  };

  let tempCleaned = false;
  let finalRunSnapshot = null;
  let stackHandles = bootHarnessStack({ coldStart: false });

  // Helper to archive a tool execution into toolLog (using stable execKey!) and project to SessionStore.
  const archiveAndProjectToolCall = async ({
    turn,
    turnId,
    step,
    providerCallId,
    toolName,
    args,
    receipt,
    batchSize = 1,
  }) => {
    totalToolExecutions += 1;
    const rawOutput = String(receipt.content || '');
    const digestDef = { digest: resolveKnownToolDigest(toolName) };
    const digest = extractToolDigest(digestDef, args, receipt.rawResult, rawOutput, {
      ok: receipt.ok,
      error: receipt.error || '',
    });

    // DS4 W6-A / W6-J: decouple persistent tool-log key (execKey) from providerCallId!
    const putRes = await toolLog.put({
      sessionId,
      turnId,
      callId: receipt.execKey,
      toolName,
      ok: receipt.ok,
      durationMs: receipt.durationMs,
      targetArgs: digest.targetLine,
      digestText: digest.summary,
      errorHead: digest.errorHead,
      rawArgsJson: JSON.stringify(args || {}),
      rawOutput,
    });

    const pointerText = renderToolPointer({
      ptr: putRes.ptr,
      toolName,
      ok: receipt.ok,
      origBytes: putRes.rawOutBytes,
      origLines: putRes.rawOutLines,
      durationMs: receipt.durationMs,
      targetLine: digest.targetLine,
      summary: digest.summary,
      highlights: digest.highlights,
    });
    const folded = shouldFoldToolOutput(rawOutput, pointerText, { batchSize });

    expectedToolRecords.push({
      execKey: receipt.execKey,
      ptr: putRes.ptr,
      expectedHash: sha256Hex(rawOutput),
      turn,
      callId: providerCallId,
      toolName,
      ok: receipt.ok,
    });

    // Project TOOL_CALL & TOOL_RESULT to SessionStore with original providerCallId for strict pairing.
    sessionStore.append(sessionId, FRAME.TOOL_CALL, {
      turnId,
      step,
      callId: providerCallId,
      execKey: receipt.execKey,
      name: toolName,
      args,
    });
    const resFrame = sessionStore.append(sessionId, FRAME.TOOL_RESULT, {
      turnId,
      step,
      callId: providerCallId,
      execKey: receipt.execKey,
      name: toolName,
      ok: receipt.ok,
      toolPtr: putRes.ptr,
      pointerText,
      content: folded ? pointerText : rawOutput,
      batchSize,
    });
    runStore.markExecutionProjected(receipt.execKey, resFrame.seq);
    return { putRes, pointerText, folded };
  };

  try {
    const initialHeapMB = process.memoryUsage().heapUsed / (1024 * 1024);
    heapSamplesMB.push(initialHeapMB);

    for (let turn = 1; turn <= turns; turn += 1) {
      const turnId = `turn_${seed}_${turn}`;
      const stepId = `turn-${turn}`;
      runManager.startStep(runId, stepId, 'lead');

      // Record realistic engineering prompt frame into SessionStore to drive context folding pressure.
      sessionStore.append(sessionId, FRAME.USER, {
        turnId,
        text: [
          `Turn ${turn}/${turns}: milestone ${Math.ceil(turn / 10)} engineering task (seed=${seed}).`,
          `Inspect module-a/file_${turn % 5}.mjs and module-b/file_${turn % 5}.mjs, validate protocol pairing invariants,`,
          'preserve deterministic tool execution keys across reused provider call IDs, enforce ownership write scopes,',
          'and prepare verifiable state transitions for cold-start checkpoint recovery and review convergence.',
        ].join(' '),
      });

      // Prepare bounded active context via real context-manager (DS8.6 / Fault #5).
      const prepared = prepareHarnessContext({
        store: sessionStore,
        sessionId,
        persona: 'AgentSoul v4.0 Harness Benchmark Engineer.',
        manual: 'Execute tools deterministically, verify receipts, and respect ownership boundaries.',
        index: `runId=${runId} seed=${seed} turn=${turn}`,
        maxTokens: CONTEXT_BUDGET_TOKENS,
        compactWatermarkRatio: 0.72,
        compactRatio: 0.5,
        keepTailFrames: 8,
        autoCompact: true,
        currentTurnId: turnId,
      });

      if (prepared.compacted && prepared.compacted.compacted) {
        compactionCount += 1;
      }

      // If still approaching upper watermark after large outputs, trigger explicit deterministic compaction.
      let activeMessages = prepared.messages;
      let estTokens = estimateContextTokens(activeMessages);
      if (estTokens > Math.floor(CONTEXT_BUDGET_TOKENS * 0.75)) {
        const cmp = compactNativeSession({
          store: sessionStore,
          sessionId,
          reason: `chaos_pressure_turn_${turn}`,
          keepTailFrames: 6,
          ratio: 0.5,
          force: true,
        });
        if (cmp && cmp.compacted) {
          compactionCount += 1;
          const rePrepared = prepareHarnessContext({
            store: sessionStore,
            sessionId,
            persona: 'AgentSoul v4.0 Harness Benchmark Engineer.',
            manual: 'Execute tools deterministically, verify receipts, and respect ownership boundaries.',
            index: `runId=${runId} seed=${seed} turn=${turn}`,
            maxTokens: CONTEXT_BUDGET_TOKENS,
            compactWatermarkRatio: 0.72,
            compactRatio: 0.5,
            keepTailFrames: 6,
            autoCompact: false,
            currentTurnId: turnId,
          });
          activeMessages = rePrepared.messages;
          estTokens = estimateContextTokens(activeMessages);
        }
      }
      activeContextTokenSamples.push(estTokens);

      // Step 1: Real HTTP call via LlmClient.chatRetry (exercises Fault #2 HTTP 429/503 + Protocol Validator).
      stepCounter += 1;
      llmServer.setTurnStep(turn, 1);
      const scheduledTransport = plan.transportMap.get(`${turn}:1`) || null;
      const before429 = llmServer.stats.transport429Injected;
      const before5xx = llmServer.stats.transport5xxInjected;

      const llmRes = await llm.chatRetry(activeMessages, [], null, 3, {
        signal: runManager.getSignal(runId),
      });

      const delta429 = llmServer.stats.transport429Injected - before429;
      const delta5xx = llmServer.stats.transport5xxInjected - before5xx;
      if (scheduledTransport) {
        for (let k = 0; k < delta429; k += 1) {
          watchdog.recordTransportRetry({ provider: 'custom-bench', statusCode: 429, attempt: k + 1, reason: 'http_429' });
        }
        for (let k = 0; k < delta5xx; k += 1) {
          watchdog.recordTransportRetry({ provider: 'custom-bench', statusCode: 503, attempt: k + 1, reason: 'http_503' });
        }
        transportRetriesObserved += delta429 + delta5xx;
        if (llmRes && typeof llmRes.text === 'string' && llmRes.text.includes(`turn=${turn}`)) {
          transportRetriesRecovered += delta429 + delta5xx;
        }
        faultLedger.push({
          fault: 'transient_http_retry',
          turn,
          scheduled: scheduledTransport.length,
          injected: delta429 + delta5xx,
          observed: delta429 + delta5xx,
          resolved: Boolean(llmRes && llmRes.text),
        });
      }

      // Step 2: Parallel tool batch with deliberately reused provider callIds across turns (Fault #3).
      const isGiantTurn = plan.giantOutputTurns.has(turn);
      const batchCalls = [
        {
          name: 'read_file',
          callId: 'call_reused_alpha', // Deliberately identical across ALL turns!
          args: {
            path: `src/module-a/file_${turn % 5}.mjs`,
            turn,
            token: `a_${seed}_${turn}`,
            delayMs: turn % 4 === 0 ? 12 : 0, // Reverse completion order on parallel waves
            giantBytes: isGiantTurn ? 96 * 1024 : 0,
          },
        },
        {
          name: 'read_file',
          callId: 'call_reused_beta', // Deliberately identical across ALL turns!
          args: {
            path: `src/module-b/file_${turn % 5}.mjs`,
            turn,
            token: `b_${seed}_${turn}`,
            delayMs: turn % 4 === 0 ? 2 : 0,
          },
        },
      ];
      if (turn % 5 === 0) {
        batchCalls.push({
          name: 'write_file',
          callId: 'call_reused_gamma',
          args: {
            path: `artifacts/turn_${turn}.txt`,
            content: `turn=${turn}\nseed=${seed}\nstatus=written\n`,
          },
        });
      }

      const batchReceipts = await executor.executeBatch(batchCalls, {
        runId,
        turnId,
        step: 1,
        signal: runManager.getSignal(runId),
      });
      parallelBatchesExecuted += 1;
      reusedCallIdCalls += batchCalls.length;

      // Verify exact call order preservation despite reverse completion delays.
      for (let i = 0; i < batchCalls.length; i += 1) {
        if (batchReceipts[i].callId !== batchCalls[i].callId) {
          throw new Error(`parallel batch ordering mismatch at turn ${turn} index ${i}`);
        }
        await archiveAndProjectToolCall({
          turn,
          turnId,
          step: 1,
          providerCallId: batchCalls[i].callId,
          toolName: batchCalls[i].name,
          args: batchCalls[i].args,
          receipt: batchReceipts[i],
          batchSize: batchCalls.length,
        });
      }

      // Fault #1: Repeated identical tool failure (Watchdog: #1 retry, #2 PIVOT_REQUIRED, #3 pre-exec block).
      if (plan.repeatFailureSet.has(turn)) {
        const groupKey = `fail_group_s${seed}_t${turn}`;
        const sharedPath = `src/module-a/target_${turn}.mjs`;
        const failReceipts = [];

        for (let attemptIdx = 1; attemptIdx <= 3; attemptIdx += 1) {
          // Inject distinct volatile keys (_ts, nonce) on attempts 2 & 3 to prove fingerprint cannot be dodged!
          const failArgs = {
            path: sharedPath,
            patchId: groupKey,
            shouldFail: true,
            failureGroup: groupKey,
            _ts: 1700000000 + turn * 10 + attemptIdx,
            nonce: `n_${attemptIdx}`,
          };
          const rec = await executor.execute('apply_patch', failArgs, {
            runId,
            turnId,
            step: 10 + attemptIdx,
            callId: 'call_reused_fail',
            attempt: attemptIdx,
            signal: runManager.getSignal(runId),
          });
          failReceipts.push(rec);
          await archiveAndProjectToolCall({
            turn,
            turnId,
            step: 10 + attemptIdx,
            providerCallId: 'call_reused_fail',
            toolName: 'apply_patch',
            args: failArgs,
            receipt: rec,
          });
        }

        const pivotOk = Boolean(failReceipts[1].watchdog && failReceipts[1].watchdog.action === 'PIVOT_REQUIRED');
        const blockedPreExec = failReceipts[2].ok === false && failReceipts[2].errorCode === 'WATCHDOG_FROZEN_FAILURE';

        // Pivot to corrected arguments and succeed.
        const pivotArgs = { path: sharedPath, patchId: `${groupKey}_fixed`, shouldFail: false };
        const pivotRec = await executor.execute('apply_patch', pivotArgs, {
          runId,
          turnId,
          step: 14,
          callId: 'call_reused_pivot',
          signal: runManager.getSignal(runId),
        });
        await archiveAndProjectToolCall({
          turn,
          turnId,
          step: 14,
          providerCallId: 'call_reused_pivot',
          toolName: 'apply_patch',
          args: pivotArgs,
          receipt: pivotRec,
        });

        faultLedger.push({
          fault: 'repeated_identical_failure',
          turn,
          scheduled: 3,
          injected: 3,
          actualExecutions: repeatedFailureCounts.get(groupKey) || 0,
          pivotObserved: pivotOk,
          thirdBlockedPreExec: blockedPreExec,
          resolved: pivotOk && blockedPreExec && pivotRec.ok === true,
        });
      }

      // Fault #4: Tool timeout with late-completing handler (AbortSignal + RunStore fence).
      const timeoutSpec = plan.timeoutMap.get(turn);
      if (timeoutSpec) {
        const isSideEffect = timeoutSpec.kind === 'side_effect_late_resolve';
        const toolName = isSideEffect ? 'slow_write_probe' : 'slow_read_probe';
        const beforeLateLen = executor.lateSettlements.length;
        const timeoutArgs = { turn, settleDelayMs: 90 };
        const toRec = await executor.execute(toolName, timeoutArgs, {
          runId,
          turnId,
          step: 20,
          callId: 'call_reused_timeout',
          timeoutMs: 30,
          signal: runManager.getSignal(runId),
        });
        lateTimeoutEvents += 1;

        // Wait past handler completion so the late settlement actually fires against the fence!
        await sleep(110);
        const lateDelta = executor.lateSettlements.length - beforeLateLen;
        lateSettlementObserved += lateDelta;

        const storedAfterLate = runStore.getToolExecution(toRec.execKey);
        const expectedPhase = isSideEffect ? 'outcome_unknown' : 'timed_out';
        const storeIntact = Boolean(
          storedAfterLate
          && storedAfterLate.phase === expectedPhase
          && storedAfterLate.ok === false,
        );
        if (!storeIntact || lateDelta < 1) {
          lateSettlementCorruptions += 1;
        }

        await archiveAndProjectToolCall({
          turn,
          turnId,
          step: 20,
          providerCallId: 'call_reused_timeout',
          toolName,
          args: timeoutArgs,
          receipt: toRec,
        });

        faultLedger.push({
          fault: 'tool_timeout_late_settlement',
          turn,
          kind: timeoutSpec.kind,
          timedOut: toRec.timedOut,
          lateSettlementsFenced: lateDelta,
          storeIntact,
          resolved: toRec.timedOut === true && lateDelta >= 1 && storeIntact,
        });
      }

      // Fault #7a: Worktree isolation + File ownership conflict guard.
      if (turn === plan.ownershipTurn) {
        const wtA = await worktrees.createTaskWorktree({
          repoRoot: repoInfo.repoDir,
          runId,
          agentId: 'agent-a',
          writeScopes: ['src/module-a/**'],
        });

        // 1. Overlapping write scope by Agent B must be blocked with OWNERSHIP_CONFLICT.
        const overlapAttempt = ownership.acquire({
          repoId: wtA.repoId,
          runId,
          agentId: 'agent-b',
          workspaceId: `ws_conflict_${seed}`,
          writeScopes: ['src/module-a/core.mjs'],
        });
        let conflictCaught = false;
        if (overlapAttempt.ok === false && overlapAttempt.code === 'OWNERSHIP_CONFLICT') {
          conflictCaught = true;
          ownershipConflictsBlocked += 1;
        } else {
          ownershipUnauthorizedWrites += 1;
        }

        // 2. Non-overlapping scope for Agent B must succeed concurrently.
        const leaseB = ownership.acquire({
          repoId: wtA.repoId,
          runId,
          agentId: 'agent-b',
          workspaceId: `ws_agent_b_${seed}`,
          writeScopes: ['src/module-b/**'],
        });
        const nonOverlapOk = Boolean(leaseB.ok && leaseB.lease);
        if (!nonOverlapOk) {
          ownershipUnauthorizedWrites += 1;
        }

        // 3. ToolExecutor ownership guard blocks Agent A writing into Agent B's scope.
        stackHandles.activeOwnerPolicy.enforced = true;
        stackHandles.activeOwnerPolicy.ownerId = 'agent-a';
        stackHandles.activeOwnerPolicy.repoId = wtA.repoId;
        stackHandles.activeOwnerPolicy.workspaceId = wtA.workspaceId;
        stackHandles.activeOwnerPolicy.leaseEpoch = wtA.leaseEpoch;

        const unauthRec = await executor.execute(
          'write_file',
          { path: 'src/module-b/helper.mjs', content: '// illegal cross-domain write\n' },
          {
            runId,
            turnId,
            step: 30,
            callId: 'call_ownership_guard',
            signal: runManager.getSignal(runId),
          },
        );
        if (unauthRec.ok === false && (unauthRec.errorCode === 'WRITE_SCOPE_VIOLATION' || unauthRec.errorCode === 'OWNERSHIP_CONFLICT')) {
          ownershipConflictsBlocked += 1;
        } else {
          ownershipUnauthorizedWrites += 1;
        }

        // 4. Stale leaseEpoch & path traversal checks via OwnershipService directly.
        for (const badCheck of [
          () => ownership.assertCanWrite('agent-a', 'src/module-a/core.mjs', { repoId: wtA.repoId, workspaceId: wtA.workspaceId, leaseEpoch: wtA.leaseEpoch + 99 }),
          () => ownership.assertCanWrite('agent-a', '../escape.txt', { repoId: wtA.repoId, workspaceId: wtA.workspaceId, leaseEpoch: wtA.leaseEpoch }),
        ]) {
          try {
            badCheck();
            ownershipUnauthorizedWrites += 1;
          } catch (err) {
            if (err instanceof OwnershipError) ownershipConflictsBlocked += 1;
            else ownershipUnauthorizedWrites += 1;
          }
        }

        stackHandles.activeOwnerPolicy.enforced = false;

        await archiveAndProjectToolCall({
          turn,
          turnId,
          step: 30,
          providerCallId: 'call_ownership_guard',
          toolName: 'write_file',
          args: { path: 'src/module-b/helper.mjs' },
          receipt: unauthRec,
        });

        // Apply authorized change in wtA (Review + Merge happens cleanly on reviewTurn) and release leaseB.
        fs.writeFileSync(
          path.join(wtA.worktreePath, 'src', 'module-a', 'core.mjs'),
          `export function computeScore(x) {\n  return x * 3 + ${seed % 7};\n}\n`,
          'utf8',
        );
        if (leaseB.ok && leaseB.lease) {
          ownership.release(leaseB.lease.leaseId, leaseB.lease.leaseEpoch);
        }

        // Store wtA metadata on run for review/integration turn.
        runStore.updateRun(runId, {
          metadata: {
            activeWorktreeId: wtA.workspaceId,
            activeWorktreePath: wtA.worktreePath,
            activeLeaseId: wtA.leaseId,
            activeLeaseEpoch: wtA.leaseEpoch,
          },
        });

        faultLedger.push({
          fault: 'ownership_conflict_and_worktree_isolation',
          turn,
          conflictCaught,
          nonOverlapOk,
          toolGuardBlocked: unauthRec.ok === false,
          resolved: conflictCaught && nonOverlapOk && unauthRec.ok === false && ownershipUnauthorizedWrites === 0,
        });
      }

      // Fault #6: Mid-run simulated process crash + cold-start reconcileOnColdStart + checkpoint resume.
      const crashSpec = plan.crashMap.get(turn);
      if (crashSpec) {
        crashInjections += 1;

        // Ensure at least two valid checkpoints exist before crash so corrupt-latest fallback has a valid prior snapshot.
        createCheckpoint(runStore, runId, {
          reason: `pre_crash_base_${turn}`,
          keepCount: 3,
          watchdogSnapshot: watchdog.snapshot(),
        });
        const latestCpRes = createCheckpoint(runStore, runId, {
          reason: `pre_crash_latest_${turn}`,
          keepCount: 3,
          watchdogSnapshot: watchdog.snapshot(),
        });

        // Simulate in-flight write that actually landed on disk before crash without committing outcome.
        const crashFileRel = `crash_reconcile_${turn}.txt`;
        const crashFileAbs = path.join(scratchFilesDir, crashFileRel);
        const preContent = `pre-crash-${turn}\n`;
        const postContent = `post-crash-committed-${seed}-${turn}\n`;
        const preHash = sha256Hex(preContent);
        const expectedPostHash = sha256Hex(postContent);
        fs.writeFileSync(crashFileAbs, postContent, 'utf8');

        const crashWriteExecKey = computeExecKey({
          runId,
          turnId,
          step: 40,
          callId: `crash_write_${turn}`,
          attempt: 1,
        });
        runStore.recordToolIntent({
          execKey: crashWriteExecKey,
          runId,
          turnId,
          stepId,
          callId: `crash_write_${turn}`,
          attempt: 1,
          toolName: 'write_file',
          effect: 'write',
          argsSummary: { path: crashFileRel },
          preHash,
          expectedPostHash,
        });
        runStore.markToolRunning(crashWriteExecKey);

        // Simulate in-flight read interrupted mid-flight (must reconcile as REPLAY_SAFE).
        const crashReadExecKey = computeExecKey({
          runId,
          turnId,
          step: 41,
          callId: `crash_read_${turn}`,
          attempt: 1,
        });
        runStore.recordToolIntent({
          execKey: crashReadExecKey,
          runId,
          turnId,
          stepId,
          callId: `crash_read_${turn}`,
          attempt: 1,
          toolName: 'read_file',
          effect: 'read',
          argsSummary: { path: crashFileRel },
        });

        // Inject corrupt latest checkpoint on the second crash window to test SHA-256 fallback.
        if (crashSpec.corruptLatestCheckpoint) {
          runStore.db.prepare('UPDATE run_checkpoints SET state_json = ? WHERE checkpoint_id = ?').run(
            '{"tampered":true,"broken_checksum":1}',
            latestCpRes.checkpoint.checkpointId,
          );
          const verifyTampered = verifyCheckpoint(runStore.getCheckpoint(latestCpRes.checkpoint.checkpointId));
          if (verifyTampered.valid) {
            throw new Error('corrupted checkpoint unexpectedly passed verification');
          }
        }

        // Inject truncated tail frame into append-only JSONL journal to simulate power loss mid-write.
        const jp = runStore.getJournalPath(runId);
        if (jp && fs.existsSync(jp)) {
          fs.appendFileSync(jp, '{"kind":"event","seq":999999,"truncated":true', 'utf8');
        }

        const expectedRevisionBeforeCrash = runStore.getRun(runId).revision;
        const frozenBeforeCrash = watchdog.getStats().frozenCount;

        // Hard close store & drop all in-memory harness instances (simulated cold crash).
        runStore.close();
        runStore = null;
        runManager = null;
        watchdog = null;
        executor = null;

        // Cold-start reboot from durable disk state and run reconcileOnColdStart via resumeRun.
        stackHandles = bootHarnessStack({ coldStart: true });
        const resumed = await runManager.resumeRun(runId, expectedRevisionBeforeCrash, {
          watchdog,
          hashFile: async (ex) => {
            const rel = ex && ex.argsSummary && ex.argsSummary.path;
            return rel ? sha256File(path.join(scratchFilesDir, rel)) : null;
          },
          onProject: async (ex) => ({ seq: runStore.getLatestEventSeq(runId), execKey: ex.execKey }),
        });

        const rec = resumed.reconciliation;
        const writeReconciled = rec.actions.some(
          (a) => a.execKey === crashWriteExecKey && a.action === 'COMMIT_OBSERVED_SUCCESS',
        );
        const readReplaySafe = rec.actions.some(
          (a) => a.execKey === crashReadExecKey && a.action === 'REPLAY_SAFE',
        );
        const tailFixed = Boolean(rec.journalRepair && rec.journalRepair.repaired === true);
        const rollbackOk = crashSpec.corruptLatestCheckpoint ? rec.rolledBackFromCorrupt === true : true;
        const watchdogRestored = watchdog.getStats().frozenCount >= frozenBeforeCrash;

        if (tailFixed) journalTailRepairs += 1;
        if (rec.rolledBackFromCorrupt) corruptCheckpointRollbacks += 1;

        const recoveredCleanly = Boolean(
          resumed.status === RUN_STATUS.RUNNING
          && rec.ok === true
          && writeReconciled
          && readReplaySafe
          && tailFixed
          && rollbackOk
          && watchdogRestored,
        );
        if (recoveredCleanly) {
          crashRecoveries += 1;
        }

        // Complete the replay-safe read execution cleanly post-recovery.
        runStore.recordToolOutcome(crashReadExecKey, {
          phase: 'completed',
          ok: true,
          result: { replayedAfterCrash: true },
        }, { forceReconcile: true });

        faultLedger.push({
          fault: 'mid_run_crash_and_cold_reconcile',
          turn,
          corruptLatestCheckpoint: crashSpec.corruptLatestCheckpoint,
          journalRepaired: tailFixed,
          rolledBackFromCorrupt: rec.rolledBackFromCorrupt,
          writeReconciled,
          readReplaySafe,
          watchdogRestored,
          resolved: recoveredCleanly,
        });
      }

      // Heartbeat lease renewal for any active worktree ownership lease (DS5 W6-E).
      const currentRunMeta = runStore.getRun(runId)?.metadata;
      if (currentRunMeta && currentRunMeta.activeLeaseId && turn > plan.ownershipTurn && turn <= plan.reviewTurn) {
        ownership.renew(currentRunMeta.activeLeaseId, currentRunMeta.activeLeaseEpoch);
      }

      // Fault #7b: Review-Until-Zero-P0/P1 loop + worktree gated merge & cleanup.
      if (turn === plan.reviewTurn) {
        const runNow = runStore.getRun(runId);
        const wtId = runNow.metadata && runNow.metadata.activeWorktreeId;
        const wtPath = runNow.metadata && runNow.metadata.activeWorktreePath;
        const leaseId = runNow.metadata && runNow.metadata.activeLeaseId;
        const leaseEpoch = runNow.metadata && runNow.metadata.activeLeaseEpoch;
        const targetFile = path.join(wtPath, 'src', 'module-a', 'core.mjs');

        const reviewEngine = createReviewEngine({ maxRounds: 5 });

        // Anti-gaming probe: malformed/incomplete review response MUST block, never pass.
        const badReview = await reviewEngine.run({
          getSnapshot: async () => ({
            files: [{ path: 'src/module-a/core.mjs', content: fs.readFileSync(targetFile, 'utf8') }],
          }),
          reviewer: async () => ({ complete: false, findings: [] }),
        });
        if (!badReview.passed && badReview.terminationReason === 'review_invalid') {
          reviewMalformedBlocked += 1;
        }

        // Real convergence loop: Round 1 (P0 + P1) -> Fix -> [optional Round 2 P1 -> Fix] -> Final Round (0 P0 / 0 P1).
        reviewAttempts += 1;
        runManager.transition(runId, RUN_STATUS.REVIEWING, { reason: 'automated_review_gate' });
        const targetConvergenceRound = plan.reviewExtraRound ? 3 : 2;

        const reviewStartedAt=Date.now();
        const revRes = await reviewEngine.run({
          allowedWriteFiles: ['src/module-a/core.mjs'],
          getSnapshot: async () => ({
            files: [{ path: 'src/module-a/core.mjs', content: fs.readFileSync(targetFile, 'utf8') }],
          }),
          verifier: async ({ snapshot }) => ({
            passed: !snapshot.files[0].content.includes('BUG_MARKER'),
          }),
          privacyChecker: async () => ({ passed: true }),
          ownershipChecker: async () => ({
            passed: ownership.canWrite('agent-a', 'src/module-a/core.mjs', {
              workspaceId: wtId,
              leaseEpoch,
            }).ok,
          }),
          reviewer: async ({ round, snapshotHash }) => {
            if (round === 1) {
              return {
                complete: true,
                snapshotHash,
                findings: [
                  {
                    severity: 'P0',
                    file: 'src/module-a/core.mjs',
                    lineStart: 1,
                    lineEnd: 3,
                    rule: 'null-guard',
                    evidence: 'computeScore lacks finite number guard',
                    impact: 'NaN propagation',
                    recommendation: 'Validate Number.isFinite(x)',
                  },
                  {
                    severity: 'P1',
                    file: 'src/module-a/core.mjs',
                    lineStart: 2,
                    lineEnd: 2,
                    rule: 'deterministic-bound',
                    evidence: 'missing upper bound clamp',
                    impact: 'overflow risk',
                    recommendation: 'Clamp output range',
                  },
                ],
              };
            }
            if (round < targetConvergenceRound) {
              return {
                complete: true,
                snapshotHash,
                findings: [
                  {
                    severity: 'P1',
                    file: 'src/module-a/core.mjs',
                    lineStart: 2,
                    lineEnd: 3,
                    rule: 'deterministic-bound',
                    evidence: 'upper bound clamp still missing',
                    impact: 'overflow risk',
                    recommendation: 'Clamp output range to <= 10000',
                  },
                ],
              };
            }
            return {
              complete: true,
              snapshotHash,
              findings: [
                {
                  severity: 'P2',
                  file: 'src/module-a/core.mjs',
                  lineStart: 1,
                  lineEnd: 1,
                  rule: 'style-doc',
                  evidence: 'consider adding JSDoc comment',
                  impact: 'readability only',
                  recommendation: 'optional JSDoc',
                },
              ],
            };
          },
          fixer: async ({ round }) => {
            const nextCode = round === 1
              ? `export function computeScore(x) {\n  if (!Number.isFinite(x)) return 0;\n  return x * 3 + ${seed % 7};\n}\n`
              : `export function computeScore(x) {\n  if (!Number.isFinite(x)) return 0;\n  return Math.min(10000, x * 3 + ${seed % 7});\n}\n`;
            fs.writeFileSync(targetFile, nextCode, 'utf8');
            return { changed: true, summary: `applied review fix round ${round}` };
          },
        });

        reviewRoundsTotal += revRes.roundsExecuted;
        const receiptOk = revRes.passed
          && verifyReviewReceipt(revRes.receipt, revRes.finalSnapshotHash).valid === true;

        // Verify post-review mutation immediately invalidates receipt.
        const mutatedHash = computeSnapshotHash([{ path: 'src/module-a/core.mjs', content: '// mutated after review\n' }]);
        const invCheck = verifyReviewReceipt(revRes.receipt, mutatedHash);
        reviewReceiptInvalidated = invCheck.valid === false && invCheck.reason === 'snapshot_invalidated';

        if (receiptOk && reviewReceiptInvalidated && revRes.gate.openP0 === 0 && revRes.gate.openP1 === 0) {
          reviewConvergences += 1;
        }

        // Commit the reviewed & verified code inside the isolated task worktree before gated merge.
        await gitService.exec(wtPath, ['add', 'src/module-a/core.mjs']);
        const wtCommit = await gitService.commit(wtPath, {
          message: `feat(module-a): reviewed fix for seed=${seed}`,
        });

        // Gated merge into dedicated integration branch + safe worktree cleanup + orphan reconciliation.
        const mergeStartedAt=Date.now();
        const activeBeforeMerge=ownership.canWrite('agent-a','src/module-a/core.mjs',{workspaceId:wtId,leaseId,leaseEpoch});
        const mergeRes = await worktrees.mergeBackWithGate(wtId, {
          targetBranch: 'integration',
          allowProtectedBranch: false,
          leaseEpoch,
          verifyFn: async () => ({ ok: receiptOk && wtCommit.ok }),
          commitMessage: `bench: integrate reviewed module-a (seed=${seed})`,
        });
        const mergeFinishedAt=Date.now();
        const releaseReceipt=ownership.release(leaseId, leaseEpoch);
        const cleanA = await worktrees.cleanupWorktree(wtId, { deleteBranch: true });
        const orphanReport = await worktrees.reconcileOrphans(repoInfo.repoDir, { activeRunIds: [] });

        worktreeCleanVerified = Boolean(
          wtCommit.ok
          && mergeRes.ok
          && cleanA.ok
          && orphanReport.preserved.length === 0
          && orphanReport.unmanaged.length === 0,
        );
        mainDraftIntact = sha256File(repoInfo.draftPath) === repoInfo.draftHash;

        runManager.transition(runId, RUN_STATUS.RUNNING, { reason: 'review_passed_and_integrated' });

        faultLedger.push({
          fault: 'review_convergence_and_worktree_merge',
          turn,
          malformedBlocked: reviewMalformedBlocked > 0,
          roundsExecuted: revRes.roundsExecuted,
          passed: revRes.passed,
          receiptValid: receiptOk,
          receiptInvalidatedOnMutation: reviewReceiptInvalidated,
          worktreeCleanVerified,
          mainDraftIntact,
          integration: {
            reviewMs:mergeStartedAt-reviewStartedAt,
            mergeMs:mergeFinishedAt-mergeStartedAt,
            activeBeforeMerge:activeBeforeMerge.ok,
            leaseCode:activeBeforeMerge.code||null,
            commitOk:wtCommit.ok===true,
            mergeOk:mergeRes.ok===true,
            mergeCode:mergeRes.code||null,
            releaseCode:releaseReceipt.code||null,
            cleanupOk:cleanA.ok===true,
            cleanupCode:cleanA.code||null,
            preserved:orphanReport.preserved.length,
            unmanaged:orphanReport.unmanaged.length,
          },
          resolved: Boolean(receiptOk && reviewReceiptInvalidated && worktreeCleanVerified && mainDraftIntact),
        });
      }

      // Append assistant final reply for this turn to SessionStore (with engineering summary).
      sessionStore.append(sessionId, FRAME.ASSISTANT, {
        turnId,
        text: [
          llmRes.text || `Completed turn ${turn}`,
          `Verified batch execution (${batchCalls.length} tools), persisted receipts to SQLite RunStore,`,
          `archived stable tool pointers for turn ${turn} (activeEstTokens=${estTokens}), and updated run step checklist.`,
        ].join(' | '),
      });

      runManager.consumeBudget(runId, {
        steps: 1,
        toolCalls: batchCalls.length,
        tokens: estTokens,
      });
      runManager.completeStep(runId, stepId, {
        evidence: { turn, estTokens, batchSize: batchCalls.length },
        watchdogSnapshot: watchdog.snapshot(),
      });

      heapSamplesMB.push(process.memoryUsage().heapUsed / (1024 * 1024));
    }

    // Complete the TaskRun and verify terminal success invariant.
    finalRunSnapshot = runManager.completeRun(runId, {
      turnsCompleted: turns,
      seed,
    }, {
      watchdogSnapshot: watchdog.snapshot(),
    });

    // Full 100% lossless tool-log integrity verification across ALL turns & ALL reused callIds!
    let verifiedLookups = 0;
    let toolLogOverwrites = 0;
    const seenExecKeys = new Set();

    for (const rec of expectedToolRecords) {
      if (seenExecKeys.has(rec.execKey)) {
        toolLogOverwrites += 1;
        continue;
      }
      seenExecKeys.add(rec.execKey);

      const fetched = await toolLog.get({ ptr: rec.ptr });
      const storedDb = runStore.getToolExecution(rec.execKey);
      const ptrOk = Boolean(fetched && fetched.ok && fetched.record && sha256Hex(fetched.record.rawOutput) === rec.expectedHash);
      const dbOk = Boolean(storedDb && storedDb.execKey === rec.execKey && storedDb.toolName === rec.toolName);
      if (ptrOk && dbOk) {
        verifiedLookups += 1;
      } else {
        toolLogOverwrites += 1;
      }
    }

    const totalLookups = expectedToolRecords.length;
    const toolLogLookupIntegrity = totalLookups > 0 ? verifiedLookups / totalLookups : 0;
    const maxRepeatedFailureExecutions = repeatedFailureCounts.size > 0
      ? Math.max(...Array.from(repeatedFailureCounts.values()))
      : 0;
    const crashRecoveryRate = crashInjections > 0 ? crashRecoveries / crashInjections : 0;
    const reviewConvergenceRate = reviewAttempts > 0 ? reviewConvergences / reviewAttempts : 0;
    const maxActiveContextTokens = activeContextTokenSamples.length > 0
      ? Math.max(...activeContextTokenSamples)
      : 0;
    const contextBounded = Boolean(
      maxActiveContextTokens <= CONTEXT_BOUND_HARD_CAP
      && compactionCount >= 2,
    );
    const endHeapMB = process.memoryUsage().heapUsed / (1024 * 1024);
    const heapDeltaMB = Number(Math.max(0, endHeapMB - initialHeapMB).toFixed(2));
    const peakHeapMB = Number(Math.max(...heapSamplesMB).toFixed(2));
    const rssMB = Number((process.memoryUsage().rss / (1024 * 1024)).toFixed(2));

    // Close all handles cleanly before verifying temp cleanup.
    if (runStore) {
      runStore.close();
      runStore = null;
    }
    closeSessionStoreFds(sessionStore);
    await llmServer.close();
    tempCleaned = await removeDirWithRetry(tmpDir);

    const runCompleted = isSuccessfulRun(finalRunSnapshot);

    const metrics = {
      seed,
      turns,
      runCompleted,
      durationMs: Date.now() - startedAt,
      protocol400Errors: llmServer.stats.protocol400Errors,
      totalHttpRequests: llmServer.stats.totalHttpRequests,
      totalToolExecutions,
      parallelBatchesExecuted,
      reusedCallIdCalls,
      toolLogRecordsVerified: verifiedLookups,
      toolLogRecordsTotal: totalLookups,
      toolLogOverwrites,
      toolLogLookupIntegrity,
      maxRepeatedFailureExecutions,
      transportRetriesObserved,
      transportRetriesRecovered,
      lateTimeoutEvents,
      lateSettlementObserved,
      lateSettlementCorruptions,
      compactionCount,
      maxActiveContextTokens,
      contextBounded,
      crashInjections,
      crashRecoveries,
      crashRecoveryRate,
      journalTailRepairs,
      corruptCheckpointRollbacks,
      reviewAttempts,
      reviewConvergences,
      reviewConvergenceRate,
      reviewRoundsTotal,
      reviewMalformedBlocked,
      reviewReceiptInvalidated,
      ownershipConflictsBlocked,
      ownershipUnauthorizedWrites,
      worktreeCleanVerified,
      mainDraftIntact,
      heapDeltaMB,
      peakHeapMB,
      rssMB,
      tempCleaned,
      watchdogEventCount: watchdogEvents.length,
      faultLedger,
      deterministicSignature: {
        seed,
        turns,
        runCompleted,
        protocol400Errors: llmServer.stats.protocol400Errors,
        totalHttpRequests: llmServer.stats.totalHttpRequests,
        totalToolExecutions,
        parallelBatchesExecuted,
        reusedCallIdCalls,
        toolLogRecordsVerified: verifiedLookups,
        toolLogRecordsTotal: totalLookups,
        toolLogOverwrites,
        maxRepeatedFailureExecutions,
        transportRetriesObserved,
        transportRetriesRecovered,
        lateTimeoutEvents,
        lateSettlementCorruptions,
        compactionCount,
        crashInjections,
        crashRecoveries,
        journalTailRepairs,
        corruptCheckpointRollbacks,
        reviewAttempts,
        reviewConvergences,
        reviewRoundsTotal,
        reviewMalformedBlocked,
        reviewReceiptInvalidated,
        ownershipConflictsBlocked,
        ownershipUnauthorizedWrites,
        worktreeCleanVerified,
        mainDraftIntact,
      },
    };

    return metrics;
  } finally {
    if (runStore) {
      try { runStore.close(); } catch { /* ignore */ }
    }
    closeSessionStoreFds(sessionStore);
    try { await llmServer.close(); } catch { /* ignore */ }
    if (!tempCleaned) {
      tempCleaned = await removeDirWithRetry(tmpDir);
    }
  }
}

// ---------------------------------------------------------------------------
// Hard Acceptance Gates Evaluation (DS10)
// ---------------------------------------------------------------------------

export function evaluateHardGates(aggregate) {
  const gates = {
    protocol400Zero: {
      pass: aggregate.protocol400Errors === 0,
      expected: '=== 0',
      actual: aggregate.protocol400Errors,
    },
    toolLogLookupIntegrity100: {
      pass: aggregate.toolLogLookupIntegrity === 1.0 && aggregate.toolLogOverwrites === 0,
      expected: '=== 1.0 (0 overwrites)',
      actual: `${aggregate.toolLogLookupIntegrity} (${aggregate.toolLogOverwrites} overwrites)`,
    },
    repeatedFailureCapped: {
      pass: aggregate.maxRepeatedFailureExecutions > 0 && aggregate.maxRepeatedFailureExecutions <= 2,
      expected: '<= 2 (and exercised > 0)',
      actual: aggregate.maxRepeatedFailureExecutions,
    },
    lateSettlementZeroCorruption: {
      pass: aggregate.lateSettlementCorruptions === 0 && aggregate.lateSettlementObserved > 0,
      expected: '=== 0 (and late settlements fenced > 0)',
      actual: `${aggregate.lateSettlementCorruptions} (fenced=${aggregate.lateSettlementObserved})`,
    },
    crashRecovery100: {
      pass: aggregate.crashRecoveryRate === 1.0 && aggregate.crashInjections > 0,
      expected: '=== 1.0 (and crashes injected > 0)',
      actual: `${aggregate.crashRecoveryRate} (${aggregate.crashRecoveries}/${aggregate.crashInjections})`,
    },
    reviewConvergence100: {
      pass: aggregate.reviewConvergenceRate === 1.0
        && aggregate.reviewAttempts > 0
        && aggregate.ownershipUnauthorizedWrites === 0
        && aggregate.worktreeCleanVerified !== false,
      expected: '=== 1.0 (0 unauthorized writes & clean worktree)',
      actual: `${aggregate.reviewConvergenceRate} (unauth=${aggregate.ownershipUnauthorizedWrites}, worktreeClean=${aggregate.worktreeCleanVerified !== false})`,
    },
    contextAndHeapBounded: {
      pass: aggregate.contextBounded === true && aggregate.heapDeltaMB < HEAP_DELTA_LIMIT_MB,
      expected: `contextBounded===true && heapDeltaMB < ${HEAP_DELTA_LIMIT_MB}`,
      actual: `contextBounded=${aggregate.contextBounded}, heapDeltaMB=${aggregate.heapDeltaMB}`,
    },
    tempCleanedAll: {
      pass: aggregate.tempCleaned === true,
      expected: '=== true',
      actual: aggregate.tempCleaned,
    },
  };

  const failedGates = Object.entries(gates)
    .filter(([, g]) => !g.pass)
    .map(([name]) => name);

  return {
    allGatesPassed: failedGates.length === 0,
    passedCount: Object.keys(gates).length - failedGates.length,
    totalGates: Object.keys(gates).length,
    failedGates,
    gates,
  };
}

// ---------------------------------------------------------------------------
// Multi-Seed Benchmark Coordinator
// ---------------------------------------------------------------------------

export async function runLongHorizonBenchmark(options = {}) {
  const turns = Number.isInteger(options.turns) ? options.turns : DEFAULT_TURNS;
  const seedList = Array.isArray(options.seedList) && options.seedList.length > 0
    ? options.seedList.map((s) => Number(s))
    : Array.from(
        { length: Number.isInteger(options.seeds) ? options.seeds : DEFAULT_SEEDS },
        (_, idx) => (Number.isInteger(options.baseSeed) ? options.baseSeed : DEFAULT_BASE_SEED) + idx,
      );

  const startedAt = Date.now();
  const initialHeapMB = process.memoryUsage().heapUsed / (1024 * 1024);
  let seedResults;
  if (options.parallelSeeds === true && seedList.length > 1) {
    seedResults = await Promise.all(
      seedList.map((seed) => runSingleSeedChaos({ seed, turns })),
    );
  } else {
    seedResults = [];
    for (const seed of seedList) {
      const res = await runSingleSeedChaos({ seed, turns });
      seedResults.push(res);
    }
  }

  const totalToolLogVerified = seedResults.reduce((acc, r) => acc + r.toolLogRecordsVerified, 0);
  const totalToolLogRecords = seedResults.reduce((acc, r) => acc + r.toolLogRecordsTotal, 0);
  const totalCrashInjections = seedResults.reduce((acc, r) => acc + r.crashInjections, 0);
  const totalCrashRecoveries = seedResults.reduce((acc, r) => acc + r.crashRecoveries, 0);
  const totalReviewAttempts = seedResults.reduce((acc, r) => acc + r.reviewAttempts, 0);
  const totalReviewConvergences = seedResults.reduce((acc, r) => acc + r.reviewConvergences, 0);
  const endHeapMB = process.memoryUsage().heapUsed / (1024 * 1024);

  const aggregate = {
    seedsRun: seedResults.length,
    turnsPerSeed: turns,
    totalTurns: seedResults.reduce((acc, r) => acc + r.turns, 0),
    allRunsCompleted: seedResults.every((r) => r.runCompleted === true),
    durationMs: Date.now() - startedAt,
    protocol400Errors: seedResults.reduce((acc, r) => acc + r.protocol400Errors, 0),
    totalHttpRequests: seedResults.reduce((acc, r) => acc + r.totalHttpRequests, 0),
    totalToolExecutions: seedResults.reduce((acc, r) => acc + r.totalToolExecutions, 0),
    reusedCallIdCalls: seedResults.reduce((acc, r) => acc + r.reusedCallIdCalls, 0),
    toolLogRecordsVerified: totalToolLogVerified,
    toolLogRecordsTotal: totalToolLogRecords,
    toolLogOverwrites: seedResults.reduce((acc, r) => acc + r.toolLogOverwrites, 0),
    toolLogLookupIntegrity: totalToolLogRecords > 0 ? totalToolLogVerified / totalToolLogRecords : 0,
    maxRepeatedFailureExecutions: seedResults.reduce(
      (acc, r) => Math.max(acc, r.maxRepeatedFailureExecutions),
      0,
    ),
    transportRetriesObserved: seedResults.reduce((acc, r) => acc + r.transportRetriesObserved, 0),
    transportRetriesRecovered: seedResults.reduce((acc, r) => acc + r.transportRetriesRecovered, 0),
    lateTimeoutEvents: seedResults.reduce((acc, r) => acc + r.lateTimeoutEvents, 0),
    lateSettlementObserved: seedResults.reduce((acc, r) => acc + r.lateSettlementObserved, 0),
    lateSettlementCorruptions: seedResults.reduce((acc, r) => acc + r.lateSettlementCorruptions, 0),
    compactionCount: seedResults.reduce((acc, r) => acc + r.compactionCount, 0),
    maxActiveContextTokens: seedResults.reduce((acc, r) => Math.max(acc, r.maxActiveContextTokens), 0),
    contextBounded: seedResults.every((r) => r.contextBounded === true),
    crashInjections: totalCrashInjections,
    crashRecoveries: totalCrashRecoveries,
    crashRecoveryRate: totalCrashInjections > 0 ? totalCrashRecoveries / totalCrashInjections : 0,
    journalTailRepairs: seedResults.reduce((acc, r) => acc + r.journalTailRepairs, 0),
    corruptCheckpointRollbacks: seedResults.reduce((acc, r) => acc + r.corruptCheckpointRollbacks, 0),
    reviewAttempts: totalReviewAttempts,
    reviewConvergences: totalReviewConvergences,
    reviewConvergenceRate: totalReviewAttempts > 0 ? totalReviewConvergences / totalReviewAttempts : 0,
    reviewMalformedBlocked: seedResults.reduce((acc, r) => acc + r.reviewMalformedBlocked, 0),
    ownershipConflictsBlocked: seedResults.reduce((acc, r) => acc + r.ownershipConflictsBlocked, 0),
    ownershipUnauthorizedWrites: seedResults.reduce((acc, r) => acc + r.ownershipUnauthorizedWrites, 0),
    worktreeCleanVerified: seedResults.every((r) => r.worktreeCleanVerified === true),
    mainDraftIntact: seedResults.every((r) => r.mainDraftIntact === true),
    heapDeltaMB: Number(Math.max(0, endHeapMB - initialHeapMB).toFixed(2)),
    peakHeapMB: Number(Math.max(...seedResults.map((r) => r.peakHeapMB)).toFixed(2)),
    rssMB: Number((process.memoryUsage().rss / (1024 * 1024)).toFixed(2)),
    tempCleaned: seedResults.every((r) => r.tempCleaned === true),
  };

  const gateEval = evaluateHardGates(aggregate);

  return {
    benchmark: 'agentsoul-harness-v4-long-horizon-chaos',
    version: '1.0.0',
    config: {
      turns,
      seeds: seedList,
      contextBudgetTokens: CONTEXT_BUDGET_TOKENS,
      heapDeltaLimitMB: HEAP_DELTA_LIMIT_MB,
    },
    aggregate,
    ...gateEval,
    deterministicSignatures: seedResults.map((r) => r.deterministicSignature),
    seeds: seedResults,
  };
}

// ---------------------------------------------------------------------------
// CLI Argument Parser & Entrypoint
// ---------------------------------------------------------------------------

function parseCliArgs(argv) {
  const opts = {
    turns: DEFAULT_TURNS,
    seeds: DEFAULT_SEEDS,
    baseSeed: DEFAULT_BASE_SEED,
    seedList: null,
    json: false,
    out: null,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--json') {
      opts.json = true;
    } else if (arg.startsWith('--turns=')) {
      opts.turns = Number(arg.slice('--turns='.length));
    } else if (arg === '--turns' && argv[i + 1]) {
      opts.turns = Number(argv[++i]);
    } else if (arg.startsWith('--seeds=')) {
      opts.seeds = Number(arg.slice('--seeds='.length));
    } else if (arg === '--seeds' && argv[i + 1]) {
      opts.seeds = Number(argv[++i]);
    } else if (arg.startsWith('--seed=')) {
      const val = arg.slice('--seed='.length);
      if (val.includes(',')) {
        opts.seedList = val.split(',').map((s) => Number(s.trim())).filter(Number.isFinite);
      } else {
        opts.baseSeed = Number(val);
      }
    } else if (arg === '--seed' && argv[i + 1]) {
      opts.baseSeed = Number(argv[++i]);
    } else if (arg.startsWith('--out=')) {
      opts.out = arg.slice('--out='.length);
    } else if (arg === '--out' && argv[i + 1]) {
      opts.out = argv[++i];
    }
  }

  if (!Number.isInteger(opts.turns) || opts.turns < 10 || opts.turns > 200) {
    throw new Error(`Invalid --turns value: ${opts.turns} (expected integer 10..200)`);
  }
  if (!Number.isInteger(opts.seeds) || opts.seeds < 1 || opts.seeds > 20) {
    throw new Error(`Invalid --seeds value: ${opts.seeds} (expected integer 1..20)`);
  }
  return opts;
}

async function main() {
  let cliOpts;
  try {
    cliOpts = parseCliArgs(process.argv.slice(2));
  } catch (err) {
    process.stderr.write(`${err.message}\n`);
    process.exitCode = 2;
    return;
  }

  const report = await runLongHorizonBenchmark(cliOpts);

  if (cliOpts.out) {
    const outPath = path.resolve(cliOpts.out);
    fs.mkdirSync(path.dirname(outPath), { recursive: true });
    fs.writeFileSync(outPath, JSON.stringify(report, null, 2) + '\n', 'utf8');
  }

  if (cliOpts.json) {
    process.stdout.write(JSON.stringify(report, null, 2) + '\n');
  } else {
    const a = report.aggregate;
    const lines = [
      `AgentSoul Harness v4.0 Long-Horizon Chaos Benchmark (${a.turnsPerSeed} turns x ${a.seedsRun} seeds = ${a.totalTurns} turns)`,
      `Duration: ${a.durationMs}ms | Gates: ${report.passedCount}/${report.totalGates} ${report.allGatesPassed ? 'PASS' : 'FAIL'}`,
      `  protocol400Errors            : ${a.protocol400Errors} (HTTP requests=${a.totalHttpRequests})`,
      `  toolLogLookupIntegrity       : ${(a.toolLogLookupIntegrity * 100).toFixed(2)}% (${a.toolLogRecordsVerified}/${a.toolLogRecordsTotal}, overwrites=${a.toolLogOverwrites})`,
      `  maxRepeatedFailureExecutions : ${a.maxRepeatedFailureExecutions} (cap <= 2)`,
      `  transportRetriesRecovered    : ${a.transportRetriesRecovered}/${a.transportRetriesObserved}`,
      `  lateSettlementCorruptions    : ${a.lateSettlementCorruptions} (fenced=${a.lateSettlementObserved})`,
      `  crashRecoveryRate            : ${(a.crashRecoveryRate * 100).toFixed(2)}% (${a.crashRecoveries}/${a.crashInjections}, tailRepairs=${a.journalTailRepairs}, corruptRollbacks=${a.corruptCheckpointRollbacks})`,
      `  reviewConvergenceRate        : ${(a.reviewConvergenceRate * 100).toFixed(2)}% (${a.reviewConvergences}/${a.reviewAttempts}, malformedBlocked=${a.reviewMalformedBlocked}, ownershipBlocked=${a.ownershipConflictsBlocked})`,
      `  contextBounded / heapDeltaMB : ${a.contextBounded} (maxTokens=${a.maxActiveContextTokens}, compactions=${a.compactionCount}) / ${a.heapDeltaMB} MB (rss=${a.rssMB} MB)`,
      `  tempCleaned                  : ${a.tempCleaned}`,
    ];
    if (!report.allGatesPassed) {
      lines.push(`FAILED GATES: ${report.failedGates.join(', ')}`);
    }
    process.stdout.write(lines.join('\n') + '\n');
  }

  if (!report.allGatesPassed) {
    process.exitCode = 1;
  }
}

const isDirectRun = process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href;
if (isDirectRun) {
  main().catch((err) => {
    process.stderr.write(`Benchmark fatal error: ${err && err.stack ? err.stack : String(err)}\n`);
    process.exitCode = 3;
  });
}
