import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const SUITES = ['hive-memory-bench', 'locomo', 'longmemeval_s'];
const TIERS = ['local_zero_llm', 'cloud_light_extract'];
const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');

function readDataset(file, suite) {
  const bytes = fs.readFileSync(file);
  const data = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes));
  const rows = Array.isArray(data) ? data : data?.items ?? data?.questions ?? data?.data ?? data?.samples;
  assert.ok(Array.isArray(rows) && rows.length > 0, 'Dataset must contain a nonempty array of items');
  const items = suite === 'locomo' ? rows.flatMap((sample) => Array.isArray(sample?.qa)
    ? sample.qa.map((question) => ({ sample, question })) : [sample]) : rows;
  assert.ok(items.length > 0 && items.every((item) => item && typeof item === 'object' && !Array.isArray(item)),
    'Dataset must contain nonempty benchmark records');
  return { items, sha256: sha256(bytes) };
}

export async function runPublicBenchmark({ suite, datasetPath, writeTier, runnerPath, seed = 42 }) {
  suite = String(suite || '').toLowerCase();
  assert.ok(SUITES.includes(suite), 'Choose hive-memory-bench, LoCoMo or LongMemEval_S');
  assert.ok(TIERS.includes(writeTier), 'Choose local_zero_llm or cloud_light_extract explicitly');
  assert.ok(datasetPath && runnerPath, 'The dataset and published runner module are required');
  assert.ok(Number.isSafeInteger(seed) && seed >= 0, 'Seed must be a nonnegative integer');

  const input = readDataset(datasetPath, suite);
  const runnerFile = path.resolve(runnerPath);
  const runnerSha256 = sha256(fs.readFileSync(runnerFile));
  const { protocol, evaluateItem, runBenchmark } = await import(pathToFileURL(runnerFile).href);
  assert.equal(typeof evaluateItem, 'function', 'Runner must export evaluateItem(item, hooks)');
  assert.equal(typeof runBenchmark, 'function', 'Runner must export runBenchmark(request)');
  assert.equal(String(protocol?.suite).toLowerCase(), suite, 'Runner suite does not match');
  assert.ok(typeof protocol.version === 'string' && protocol.version.trim(), 'Runner must identify the published protocol version');
  assert.equal(protocol.zeroOverride, true, 'Runner protocol must support Zero-Override');

  const request = Object.freeze({
    suite, datasetPath: path.resolve(datasetPath), datasetSha256: input.sha256, writeTier, seed, zeroOverride: true,
  });
  const writeStage = { writeLlmCalls: 0, cloudWriteLlmCalls: 0, cloudExtractionCalls: 0 };
  const evaluations = [];
  for (const [index, item] of input.items.entries()) {
    const pending = [];
    let evaluating = true;
    const runWriteLlm = ({ location, purpose } = {}, invoke) => {
      assert.ok(evaluating, 'Write LLM hook used outside item evaluation');
      assert.ok(['local', 'cloud'].includes(location), 'Write LLM hook requires local or cloud location');
      assert.equal(typeof invoke, 'function', 'Write LLM hook requires the actual operation');
      writeStage.writeLlmCalls += 1;
      if (location === 'cloud') {
        writeStage.cloudWriteLlmCalls += 1;
        if (purpose === 'extract') writeStage.cloudExtractionCalls += 1;
      }
      assert.notEqual(writeTier, 'local_zero_llm', 'local_zero_llm had write-stage LLM calls');
      assert.ok(location !== 'cloud' || purpose === 'extract', 'Cloud writes must be extraction only');
      const operation = Promise.resolve().then(invoke).then((res) => {
        if (location === 'cloud' && purpose === 'extract') {
          const hasPayload = res !== undefined && res !== null
            && (typeof res === 'string' ? res.trim().length > 0
              : (Array.isArray(res) ? res.length > 0
                : (typeof res === 'object' ? Object.keys(res).length > 0 : Boolean(res))));
          assert.ok(hasPayload, 'Cloud extraction hook must return a non-empty extraction payload (no-op rejected)');
        }
        return res;
      });
      pending.push(operation);
      operation.catch(() => {}); // collect even if the adapter neglects to await it
      return operation;
    };
    let evaluated;
    try {
      evaluated = await evaluateItem(structuredClone(item), Object.freeze({ ...request, index, runWriteLlm }));
    } finally {
      evaluating = false;
      await Promise.all(pending);
    }
    assert.ok(evaluated !== null && typeof evaluated === 'object' && !Array.isArray(evaluated)
      && Object.keys(evaluated).length > 0, `No evaluation result for dataset item ${index}`);
    assert.notEqual(evaluated.skipped, true, `Dataset item ${index} was skipped`);
    assert.notEqual(String(evaluated.status || '').toLowerCase(), 'skipped', `Dataset item ${index} was skipped`);
    const hasSubstantiveOutput = ['prediction', 'answer', 'response', 'output', 'score', 'correct', 'passed', 'hits', 'retrieved', 'metrics', 'result']
      .some((k) => evaluated[k] !== undefined && evaluated[k] !== null && evaluated[k] !== '');
    assert.ok(hasSubstantiveOutput, `Dataset item ${index} evaluation record lacks substantive prediction/score output`);
    evaluations.push(structuredClone(evaluated));
  }
  const evaluatedCount = evaluations.length;
  assert.equal(evaluatedCount, input.items.length, 'Runner did not evaluate every dataset item');
  const report = await runBenchmark(Object.freeze({ ...request, evaluations: Object.freeze(evaluations) }));
  const { audit, metrics } = report || {};
  assert.equal(audit?.zeroOverride, true, 'Runner did not verify Zero-Override');
  assert.deepEqual(audit?.overrides, [], 'Benchmark prompts, labels and scoring must have zero overrides');
  assert.equal(audit.datasetSha256, input.sha256, 'Runner evaluated a different dataset');
  assert.equal(sha256(fs.readFileSync(datasetPath)), input.sha256, 'Runner modified the source dataset');
  assert.equal(sha256(fs.readFileSync(runnerFile)), runnerSha256, 'Runner changed during evaluation');
  assert.equal(audit.writeTier, writeTier, 'Runner write tier does not match the requested tier');

  assert.equal(audit.evaluatedCount, evaluatedCount, 'Reported evaluation count does not match observed dataset items');
  const { writeLlmCalls, cloudWriteLlmCalls, cloudExtractionCalls } = writeStage;
  for (const [key, count] of Object.entries(writeStage)) {
    assert.equal(audit[key], count, `Reported ${key} does not match the observed write-stage hook calls`);
  }
  if (writeTier === 'local_zero_llm') {
    assert.equal(writeLlmCalls, 0, 'local_zero_llm had write-stage LLM calls');
  } else {
    assert.ok(cloudExtractionCalls > 0 && cloudExtractionCalls === cloudWriteLlmCalls,
      'cloud_light_extract requires observed cloud writes limited to extraction');
  }
  assert.ok(metrics && typeof metrics === 'object' && !Array.isArray(metrics) && Object.keys(metrics).length,
    'The published runner did not return benchmark metrics');

  return {
    schema: 'echo-public-benchmark/2',
    suite, protocolVersion: protocol.version, seed, writeTier,
    datasetSha256: input.sha256, runnerSha256,
    zeroOverride: true, evaluatedCount, writeStage,
    metrics,
  };
}

