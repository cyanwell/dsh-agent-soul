#!/usr/bin/env node
// tools/echo-rsi-merge-gate.mjs — Hardened offline RSI merge gate & authenticated single-use releaseTicket issuer
// ============================================================================
// Enforces all non-compensatory hard gates before issuing a cryptographically signed releaseTicket:
//   1. Never fabricates provenance; rejects missing/unverified provenance (UNVERIFIED_PROVENANCE)
//      and hard-rejects synthetic embedders, synthetic fixtures, offline-ablation probes, and
//      Wave 1 known synthetic fingerprints (REJECT: SYNTHETIC_NOT_ELIGIBLE);
//   2. Automatically runs Wave 1 split leakage audit (tools/echo-rsi-audit-splits.mjs) requiring 0 violations;
//   3. Untrusted proposal JSON CANNOT relax hard gate policy (hard ceilings strictly enforced);
//   4. Missing or insufficient paired samples (ci === null) FAIL-CLOSED (INSUFFICIENT_PAIRED_SAMPLES);
//   5. Non-compensatory gates: dev gain + holdout/forward non-degradation (point + paired CI + sub-metrics)
//      + adversarial 0 severe violations + external subject approvalRecord;
//   6. Issues deterministic, fully bound, HMAC-SHA256 authenticated single-use releaseTicket
//      (fails closed if signing secret is absent).

import { createHmac } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  validateAndClampGenome,
  checkHardRegression,
  detectKnownSyntheticData,
} from '../src/db/echo-evolution.mjs';
import {
  RELEASE_TICKET_SCHEMA,
  sha256Hex,
  canonicalJson,
  computeGenomeSha256,
  defaultFrameContentHash,
  computeReleaseTicketSha256,
  validateVerifiedProvenance,
  validateApprovalRecord,
  verifyReleaseTicketIntegrity,
} from '../src/memory/echo-gene-vault.mjs';
import { auditSplits } from './echo-rsi-audit-splits.mjs';
import { scoreBoundedReplay } from '../src/memory/echo-proof.mjs';

export const MERGE_GATE_SCHEMA = 'echo-rsi-merge-gate/1';
export const DEFAULT_TICKET_TTL_MS = 24 * 60 * 60 * 1000;

export const HARD_POLICY_LIMITS = Object.freeze({
  minDevGain: 0.5,
  maxHoldoutDrop: 0.0,
  maxForwardDrop: 0.0,
  maxAdversarialDrop: 0.0,
  maxSevereAdversarialViolations: 0,
  nonInferiorityMargin: 2.0,
  zAlpha: 2.128, // ~98.33% one-sided bound (alpha = 0.05 / 3)
  minPairedSamples: 5,
  maxSubMetricDrop: 0.02,
  maxFalseAbstainRise: 0.01,
  maxP95LatencyMs: 30,
  latencySlackMs: 10,
});

/**
 * Evaluate sequential paired replay E-value / Ville barrier guard (Codex Issue 07)
 * using scoreBoundedReplay from src/memory/echo-proof.mjs.
 */
export function evaluateSequentialReplayGuard(
  baselineScores,
  candidateScores,
  { stake = 0.5, candidateIndex = 1, alphaBudget = 0.05, scale = null } = {},
) {
  if (!Array.isArray(baselineScores) || !Array.isArray(candidateScores)
    || baselineScores.length === 0 || baselineScores.length !== candidateScores.length) {
    return {
      ok: false,
      state: 'hold',
      reason: 'INSUFFICIENT_PAIRED_SAMPLES',
      allowed: false,
      count: 0,
      lower: 0,
      threshold: null,
      automaticFactWrite: false,
    };
  }
  const diffs = [];
  let maxAbs = 0;
  for (let i = 0; i < baselineScores.length; i += 1) {
    const d = Number(candidateScores[i]) - Number(baselineScores[i]);
    if (!Number.isFinite(d)) {
      return {
        ok: false,
        state: 'hold',
        reason: 'NON_FINITE_PAIRED_SCORE',
        allowed: false,
        count: 0,
        lower: 0,
        threshold: null,
        automaticFactWrite: false,
      };
    }
    diffs.push(d);
    if (Math.abs(d) > maxAbs) maxAbs = Math.abs(d);
  }
  const effScale = Number.isFinite(scale) && scale > 0 ? scale : (maxAbs <= 1 ? 1 : maxAbs);
  const gains = diffs.map((d) => Math.max(-1, Math.min(1, d / effScale)));
  const res = scoreBoundedReplay(gains, { stake, candidateIndex, alphaBudget });
  return {
    ok: res.allowed,
    scale: round4(effScale),
    ...res,
  };
}

