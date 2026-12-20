import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';

import {
  HOOK_EVENTS,
  ProjectHooksEngine,
  createProjectHooksEngine,
  loadProjectHooksConfig,
  sanitizeHookPayload,
} from '../src/harness/project-hooks.mjs';
import {
  ReviewEngine,
  computeSnapshotHash,
  evaluateReviewGate,
  runReviewLoop,
  validateReviewResponse,
  verifyReviewReceipt,
} from '../src/harness/review-engine.mjs';
import {
  TRIGGER_TYPES,
  ReviewTriggerManager,
  makeTriggerKey,
} from '../src/harness/review-triggers.mjs';
import {
  MAX_PACKAGE_BYTES,
  PACKAGE_KINDS,
  PackagePublisher,
  runPackagePreflight,
  verifyManifest,
} from '../src/harness/package-publisher.mjs';

function makeTmpDir(t, prefix = 'v4-w6-rhp-') {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  t.after(() => {
    try { fs.rmSync(dir, { recursive: true, force: true, maxRetries: 8, retryDelay: 100 }); } catch {}
  });
  return dir;
}

// Runtime-constructed synthetic samples so test source itself never triggers static secret/privacy scanners.
function makeSyntheticSensitiveSamples() {
  return {
    apiKey: ['sk', 'live', '9a8b7c6d5e4f3a2b1c0d9e8f7a6b'].join('-'),
    ghToken: ['ghp', 'A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8'].join('_'),
    winUserPath: ['C:', 'Users', 'alice_dev_99', 'workspace', 'app.js'].join('\\'),
    posixUserPath: ['', 'home', 'bob_dev_42', 'secrets.txt'].join('/'),
  };
}

// ---------------------------------------------------------------------------
// 1. Project Hooks Engine (W6-H)
// ---------------------------------------------------------------------------

test('W6-H: loads .agentsoul/harness.json, supports all 5 events, and enforces allowlist + trusted registration', async (t) => {
  const repo = makeTmpDir(t, 'w6-hooks-cfg-');
  const cfgDir = path.join(repo, '.agentsoul');
  const scriptsDir = path.join(repo, 'scripts');
  fs.mkdirSync(cfgDir, { recursive: true });
  fs.mkdirSync(scriptsDir, { recursive: true });

  const goodScript = path.join(scriptsDir, 'allow-hook.mjs');
  fs.writeFileSync(
    goodScript,
    'process.stdout.write(JSON.stringify({ decision: "allow", reason: "ok from script" }));\n',
    'utf8',
  );

  const untrustedScript = path.join(scriptsDir, 'untrusted.mjs');
  fs.writeFileSync(untrustedScript, 'process.stdout.write(JSON.stringify({ decision: "allow" }));\n', 'utf8');

  fs.writeFileSync(
    path.join(cfgDir, 'harness.json'),
    JSON.stringify({
      version: 1,
      coding: {
        hookAllowlist: ['trusted-script'],
        hooks: {
          preTool: ['scope-check', 'trusted-script'],
          postTool: ['audit-receipt'],
          preCommit: ['privacy-guard'],
          preReview: ['privacy-guard'],
          postWave: ['audit-receipt'],
        },
        hookDefinitions: {
          'trusted-script': {
            kind: 'script',
            trusted: true,
            scriptPath: 'scripts/allow-hook.mjs',
            timeoutMs: 3000,
          },
          'untrusted-script': {
            kind: 'script',
            trusted: false,
            scriptPath: 'scripts/untrusted.mjs',
          },
        },
      },
    }, null, 2),
    'utf8',
  );

  const cfg = loadProjectHooksConfig(repo);
  assert.equal(cfg.exists, true);
  assert.deepEqual(HOOK_EVENTS, ['pre-tool', 'post-tool', 'pre-commit', 'pre-review', 'post-wave']);

  const engine = createProjectHooksEngine({ repoRoot: repo });

  // Allowed pre-tool
  const okRes = await engine.runEvent('pre-tool', {
    toolName: 'edit_file',
    targetPath: 'src/app.mjs',
    allowedPaths: ['src/'],
  });
  assert.equal(okRes.decision, 'allow');
  assert.equal(okRes.allowed, true);
  assert.equal(okRes.results.length, 2);

  // Scope violation blocked
  const scopeBlock = await engine.runEvent('pre-tool', {
    toolName: 'edit_file',
    targetPath: 'docs/secret.md',
    allowedPaths: ['src/'],
  });
  assert.equal(scopeBlock.decision, 'block');
  assert.equal(scopeBlock.blockedBy, 'scope-check');

  // Untrusted script blocked even when called explicitly
  const untrustedRes = await engine.runEvent('pre-tool', {}, { hookIds: ['untrusted-script'] });
  assert.equal(untrustedRes.decision, 'block');
  assert.match(untrustedRes.results[0].reason, /allowlist|untrusted/i);

  // Path traversal script blocked
  engine.registerHook({
    id: 'escape-script',
    kind: 'script',
    trusted: true,
    scriptPath: '../outside.mjs',
  });
  engine.setAllowlist(['trusted-script', 'escape-script']);
  const escapeRes = await engine.runEvent('pre-tool', {}, { hookIds: ['escape-script'] });
  assert.equal(escapeRes.decision, 'block');
  assert.match(escapeRes.results[0].reason, /escapes repoRoot/i);

  // Post-wave and post-tool run cleanly
  const postWave = await engine.runEvent('post-wave', { snapshotHash: 'snap-1' });
  assert.equal(postWave.decision, 'allow');
  assert.ok(engine.getAuditLog().length >= 4);
});

