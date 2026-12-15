export async function reconcileRunForResume(store, runId, options = {}) {
  const run = store.getRun(runId);
  if (!run) throw Object.assign(new Error(`run not found: ${runId}`), { code: 'RUN_NOT_FOUND' });
  if (['completed', 'failed', 'cancelled'].includes(run.status)) return { ok: false, status: 'blocked', code: 'RUN_TERMINAL', leaseEpoch: run.leaseEpoch, run };
  const reasons = [];
  const executions = store.listToolExecutions(runId);
  for (const execution of executions) {
    if (['completed', 'failed', 'cancelled', 'timed_out', 'outcome_unknown'].includes(execution.phase)) continue;
    if (execution.effect === 'read') {
      store.resetToolExecutionForReplay?.(execution.execKey);
      continue;
    }
    if (execution.effect === 'write') {
      let check = null;
      if (typeof options.verifyWriteHash === 'function') {
        try { check = await options.verifyWriteHash(execution); } catch { check = null; }
      }
      if (check === true || check?.state === 'applied') {
        store.recordToolOutcome(execution.execKey, {
          phase: 'completed', ok: true,
          actualPostHash: check?.actualPostHash || execution.expectedPostHash || null,
          result: { reconciled: 'write_hash_verified' },
        });
      } else if (check?.state === 'not_applied') {
        const reset = store.resetToolExecutionForReplay?.(execution.execKey, { allowWrite: true });
        if (!reset?.updated) reasons.push(`write_replay_not_scheduled:${execution.execKey}`);
      } else {
        const reason = `write_hash_unverified:${execution.execKey}`;
        store.recordToolOutcome(execution.execKey, { phase: 'outcome_unknown', ok: false, error: { code: 'UNVERIFIED_WRITE_STATE', message: reason } });
        reasons.push(reason);
      }
      continue;
    }
    if (execution.effect === 'exec' && typeof options.verifyGitCommit === 'function') {
      let committed = false;
      try { committed = (await options.verifyGitCommit(execution)) === true; } catch { committed = false; }
      if (committed) {
        store.recordToolOutcome(execution.execKey, { phase: 'completed', ok: true, result: { reconciled: 'git_commit_verified' } });
        continue;
      }
    }
    if (execution.effect === 'network' && typeof options.queryExternalStatus === 'function') {
      let known = null;
      try { known = await options.queryExternalStatus(execution); } catch { known = null; }
      if (known === 'completed' || known === 'failed') {
        store.recordToolOutcome(execution.execKey, { phase: known, ok: known === 'completed', error: known === 'failed' ? { code: 'EXTERNAL_FAILED', message: 'External operation was reconciled as failed' } : null });
        continue;
      }
    }
    const reason = `external_effect_unknown:${execution.execKey}`;
    store.recordToolOutcome(execution.execKey, { phase: 'outcome_unknown', ok: false, error: { code: 'OUTCOME_UNKNOWN', message: reason } });
    reasons.push(reason);
  }
  const latest = store.getRun(runId);
  const epoch = (Number(latest.leaseEpoch) || 0) + 1;
  const status = reasons.length ? 'blocked' : 'recovering';
  const updated = store.updateRun(runId, { status, leaseEpoch: epoch, metadata: { ...(latest.metadata || {}), resumeReconciliation: { at: new Date().toISOString(), reasons } } }, { eventType: reasons.length ? 'run.resume_blocked' : 'run.resume_reconciled', eventPayload: { leaseEpoch: epoch, reasons } });
  return { ok: reasons.length === 0, status, leaseEpoch: epoch, run: updated.run, blockedReasons: reasons, steps: store.getSteps(runId), budget: updated.run.budget, toolExecutions: store.listToolExecutions(runId) };
}
