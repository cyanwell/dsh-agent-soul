/**
 * AgentSoul v4.0 (Wave 6 / W6-G) — Automated Code Review Triggers
 *
 * Implements the three review trigger modes:
 *   1. on_pr           (alias: onPR)           — PR base..head review queue with dedupe
 *   2. pre_commit      (alias: preCommit)      — Non-blocking gate: checks matching receipt;
 *                                                if absent/stale, blocks commit immediately and
 *                                                queues background review without hanging Git hook
 *   3. wave_completion (alias: onWaveComplete) — Full Wave candidate tree verification + review loop
 *
 * Guarantees:
 *   - Deduplication by (repo, snapshotHash, trigger)
 *   - Re-entrancy guard (in-flight lock) + configurable cooldown window
 *   - Snapshot-bound receipts (any snapshot change invalidates previous receipts)
 */

import crypto from 'node:crypto';
import {
  computeSnapshotHash,
  verifyReviewReceipt,
} from './review-engine.mjs';

export const TRIGGER_TYPES = Object.freeze([
  'on_pr',
  'pre_commit',
  'wave_completion',
]);

const TRIGGER_ALIASES = Object.freeze({
  on_pr: 'on_pr',
  onPR: 'on_pr',
  pr: 'on_pr',
  pre_commit: 'pre_commit',
  preCommit: 'pre_commit',
  'pre-commit': 'pre_commit',
  wave_completion: 'wave_completion',
  onWaveComplete: 'wave_completion',
  on_wave_complete: 'wave_completion',
  'wave-complete': 'wave_completion',
});

export const DEFAULT_COOLDOWN_MS = 60_000;

export function normalizeTriggerType(trigger) {
  if (typeof trigger !== 'string') return null;
  return TRIGGER_ALIASES[trigger.trim()] || null;
}

export function normalizeRepoId(repo) {
  if (typeof repo !== 'string' || !repo.trim()) {
    throw new Error('Trigger requires a non-empty repo identifier');
  }
  return repo.trim().replace(/\\/g, '/').replace(/\/+$/, '');
}

export function makeTriggerKey(repo, snapshotHash, trigger) {
  const normRepo = normalizeRepoId(repo);
  const canonical = normalizeTriggerType(trigger);
  if (!canonical) throw new Error(`Unsupported review trigger: ${trigger}`);
  if (!snapshotHash || typeof snapshotHash !== 'string' || !snapshotHash.trim()) {
    throw new Error('Trigger key requires a non-empty snapshotHash');
  }
  return `${normRepo}::${snapshotHash.trim()}::${canonical}`;
}

function makeReceiptKey(repo, snapshotHash) {
  return `${normalizeRepoId(repo)}::${String(snapshotHash || '').trim()}`;
}

/**
 * ReviewTriggerManager: coordinates deduplicated, cooldown-protected review executions.
 */
export class ReviewTriggerManager {
  constructor(options = {}) {
    this.reviewEngine = options.reviewEngine || null;
    this.runReview = typeof options.runReview === 'function' ? options.runReview : null;
    this.hooksEngine = options.hooksEngine || null;
    this.cooldownMs = Number.isFinite(options.cooldownMs) && options.cooldownMs >= 0
      ? options.cooldownMs
      : DEFAULT_COOLDOWN_MS;
    this.cooldownByTrigger = options.cooldownByTrigger || {};
    this.now = typeof options.now === 'function' ? options.now : () => Date.now();
    this.enabledTriggers = {
      on_pr: options.enabledTriggers?.on_pr ?? options.enabledTriggers?.onPR ?? true,
      pre_commit: options.enabledTriggers?.pre_commit ?? options.enabledTriggers?.preCommit ?? true,
      wave_completion: options.enabledTriggers?.wave_completion ?? options.enabledTriggers?.onWaveComplete ?? true,
    };

    this._inFlight = new Map();       // triggerKey -> { jobId, promise, startedAt }
    this._completed = new Map();      // triggerKey -> { jobId, completedAt, result, status }
    this._jobs = new Map();           // jobId -> jobRecord
    this._receipts = new Map();       // `${repo}::${snapshotHash}` -> receipt
    this._stats = {
      totalRequests: 0,
      accepted: 0,
      dedupedInFlight: 0,
      dedupedCooldown: 0,
      disabledRejected: 0,
      preCommitAllowed: 0,
      preCommitBlocked: 0,
      completedPassed: 0,
      completedBlocked: 0,
      completedErrors: 0,
    };
  }

  _getCooldownFor(trigger) {
    const specific = this.cooldownByTrigger[trigger];
    if (Number.isFinite(specific) && specific >= 0) return specific;
    return this.cooldownMs;
  }

  recordReceipt(repo, snapshotHash, receipt) {
    const key = makeReceiptKey(repo, snapshotHash);
    this._receipts.set(key, receipt);
  }