test('W6-H: hard-terminates timed-out script hook and blocks operation', async (t) => {
  const repo = makeTmpDir(t, 'w6-hooks-timeout-');
  const scriptPath = path.join(repo, 'hang.mjs');
  fs.writeFileSync(scriptPath, 'setTimeout(() => { process.stdout.write("late"); }, 20000);\n', 'utf8');

  const engine = new ProjectHooksEngine({ repoRoot: repo, loadConfig: false });
  engine.registerHook({
    id: 'slow-script',
    kind: 'script',
    trusted: true,
    event: 'pre-tool',
    scriptPath: 'hang.mjs',
    timeoutMs: 200,
  });

  const started = Date.now();
  const res = await engine.runEvent('pre-tool', { toolName: 'write_file' });
  const elapsed = Date.now() - started;

  assert.equal(res.decision, 'block');
  assert.equal(res.allowed, false);
  assert.equal(res.blockedBy, 'slow-script');
  assert.equal(res.results[0].timedOut, true);
  assert.ok(elapsed < 5000, `expected fast timeout termination, took ${elapsed}ms`);
});

test('W6-H: built-in privacy-guard hook blocks secrets/paths and passes clean files', async (t) => {
  const repo = makeTmpDir(t, 'w6-hooks-priv-');
  const samples = makeSyntheticSensitiveSamples();
  const engine = new ProjectHooksEngine({ repoRoot: repo, loadConfig: false });
  engine.bindHookToEvent('pre-commit', 'privacy-guard');

  const secretRes = await engine.runEvent('pre-commit', {
    files: [{ path: 'src/config.mjs', content: `export const KEY = "${samples.apiKey}";\n` }],
  });
  assert.equal(secretRes.decision, 'block');
  assert.equal(secretRes.blockedBy, 'privacy-guard');
  assert.ok(secretRes.results[0].details.blockerCount >= 1);

  const pathRes = await engine.runEvent('pre-commit', {
    files: [{ path: 'README.md', content: `Local dir: ${samples.winUserPath}\n` }],
  });
  assert.equal(pathRes.decision, 'block');
  assert.equal(pathRes.blockedBy, 'privacy-guard');

  const cleanRes = await engine.runEvent('pre-commit', {
    files: [{ path: 'src/clean.mjs', content: 'export const add = (a, b) => a + b;\n' }],
  });
  assert.equal(cleanRes.decision, 'allow');
  assert.equal(cleanRes.allowed, true);
});