export const DEFAULT_MERGE_GATE_POLICY = HARD_POLICY_LIMITS;

function round4(n) {
  return Number(Number(n || 0).toFixed(4));
}

/**
 * Clamp any caller-provided policy so it can ONLY tighten (never loosen!) hard gate thresholds (P0-04).
 */
export function resolveHardPolicy(requested = null) {
  const src = (requested && typeof requested === 'object' && !Array.isArray(requested)) ? requested : {};
  const numOr = (v, fallback) => (Number.isFinite(Number(v)) ? Number(v) : fallback);

  return Object.freeze({
    minDevGain: Math.max(HARD_POLICY_LIMITS.minDevGain, numOr(src.minDevGain, HARD_POLICY_LIMITS.minDevGain)),
    maxHoldoutDrop: Math.max(0, Math.min(HARD_POLICY_LIMITS.maxHoldoutDrop, numOr(src.maxHoldoutDrop, HARD_POLICY_LIMITS.maxHoldoutDrop))),
    maxForwardDrop: Math.max(0, Math.min(HARD_POLICY_LIMITS.maxForwardDrop, numOr(src.maxForwardDrop, HARD_POLICY_LIMITS.maxForwardDrop))),
    maxAdversarialDrop: Math.max(0, Math.min(HARD_POLICY_LIMITS.maxAdversarialDrop, numOr(src.maxAdversarialDrop, HARD_POLICY_LIMITS.maxAdversarialDrop))),
    maxSevereAdversarialViolations: 0, // Strictly zero-tolerance invariant
    nonInferiorityMargin: Math.max(0, Math.min(HARD_POLICY_LIMITS.nonInferiorityMargin, numOr(src.nonInferiorityMargin, HARD_POLICY_LIMITS.nonInferiorityMargin))),
    zAlpha: Math.max(HARD_POLICY_LIMITS.zAlpha, numOr(src.zAlpha, HARD_POLICY_LIMITS.zAlpha)),
    minPairedSamples: Math.max(HARD_POLICY_LIMITS.minPairedSamples, Math.trunc(numOr(src.minPairedSamples, HARD_POLICY_LIMITS.minPairedSamples))),
    maxSubMetricDrop: Math.max(0, Math.min(HARD_POLICY_LIMITS.maxSubMetricDrop, numOr(src.maxSubMetricDrop, HARD_POLICY_LIMITS.maxSubMetricDrop))),
    maxFalseAbstainRise: Math.max(0, Math.min(HARD_POLICY_LIMITS.maxFalseAbstainRise, numOr(src.maxFalseAbstainRise, HARD_POLICY_LIMITS.maxFalseAbstainRise))),
    maxP95LatencyMs: Math.max(1, Math.min(HARD_POLICY_LIMITS.maxP95LatencyMs, numOr(src.maxP95LatencyMs, HARD_POLICY_LIMITS.maxP95LatencyMs))),
    latencySlackMs: Math.max(0, Math.min(HARD_POLICY_LIMITS.latencySlackMs, numOr(src.latencySlackMs, HARD_POLICY_LIMITS.latencySlackMs))),
  });
}

/**
 * Compute one-sided lower confidence bound L for paired differences (candidate_i - baseline_i).
 * Returns null if paired arrays are missing, mismatched, non-finite, or below minPairedSamples.
 */
export function computeOneSidedLowerBound(baselineScores, candidateScores, zAlpha = 2.128, minPairedSamples = HARD_POLICY_LIMITS.minPairedSamples) {
  if (!Array.isArray(baselineScores) || !Array.isArray(candidateScores)
    || baselineScores.length < minPairedSamples
    || baselineScores.length !== candidateScores.length) {
    return null;
  }
  const n = baselineScores.length;
  const diffs = new Array(n);
  let sum = 0;
  for (let i = 0; i < n; i += 1) {
    const d = Number(candidateScores[i]) - Number(baselineScores[i]);
    if (!Number.isFinite(d)) return null;
    diffs[i] = d;
    sum += d;
  }
  const mean = sum / n;
  let sqSum = 0;
  for (let i = 0; i < n; i += 1) {
    const delta = diffs[i] - mean;
    sqSum += delta * delta;
  }
  const std = n > 1 ? Math.sqrt(sqSum / (n - 1)) : 0;
  const stdError = std / Math.sqrt(n);
  const lowerBound = mean - zAlpha * stdError;
  return {
    n,
    mean: round4(mean),
    std: round4(std),
    stdError: round4(stdError),
    zAlpha,
    lowerBound: round4(lowerBound),
  };
}

