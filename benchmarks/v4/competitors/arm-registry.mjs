// benchmarks/v4/competitors/arm-registry.mjs
// Same-ruler open-source competitor registry, four-tuple provenance builder,
// strict offline Python bridge launcher (zero API key passthrough), and anti-cheat validator.

import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import {
  DEFAULT_CORPUS_ROOT,
  canonicalJson,
  formatPrivacyLeakSummary,
  scanPrivacyLeaks,
  sha256File,
  sha256Text,
} from '../v4-utils.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
export const PYTHON_BRIDGE_PATH = path.join(HERE, 'python_competitors_bridge.py');

export const COMPETITOR_ARMS = Object.freeze({
  bm25: Object.freeze({
    id: 'bm25',
    displayName: 'BM25 (rank-bm25 BM25Plus)',
    architectureClass: 'local_zero_llm',
    engine: 'python:rank_bm25.BM25Plus',
    retrievalPath: 'lexical_bm25_plus_cjk_bigram_and_alnum',
    usesVector: false,
    usesEchoOpen: false,
    requiresLlmKey: false,
    offlineMode: 'native_full',
  }),
  dense: Object.freeze({
    id: 'dense',
    displayName: 'Dense Cosine (qdrant-client :memory:)',
    architectureClass: 'local_zero_llm',
    engine: 'python:qdrant_client.QdrantClient(:memory:)',
    retrievalPath: 'dense_cosine_qdrant_local',
    usesVector: true,
    usesEchoOpen: false,
    requiresLlmKey: false,
    offlineMode: 'native_full',
  }),
  hybrid_rrf: Object.freeze({
    id: 'hybrid_rrf',
    displayName: 'Hybrid RRF (rank-bm25 + qdrant-client, k=60)',
    architectureClass: 'local_zero_llm',
    engine: 'python:rank_bm25+qdrant_client(RRF-k60)',
    retrievalPath: 'hybrid_bm25_plus_dense_rrf_k60',
    usesVector: true,
    usesEchoOpen: false,
    requiresLlmKey: false,
    offlineMode: 'native_full',
  }),
  mem0_local: Object.freeze({
    id: 'mem0_local',
    displayName: 'Mem0 Local (mem0ai Memory + qdrant-client, infer=False)',
    architectureClass: 'local_zero_llm_offline_adapter',
    engine: 'python:mem0.Memory(vector_store=qdrant_local,infer=False)',
    retrievalPath: 'mem0_memory_vector_plus_metadata_scope',
    usesVector: true,
    usesEchoOpen: false,
    requiresLlmKey: false,
    offlineMode: 'local_offline_infer_false',
    protocolDisclosure: 'Runs authentic mem0ai Memory class with local Qdrant vector store and shared offline embedder (infer=False). Cloud LLM fact extraction/consolidation is disabled in offline mode (llmFactExtraction=requires_llm_key).',
  }),
  sliding_window: Object.freeze({
    id: 'sliding_window',
    displayName: 'Sliding-Window Naive (Recency / Tail Context)',
    architectureClass: 'local_zero_llm',
    engine: 'python:sliding_window_recency_naive',
    retrievalPath: 'recency_tail_window_no_index',
    usesVector: false,
    usesEchoOpen: false,
    requiresLlmKey: false,
    offlineMode: 'native_full',
  }),
  echo_v43: Object.freeze({
    id: 'echo_v43',
    displayName: 'AgentSoul ECHO v4.3 (Production Engine + Per-Track Adapter)',
    architectureClass: 'local_zero_llm',
    engine: 'node:agentsoul-echo-v4.3',
    retrievalPath: 'per_track_dynamic_components',
    usesVector: true,
    usesEchoOpen: true,
    requiresLlmKey: false,
    offlineMode: 'native_full',
    protocolDisclosure: 'T4 runs the full production hybridSearchEcho stack; T3 and T6 run track adapters over live ECHO SQLite/FTS5/Vector/CRAG/echoOpen primitives. Exact executed components are disclosed per track in fourTuple.system_config.componentsExecuted.',
  }),
});

export const DEFAULT_ARMS = Object.freeze([
  'bm25',
  'dense',
  'hybrid_rrf',
  'mem0_local',
  'sliding_window',
  'echo_v43',
]);