test('W6-H: post-tool preserves side effects without retrying tool, blocks recursion, and sanitizes payload', async () => {
  const engine = new ProjectHooksEngine({ loadConfig: false });

  // Verify payload redaction
  const redacted = sanitizeHookPayload({
    toolName: 'run',
    apiKey: 'placeholder-val',
    nested: { authToken: 'mock-tok', ok: true },
  });
  assert.equal(redacted.apiKey, '[REDACTED]');
  assert.equal(redacted.nested.authToken, '[REDACTED]');
  assert.equal(redacted.nested.ok, true);

  // Post-tool failing hook preserves sideEffectPreserved=true and retryTool=false
  engine.registerHook({
    id: 'post-fail',
    kind: 'handler',
    trusted: true,
    event: 'post-tool',
    handler: () => ({ decision: 'block', reason: 'post audit warning' }),
  });
  const postRes = await engine.runEvent('post-tool', { toolName: 'write_file', callId: 'c1' });
  assert.equal(postRes.sideEffectPreserved, true);
  assert.equal(postRes.retryTool, false);
  assert.equal(postRes.decision, 'block');

  // Recursion blocked
  let innerOutcome = null;
  engine.registerHook({
    id: 'recursive-hook',
    kind: 'handler',
    trusted: true,
    event: 'pre-review',
    handler: async () => {
      innerOutcome = await engine.runEvent('pre-review', {});
      return { decision: 'allow' };
    },
  });
  await engine.runEvent('pre-review', {});
  assert.equal(innerOutcome.decision, 'block');
  assert.equal(innerOutcome.results[0].recursiveBlocked, true);
});

// ---------------------------------------------------------------------------
// 2. Automated Code Review Engine (W6-F)
// ---------------------------------------------------------------------------

test('W6-F: converges across multiple review -> fix -> re-review rounds to 0 P0 / 0 P1 and issues valid receipt', async () => {
  let codeFiles = [{ path: 'src/calc.mjs', content: 'export function div(a, b) { return a / b; }\n' }];
  let reviewerRoles = [];
  let fixerAuthorized = [];

  const engine = new ReviewEngine({ maxRounds: 5 });
  const result = await engine.run({
    getSnapshot: () => ({ files: codeFiles.map((f) => ({ ...f })) }),
    reviewer: async ({ round, snapshotHash, role }) => {
      reviewerRoles.push(role);
      if (round === 1) {
        return {
          snapshotHash,
          complete: true,
          verificationPassed: true,
          findings: [
            {
              severity: 'P0',
              file: 'src/calc.mjs',
              lineStart: 1,
              lineEnd: 1,
              rule: 'no-div-by-zero',
              evidence: 'return a / b without checking b === 0',
              impact: 'Produces Infinity/NaN',
              recommendation: 'Guard b === 0',
            },
            {
              severity: 'P1',
              file: 'src/calc.mjs',
              lineStart: 1,
              lineEnd: 1,
              rule: 'input-validation',
              evidence: 'Missing finite number checks',
            },
            {
              severity: 'P2',
              file: 'src/calc.mjs',
              lineStart: 1,
              lineEnd: 1,
              rule: 'style-jsdoc',
              evidence: 'Function lacks JSDoc comment',
            },
          ],
        };
      }
      if (round === 2) {
        return {
          snapshotHash,
          complete: true,
          verificationPassed: true,
          findings: [
            {
              severity: 'P1',
              file: 'src/calc.mjs',
              lineStart: 2,
              lineEnd: 2,
              rule: 'input-validation',
              evidence: 'Still missing Number.isFinite check',
            },
            {
              severity: 'P2',
              file: 'src/calc.mjs',
              lineStart: 1,
              lineEnd: 1,
              rule: 'style-jsdoc',
              evidence: 'Function lacks JSDoc comment',
            },
          ],
        };
      }
      return {
        snapshotHash,
        complete: true,
        verificationPassed: true,
        findings: [
          {
            severity: 'P2',
            file: 'src/calc.mjs',
            lineStart: 1,
            lineEnd: 1,
            rule: 'style-jsdoc',
            evidence: 'Function lacks JSDoc comment',
          },
        ],
      };
    },
    fixer: async ({ round, authorizedFiles }) => {
      fixerAuthorized.push(authorizedFiles);
      if (round === 1) {
        codeFiles = [{ path: 'src/calc.mjs', content: 'export function div(a, b) {\n  if (b === 0) throw new Error("div0");\n  return a / b;\n}\n' }];
      } else {
        codeFiles = [{ path: 'src/calc.mjs', content: 'export function div(a, b) {\n  if (!Number.isFinite(a) || !Number.isFinite(b) || b === 0) throw new Error("invalid");\n  return a / b;\n}\n' }];
      }
      return { summary: `fixed round ${round}` };
    },
    verifier: async () => ({ passed: true }),
    privacyChecker: async () => ({ passed: true }),
    ownershipChecker: async () => ({ passed: true }),
  });

  assert.equal(result.status, 'passed');
  assert.equal(result.passed, true);
  assert.equal(result.terminationReason, 'clean_pass');
  assert.equal(result.roundsExecuted, 3);
  assert.equal(result.gate.openP0, 0);
  assert.equal(result.gate.openP1, 0);
  assert.equal(result.gate.counts.P2, 1);
  assert.ok(reviewerRoles.every((r) => r.readonly === true));
  assert.deepEqual(fixerAuthorized, [['src/calc.mjs'], ['src/calc.mjs']]);

  // Verify receipt matches final snapshot and invalidates immediately upon any change
  const currentHash = computeSnapshotHash(codeFiles);
  assert.equal(verifyReviewReceipt(result.receipt, currentHash).valid, true);
  const mutatedHash = computeSnapshotHash([{ path: 'src/calc.mjs', content: codeFiles[0].content + '// edit\n' }]);
  const afterEdit = verifyReviewReceipt(result.receipt, mutatedHash);
  assert.equal(afterEdit.valid, false);
  assert.equal(afterEdit.reason, 'snapshot_invalidated');
});

