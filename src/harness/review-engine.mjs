/**
 * AgentSoul v4.0 (Wave 6 / W6-F) — Automated Code Review Engine
 *
 * Implements closed-loop "Review Until 0 P0 / 0 P1" bound to immutable snapshot hashes:
 *   - Roles: Reviewer (read-only), Fixer (scoped to authorized finding files), Verifier
 *   - Structured findings with severity (P0/P1/P2/P3), file, lineStart, lineEnd, evidence, fingerprint
 *   - Hard gate:
 *       PASS = complete && reviewedSnapshot === currentSnapshot
 *              && openP0 === 0 && openP1 === 0
 *              && verificationPassed && privacyPassed && ownershipPassed
 *   - Anti-gaming invariants:
 *       * Malformed / incomplete / timed-out / errored review NEVER counts as zero findings.
 *       * Unchanged snapshot after blocking findings NEVER passes or spins forever.
 *       * Consecutive identical blocking finding fingerprints trigger stagnation exit.
 *       * Any new change invalidates prior review receipts immediately.
 */

import crypto from 'node:crypto';

export const REVIEW_SEVERITIES = Object.freeze(['P0', 'P1', 'P2', 'P3']);
export const DEFAULT_BLOCK_SEVERITIES = Object.freeze(['P0', 'P1']);
export const DEFAULT_MAX_ROUNDS = 5;
export const MAX_ALLOWED_ROUNDS = 20;
export const DEFAULT_STAGNATION_ROUNDS = 2;
export const DEFAULT_REVIEW_TIMEOUT_MS = 60_000;

export const REVIEW_ROLES = Object.freeze({
  Implementer: Object.freeze({ role: 'Implementer', readonly: false, scope: 'assigned-write-domain' }),
  Reviewer: Object.freeze({ role: 'Reviewer', readonly: true, scope: 'readonly-diff-evidence' }),
  Fixer: Object.freeze({ role: 'Fixer', readonly: false, scope: 'authorized-finding-files' }),
  Verifier: Object.freeze({ role: 'Verifier', readonly: true, scope: 'deterministic-checks' }),
  Coordinator: Object.freeze({ role: 'Coordinator', readonly: true, scope: 'state-and-gate' }),
});

/**
 * Compute deterministic SHA-256 hash for a snapshot (files array, string, or structured object).
 */
export function computeSnapshotHash(snapshot) {
  const hash = crypto.createHash('sha256');
  if (typeof snapshot === 'string') {
    hash.update('str:');
    hash.update(snapshot);
    return hash.digest('hex');
  }
  if (Buffer.isBuffer(snapshot)) {
    hash.update('buf:');
    hash.update(snapshot);
    return hash.digest('hex');
  }
  if (snapshot && typeof snapshot === 'object' && typeof snapshot.snapshotHash === 'string' && snapshot.snapshotHash.trim()) {
    return snapshot.snapshotHash.trim();
  }
  if (Array.isArray(snapshot)) {
    const sorted = [...snapshot]
      .map((item) => ({
        path: String(item?.path || '').replace(/\\/g, '/'),
        content: Buffer.isBuffer(item?.content) ? item.content.toString('base64') : String(item?.content ?? ''),
      }))
      .sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0));
    hash.update('files:');
    for (const entry of sorted) {
      hash.update(entry.path);
      hash.update('\0');
      hash.update(entry.content);
      hash.update('\0');
    }
    return hash.digest('hex');
  }
  if (snapshot && typeof snapshot === 'object') {
    if (Array.isArray(snapshot.files)) {
      return computeSnapshotHash(snapshot.files);
    }
    hash.update('obj:');
    hash.update(stableStringify(snapshot));
    return hash.digest('hex');
  }
  throw new Error('Cannot compute snapshotHash from empty/unsupported snapshot input');
}

function stableStringify(val) {
  if (val === null || typeof val !== 'object') return JSON.stringify(val);
  if (Array.isArray(val)) return '[' + val.map((v) => stableStringify(v)).join(',') + ']';
  const keys = Object.keys(val).sort();
  return '{' + keys.map((k) => `${JSON.stringify(k)}:${stableStringify(val[k])}`).join(',') + '}';
}

/**
 * Compute stable fingerprint for a normalized finding to detect cross-round stagnation.
 */