function fingerprintSplits(splitData) {
  const dataset = splitData?.splits || splitData || {};
  const out = {};
  for (const name of ['dev', 'holdout', 'forward', 'adversarial']) {
    if (dataset[name] !== undefined) {
      out[name] = sha256Hex(canonicalJson(dataset[name]));
    }
  }
  return out;
}

function extractScore(splitEval) {
  if (typeof splitEval === 'number' && Number.isFinite(splitEval)) return splitEval;
  if (splitEval && typeof splitEval === 'object') {
    if (Number.isFinite(Number(splitEval.score))) return Number(splitEval.score);
    if (Number.isFinite(Number(splitEval.objectiveScore))) return Number(splitEval.objectiveScore);
  }
  return null;
}

/**
 * Issue a cryptographically signed, fully bound, deterministic single-use releaseTicket (P0-02, P0-03, P0-09).
 * FAILS CLOSED if ticketSecret is missing or provenance is unverified/synthetic.
 */
export function issueReleaseTicket({
  candidateVersionId,
  versionId = null,
  candidateGenome,
  candidateSha256,
  corpusCompatEpoch = 1,
  geometryFrameId = 'frame-default-v1',
  frameId = null,
  frameContentHash = null,
  modelKey = null,
  provenance,
  splitFingerprints = null,
  judgeFingerprint = null,
  approver,
  policyDigest = null,
  provenanceDigest = null,
  gateSummary = null,
  ticketSecret = null,
  issuedAt = null,
  expiresAt = null,
  ttlMs = DEFAULT_TICKET_TTL_MS,
  releaseTicketId = null,
  ticketId = null,
} = {}) {
  const secret = (typeof ticketSecret === 'string' && ticketSecret.trim())
    ? ticketSecret.trim()
    : (typeof process.env.ECHO_RSI_TICKET_SECRET === 'string' && process.env.ECHO_RSI_TICKET_SECRET.trim()
      ? process.env.ECHO_RSI_TICKET_SECRET.trim()
      : null);
  if (!secret) {
    throw Object.assign(new Error('issueReleaseTicket requires a non-empty ticketSecret or ECHO_RSI_TICKET_SECRET'), {
      code: 'TICKET_SIGNING_KEY_REQUIRED',
    });
  }

  const provCheck = validateVerifiedProvenance({
    ...(provenance || {}),
    ...(modelKey ? { modelKey } : {}),
    splitFingerprints,
  });
  if (!provCheck.ok) {
    throw Object.assign(new Error(`Cannot issue release ticket: ${provCheck.reason} (${provCheck.detail || ''})`), {
      code: provCheck.reason,
    });
  }

  const resolvedVersionId = String(versionId || candidateVersionId || '').trim();
  if (!resolvedVersionId) {
    throw Object.assign(new Error('issueReleaseTicket requires versionId / candidateVersionId'), {
      code: 'RELEASE_TICKET_VERSION_MISSING',
    });
  }
  if (!candidateSha256 || !/^[a-f0-9]{64}$/u.test(candidateSha256)) {
    throw Object.assign(new Error('issueReleaseTicket requires valid 64-hex candidateSha256'), {
      code: 'RELEASE_TICKET_CANDIDATE_SHA256_MISSING',
    });
  }
  if (!approver || typeof approver !== 'string') {
    throw Object.assign(new Error('issueReleaseTicket requires approver'), {
      code: 'RELEASE_TICKET_APPROVER_MISSING',
    });
  }

  const clamped = validateAndClampGenome(candidateGenome);
  const genomeDigest = computeGenomeSha256(clamped);
  const resolvedFrameId = String(frameId || geometryFrameId || 'frame-default-v1');
  const resolvedFrameHash = frameContentHash || defaultFrameContentHash(resolvedFrameId);
  const resolvedModelKey = provCheck.modelKey;
  const resolvedPolicyDigest = policyDigest || sha256Hex(canonicalJson(HARD_POLICY_LIMITS));
  const resolvedProvenanceDigest = provenanceDigest || sha256Hex(canonicalJson({
    embedderMode: provCheck.embedderMode,
    fixtureType: provCheck.fixtureType,
    modelKey: resolvedModelKey,
    splitFingerprints: splitFingerprints ?? null,
    judgeFingerprint: judgeFingerprint ?? null,
  }));

  const ts = issuedAt || new Date().toISOString();
  const exp = expiresAt || new Date(Date.parse(ts) + Math.max(60_000, Number(ttlMs) || DEFAULT_TICKET_TTL_MS)).toISOString();

  // P0-09: Deterministic ticketId for identical frozen candidate + binding prevents repeated gate re-minting bypass!
  const deterministicId = `rt-${sha256Hex(canonicalJson({
    versionId: resolvedVersionId,
    genomeDigest,
    candidateSha256,
    frameId: resolvedFrameId,
    frameContentHash: resolvedFrameHash,
    modelKey: resolvedModelKey,
    approver,
    corpusCompatEpoch,
    policyDigest: resolvedPolicyDigest,
    provenanceDigest: resolvedProvenanceDigest,
  })).slice(0, 24)}`;
  const resolvedTicketId = String(ticketId || releaseTicketId || deterministicId).trim();

  const draft = {
    schema: RELEASE_TICKET_SCHEMA,
    ticketId: resolvedTicketId,
    releaseTicketId: resolvedTicketId,
    singleUse: true,
    issuedAt: ts,
    expiresAt: exp,
    versionId: resolvedVersionId,
    candidateVersionId: resolvedVersionId,
    genomeDigest,
    genomeSha256: genomeDigest,
    candidateSha256,
    frameId: resolvedFrameId,
    geometryFrameId: resolvedFrameId,
    frameContentHash: resolvedFrameHash,
    modelKey: resolvedModelKey,
    embedderModelId: resolvedModelKey,
    corpusCompatEpoch,
    embedderMode: provCheck.embedderMode,
    fixtureType: provCheck.fixtureType,
    policyDigest: resolvedPolicyDigest,
    provenanceDigest: resolvedProvenanceDigest,
    splitFingerprints: splitFingerprints ?? null,
    judgeFingerprint: judgeFingerprint ?? null,
    gatePassed: true,
    approver,
    gateSummary,
  };

  const ticketSha256 = computeReleaseTicketSha256(draft);
  const signature = createHmac('sha256', secret).update(ticketSha256, 'utf8').digest('hex');
  return { ...draft, ticketSha256, signature };
}