test('W6-F: forbids empty-spin greenwashing when fixer makes no snapshot change', async () => {
  const unchangedFiles = [{ path: 'src/a.mjs', content: 'export const x = 1;\n' }];
  let reviewCalls = 0;

  const result = await runReviewLoop({
    maxRounds: 5,
    getSnapshot: () => ({ files: unchangedFiles }),
    reviewer: async ({ round, snapshotHash }) => {
      reviewCalls++;
      if (round === 1) {
        return {
          snapshotHash,
          complete: true,
          findings: [{ severity: 'P1', file: 'src/a.mjs', lineStart: 1, lineEnd: 1, rule: 'bug', evidence: 'broken logic' }],
        };
      }
      // Even if reviewer tried to claim clean on round 2 without code changes, engine must never allow it.
      return { snapshotHash, complete: true, findings: [] };
    },
    fixer: async () => ({ summary: 'did nothing' }),
  });

  assert.equal(result.status, 'blocked');
  assert.equal(result.passed, false);
  assert.equal(result.terminationReason, 'no_effective_change');
  assert.equal(reviewCalls, 1);
});

test('W6-F: exits early on stagnation when identical blocking findings persist across 2 consecutive rounds', async () => {
  let version = 1;
  const result = await runReviewLoop({
    maxRounds: 5,
    stagnationRounds: 2,
    getSnapshot: () => ({ files: [{ path: 'src/s.mjs', content: `// v${version}\nexport const bad = true;\n` }] }),
    reviewer: async ({ snapshotHash }) => ({
      snapshotHash,
      complete: true,
      findings: [{
        severity: 'P1',
        file: 'src/s.mjs',
        lineStart: 2,
        lineEnd: 2,
        rule: 'persistent-bug',
        evidence: 'export const bad = true',
      }],
    }),
    fixer: async () => {
      version++;
      return { summary: 'touched comment only' };
    },
  });

  assert.equal(result.status, 'blocked');
  assert.equal(result.passed, false);
  assert.equal(result.terminationReason, 'stagnated');
  assert.equal(result.roundsExecuted, 2);
});