  getReceipt(repo, snapshotHash) {
    const key = makeReceiptKey(repo, snapshotHash);
    return this._receipts.get(key) || null;
  }

  invalidateRepoReceipts(repo) {
    const prefix = `${normalizeRepoId(repo)}::`;
    let removed = 0;
    for (const k of [...this._receipts.keys()]) {
      if (k.startsWith(prefix)) {
        this._receipts.delete(k);
        removed++;
      }
    }
    return removed;
  }

  getJob(jobId) {
    return this._jobs.get(jobId) || null;
  }

  listJobs(filter = {}) {
    return Array.from(this._jobs.values()).filter((job) => {
      if (filter.repo && job.repo !== normalizeRepoId(filter.repo)) return false;
      if (filter.trigger && job.trigger !== normalizeTriggerType(filter.trigger)) return false;
      if (filter.status && job.status !== filter.status) return false;
      if (filter.snapshotHash && job.snapshotHash !== filter.snapshotHash) return false;
      return true;
    });
  }

  async waitForJob(jobId) {
    const job = this._jobs.get(jobId);
    if (!job) return null;
    if (job._promise) {
      await job._promise;
    }
    return this._jobs.get(jobId);
  }

  getStats() {
    return { ...this._stats, activeInFlight: this._inFlight.size, storedReceipts: this._receipts.size };
  }

  _resolveSnapshotHash(event) {
    if (typeof event.snapshotHash === 'string' && event.snapshotHash.trim()) {
      return event.snapshotHash.trim();
    }
    if (event.snapshot !== undefined) {
      return computeSnapshotHash(event.snapshot);
    }
    if (event.headSha) {
      return computeSnapshotHash({
        baseSha: event.baseSha || '',
        headSha: event.headSha,
        prNumber: event.prNumber ?? null,
      });
    }
    throw new Error('Trigger event requires snapshotHash, snapshot, or headSha');
  }

  async _executeReview(event, canonicalTrigger, repo, snapshotHash) {
    if (this.runReview) {
      return this.runReview({
        trigger: canonicalTrigger,
        repo,
        snapshotHash,
        event,
      });
    }
    if (this.reviewEngine && typeof event.reviewOptions === 'object') {
      return this.reviewEngine.run({
        ...event.reviewOptions,
        snapshot: event.reviewOptions.snapshot ?? event.snapshot ?? { snapshotHash },
      });
    }
    throw new Error('ReviewTriggerManager requires runReview callback or reviewEngine + event.reviewOptions');
  }

  _enqueueOrDedupe(canonicalTrigger, repo, snapshotHash, event) {
    const key = makeTriggerKey(repo, snapshotHash, canonicalTrigger);
    const currentTime = this.now();

    // 1. In-flight re-entrancy guard
    const existingInFlight = this._inFlight.get(key);
    if (existingInFlight) {
      this._stats.dedupedInFlight++;
      return {
        accepted: false,
        deduplicated: true,
        reason: 'in_flight',
        triggerKey: key,
        jobId: existingInFlight.jobId,
        promise: existingInFlight.promise,
      };
    }

    // 2. Cooldown guard (unless force === true)
    const cooldown = this._getCooldownFor(canonicalTrigger);
    const prev = this._completed.get(key);
    if (!event.force && prev && cooldown > 0) {
      const elapsed = currentTime - prev.completedAt;
      if (elapsed >= 0 && elapsed < cooldown) {
        this._stats.dedupedCooldown++;
        return {
          accepted: false,
          deduplicated: true,
          reason: 'cooldown',
          triggerKey: key,
          cooldownRemainingMs: cooldown - elapsed,
          jobId: prev.jobId,
          lastResult: prev.result,
        };
      }
    }

    // 3. Create new review job
    const jobId = `trg_${crypto.randomUUID().slice(0, 12)}`;
    const job = {
      jobId,
      triggerKey: key,
      trigger: canonicalTrigger,
      repo,
      snapshotHash,
      status: 'running',
      createdAt: currentTime,
      completedAt: null,
      result: null,
      error: null,
      metadata: event.metadata || {},
      _promise: null,
    };

    const runPromise = (async () => {
      try {
        const result = await this._executeReview(event, canonicalTrigger, repo, snapshotHash);
        const doneAt = this.now();
        job.completedAt = doneAt;
        job.result = result;
        job.status = result?.passed ? 'passed' : 'blocked';

        if (result?.passed) {
          this._stats.completedPassed++;
          if (result.receipt) {
            this.recordReceipt(repo, result.finalSnapshotHash || snapshotHash, result.receipt);
          }
        } else {
          this._stats.completedBlocked++;
        }

        if (canonicalTrigger === 'wave_completion' && this.hooksEngine) {
          job.postWaveHook = await this.hooksEngine.runEvent('post-wave', {
            repo,
            snapshotHash: result?.finalSnapshotHash || snapshotHash,
            reviewPassed: Boolean(result?.passed),
            reviewId: result?.reviewId || null,
          });
        }

        this._completed.set(key, {
          jobId,
          completedAt: doneAt,
          result,
          status: job.status,
        });
        return result;
      } catch (err) {
        const doneAt = this.now();
        job.completedAt = doneAt;
        job.status = 'error';
        job.error = err?.message || String(err);
        this._stats.completedErrors++;
        this._completed.set(key, {
          jobId,
          completedAt: doneAt,
          result: null,
          status: 'error',
        });
        return null;
      } finally {
        this._inFlight.delete(key);
      }
    })();

    job._promise = runPromise;
    this._jobs.set(jobId, job);
    this._inFlight.set(key, { jobId, promise: runPromise, startedAt: currentTime });
    this._stats.accepted++;

    return {
      accepted: true,
      deduplicated: false,
      reason: 'queued',
      triggerKey: key,
      jobId,
      promise: runPromise,
    };
  }