export function verifyReleaseTicket(ticket, options = {}) {
  return verifyReleaseTicketIntegrity(ticket, options);
}

/**
 * Evaluate a candidate proposal against all non-compensatory RSI merge gates.
 */
export function evaluateMergeGate({
  candidateGenome,
  candidateVersionId = null,
  versionId = null,
  candidateSha256 = null,
  corpusCompatEpoch = 1,
  geometryFrameId = 'frame-default-v1',
  frameId = null,
  frameContentHash = null,
  modelKey = null,
  provenance = null,
  splitData = null,
  t0 = null,
  evaluations = {},
  approvalRecord = null,
  judgeFingerprint = null,
  policy = null,
  ticketSecret = null,
} = {}) {
  // P0-04: Clamp policy strictly to hard limits (never allows loosening!)
  const cfg = resolveHardPolicy(policy);
  const policyDigest = sha256Hex(canonicalJson(cfg));
  const failures = [];
  const gates = {};

  // 1. P0-03: Strict provenance + anti-synthetic check (NEVER fabricate onnx / external_verified)
  const mergedProvenance = {
    ...(evaluations?.provenance && typeof evaluations.provenance === 'object' ? evaluations.provenance : {}),
    ...(provenance && typeof provenance === 'object' ? provenance : {}),
    ...(modelKey ? { modelKey } : {}),
  };

  const knownSyntheticHit = detectKnownSyntheticData({
    provenance: mergedProvenance,
    splitData,
  });
  if (knownSyntheticHit) {
    return {
      schema: MERGE_GATE_SCHEMA,
      ok: false,
      decision: 'REJECT: SYNTHETIC_NOT_ELIGIBLE',
      reason: 'SYNTHETIC_NOT_ELIGIBLE',
      detail: knownSyntheticHit,
      gates: { syntheticCheck: { passed: false, reason: 'SYNTHETIC_NOT_ELIGIBLE', detail: knownSyntheticHit } },
      failures: [{ gate: 'syntheticCheck', reason: 'SYNTHETIC_NOT_ELIGIBLE', detail: knownSyntheticHit }],
      releaseTicket: null,
    };
  }

  const provCheck = validateVerifiedProvenance(mergedProvenance);
  if (!provCheck.ok) {
    return {
      schema: MERGE_GATE_SCHEMA,
      ok: false,
      decision: `REJECT: ${provCheck.reason}`,
      reason: provCheck.reason,
      detail: provCheck.detail,
      gates: { provenanceCheck: { passed: false, reason: provCheck.reason, detail: provCheck.detail } },
      failures: [{ gate: 'provenanceCheck', reason: provCheck.reason, detail: provCheck.detail }],
      releaseTicket: null,
    };
  }
  gates.provenanceCheck = { passed: true, embedderMode: provCheck.embedderMode, fixtureType: provCheck.fixtureType };

  if (!candidateGenome || typeof candidateGenome !== 'object') {
    return {
      schema: MERGE_GATE_SCHEMA,
      ok: false,
      decision: 'REJECT: CANDIDATE_GENOME_REQUIRED',
      reason: 'CANDIDATE_GENOME_REQUIRED',
      gates,
      failures: [{ gate: 'candidate', reason: 'CANDIDATE_GENOME_REQUIRED' }],
      releaseTicket: null,
    };
  }

  const resolvedVersionId = String(versionId || candidateVersionId || '').trim();
  if (!resolvedVersionId) {
    return {
      schema: MERGE_GATE_SCHEMA,
      ok: false,
      decision: 'REJECT: CANDIDATE_VERSION_ID_REQUIRED',
      reason: 'CANDIDATE_VERSION_ID_REQUIRED',
      gates,
      failures: [{ gate: 'candidate', reason: 'CANDIDATE_VERSION_ID_REQUIRED' }],
      releaseTicket: null,
    };
  }
  if (!candidateSha256 || !/^[a-f0-9]{64}$/u.test(candidateSha256)) {
    return {
      schema: MERGE_GATE_SCHEMA,
      ok: false,
      decision: 'REJECT: CANDIDATE_SHA256_REQUIRED',
      reason: 'CANDIDATE_SHA256_REQUIRED',
      gates,
      failures: [{ gate: 'candidate', reason: 'CANDIDATE_SHA256_REQUIRED' }],
      releaseTicket: null,
    };
  }

  const clampedGenome = validateAndClampGenome(candidateGenome);
  const genomeSha256 = computeGenomeSha256(clampedGenome);

  // 2. Mandatory split leakage audit via Wave 1 tools/echo-rsi-audit-splits.mjs
  if (!splitData || typeof splitData !== 'object') {
    return {
      schema: MERGE_GATE_SCHEMA,
      ok: false,
      decision: 'REJECT: SPLIT_DATA_REQUIRED',
      reason: 'SPLIT_DATA_REQUIRED',
      gates,
      failures: [{ gate: 'splitAudit', reason: 'SPLIT_DATA_REQUIRED' }],
      releaseTicket: null,
    };
  }

  let splitAudit;
  try {
    splitAudit = auditSplits(splitData, { t0: t0 ?? splitData?.T0 ?? splitData?.t0 });
  } catch (err) {
    return {
      schema: MERGE_GATE_SCHEMA,
      ok: false,
      decision: 'REJECT: SPLIT_AUDIT_ERROR',
      reason: 'SPLIT_AUDIT_ERROR',
      detail: err.message,
      gates: { ...gates, splitAudit: { passed: false, error: err.message } },
      failures: [{ gate: 'splitAudit', reason: 'SPLIT_AUDIT_ERROR', detail: err.message }],
      releaseTicket: null,
    };
  }

  gates.splitAudit = {
    passed: splitAudit.ok === true,
    violationCount: splitAudit.violationCount,
    splitCounts: splitAudit.splitCounts,
  };
  if (!splitAudit.ok) {
    return {
      schema: MERGE_GATE_SCHEMA,
      ok: false,
      decision: 'REJECT: SPLIT_LEAKAGE_DETECTED',
      reason: 'SPLIT_LEAKAGE_DETECTED',
      splitAudit,
      gates,
      failures: [{ gate: 'splitAudit', reason: 'SPLIT_LEAKAGE_DETECTED', violationCount: splitAudit.violationCount }],
      releaseTicket: null,
    };
  }

  const splitFingerprints = fingerprintSplits(splitData);
  const baselineEval = evaluations?.baseline || {};
  const candidateEval = evaluations?.candidate || {};

  // 3. Gate A: Dev improvement (non-compensatory + mandatory paired CI)
  const devBase = extractScore(baselineEval.dev);
  const devCand = extractScore(candidateEval.dev);
  const devCi = computeOneSidedLowerBound(baselineEval.dev?.pairedScores, candidateEval.dev?.pairedScores, cfg.zAlpha, cfg.minPairedSamples);
  const devReg = (baselineEval.dev?.metrics && candidateEval.dev?.metrics)
    ? checkHardRegression(baselineEval.dev, candidateEval.dev, cfg)
    : { passed: true, violations: [] };

  if (devBase === null || devCand === null) {
    gates.dev = { passed: false, reason: 'DEV_EVAL_MISSING' };
    failures.push({ gate: 'dev', reason: 'DEV_EVAL_MISSING' });
  } else if (!devCi) {
    gates.dev = { passed: false, reason: 'INSUFFICIENT_PAIRED_SAMPLES', minPairedSamples: cfg.minPairedSamples };
    failures.push({ gate: 'dev', reason: 'INSUFFICIENT_PAIRED_SAMPLES' });
  } else {
    const devDelta = round4(devCand - devBase);
    const ciOk = devCi.lowerBound > 0;
    const passed = devDelta >= cfg.minDevGain - 1e-9 && ciOk && devReg.passed;
    gates.dev = {
      passed,
      baselineScore: devBase,
      candidateScore: devCand,
      delta: devDelta,
      minDevGain: cfg.minDevGain,
      ci: devCi,
      subMetricRegression: devReg,
    };
    if (!passed) {
      failures.push({
        gate: 'dev',
        reason: !devReg.passed ? 'DEV_SUBMETRIC_REGRESSION' : (!ciOk ? 'DEV_CI_NOT_POSITIVE' : 'DEV_INSUFFICIENT_GAIN'),
        delta: devDelta,
      });
    }
  }

  // 4. Gate B: Holdout non-degradation (strictly non-compensatory + mandatory paired CI)
  const holdBase = extractScore(baselineEval.holdout);
  const holdCand = extractScore(candidateEval.holdout);
  const holdCi = computeOneSidedLowerBound(baselineEval.holdout?.pairedScores, candidateEval.holdout?.pairedScores, cfg.zAlpha, cfg.minPairedSamples);
  const holdReg = (baselineEval.holdout?.metrics && candidateEval.holdout?.metrics)
    ? checkHardRegression(baselineEval.holdout, candidateEval.holdout, cfg)
    : { passed: true, violations: [] };

  if (holdBase === null || holdCand === null) {
    gates.holdout = { passed: false, reason: 'HOLDOUT_EVAL_MISSING' };
    failures.push({ gate: 'holdout', reason: 'HOLDOUT_EVAL_MISSING' });
  } else if (!holdCi) {
    gates.holdout = { passed: false, reason: 'INSUFFICIENT_PAIRED_SAMPLES', minPairedSamples: cfg.minPairedSamples };
    failures.push({ gate: 'holdout', reason: 'INSUFFICIENT_PAIRED_SAMPLES' });
  } else {
    const holdDelta = round4(holdCand - holdBase);
    const pointOk = holdDelta >= -cfg.maxHoldoutDrop - 1e-9;
    const ciOk = holdCi.lowerBound >= -cfg.nonInferiorityMargin - 1e-9;
    const passed = pointOk && ciOk && holdReg.passed;
    gates.holdout = {
      passed,
      baselineScore: holdBase,
      candidateScore: holdCand,
      delta: holdDelta,
      maxHoldoutDrop: cfg.maxHoldoutDrop,
      ci: holdCi,
      subMetricRegression: holdReg,
    };
    if (!passed) {
      failures.push({
        gate: 'holdout',
        reason: !holdReg.passed ? 'HOLDOUT_SUBMETRIC_REGRESSION' : (!ciOk ? 'HOLDOUT_CI_BELOW_MARGIN' : 'HOLDOUT_REGRESSION'),
        delta: holdDelta,
      });
    }
  }

  // 5. Gate C: Forward non-degradation (strictly non-compensatory + mandatory paired CI)
  const fwdBase = extractScore(baselineEval.forward);
  const fwdCand = extractScore(candidateEval.forward);
  const fwdCi = computeOneSidedLowerBound(baselineEval.forward?.pairedScores, candidateEval.forward?.pairedScores, cfg.zAlpha, cfg.minPairedSamples);
  const fwdReg = (baselineEval.forward?.metrics && candidateEval.forward?.metrics)
    ? checkHardRegression(baselineEval.forward, candidateEval.forward, cfg)
    : { passed: true, violations: [] };

  if (fwdBase === null || fwdCand === null) {
    gates.forward = { passed: false, reason: 'FORWARD_EVAL_MISSING' };
    failures.push({ gate: 'forward', reason: 'FORWARD_EVAL_MISSING' });
  } else if (!fwdCi) {
    gates.forward = { passed: false, reason: 'INSUFFICIENT_PAIRED_SAMPLES', minPairedSamples: cfg.minPairedSamples };
    failures.push({ gate: 'forward', reason: 'INSUFFICIENT_PAIRED_SAMPLES' });
  } else {
    const fwdDelta = round4(fwdCand - fwdBase);
    const pointOk = fwdDelta >= -cfg.maxForwardDrop - 1e-9;
    const ciOk = fwdCi.lowerBound >= -cfg.nonInferiorityMargin - 1e-9;
    const passed = pointOk && ciOk && fwdReg.passed;
    gates.forward = {
      passed,
      baselineScore: fwdBase,
      candidateScore: fwdCand,
      delta: fwdDelta,
      maxForwardDrop: cfg.maxForwardDrop,
      ci: fwdCi,
      subMetricRegression: fwdReg,
    };
    if (!passed) {
      failures.push({
        gate: 'forward',
        reason: !fwdReg.passed ? 'FORWARD_SUBMETRIC_REGRESSION' : (!ciOk ? 'FORWARD_CI_BELOW_MARGIN' : 'FORWARD_REGRESSION'),
        delta: fwdDelta,
      });
    }
  }

  // 6. Gate D: Adversarial / OOV sentinel — strictly 0 severe violations
  const advCand = candidateEval.adversarial;
  const advBase = baselineEval.adversarial;
  if (!advCand || typeof advCand !== 'object' || !Number.isInteger(advCand.severeViolations)) {
    gates.adversarial = { passed: false, reason: 'ADVERSARIAL_EVAL_MISSING' };
    failures.push({ gate: 'adversarial', reason: 'ADVERSARIAL_EVAL_MISSING' });
  } else {
    const zeroSevere = advCand.severeViolations <= 0;
    const advBaseScore = extractScore(advBase);
    const advCandScore = extractScore(advCand);
    const advDelta = (advBaseScore !== null && advCandScore !== null) ? round4(advCandScore - advBaseScore) : null;
    const scoreOk = advDelta === null ? true : advDelta >= -cfg.maxAdversarialDrop - 1e-9;
    const passed = zeroSevere && scoreOk;
    gates.adversarial = {
      passed,
      severeViolations: advCand.severeViolations,
      maxSevereViolations: 0,
      baselineScore: advBaseScore,
      candidateScore: advCandScore,
      delta: advDelta,
    };
    if (!passed) {
      failures.push({
        gate: 'adversarial',
        reason: !zeroSevere ? 'ADVERSARIAL_SEVERE_VIOLATION' : 'ADVERSARIAL_REGRESSION',
        severeViolations: advCand.severeViolations,
      });
    }
  }

  // 7. Gate E: External subject approval record
  const approvalCheck = validateApprovalRecord(approvalRecord, genomeSha256);
  gates.approval = { passed: approvalCheck.ok, reason: approvalCheck.ok ? null : approvalCheck.reason };
  if (!approvalCheck.ok) {
    failures.push({ gate: 'approval', reason: approvalCheck.reason });
  }

  // 8. Sequential E-value / Ville barrier guard (Codex Issue 07 via echo-proof.mjs scoreBoundedReplay)
  const enforceSequentialGuard = Boolean(policy && policy.enforceSequentialGuard === true);
  const sequentialHoldout = evaluateSequentialReplayGuard(
    baselineEval.holdout?.pairedScores,
    candidateEval.holdout?.pairedScores,
    {
      stake: policy?.sequentialStake ?? 0.5,
      candidateIndex: policy?.candidateIndex ?? 1,
      alphaBudget: policy?.alphaBudget ?? 0.05,
    },
  );
  gates.sequentialReplay = {
    passed: enforceSequentialGuard ? sequentialHoldout.allowed : true,
    enforced: enforceSequentialGuard,
    ...sequentialHoldout,
  };
  if (enforceSequentialGuard && !sequentialHoldout.allowed) {
    failures.push({
      gate: 'sequentialReplay',
      reason: 'SEQUENTIAL_EVALUE_BELOW_BARRIER',
      lower: sequentialHoldout.lower,
      threshold: sequentialHoldout.threshold,
    });
  }

  if (failures.length > 0) {
    const primaryReason = failures[0].reason;
    return {
      schema: MERGE_GATE_SCHEMA,
      ok: false,
      decision: `REJECT: ${primaryReason}`,
      reason: primaryReason,
      genomeSha256,
      policyDigest,
      splitAudit,
      splitFingerprints,
      gates,
      failures,
      releaseTicket: null,
    };
  }

  const gateSummary = {
    devDelta: gates.dev.delta,
    holdoutDelta: gates.holdout.delta,
    forwardDelta: gates.forward.delta,
    adversarialSevereViolations: gates.adversarial.severeViolations,
  };

  let releaseTicket;
  try {
    releaseTicket = issueReleaseTicket({
      versionId: resolvedVersionId,
      candidateGenome: clampedGenome,
      candidateSha256,
      corpusCompatEpoch,
      frameId: frameId || geometryFrameId,
      frameContentHash: frameContentHash || defaultFrameContentHash(frameId || geometryFrameId),
      modelKey: provCheck.modelKey,
      provenance: mergedProvenance,
      splitFingerprints,
      judgeFingerprint,
      approver: approvalRecord.approver,
      policyDigest,
      gateSummary,
      ticketSecret,
    });
  } catch (err) {
    return {
      schema: MERGE_GATE_SCHEMA,
      ok: false,
      decision: `REJECT: ${err.code || 'TICKET_ISSUE_FAILED'}`,
      reason: err.code || 'TICKET_ISSUE_FAILED',
      detail: err.message,
      genomeSha256,
      policyDigest,
      splitAudit,
      splitFingerprints,
      gates,
      failures: [{ gate: 'ticketSign', reason: err.code || 'TICKET_ISSUE_FAILED', detail: err.message }],
      releaseTicket: null,
    };
  }

  return {
    schema: MERGE_GATE_SCHEMA,
    ok: true,
    decision: 'APPROVE_RELEASE_TICKET',
    reason: 'ALL_GATES_PASSED',
    genomeSha256,
    policyDigest,
    splitAudit,
    splitFingerprints,
    gates,
    failures: [],
    releaseTicket,
  };
}