test('W6-F: enforces maxRounds limit and never treats malformed/incomplete/missing-evidence reviews as pass', async () => {
  // 1. maxRounds exceeded
  let v = 1;
  const maxRes = await runReviewLoop({
    maxRounds: 2,
    getSnapshot: () => ({ files: [{ path: 'src/m.mjs', content: `export const v = ${v};\n` }] }),
    reviewer: async ({ round, snapshotHash }) => ({
      snapshotHash,
      complete: true,
      findings: [{
        severity: 'P1',
        file: 'src/m.mjs',
        lineStart: 1,
        lineEnd: 1,
        rule: `issue-round-${round}`,
        evidence: `distinct issue ${round}`,
      }],
    }),
    fixer: async () => {
      v++;
      return { summary: 'attempted fix' };
    },
  });
  assert.equal(maxRes.status, 'blocked');
  assert.equal(maxRes.terminationReason, 'max_rounds_exceeded');
  assert.equal(maxRes.roundsExecuted, 2);

  // 2. Incomplete review (complete: false) never counts as clean
  const incompleteRes = await runReviewLoop({
    snapshot: { files: [{ path: 'src/x.mjs', content: 'export const x = 1;\n' }] },
    reviewer: async ({ snapshotHash }) => ({ snapshotHash, complete: false, findings: [] }),
  });
  assert.equal(incompleteRes.passed, false);
  assert.equal(incompleteRes.terminationReason, 'review_invalid');

  // 3. Finding missing line number evidence rejected
  const badEvidence = await runReviewLoop({
    snapshot: { files: [{ path: 'src/x.mjs', content: 'export const x = 1;\n' }] },
    reviewer: async ({ snapshotHash }) => ({
      snapshotHash,
      complete: true,
      findings: [{ severity: 'P2', file: 'src/x.mjs', lineStart: 0, evidence: '' }],
    }),
  });
  assert.equal(badEvidence.passed, false);
  assert.equal(badEvidence.terminationReason, 'review_invalid');

  // 4. Reviewer throw rejected
  const errRes = await runReviewLoop({
    snapshot: { files: [{ path: 'src/x.mjs', content: 'export const x = 1;\n' }] },
    reviewer: async () => { throw new Error('model unavailable'); },
  });
  assert.equal(errRes.passed, false);
  assert.equal(errRes.terminationReason, 'review_error');

  // 5. Direct hard-gate check with snapshot mismatch
  const gate = evaluateReviewGate({
    complete: true,
    reviewedSnapshot: 'hash-a',
    currentSnapshot: 'hash-b',
    findings: [],
    verificationPassed: true,
    privacyPassed: true,
    ownershipPassed: true,
  });
  assert.equal(gate.passed, false);
  assert.ok(gate.failedChecks.includes('snapshotMatches'));

  // 6. Adversarial regression (P1-1): omitting BOTH snapshotHash and snapshotId must NEVER backfill/pass
  const missingSnapRes = validateReviewResponse({ complete: true, findings: [] }, 'snapshot-current', 1);
  assert.equal(missingSnapRes.valid, false);
  assert.equal(missingSnapRes.reason, 'missing_snapshot_binding');

  const blankSnapRes = validateReviewResponse(
    { complete: true, findings: [], snapshotHash: '   ', snapshotId: '' },
    'snapshot-current',
    1,
  );
  assert.equal(blankSnapRes.valid, false);
  assert.equal(blankSnapRes.reason, 'missing_snapshot_binding');

  const conflictingSnapRes = validateReviewResponse(
    { complete: true, findings: [], snapshotHash: 'snapshot-current', snapshotId: 'snapshot-other' },
    'snapshot-current',
    1,
  );
  assert.equal(conflictingSnapRes.valid, false);
  assert.equal(conflictingSnapRes.reason, 'conflicting_snapshot_binding');

  // End-to-end loop: reviewer omitting snapshot binding is hard-blocked
  const loopMissingSnap = await runReviewLoop({
    snapshot: { files: [{ path: 'src/x.mjs', content: 'export const x = 1;\n' }] },
    reviewer: async () => ({ complete: true, findings: [] }),
  });
  assert.equal(loopMissingSnap.passed, false);
  assert.equal(loopMissingSnap.status, 'blocked');
  assert.equal(loopMissingSnap.terminationReason, 'review_invalid');
});

// ---------------------------------------------------------------------------
// 3. Review Triggers (W6-G)
// ---------------------------------------------------------------------------