export const PYTHON_ARM_IDS = Object.freeze([
  'bm25',
  'dense',
  'hybrid_rrf',
  'mem0_local',
  'sliding_window',
]);

export function normalizeArmId(raw) {
  const s = String(raw ?? '').trim().toLowerCase();
  if (s === 'echo' || s === 'agentsoul_echo' || s === 'echo-v43' || s === 'echo_v4.3') return 'echo_v43';
  if (s === 'mem0' || s === 'mem0-local') return 'mem0_local';
  if (s === 'hybrid' || s === 'hybrid-rrf' || s === 'rrf') return 'hybrid_rrf';
  if (s === 'dense_vector' || s === 'qdrant' || s === 'qdrant_dense') return 'dense';
  if (s === 'bm25_only' || s === 'bm25_plus') return 'bm25';
  if (s === 'sliding-window' || s === 'naive' || s === 'full_context_naive') return 'sliding_window';
  return s;
}

export function parseArmsOption(raw) {
  if (!raw) return [...DEFAULT_ARMS];
  const parts = (Array.isArray(raw) ? raw : String(raw).split(','))
    .map(normalizeArmId)
    .filter(Boolean);
  const uniq = [];
  for (const id of parts) {
    if (!COMPETITOR_ARMS[id]) {
      throw new Error(`Unknown competitor arm "${id}". Allowed: ${Object.keys(COMPETITOR_ARMS).join(', ')}`);
    }
    if (!uniq.includes(id)) uniq.push(id);
  }
  if (!uniq.length) {
    throw new Error('At least one valid arm must be specified');
  }
  return uniq;
}

export function parseTracksOption(raw) {
  if (!raw) return ['t3', 't4', 't6'];
  const allowed = new Set(['t3', 't4', 't6']);
  const parts = (Array.isArray(raw) ? raw : String(raw).split(','))
    .map((x) => String(x).trim().toLowerCase())
    .filter(Boolean);
  const uniq = [];
  for (const t of parts) {
    if (!allowed.has(t)) {
      throw new Error(`Unsupported offline track "${t}". Allowed: t3, t4, t6`);
    }
    if (!uniq.includes(t)) uniq.push(t);
  }
  if (!uniq.length) throw new Error('At least one track must be specified');
  return uniq;
}

export function resolvePythonBenchBin({ pythonBin = null, corpusRoot = DEFAULT_CORPUS_ROOT } = {}) {
  const candidates = [
    pythonBin,
    process.env.AGENT_SOUL_BENCH_PYTHON,
    path.resolve(corpusRoot, '..', '.venv-bench', 'Scripts', 'python.exe'),
    path.resolve(corpusRoot, '..', '.venv-bench', 'bin', 'python'),
  ].filter(Boolean);

  for (const cand of candidates) {
    if (fs.existsSync(cand)) return path.resolve(cand);
  }
  throw new Error(
    `Isolated benchmark Python virtualenv not found. Expected .venv-bench adjacent to corpusRoot or pass --python=<path>. Checked ${candidates.length} candidate(s).`,
  );
}

/**
 * Build a strictly sanitized child environment for Python competitor runs:
 * - Zero cloud LLM API keys or secrets passed through (guarantees 100% offline execution).
 * - Redirects TEMP / TMP / cache directories off C: drive onto the benchmark volume.
 */
function buildSanitizedPythonEnv(corpusRoot) {
  const benchParent = path.resolve(corpusRoot, '..');
  const tmpDir = path.join(benchParent, '.tmp-py-bridge');
  const mem0Dir = path.join(tmpDir, 'mem0');
  fs.mkdirSync(mem0Dir, { recursive: true });

  const safeEnv = {
    PYTHONUTF8: '1',
    PYTHONIOENCODING: 'utf-8',
    MEM0_TELEMETRY: 'False',
    MEM0_DIR: mem0Dir,
    POSTHOG_DISABLED: 'true',
    DO_NOT_TRACK: '1',
    USERPROFILE: tmpDir,
    HOME: tmpDir,
    TEMP: tmpDir,
    TMP: tmpDir,
    TMPDIR: tmpDir,
  };

  for (const k of ['PATH', 'Path', 'SYSTEMROOT', 'SystemRoot', 'WINDIR', 'COMSPEC', 'PATHEXT', 'NUMBER_OF_PROCESSORS', 'PROCESSOR_ARCHITECTURE']) {
    if (process.env[k] !== undefined) safeEnv[k] = process.env[k];
  }
  return safeEnv;
}