export function computeFindingFingerprint(finding) {
  const normFile = String(finding.file || '').replace(/\\/g, '/').trim();
  const payload = [
    String(finding.severity || '').toUpperCase(),
    normFile,
    String(finding.lineStart ?? ''),
    String(finding.lineEnd ?? ''),
    String(finding.rule || '').trim(),
    String(finding.evidence || '').trim().replace(/\s+/g, ' '),
  ].join('|');
  return crypto.createHash('sha256').update(payload).digest('hex').slice(0, 20);
}

/**
 * Validate and normalize a single ReviewFinding with mandatory severity & line evidence.
 */
export function normalizeFinding(raw, index = 0) {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return { valid: false, error: `finding[${index}] must be an object` };
  }

  const severity = typeof raw.severity === 'string' ? raw.severity.trim().toUpperCase() : '';
  if (!REVIEW_SEVERITIES.includes(severity)) {
    return { valid: false, error: `finding[${index}] has invalid severity "${raw.severity}"` };
  }

  const file = typeof raw.file === 'string' ? raw.file.replace(/\\/g, '/').trim() : '';
  if (!file) {
    return { valid: false, error: `finding[${index}] missing non-empty file path` };
  }

  const lineStart = Number(raw.lineStart ?? raw.line);
  const lineEnd = Number(raw.lineEnd ?? raw.lineStart ?? raw.line);
  if (!Number.isInteger(lineStart) || lineStart < 1) {
    return { valid: false, error: `finding[${index}] missing valid positive integer lineStart` };
  }
  if (!Number.isInteger(lineEnd) || lineEnd < lineStart) {
    return { valid: false, error: `finding[${index}] has invalid lineEnd (${raw.lineEnd}) < lineStart (${lineStart})` };
  }

  const evidence = typeof raw.evidence === 'string' ? raw.evidence.trim() : '';
  if (!evidence) {
    return { valid: false, error: `finding[${index}] missing non-empty evidence` };
  }

  const rule = typeof raw.rule === 'string' && raw.rule.trim() ? raw.rule.trim() : 'unspecified-rule';
  const impact = typeof raw.impact === 'string' ? raw.impact.trim() : '';
  const recommendation = typeof raw.recommendation === 'string' ? raw.recommendation.trim() : '';

  const base = {
    id: typeof raw.id === 'string' && raw.id.trim() ? raw.id.trim() : `F-${index + 1}`,
    severity,
    file,
    lineStart,
    lineEnd,
    rule,
    evidence,
    impact,
    recommendation,
  };
  const fingerprint = typeof raw.fingerprint === 'string' && raw.fingerprint.trim()
    ? raw.fingerprint.trim()
    : computeFindingFingerprint(base);

  return {
    valid: true,
    finding: {
      ...base,
      fingerprint,
    },
  };
}

/**
 * Validate raw reviewer response. Malformed/incomplete responses are NEVER treated as clean.
 */
export function validateReviewResponse(raw, expectedSnapshotHash, round) {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return { valid: false, error: 'reviewer returned non-object or null payload' };
  }
  if (raw.complete !== true) {
    return { valid: false, error: 'review marked incomplete (complete !== true)' };
  }
  if (!Array.isArray(raw.findings)) {
    return { valid: false, error: 'reviewer response missing findings array' };
  }

  const rawHash = typeof raw.snapshotHash === 'string' ? raw.snapshotHash.trim() : '';
  const rawId = typeof raw.snapshotId === 'string' ? raw.snapshotId.trim() : '';

  if (rawHash && rawId && rawHash !== rawId) {
    return {
      valid: false,
      reason: 'conflicting_snapshot_binding',
      error: `reviewer response has conflicting snapshotHash ("${rawHash}") and snapshotId ("${rawId}")`,
    };
  }

  const attestedSnapshot = rawHash || rawId;
  if (!attestedSnapshot) {
    return {
      valid: false,
      reason: 'missing_snapshot_binding',
      error: 'reviewer response missing explicit non-empty snapshotHash or snapshotId',
    };
  }

  const expected = typeof expectedSnapshotHash === 'string' ? expectedSnapshotHash.trim() : '';
  if (!expected) {
    return {
      valid: false,
      reason: 'missing_expected_snapshot',
      error: 'expectedSnapshotHash must be a non-empty string',
    };
  }

  if (attestedSnapshot !== expected) {
    return {
      valid: false,
      reason: 'snapshot_mismatch',
      error: `reviewer snapshot mismatch: reviewed "${attestedSnapshot}" !== current "${expected}"`,
    };
  }

  const findings = [];
  for (let i = 0; i < raw.findings.length; i++) {
    const norm = normalizeFinding(raw.findings[i], i);
    if (!norm.valid) {
      return { valid: false, reason: 'invalid_finding', error: norm.error };
    }
    findings.push(norm.finding);
  }

  return {
    valid: true,
    result: {
      snapshotId: attestedSnapshot,
      snapshotHash: attestedSnapshot,
      round,
      complete: true,
      findings,
      verificationPassed: raw.verificationPassed !== false,
    },
  };
}