test('W6-G: deduplicates (repo, snapshotHash, trigger) in-flight & cooldown, supports all 3 triggers', async () => {
  assert.deepEqual(TRIGGER_TYPES, ['on_pr', 'pre_commit', 'wave_completion']);
  assert.equal(makeTriggerKey('org/repo', 'snap-1', 'onPR'), 'org/repo::snap-1::on_pr');

  let clock = 10_000;
  let executions = 0;
  let releaseFirst;
  const firstBarrier = new Promise((r) => { releaseFirst = r; });

  const engine = new ReviewEngine();
  const hooks = new ProjectHooksEngine({ loadConfig: false });
  let postWaveRan = false;
  hooks.registerHook({
    id: 'wave-observer',
    kind: 'handler',
    trusted: true,
    event: 'post-wave',
    handler: () => {
      postWaveRan = true;
      return { decision: 'allow' };
    },
  });

  const mgr = new ReviewTriggerManager({
    reviewEngine: engine,
    hooksEngine: hooks,
    cooldownMs: 30_000,
    now: () => clock,
    runReview: async ({ snapshotHash, trigger }) => {
      executions++;
      if (trigger === 'on_pr' && executions === 1) {
        await firstBarrier;
      }
      return engine.run({
        snapshot: { snapshotHash },
        verifier: async (job) => ({ passed: job.snapshotHash === snapshotHash && job.role?.role === 'Verifier' }),
        reviewer: async () => ({ snapshotHash, complete: true, findings: [] }),
      });
    },
  });

  // 1. on_pr in-flight dedupe
  const firstPr = await mgr.triggerOnPR({ repo: 'org/app', snapshotHash: 'sha-100', awaitResult: false });
  assert.equal(firstPr.accepted, true);
  assert.equal(firstPr.queued, true);

  const dupInFlight = await mgr.triggerOnPR({ repo: 'org/app', snapshotHash: 'sha-100', awaitResult: false });
  assert.equal(dupInFlight.accepted, false);
  assert.equal(dupInFlight.deduplicated, true);
  assert.equal(dupInFlight.reason, 'in_flight');
  assert.equal(dupInFlight.jobId, firstPr.jobId);

  releaseFirst();
  const finishedJob = await mgr.waitForJob(firstPr.jobId);
  assert.equal(finishedJob.status, 'passed');

  // 2. Cooldown dedupe within window
  clock += 5_000;
  const dupCooldown = await mgr.triggerOnPR({ repo: 'org/app', snapshotHash: 'sha-100' });
  assert.equal(dupCooldown.accepted, false);
  assert.equal(dupCooldown.deduplicated, true);
  assert.equal(dupCooldown.reason, 'cooldown');
  assert.equal(dupCooldown.cooldownRemainingMs, 25_000);

  // 3. Different trigger or different snapshot is NOT deduped by on_pr key
  const waveRes = await mgr.triggerWaveCompletion({ repo: 'org/app', snapshotHash: 'sha-100' });
  assert.equal(waveRes.accepted, true);
  assert.equal(waveRes.passed, true);
  assert.equal(postWaveRan, true);

  // 4. After cooldown expires, same key can run again
  clock += 30_000;
  const afterCooldown = await mgr.triggerOnPR({ repo: 'org/app', snapshotHash: 'sha-100', awaitResult: true });
  assert.equal(afterCooldown.accepted, true);
  assert.equal(afterCooldown.passed, true);
  assert.equal(executions, 3);
});

test('W6-G: pre_commit blocks immediately when receipt missing, queues background review, then allows matching snapshot', async () => {
  const engine = new ReviewEngine();
  let runCount = 0;
  const mgr = new ReviewTriggerManager({
    cooldownMs: 10_000,
    runReview: async ({ snapshotHash }) => {
      runCount++;
      return engine.run({
        snapshot: { snapshotHash },
        verifier: async (job) => ({ passed: job.snapshotHash === snapshotHash && job.role?.role === 'Verifier' }),
        reviewer: async () => ({ snapshotHash, complete: true, findings: [] }),
      });
    },
  });

  // First pre_commit: no receipt -> immediate non-blocking block + background review queued
  const first = await mgr.triggerPreCommit({ repo: 'org/repo', snapshotHash: 'staged-v1' });
  assert.equal(first.decision, 'block');
  assert.equal(first.allowed, false);
  assert.equal(first.backgroundReviewQueued, true);
  assert.ok(first.jobId);

  // Wait for background review to finish and store receipt
  const doneJob = await mgr.waitForJob(first.jobId);
  assert.equal(doneJob.status, 'passed');

  // Second pre_commit for same snapshot: receipt matches -> immediate allow without re-running review
  const second = await mgr.triggerPreCommit({ repo: 'org/repo', snapshotHash: 'staged-v1' });
  assert.equal(second.decision, 'allow');
  assert.equal(second.allowed, true);
  assert.equal(second.reason, 'valid_receipt');
  assert.equal(runCount, 1);

  // Staged tree changes -> new snapshot -> old receipt does not match -> blocks again
  const third = await mgr.triggerPreCommit({ repo: 'org/repo', snapshotHash: 'staged-v2' });
  assert.equal(third.decision, 'block');
  assert.equal(third.allowed, false);
  await mgr.waitForJob(third.jobId);
  assert.equal(runCount, 2);
});