export function runPythonBridge(payload, { pythonBin = null, corpusRoot = DEFAULT_CORPUS_ROOT, timeoutMs = 180_000 } = {}) {
  const pyExe = resolvePythonBenchBin({ pythonBin, corpusRoot });
  const env = buildSanitizedPythonEnv(corpusRoot);

  return new Promise((resolve, reject) => {
    const child = spawn(pyExe, [PYTHON_BRIDGE_PATH], {
      stdio: ['pipe', 'pipe', 'pipe'],
      env,
      windowsHide: true,
    });

    const stdoutChunks = [];
    const stderrChunks = [];
    let settled = false;

    const timer = setTimeout(() => {
      if (settled) return;
      settled = true;
      try { child.kill(); } catch {}
      reject(new Error(`Python competitor bridge timed out after ${timeoutMs}ms`));
    }, timeoutMs);

    child.stdout.on('data', (d) => stdoutChunks.push(d));
    child.stderr.on('data', (d) => stderrChunks.push(d));

    child.on('error', (err) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      reject(new Error(`Failed to spawn Python competitor bridge: ${err.message}`));
    });

    child.on('close', (code) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      const outStr = Buffer.concat(stdoutChunks).toString('utf8').trim();
      const errStr = Buffer.concat(stderrChunks).toString('utf8').trim();
      if (code !== 0) {
        reject(new Error(`Python competitor bridge exited with code ${code}: ${errStr.slice(0, 1000) || outStr.slice(0, 500)}`));
        return;
      }
      try {
        const parsed = JSON.parse(outStr);
        if (parsed && parsed.ok === false) {
          reject(new Error(`Python competitor bridge returned error: ${parsed.error || 'unknown error'}`));
          return;
        }
        resolve(parsed);
      } catch (parseErr) {
        reject(new Error(`Invalid JSON from Python bridge (${parseErr.message}): stdout=${outStr.slice(0, 400)} stderr=${errStr.slice(0, 400)}`));
      }
    });

    child.stdin.write(JSON.stringify(payload));
    child.stdin.end();
  });
}

export async function probePythonEnvironment({ pythonBin = null, corpusRoot = DEFAULT_CORPUS_ROOT } = {}) {
  const res = await runPythonBridge({ command: 'probe' }, { pythonBin, corpusRoot, timeoutMs: 60_000 });
  return {
    pythonVersion: res.pythonVersion,
    packages: res.packages || {},
    mem0OfflineReady: Boolean(res.mem0OfflineReady),
    mem0OfflineDetail: res.mem0OfflineDetail || null,
    qdrantLocalReady: Boolean(res.qdrantLocalReady),
    bm25Ready: Boolean(res.bm25Ready),
  };
}

const TRACK_SHORT_TO_MANIFEST = Object.freeze({
  t1: 'T1_EN_LongMem',
  t2: 'T2_EN_MultiSession',
  t3: 'T3_CN_CausalChain',
  t4: 'T4_Local_Governance',
  t5: 'T5_EN_UltraLong',
  t6: 'T6_Paper_Reconstruct',
});

/**
 * Load & verify frozen corpus manifest metadata AND SHA-256 + byte-size of every actual input file
 * declared for the selected tracks (P1-13).
 */