export function countFindingsBySeverity(findings) {
  const counts = { P0: 0, P1: 0, P2: 0, P3: 0 };
  for (const f of findings || []) {
    if (counts[f.severity] !== undefined) counts[f.severity]++;
  }
  return counts;
}

/**
 * Hard Gate evaluation (exact spec DS6 formula).
 */
export function evaluateReviewGate({
  complete,
  reviewedSnapshot,
  currentSnapshot,
  findings = [],
  verificationPassed,
  privacyPassed,
  ownershipPassed,
  blockSeverities = DEFAULT_BLOCK_SEVERITIES,
}) {
  const counts = countFindingsBySeverity(findings);
  const effectiveBlockSet = new Set(['P0', 'P1', ...(Array.isArray(blockSeverities) ? blockSeverities : [])]);
  const blockingFindings = (findings || []).filter((f) => effectiveBlockSet.has(f.severity));

  const checks = {
    complete: complete === true,
    snapshotMatches: Boolean(reviewedSnapshot && currentSnapshot && reviewedSnapshot === currentSnapshot),
    zeroP0: counts.P0 === 0,
    zeroP1: counts.P1 === 0,
    zeroBlocking: blockingFindings.length === 0,
    verificationPassed: verificationPassed === true,
    privacyPassed: privacyPassed === true,
    ownershipPassed: ownershipPassed === true,
  };

  const passed = Object.values(checks).every(Boolean);
  const failedChecks = Object.entries(checks)
    .filter(([, ok]) => !ok)
    .map(([name]) => name);

  return {
    passed,
    checks,
    failedChecks,
    counts,
    openP0: counts.P0,
    openP1: counts.P1,
    blockingCount: blockingFindings.length,
    blockingFindings,
  };
}

/**
 * Issue an immutable review receipt bound to a specific snapshotHash.
 */
export function issueReviewReceipt(loopResult) {
  if (!loopResult || typeof loopResult !== 'object') {
    throw new Error('Cannot issue review receipt from empty result');
  }
  const receiptId = `rcpt_${crypto.randomUUID().slice(0, 12)}`;
  const issuedAt = new Date().toISOString();
  const body = {
    receiptId,
    reviewId: loopResult.reviewId,
    snapshotHash: loopResult.finalSnapshotHash,
    passed: loopResult.passed === true,
    status: loopResult.status,
    rounds: loopResult.roundsExecuted,
    openP0: loopResult.gate?.openP0 ?? 0,
    openP1: loopResult.gate?.openP1 ?? 0,
    counts: loopResult.gate?.counts || { P0: 0, P1: 0, P2: 0, P3: 0 },
    issuedAt,
  };
  const digest = crypto.createHash('sha256').update(stableStringify(body)).digest('hex').slice(0, 24);
  return Object.freeze({ ...body, digest });
}

/**
 * Verify a review receipt against the current snapshotHash.
 * Any change to code (different snapshotHash) immediately invalidates the receipt.
 */
export function verifyReviewReceipt(receipt, currentSnapshotHash) {
  if (!receipt || typeof receipt !== 'object') {
    return { valid: false, reason: 'missing_receipt' };
  }
  if (!currentSnapshotHash || typeof currentSnapshotHash !== 'string') {
    return { valid: false, reason: 'missing_current_snapshot' };
  }
  const { digest, ...body } = receipt;
  const expectedDigest = crypto.createHash('sha256').update(stableStringify(body)).digest('hex').slice(0, 24);
  if (digest !== expectedDigest) {
    return { valid: false, reason: 'receipt_tampered' };
  }
  if (receipt.snapshotHash !== currentSnapshotHash) {
    return { valid: false, reason: 'snapshot_invalidated' };
  }
  if (receipt.passed !== true || receipt.openP0 !== 0 || receipt.openP1 !== 0) {
    return { valid: false, reason: 'receipt_not_passed' };
  }
  return { valid: true, reason: 'ok' };
}