// ---------------------------------------------------------------------------
// 4. Developer Package Publisher
// ---------------------------------------------------------------------------

test('Package Publisher: blocks secrets, personal paths, forbidden repo paths, path traversal, and >20MB bundles', async () => {
  assert.deepEqual(PACKAGE_KINDS, ['pr', 'issue', 'plugin', 'theme', 'code_pack']);
  const samples = makeSyntheticSensitiveSamples();

  const baseInput = {
    kind: 'plugin',
    project: 'demo-plugin',
    title: 'Demo Plugin Release',
    submitter: { id: 'dev-001', displayName: 'Dev Contributor', githubHandle: 'dev-contrib' },
    declaration: 'Original open-source plugin created by submitter.',
  };

  // 1. Secret in file content -> hard block
  const secretHit = await runPackagePreflight({
    ...baseInput,
    files: [{ path: 'index.mjs', content: `const token = "${samples.ghToken}";\n` }],
  });
  assert.equal(secretHit.passed, false);
  assert.ok(secretHit.blockers.some((b) => /GitHub token/i.test(b.kind)));

  // 2. Host user path in file -> hard block
  const pathHit = await runPackagePreflight({
    ...baseInput,
    files: [{ path: 'README.md', content: `See ${samples.posixUserPath}\n` }],
  });
  assert.equal(pathHit.passed, false);
  assert.ok(pathHit.blockers.some((b) => /user home directory/i.test(b.kind)));

  // 3. Secret hidden inside declaration metadata -> hard block
  const metaHit = await runPackagePreflight({
    ...baseInput,
    declaration: `Contains leaked key ${samples.apiKey}`,
    files: [{ path: 'index.mjs', content: 'export const ok = true;\n' }],
  });
  assert.equal(metaHit.passed, false);
  assert.ok(metaHit.blockers.length >= 1);

  // 4. Forbidden residual / runtime path -> hard block (reuses .githooks/privacy-guard.mjs rules)
  const forbiddenHit = await runPackagePreflight({
    ...baseInput,
    files: [
      { path: 'node_modules/pkg/index.js', content: 'module.exports = 1;\n' },
      { path: 'notes.bak', content: 'backup\n' },
      { path: 'token.txt', content: 'placeholder\n' },
    ],
  });
  assert.equal(forbiddenHit.passed, false);
  assert.equal(forbiddenHit.scanner, 'privacy-guard');
  assert.ok(forbiddenHit.blockers.length >= 3);

  // 5. Path traversal -> hard block
  const traversalHit = await runPackagePreflight({
    ...baseInput,
    files: [{ path: '../escape.mjs', content: 'export const bad = 1;\n' }],
  });
  assert.equal(traversalHit.passed, false);
  assert.ok(traversalHit.blockers.some((b) => /traversal/i.test(b.kind)));

  // 6. Oversized bundle (> 20 MB limit / custom maxBytes) -> hard block
  const oversizeHit = await runPackagePreflight(
    {
      ...baseInput,
      files: [{ path: 'data.txt', content: 'a'.repeat(2048) }],
    },
    { maxBytes: 1024 },
  );
  assert.equal(oversizeHit.passed, false);
  assert.ok(oversizeHit.blockers.some((b) => /exceeds 20 MB limit/i.test(b.kind)));
  assert.equal(MAX_PACKAGE_BYTES, 20 * 1024 * 1024);

  // 7. Publisher refuses to invoke transport on rejected_scan
  let transportCalled = false;
  const publisher = new PackagePublisher({
    transport: {
      createSubmission: async () => { transportCalled = true; return {}; },
    },
  });
  const pubRejected = await publisher.publish({
    ...baseInput,
    files: [{ path: 'leak.mjs', content: `export const k = "${samples.apiKey}";\n` }],
  });
  assert.equal(pubRejected.ok, false);
  assert.equal(pubRejected.submission.status, 'rejected_scan');
  assert.equal(transportCalled, false);
});