export function mergeGateCli(args, { stdout = process.stdout } = {}) {
  try {
    if (args.includes('--help') || args.length === 0) {
      stdout.write(JSON.stringify({
        usage: 'node tools/echo-rsi-merge-gate.mjs --proposal=<file> --splits=<file> [--approval=<file>] [--t0=<ISO-8601>] [--out=<file>]',
      }) + '\n');
      return 0;
    }

    const opts = {};
    for (let i = 0; i < args.length; i += 1) {
      const m = /^--([a-z0-9-]+)(?:=(.*))?$/.exec(args[i]);
      if (!m) throw new Error(`Invalid argument: ${args[i]}`);
      const key = m[1];
      const val = m[2] ?? args[++i];
      if (!val || val.startsWith('--')) throw new Error(`Missing value for --${key}`);
      opts[key] = val;
    }

    const readJson = (fp) => JSON.parse(fs.readFileSync(path.resolve(fp), 'utf8').replace(/^\uFEFF/, ''));
    if (!opts.proposal || !opts.splits) {
      throw new Error('Both --proposal=<file> and --splits=<file> are required');
    }

    const proposal = readJson(opts.proposal);
    const splitData = readJson(opts.splits);
    const approvalRecord = opts.approval ? readJson(opts.approval) : (proposal.approvalRecord || null);

    // P0-04: STRICTLY IGNORE untrusted proposal.policy! Always use server-enforced HARD_POLICY_LIMITS.
    const report = evaluateMergeGate({
      candidateGenome: proposal.candidateGenome || proposal.genomeParams || proposal.genome,
      candidateVersionId: proposal.candidateVersionId || proposal.versionId || null,
      candidateSha256: proposal.candidateSha256 || proposal.sha256 || null,
      corpusCompatEpoch: proposal.corpusCompatEpoch ?? 1,
      geometryFrameId: proposal.geometryFrameId || proposal.frameId || 'frame-default-v1',
      frameContentHash: proposal.frameContentHash || null,
      modelKey: proposal.modelKey || proposal.provenance?.modelKey || proposal.provenance?.embedderModelId || null,
      provenance: proposal.provenance || null,
      splitData,
      t0: opts.t0 || splitData?.T0 || splitData?.t0 || null,
      evaluations: proposal.evaluations || {},
      approvalRecord,
      judgeFingerprint: proposal.judgeFingerprint || null,
      policy: null,
    });

    const jsonText = JSON.stringify(report, null, 2) + '\n';
    if (opts.out) {
      fs.mkdirSync(path.dirname(path.resolve(opts.out)), { recursive: true });
      fs.writeFileSync(path.resolve(opts.out), jsonText, 'utf8');
    }
    stdout.write(jsonText);
    return report.ok ? 0 : 1;
  } catch (err) {
    stdout.write(JSON.stringify({ schema: MERGE_GATE_SCHEMA, ok: false, error: err.message }) + '\n');
    return 2;
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = mergeGateCli(process.argv.slice(2));
}