const HELP = `Usage: node tools/bench-public-runner.mjs --suite=hive-memory-bench|LoCoMo|LongMemEval_S
  --dataset=<dataset file> [--runner=<published runner adapter.mjs>]
  --write-tier=local_zero_llm|cloud_light_extract [--seed=42] [--json-out=<file>]

The public suites and their scoring code are distributed separately. Select an adapter
for the published protocol. It must export protocol {suite, version, zeroOverride: true}
plus two functions. The launcher runs async evaluateItem(item, hooks) once per dataset
item (LoCoMo QA rows include their source sample). Return a nonempty evaluation record.
Every write-stage LLM call must use hooks.runWriteLlm({location, purpose}, operation).
Read-stage answering and judging must remain outside that hook.
Export async runBenchmark({suite, datasetPath, datasetSha256, writeTier, seed,
zeroOverride, evaluations}) to score the completed records. Return {metrics, audit:
{zeroOverride, overrides, datasetSha256, writeTier, evaluatedCount, writeLlmCalls,
cloudWriteLlmCalls, cloudExtractionCalls}}. Return the actual observed counts and an
empty overrides list. Use audited, version-pinned adapters. The launcher observes and
checks the injected hook and item loop. It does not sandbox arbitrary adapter code.`;

export async function publicRunnerCli(args, { stdout = process.stdout } = {}) {
  const options = {};
  const keys = { suite: 'suite', dataset: 'datasetPath', runner: 'runnerPath', 'write-tier': 'writeTier', seed: 'seed', 'json-out': 'jsonOut' };
  if (args.includes('--help')) { stdout.write(HELP + '\n'); return null; }
  for (let i = 0; i < args.length; i += 1) {
    const match = /^--([a-z-]+)(?:=(.*))?$/.exec(args[i]);
    const key = match && Object.hasOwn(keys, match[1]) ? keys[match[1]] : null;
    if (!key || Object.hasOwn(options, key)) throw new Error(`Unknown or duplicate option: ${args[i]}`);
    const value = match[2] ?? args[++i];
    if (!value || value.startsWith('--')) throw new Error(`Missing value for --${match[1]}`);
    options[key] = key === 'seed' ? Number(value) : value;
  }
  if (options.suite === 'hive-memory-bench' && !options.runnerPath) options.runnerPath = path.resolve('tools/runners/hive-memory-bench.local.mjs');
  const report = await runPublicBenchmark(options);
  const json = JSON.stringify(report, null, 2) + '\n';
  if (options.jsonOut) fs.writeFileSync(options.jsonOut, json, 'utf8');
  stdout.write(json);
  return report;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try { await publicRunnerCli(process.argv.slice(2)); }
  catch (error) { console.error(error.message); process.exitCode = 1; }
}