  /**
   * Unified trigger entry point for on_pr, pre_commit, and wave_completion.
   */
  async trigger(event = {}) {
    this._stats.totalRequests++;
    const canonical = normalizeTriggerType(event.trigger);
    if (!canonical) {
      throw new Error(`Unsupported review trigger: ${event.trigger}`);
    }

    const repo = normalizeRepoId(event.repo);
    const snapshotHash = this._resolveSnapshotHash(event);

    if (!this.enabledTriggers[canonical]) {
      this._stats.disabledRejected++;
      return {
        accepted: false,
        deduplicated: false,
        trigger: canonical,
        repo,
        snapshotHash,
        decision: 'skipped',
        reason: 'trigger_disabled',
      };
    }

    // Special non-blocking protocol for pre_commit:
    // Never hang git commit waiting on an LLM; verify receipt or block + queue background review.
    if (canonical === 'pre_commit') {
      const existingReceipt = event.receipt || this.getReceipt(repo, snapshotHash);
      const verified = verifyReviewReceipt(existingReceipt, snapshotHash);
      if (verified.valid) {
        this._stats.preCommitAllowed++;
        return {
          accepted: true,
          deduplicated: false,
          trigger: canonical,
          repo,
          snapshotHash,
          decision: 'allow',
          allowed: true,
          reason: 'valid_receipt',
          receipt: existingReceipt,
        };
      }

      this._stats.preCommitBlocked++;
      const dispatch = this._enqueueOrDedupe(canonical, repo, snapshotHash, event);
      return {
        accepted: dispatch.accepted,
        deduplicated: dispatch.deduplicated,
        trigger: canonical,
        repo,
        snapshotHash,
        triggerKey: dispatch.triggerKey,
        decision: 'block',
        allowed: false,
        reason: verified.reason === 'snapshot_invalidated'
          ? 'stale_review_receipt_requeue'
          : 'missing_valid_review_receipt',
        backgroundReviewQueued: dispatch.accepted,
        dedupeReason: dispatch.deduplicated ? dispatch.reason : null,
        cooldownRemainingMs: dispatch.cooldownRemainingMs ?? null,
        jobId: dispatch.jobId,
      };
    }

    // on_pr and wave_completion
    const dispatch = this._enqueueOrDedupe(canonical, repo, snapshotHash, event);
    const shouldAwait = event.awaitResult === true
      || (canonical === 'wave_completion' && event.awaitResult !== false);

    if (!dispatch.accepted) {
      return {
        accepted: false,
        deduplicated: true,
        trigger: canonical,
        repo,
        snapshotHash,
        triggerKey: dispatch.triggerKey,
        reason: dispatch.reason,
        cooldownRemainingMs: dispatch.cooldownRemainingMs ?? null,
        jobId: dispatch.jobId,
        lastResult: dispatch.lastResult ?? null,
      };
    }

    if (shouldAwait) {
      const result = await dispatch.promise;
      const job = this.getJob(dispatch.jobId);
      return {
        accepted: true,
        deduplicated: false,
        trigger: canonical,
        repo,
        snapshotHash,
        triggerKey: dispatch.triggerKey,
        jobId: dispatch.jobId,
        status: job?.status || 'error',
        passed: Boolean(result?.passed),
        result,
        postWaveHook: job?.postWaveHook || null,
      };
    }

    return {
      accepted: true,
      deduplicated: false,
      trigger: canonical,
      repo,
      snapshotHash,
      triggerKey: dispatch.triggerKey,
      jobId: dispatch.jobId,
      status: 'running',
      queued: true,
    };
  }

  triggerOnPR(params) {
    return this.trigger({ ...params, trigger: 'on_pr' });
  }

  triggerPreCommit(params) {
    return this.trigger({ ...params, trigger: 'pre_commit' });
  }

  triggerWaveCompletion(params) {
    return this.trigger({ ...params, trigger: 'wave_completion' });
  }
}

export function createReviewTriggerManager(options = {}) {
  return new ReviewTriggerManager(options);
}