export function loadCorpusManifest(corpusRoot = DEFAULT_CORPUS_ROOT, { verifyTracks = null, verifyInputFiles = true } = {}) {
  const root = path.resolve(corpusRoot);
  const manifestPath = path.join(root, 'manifest.v4.json');
  if (!fs.existsSync(manifestPath)) {
    throw new Error('Frozen benchmark manifest missing under configured corpusRoot');
  }
  const manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
  const { compiledAt: _c, manifestSha256: recorded, ...core } = manifest;
  const computed = sha256Text(canonicalJson(core));
  if (recorded && computed !== recorded) {
    throw new Error(`Frozen manifestSha256 mismatch: recorded=${recorded}, computed=${computed}`);
  }

  const verifiedFiles = [];
  if (verifyInputFiles) {
    const allowedTrackNames = verifyTracks
      ? new Set((Array.isArray(verifyTracks) ? verifyTracks : [verifyTracks]).map((t) => TRACK_SHORT_TO_MANIFEST[String(t).toLowerCase()] || String(t)))
      : null;
    for (const tr of manifest.tracks || []) {
      if (allowedTrackNames && !allowedTrackNames.has(tr.track)) continue;
      for (const f of tr.files || []) {
        const fullPath = path.join(root, f.relPath);
        if (!fs.existsSync(fullPath)) {
          throw new Error(`Frozen input file missing for ${tr.track}: ${f.relPath}`);
        }
        const stat = fs.statSync(fullPath);
        if (f.bytes !== undefined && stat.size !== f.bytes) {
          throw new Error(`Frozen input byte-size mismatch for ${f.relPath}: expected=${f.bytes}, actual=${stat.size}`);
        }
        const actualSha = sha256File(fullPath);
        if (actualSha !== f.sha256) {
          throw new Error(`Frozen input SHA-256 mismatch for ${f.relPath}: expected=${f.sha256}, actual=${actualSha}`);
        }
        verifiedFiles.push({ track: tr.track, relPath: f.relPath, sha256: actualSha, bytes: stat.size });
      }
    }
  }

  return {
    manifest,
    corpusHash: recorded || computed,
    verifiedFiles,
  };
}

/**
 * Construct mandatory Reproducibility Four-Tuple binding both:
 *   1. Compact contract: { corpusHash, judgeModel, judgeProtocol, answerModel, retrievalProtocol, timestamp }
 *   2. Benchmark v4.0 disclosure: { system_config, dataset_and_mask, model_and_judge, cost_and_latency }
 * P0-17: Per-track, per-arm actual execution overrides (usesVector, usesEchoOpen, componentsExecuted,
 * executionRole, scopeMode) prevent overclaiming components that did not run on that track.
 */
export function buildFourTuple({
  corpusHash,
  trackId,
  denominator,
  validCount = denominator,
  excludedCount = 0,
  armId,
  armSpec = null,
  embedderMeta = null,
  judgeModel = 'none (mechanical_zero_llm)',
  judgeProtocol = 'mechanical_zero_llm',
  answerModel = 'none (retrieval_only_offline)',
  retrievalProtocol = null,
  usesVector = undefined,
  usesEchoOpen = undefined,
  componentsExecuted = null,
  executionRole = null,
  scopeMode = null,
  pythonEnv = null,
  costAndLatency = {},
  timestamp = new Date().toISOString(),
} = {}) {
  const spec = armSpec || COMPETITOR_ARMS[armId] || { id: armId };
  const actualUsesVector = usesVector !== undefined ? Boolean(usesVector) : Boolean(spec.usesVector);
  const actualUsesEchoOpen = usesEchoOpen !== undefined ? Boolean(usesEchoOpen) : Boolean(spec.usesEchoOpen);
  const actualComponents = Array.isArray(componentsExecuted) && componentsExecuted.length > 0
    ? [...componentsExecuted]
    : [retrievalProtocol || spec.retrievalPath || 'unspecified'];
  const retProto = retrievalProtocol || actualComponents.join('+');
  const actualRole = executionRole || (spec.id === 'echo_v43' ? 'track_adapter' : 'competitor_adapter');

  return {
    // Explicit 4-tuple contract fields
    corpusHash,
    judgeModel,
    judgeProtocol,
    answerModel,
    retrievalProtocol: retProto,
    timestamp,

    // Full Benchmark v4.0 4-tuple disclosure
    system_config: {
      armId: spec.id || armId,
      displayName: spec.displayName || armId,
      architectureClass: spec.architectureClass || 'local_zero_llm',
      executionRole: actualRole,
      engine: spec.engine || 'unknown',
      retrievalPath: retProto,
      componentsExecuted: actualComponents,
      scopeMode: scopeMode || 'unspecified',
      usesVector: actualUsesVector,
      usesEchoOpen: actualUsesEchoOpen,
      offlineMode: spec.offlineMode || 'native_full',
      requiresLlmKey: Boolean(spec.requiresLlmKey),
      protocolDisclosure: spec.protocolDisclosure || null,
      embedder: actualUsesVector && embedderMeta
        ? {
            modelId: embedderMeta.modelId,
            dimension: embedderMeta.dimension,
            isSynthetic: Boolean(embedderMeta.isSynthetic),
            sha256: embedderMeta.sha256 || null,
          }
        : null,
      pythonPackages: spec.id !== 'echo_v43' && pythonEnv?.packages ? pythonEnv.packages : null,
    },
    dataset_and_mask: {
      corpusHash,
      trackId,
      scopeMode: scopeMode || 'unspecified',
      denominator,
      validCount,
      excludedCount,
      silentDropForbidden: true,
    },
    model_and_judge: {
      answerModel,
      judgeModel,
      judgeProtocol,
      temperature: null,
      llmFactExtraction: spec.id === 'mem0_local' ? 'requires_llm_key' : 'not_applicable',
    },
    cost_and_latency: {
      ...costAndLatency,
    },
  };
}