function fingerprintSetKey(findings) {
  return [...new Set(findings.map((f) => f.fingerprint))].sort().join(',');
}

function runWithTimeout(fn, timeoutMs, label) {
  const limit = Number.isFinite(timeoutMs) && timeoutMs > 0 ? timeoutMs : DEFAULT_REVIEW_TIMEOUT_MS;
  return new Promise((resolve, reject) => {
    let settled = false;
    const timer = setTimeout(() => {
      if (settled) return;
      settled = true;
      const err = new Error(`${label} timed out after ${limit}ms`);
      err.code = 'REVIEW_TIMEOUT';
      reject(err);
    }, limit);

    Promise.resolve()
      .then(fn)
      .then(
        (value) => {
          if (settled) return;
          settled = true;
          clearTimeout(timer);
          resolve(value);
        },
        (err) => {
          if (settled) return;
          settled = true;
          clearTimeout(timer);
          reject(err);
        },
      );
  });
}

/**
 * ReviewEngine: drives snapshot-bound review -> fix -> re-review convergence loops.
 */
export class ReviewEngine {
  constructor(options = {}) {
    this.maxRounds = clampRounds(options.maxRounds ?? DEFAULT_MAX_ROUNDS);
    this.stagnationRounds = Math.max(2, Number(options.stagnationRounds ?? DEFAULT_STAGNATION_ROUNDS) || DEFAULT_STAGNATION_ROUNDS);
    this.reviewTimeoutMs = Number(options.reviewTimeoutMs ?? DEFAULT_REVIEW_TIMEOUT_MS) || DEFAULT_REVIEW_TIMEOUT_MS;
    this.fixTimeoutMs = Number(options.fixTimeoutMs ?? DEFAULT_REVIEW_TIMEOUT_MS) || DEFAULT_REVIEW_TIMEOUT_MS;
    this.blockSeverities = Array.isArray(options.blockSeverities) && options.blockSeverities.length
      ? [...new Set(['P0', 'P1', ...options.blockSeverities])]
      : [...DEFAULT_BLOCK_SEVERITIES];
    this.hooksEngine = options.hooksEngine || null;
    this._history = new Map();
  }

  getReview(reviewId) {
    return this._history.get(reviewId) || null;
  }

  listReviews() {
    return Array.from(this._history.values());
  }