test('Package Publisher: generates canonical manifest.json with SHA-256, verifies integrity, and enforces idempotency + status tracking', async (t) => {
  const srcDir = makeTmpDir(t, 'w6-pkg-src-');
  const outDir = makeTmpDir(t, 'w6-pkg-out-');

  fs.mkdirSync(path.join(srcDir, 'src'), { recursive: true });
  fs.writeFileSync(path.join(srcDir, 'README.md'), '# Clean Theme Pack\n', 'utf8');
  fs.writeFileSync(path.join(srcDir, 'src', 'theme.json'), JSON.stringify({ name: 'aurora', mode: 'dark' }, null, 2), 'utf8');

  let createCalls = 0;
  let uploadCalls = 0;
  let finalizeCalls = 0;
  const publisher = new PackagePublisher({
    transport: {
      createSubmission: async ({ idempotencyKey }) => {
        createCalls++;
        return { submissionId: `remote_${idempotencyKey.slice(0, 8)}`, uploadUrl: 'https://uploads.example.invalid/put' };
      },
      uploadBundle: async () => {
        uploadCalls++;
      },
      finalizeSubmission: async () => {
        finalizeCalls++;
        return { status: 'pr_opened', prUrl: 'https://github.com/example-org/example-repo/pull/42' };
      },
    },
  });

  const payload = {
    kind: 'theme',
    project: 'aurora-theme',
    title: 'Aurora Dark Theme v1',
    submitter: { id: 'dev-007', displayName: 'Theme Author', githubHandle: 'theme-author' },
    declaration: { statement: 'Original theme assets under MIT license.', license: 'MIT', originalityConfirmed: true },
    sourceDir: srcDir,
    idempotencyKey: 'idem-aurora-v1',
  };

  const first = await publisher.publish(payload, { outputDir: outDir });
  assert.equal(first.ok, true);
  assert.equal(first.idempotentReplay, false);
  assert.equal(first.submission.status, 'pr_opened');
  assert.equal(first.submission.prUrl, 'https://github.com/example-org/example-repo/pull/42');
  assert.deepEqual(
    first.submission.history.map((h) => h.status),
    ['preflight_passed', 'uploading', 'received', 'scanning', 'pr_opened'],
  );

  // Verify manifest.json written to disk and integrity passes
  assert.ok(first.manifestPath && fs.existsSync(first.manifestPath));
  const diskManifest = JSON.parse(fs.readFileSync(first.manifestPath, 'utf8'));
  assert.equal(diskManifest.kind, 'theme');
  assert.equal(diskManifest.project, 'aurora-theme');
  assert.equal(diskManifest.submitter.githubHandle, 'theme-author');
  assert.equal(diskManifest.privacyPreflight.passed, true);
  assert.equal(diskManifest.totalFiles, 2);
  assert.equal(verifyManifest(diskManifest, srcDir).valid, true);

  // Verify tampering detection fails manifest check
  const tamperedCheck = verifyManifest(diskManifest, [
    { path: 'README.md', content: '# Tampered Theme Pack\n' },
    { path: 'src/theme.json', content: fs.readFileSync(path.join(srcDir, 'src', 'theme.json'), 'utf8') },
  ]);
  assert.equal(tamperedCheck.valid, false);
  assert.ok(tamperedCheck.errors.some((e) => /sha256 mismatch|byte size mismatch/i.test(e)));

  // Idempotent replay with same key + same content does NOT call transport again
  const replay = await publisher.publish(payload);
  assert.equal(replay.ok, true);
  assert.equal(replay.idempotentReplay, true);
  assert.equal(replay.submission.submissionId, first.submission.submissionId);
  assert.equal(createCalls, 1);
  assert.equal(uploadCalls, 1);
  assert.equal(finalizeCalls, 1);

  // Same key with modified payload returns conflict
  const conflict = await publisher.publish({
    ...payload,
    title: 'Different Title Same Key',
  });
  assert.equal(conflict.ok, false);
  assert.equal(conflict.conflict, true);

  // All 5 package kinds build cleanly
  for (const kind of PACKAGE_KINDS) {
    const built = await publisher.buildPackage({
      kind,
      project: `proj-${kind}`,
      title: `Package ${kind}`,
      submitter: { id: 'dev-001', displayName: 'Dev' },
      declaration: 'Original contribution.',
      files: [{ path: 'README.md', content: `Kind: ${kind}\n` }],
    });
    assert.equal(built.ok, true, `expected kind ${kind} to build cleanly`);
    assert.equal(built.manifest.kind, kind);
  }
});