const FORBIDDEN_CROSS_TRACK_KEYS = new Set([
  'crosstrackmean',
  'crosstrackaverage',
  'crosstrackavg',
  'overallaverage',
  'overallmean',
  'averageacrosstracks',
  'meanacrosstracks',
  'globalaverage',
  'globalmean',
  'combinedtrackscore',
  'alltracksmean',
  'alltracksaverage',
]);

const KNOWN_TRACK_DENOMINATORS = Object.freeze({
  T3_CN_CausalChain_208: 208,
  T4_Local_Governance_80: 80,
  T6_Paper_Reconstruct_54: 54,
});

function scanForbiddenCrossTrackKeys(node, currentPath, errors) {
  if (!node || typeof node !== 'object') return;
  if (Array.isArray(node)) {
    for (let i = 0; i < node.length; i += 1) {
      scanForbiddenCrossTrackKeys(node[i], `${currentPath}[${i}]`, errors);
    }
    return;
  }
  for (const [k, v] of Object.entries(node)) {
    const low = k.toLowerCase();
    const isPolicyGuardFlag = currentPath === '$.protocolRules' && /^forbid/i.test(k) && typeof v === 'boolean';
    if (!isPolicyGuardFlag && (FORBIDDEN_CROSS_TRACK_KEYS.has(low) || /cross[_-]?track.*(?:mean|avg|average)|(?:mean|avg|average).*across[_-]?tracks/i.test(k))) {
      errors.push(`Cross-track arithmetic average field "${currentPath}.${k}" is strictly forbidden`);
    }
    scanForbiddenCrossTrackKeys(v, `${currentPath}.${k}`, errors);
  }
}

/**
 * Verify anti-cheat, denominator identity, four-tuple honesty, and zero-privacy invariants
 * over the ENTIRE compiled competitor report recursively (P1-16).
 */