  /**
   * Run closed-loop review until 0 P0 / 0 P1 + all gates pass, or hard stop on maxRounds/stagnation/error.
   *
   * Required callbacks:
   *   - getSnapshot: () => Promise<{ snapshotHash?: string, files?: [...], diff?: string, ... }>
   *   - reviewer: ({ reviewId, round, snapshot, snapshotHash, role, previousFindings }) => Promise<ReviewResult>
   * Optional callbacks:
   *   - fixer: ({ reviewId, round, snapshot, snapshotHash, blockingFindings, authorizedFiles, role }) => Promise<{ changed?: boolean, ... }>
   *   - verifier: ({ reviewId, round, snapshot, snapshotHash, role }) => Promise<{ passed: boolean, details?: any }>
   *   - privacyChecker: ({ snapshot, snapshotHash }) => Promise<{ passed: boolean, blockers?: any[] }>
   *   - ownershipChecker: ({ snapshot, snapshotHash, allowedFiles }) => Promise<{ passed: boolean, violations?: any[] }>
   */
  async run(options = {}) {
    const reviewId = options.reviewId || `rev_${crypto.randomUUID().slice(0, 12)}`;
    const maxRounds = clampRounds(options.maxRounds ?? this.maxRounds);
    const stagnationRounds = Math.max(2, Number(options.stagnationRounds ?? this.stagnationRounds) || DEFAULT_STAGNATION_ROUNDS);
    const blockSeverities = Array.isArray(options.blockSeverities) && options.blockSeverities.length
      ? [...new Set(['P0', 'P1', ...options.blockSeverities])]
      : this.blockSeverities;

    if (typeof options.reviewer !== 'function') {
      throw new Error('ReviewEngine.run requires a reviewer function');
    }

    const getSnapshot = typeof options.getSnapshot === 'function'
      ? options.getSnapshot
      : async () => options.snapshot;

    const verifier = typeof options.verifier === 'function' ? options.verifier : null;

    const privacyChecker = typeof options.privacyChecker === 'function'
      ? options.privacyChecker
      : async () => ({ passed: true });

    const ownershipChecker = typeof options.ownershipChecker === 'function'
      ? options.ownershipChecker
      : async () => ({ passed: true });

    const fixer = typeof options.fixer === 'function' ? options.fixer : null;
    const allowedWriteFiles = Array.isArray(options.allowedWriteFiles)
      ? new Set(options.allowedWriteFiles.map((f) => String(f).replace(/\\/g, '/')))
      : null;

    const startedAt = Date.now();
    const rounds = [];
    const blockingHistory = [];
    let previousBlockingFindings = [];
    let lastBlockingSnapshotHash = null;
    let consecutiveSameBlocking = 0;
    let previousBlockingKey = null;
    let finalSnapshotHash = null;
    let finalGate = null;
    let status = 'blocked';
    let terminationReason = 'max_rounds_exceeded';

    for (let round = 1; round <= maxRounds; round++) {
      const roundStart = Date.now();
      const snapshot = await getSnapshot({ reviewId, round });
      const currentSnapshotHash = computeSnapshotHash(snapshot);
      finalSnapshotHash = currentSnapshotHash;

      // Anti-gaming guard: if a previous round had blocking findings and the snapshot hash did NOT change,
      // reject immediately — never allow empty retries to turn green without code changes.
      if (lastBlockingSnapshotHash && currentSnapshotHash === lastBlockingSnapshotHash) {
        terminationReason = 'no_effective_change';
        status = 'blocked';
        finalGate = evaluateReviewGate({
          complete: false,
          reviewedSnapshot: currentSnapshotHash,
          currentSnapshot: currentSnapshotHash,
          findings: previousBlockingFindings,
          verificationPassed: false,
          privacyPassed: false,
          ownershipPassed: false,
          blockSeverities,
        });
        rounds.push({
          round,
          snapshotHash: currentSnapshotHash,
          complete: false,
          findings: previousBlockingFindings,
          counts: countFindingsBySeverity(previousBlockingFindings),
          error: 'snapshot_unchanged_after_blocking_findings',
          durationMs: Date.now() - roundStart,
        });
        break;
      }

      // Optional pre-review project hook gate
      if (this.hooksEngine) {
        const preHook = await this.hooksEngine.runEvent('pre-review', {
          reviewId,
          round,
          snapshotHash: currentSnapshotHash,
          files: Array.isArray(snapshot?.files) ? snapshot.files : undefined,
        });
        if (!preHook.allowed) {
          terminationReason = 'pre_review_hook_blocked';
          status = 'blocked';
          finalGate = evaluateReviewGate({
            complete: false,
            reviewedSnapshot: currentSnapshotHash,
            currentSnapshot: currentSnapshotHash,
            findings: [],
            verificationPassed: false,
            privacyPassed: false,
            ownershipPassed: false,
            blockSeverities,
          });
          rounds.push({
            round,
            snapshotHash: currentSnapshotHash,
            complete: false,
            findings: [],
            counts: { P0: 0, P1: 0, P2: 0, P3: 0 },
            error: `pre-review hook blocked by ${preHook.blockedBy}`,
            durationMs: Date.now() - roundStart,
          });
          break;
        }
      }

      // 1. Forensic / deterministic checks (privacy + ownership + verification)
      const [privacyRes, ownershipRes, verifyRes] = await Promise.all([
        safeCheck(() => privacyChecker({ reviewId, round, snapshot, snapshotHash: currentSnapshotHash })),
        safeCheck(() => ownershipChecker({ reviewId, round, snapshot, snapshotHash: currentSnapshotHash, allowedFiles: options.allowedWriteFiles })),
        verifier
          ? safeCheck(() => verifier({ reviewId, round, snapshot, snapshotHash: currentSnapshotHash, role: REVIEW_ROLES.Verifier }))
          : Promise.resolve({ passed: false, error: 'independent verifier is required' }),
      ]);

      // 2. Independent Reviewer (strict read-only context)
      let rawReview;
      try {
        rawReview = await runWithTimeout(
          () => options.reviewer({
            reviewId,
            round,
            snapshot,
            snapshotHash: currentSnapshotHash,
            role: REVIEW_ROLES.Reviewer,
            previousFindings: previousBlockingFindings,
          }),
          options.reviewTimeoutMs ?? this.reviewTimeoutMs,
          `reviewer(round ${round})`,
        );
      } catch (err) {
        terminationReason = err?.code === 'REVIEW_TIMEOUT' ? 'review_timeout' : 'review_error';
        status = 'blocked';
        finalGate = evaluateReviewGate({
          complete: false,
          reviewedSnapshot: currentSnapshotHash,
          currentSnapshot: currentSnapshotHash,
          findings: [],
          verificationPassed: verifyRes.passed,
          privacyPassed: privacyRes.passed,
          ownershipPassed: ownershipRes.passed,
          blockSeverities,
        });
        rounds.push({
          round,
          snapshotHash: currentSnapshotHash,
          complete: false,
          findings: [],
          counts: { P0: 0, P1: 0, P2: 0, P3: 0 },
          verificationPassed: verifyRes.passed,
          privacyPassed: privacyRes.passed,
          ownershipPassed: ownershipRes.passed,
          error: err?.message || 'reviewer execution failed',
          durationMs: Date.now() - roundStart,
        });
        break;
      }

      const validated = validateReviewResponse(rawReview, currentSnapshotHash, round);
      if (!validated.valid) {
        terminationReason = 'review_invalid';
        status = 'blocked';
        finalGate = evaluateReviewGate({
          complete: false,
          reviewedSnapshot: currentSnapshotHash,
          currentSnapshot: currentSnapshotHash,
          findings: [],
          verificationPassed: verifyRes.passed,
          privacyPassed: privacyRes.passed,
          ownershipPassed: ownershipRes.passed,
          blockSeverities,
        });
        rounds.push({
          round,
          snapshotHash: currentSnapshotHash,
          complete: false,
          findings: [],
          counts: { P0: 0, P1: 0, P2: 0, P3: 0 },
          verificationPassed: verifyRes.passed,
          privacyPassed: privacyRes.passed,
          ownershipPassed: ownershipRes.passed,
          error: validated.error,
          durationMs: Date.now() - roundStart,
        });
        break;
      }

      const reviewResult = validated.result;
      const roundVerificationPassed = verifyRes.passed && reviewResult.verificationPassed;

      // Re-check snapshot hasn't drifted during review
      const postReviewSnapshot = await getSnapshot({ reviewId, round, phase: 'post-review' });
      const postReviewHash = computeSnapshotHash(postReviewSnapshot);
      finalSnapshotHash = postReviewHash;

      const gate = evaluateReviewGate({
        complete: reviewResult.complete,
        reviewedSnapshot: reviewResult.snapshotHash,
        currentSnapshot: postReviewHash,
        findings: reviewResult.findings,
        verificationPassed: roundVerificationPassed,
        privacyPassed: privacyRes.passed,
        ownershipPassed: ownershipRes.passed,
        blockSeverities,
      });
      finalGate = gate;

      const roundRecord = {
        round,
        snapshotHash: reviewResult.snapshotHash,
        currentSnapshotHash: postReviewHash,
        complete: reviewResult.complete,
        findings: reviewResult.findings,
        counts: gate.counts,
        blockingFingerprints: gate.blockingFindings.map((f) => f.fingerprint),
        verificationPassed: roundVerificationPassed,
        privacyPassed: privacyRes.passed,
        ownershipPassed: ownershipRes.passed,
        gatePassed: gate.passed,
        failedChecks: gate.failedChecks,
        fixerResult: null,
        durationMs: Date.now() - roundStart,
      };
      rounds.push(roundRecord);

      // 3. Hard PASS check
      if (gate.passed) {
        status = 'passed';
        terminationReason = 'clean_pass';
        break;
      }

      // If snapshot drifted mid-review without blocking findings, continue to next round on fresh snapshot
      if (gate.blockingCount === 0 && !gate.checks.snapshotMatches) {
        previousBlockingFindings = [];
        lastBlockingSnapshotHash = null;
        if (round === maxRounds) {
          status = 'blocked';
          terminationReason = 'snapshot_drifted';
        }
        continue;
      }

      // If 0 P0/P1 but deterministic gates (verification/privacy/ownership) failed
      if (gate.blockingCount === 0) {
        status = 'blocked';
        terminationReason = `gate_failed:${gate.failedChecks.join(',')}`;
        break;
      }

      // 4. Stagnation detection on blocking findings
      const currentBlockingKey = fingerprintSetKey(gate.blockingFindings);
      blockingHistory.push({ round, snapshotHash: reviewResult.snapshotHash, key: currentBlockingKey });

      if (previousBlockingKey !== null && currentBlockingKey === previousBlockingKey) {
        consecutiveSameBlocking++;
      } else {
        consecutiveSameBlocking = 1;
        previousBlockingKey = currentBlockingKey;
      }

      if (consecutiveSameBlocking >= stagnationRounds) {
        status = 'blocked';
        terminationReason = 'stagnated';
        break;
      }

      // 5. Stop if maxRounds reached
      if (round >= maxRounds) {
        status = 'blocked';
        terminationReason = 'max_rounds_exceeded';
        break;
      }

      // 6. Invoke Fixer (if provided) on authorized finding files
      if (!fixer) {
        status = 'blocked';
        terminationReason = 'no_fixer_configured';
        break;
      }

      const findingFiles = [...new Set(gate.blockingFindings.map((f) => f.file))];
      const authorizedFiles = allowedWriteFiles
        ? findingFiles.filter((f) => allowedWriteFiles.has(f))
        : findingFiles;

      if (authorizedFiles.length === 0) {
        status = 'blocked';
        terminationReason = 'fixer_no_authorized_files';
        break;
      }

      lastBlockingSnapshotHash = postReviewHash;
      previousBlockingFindings = gate.blockingFindings;

      let fixOut;
      try {
        fixOut = await runWithTimeout(
          () => fixer({
            reviewId,
            round,
            snapshot: postReviewSnapshot,
            snapshotHash: postReviewHash,
            blockingFindings: gate.blockingFindings,
            authorizedFiles,
            role: REVIEW_ROLES.Fixer,
          }),
          options.fixTimeoutMs ?? this.fixTimeoutMs,
          `fixer(round ${round})`,
        );
      } catch (err) {
        roundRecord.fixerResult = { ok: false, error: err?.message || 'fixer failed' };
        status = 'blocked';
        terminationReason = err?.code === 'REVIEW_TIMEOUT' ? 'fixer_timeout' : 'fixer_error';
        break;
      }

      // Verify fixer actually produced a new snapshot — forbid empty spins
      const afterFixSnapshot = await getSnapshot({ reviewId, round, phase: 'post-fix' });
      const afterFixHash = computeSnapshotHash(afterFixSnapshot);
      const changed = afterFixHash !== postReviewHash;
      roundRecord.fixerResult = {
        ok: true,
        changed,
        beforeSnapshotHash: postReviewHash,
        afterSnapshotHash: afterFixHash,
        summary: typeof fixOut?.summary === 'string' ? fixOut.summary : undefined,
      };

      if (!changed) {
        finalSnapshotHash = afterFixHash;
        status = 'blocked';
        terminationReason = 'no_effective_change';
        break;
      }
    }

    const result = {
      reviewId,
      status,
      passed: status === 'passed',
      terminationReason,
      roundsExecuted: rounds.length,
      maxRounds,
      finalSnapshotHash,
      gate: finalGate,
      rounds,
      durationMs: Date.now() - startedAt,
      completedAt: new Date().toISOString(),
    };
    result.receipt = issueReviewReceipt(result);

    this._history.set(reviewId, result);
    return result;
  }
}

async function safeCheck(fn) {
  try {
    const res = await fn();
    if (typeof res === 'boolean') return { passed: res };
    if (res && typeof res === 'object') return { passed: res.passed === true, details: res };
    return { passed: false, error: 'check returned invalid value' };
  } catch (err) {
    return { passed: false, error: err?.message || 'check threw error' };
  }
}

function clampRounds(n) {
  const v = Number(n);
  if (!Number.isInteger(v) || v < 1) return DEFAULT_MAX_ROUNDS;
  return Math.min(v, MAX_ALLOWED_ROUNDS);
}

export function createReviewEngine(options = {}) {
  return new ReviewEngine(options);
}

export async function runReviewLoop(options = {}) {
  const engine = new ReviewEngine(options);
  return engine.run(options);
}