export function verifyCompetitorReportInvariants(report) {
  const errors = [];
  if (!report || typeof report !== 'object') {
    return { ok: false, errors: ['Report must be an object'] };
  }
  if (report.protocolRules?.forbidCrossTrackArithmeticMean !== true) {
    errors.push('Missing protocolRules.forbidCrossTrackArithmeticMean=true');
  }
  if (report.protocolRules?.forbidLocomoCorePlusCat5Sum !== true) {
    errors.push('Missing protocolRules.forbidLocomoCorePlusCat5Sum=true');
  }

  // Recursive full-tree scan rejecting any cross-track arithmetic average anywhere in the report
  scanForbiddenCrossTrackKeys(report, '$', errors);

  const ft = report.fourTuple;
  if (!ft || !ft.corpusHash || !ft.judgeProtocol || !ft.retrievalProtocol || !ft.timestamp) {
    errors.push('Top-level fourTuple missing mandatory fields (corpusHash, judgeProtocol, retrievalProtocol, timestamp)');
  }

  const tracks = report.tracks || {};
  for (const [trackKey, trackData] of Object.entries(tracks)) {
    const expectedDenom = KNOWN_TRACK_DENOMINATORS[trackKey];
    if (expectedDenom !== undefined && trackData?.denominator !== expectedDenom) {
      errors.push(`${trackKey}: track denominator=${trackData?.denominator} != expected ${expectedDenom}`);
    }
    const arms = trackData?.arms || {};
    const scopeModesSeen = new Set();
    for (const [armId, armRes] of Object.entries(arms)) {
      const armFt = armRes?.fourTuple;
      if (!armFt) {
        errors.push(`${trackKey}.${armId}: missing per-arm fourTuple`);
        continue;
      }
      for (const req of ['corpusHash', 'judgeModel', 'judgeProtocol', 'answerModel', 'retrievalProtocol', 'timestamp', 'system_config', 'dataset_and_mask', 'model_and_judge', 'cost_and_latency']) {
        if (!armFt[req]) {
          errors.push(`${trackKey}.${armId}.fourTuple missing "${req}"`);
        }
      }
      if (armFt.corpusHash !== ft?.corpusHash) {
        errors.push(`${trackKey}.${armId}: corpusHash mismatch against top-level report`);
      }

      const sc = armFt.system_config || {};
      if (!Array.isArray(sc.componentsExecuted) || sc.componentsExecuted.length === 0) {
        errors.push(`${trackKey}.${armId}.fourTuple.system_config missing non-empty componentsExecuted`);
      }
      if (sc.usesVector === false && sc.embedder !== null && sc.embedder !== undefined) {
        errors.push(`${trackKey}.${armId}: usesVector=false must not attach a non-null embedder`);
      }
      if (sc.scopeMode) scopeModesSeen.add(sc.scopeMode);

      const dm = armFt.dataset_and_mask || {};
      if (typeof dm.denominator !== 'number' || dm.denominator <= 0) {
        errors.push(`${trackKey}.${armId}: invalid dataset_and_mask.denominator`);
      } else if ((dm.validCount ?? 0) + (dm.excludedCount ?? 0) !== dm.denominator) {
        errors.push(`${trackKey}.${armId}: validCount + excludedCount != denominator`);
      }
      if (expectedDenom !== undefined) {
        if (dm.denominator !== expectedDenom) {
          errors.push(`${trackKey}.${armId}: fourTuple denominator=${dm.denominator} != expected ${expectedDenom}`);
        }
        if (armRes.denominator !== undefined && armRes.denominator !== expectedDenom) {
          errors.push(`${trackKey}.${armId}: arm denominator=${armRes.denominator} != expected ${expectedDenom}`);
        }
      }
      if (armRes?.byCategory && typeof armRes.byCategory === 'object' && typeof armRes.denominator === 'number') {
        const catSum = Object.values(armRes.byCategory).reduce((s, c) => s + Number(c?.count || 0), 0);
        if (catSum !== armRes.denominator) {
          errors.push(`${trackKey}.${armId}: sum(byCategory.count)=${catSum} != denominator=${armRes.denominator}`);
        }
      }
      if (armRes?.byDimension && typeof armRes.byDimension === 'object' && typeof armRes.denominator === 'number') {
        const dimSum = Object.values(armRes.byDimension).reduce((s, d) => s + Number(d?.count || 0), 0);
        if (dimSum !== armRes.denominator) {
          errors.push(`${trackKey}.${armId}: sum(byDimension.count)=${dimSum} != denominator=${armRes.denominator}`);
        }
      }
      if (trackKey === 'T6_Whole_Paper_ZeroFile_Reconstruct' && trackData?.primaryPaper?.chunkCount) {
        if (dm.denominator !== trackData.primaryPaper.chunkCount) {
          errors.push(`${trackKey}.${armId}: denominator=${dm.denominator} != primaryPaper.chunkCount=${trackData.primaryPaper.chunkCount}`);
        }
      }
    }
    if (scopeModesSeen.size > 1) {
      errors.push(`${trackKey}: inconsistent scopeMode across arms (${Array.from(scopeModesSeen).join(', ')})`);
    }
  }

  // Zero privacy / local path leak check (check both raw JSON and unescaped backslashes; never echo sensitive text)
  const serialized = JSON.stringify(report);
  const unescaped = serialized.replace(/\\\\/g, '\\');
  const leaks = [...scanPrivacyLeaks(serialized), ...scanPrivacyLeaks(unescaped)];
  if (leaks.length > 0) {
    errors.push(`Privacy/local-path leak detected in report: ${formatPrivacyLeakSummary(leaks)}`);
  }

  return { ok: errors.length === 0, errors };
}
