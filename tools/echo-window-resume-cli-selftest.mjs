#!/usr/bin/env node
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { DatabaseSync } from 'node:sqlite';
import { openMetaStore } from '../src/db/index.mjs';

const ROOT = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-window-resume-cli-'));
const CLI = fileURLToPath(new URL('./echo-window-vectorize.mjs', import.meta.url));
const SRC = 'resume-cli-selftest';
const TEXT = '甲'.repeat(64);
const sha = (s) => createHash('sha256').update(String(s)).digest('hex');
const MODEL_DIR = path.join(ROOT, 'model');
fs.mkdirSync(path.join(MODEL_DIR, 'onnx'), { recursive: true });
fs.writeFileSync(path.join(MODEL_DIR, 'onnx', 'model_quantized.onnx'), 'test-model');
fs.writeFileSync(path.join(MODEL_DIR, 'tokenizer.json'), '{}');
fs.writeFileSync(path.join(MODEL_DIR, 'config.json'), '{}');

const fakeEmbedder = [
  'export const DEFAULT_MODEL_DIR = process.env.ECHO_TEST_MODEL_DIR;',
  "export function buildModelFingerprint(){return {modelId:'resume-cli-test',modelRevision:'r1',modelSha256:'" + 'a'.repeat(64) + "',tokenizerSha256:'" + 'b'.repeat(64) + "',configSha256:'" + 'c'.repeat(64) + "',queryPrefix:'',documentPrefix:'',maxInputChars:1024,truncation:'tail',pooling:'mean',dtype:'float32',normalized:true,dimension:4};}",
  "export async function createBgeEmbedder(){return {device(){return 'test';},async embedDocuments(texts){return texts.map((text)=>({vector:[1,text.length,text.charCodeAt(0),2]}));}};}"
].join('\n');
const loaderPath = path.join(ROOT, 'resume-loader.mjs');
const loaderSource = [
  'const cliUrl=' + JSON.stringify(pathToFileURL(CLI).href) + ';',
  'const embedUrl=\'data:text/javascript,\'+encodeURIComponent(' + JSON.stringify(fakeEmbedder) + ');',
  "export async function resolve(specifier,context,nextResolve){if(specifier==='./echo-embed.mjs'&&context.parentURL===cliUrl)return {url:embedUrl,shortCircuit:true};return nextResolve(specifier,context);}",
  "export async function load(url,context,nextLoad){const out=await nextLoad(url,context);if(url!==cliUrl)return out;const source=String(out.source);if(!source.includes('const CHUNK = 24;'))throw new Error('CLI batch marker changed');return {format:out.format,source:source.replace('const CHUNK = 24;','const CHUNK = 1;'),shortCircuit:true};}"
].join('\n');
fs.writeFileSync(loaderPath, loaderSource);

function seed(dbPath) {
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  store.migrate();
  store.ensureReady();
  const now = new Date().toISOString();
  const db = store.db;
  db.prepare('INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)')
    .run(SRC, 'D:/synthetic/resume-cli', 'echo-index/1', 'log', 1, 'committed', 0, '{}', 1, 0, 1, sha('source'), TEXT.length, now, now, 'resume-cli-selftest');
  db.prepare('INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)')
    .run(SRC, 0, 1, now, 'session-a', 'w', 1, 0, 'log', 'assistant', 'text', TEXT.length, 0, TEXT, sha(TEXT), 'dialogue');
  store.close();
}

function runCli(dbPath, extra = []) {
  return spawnSync(process.execPath, ['--experimental-loader', pathToFileURL(loaderPath).href, CLI, '--db', dbPath, '--target-chars', '32', '--max-chars', '32', '--no-dedup', ...extra], {
    cwd: path.dirname(path.dirname(CLI)),
    encoding: 'utf8',
    maxBuffer: 8 * 1024 * 1024,
    env: { ...process.env, ECHO_TEST_MODEL_DIR: MODEL_DIR }
  });
}

function inspect(dbPath, modelKey) {
  const db = new DatabaseSync(dbPath);
  const rows = db.prepare('SELECT word_ord,window_ord,char_start,char_end,window_text_sha256,source_content_hash,vector_sha256,vector_blob FROM echo_word_windows WHERE echo_source_id=? AND model_key=? ORDER BY word_ord,window_ord').all(SRC, modelKey)
    .map((r) => ({ ...r, vector_blob: Buffer.from(r.vector_blob).toString('hex') }));
  const state = db.prepare('SELECT rebuilding FROM echo_window_state WHERE echo_source_id=? AND model_key=?').get(SRC, modelKey);
  db.close();
  return { rows, rebuilding: Boolean(state && Number(state.rebuilding) === 1) };
}

function modelKeyOf(result) {
  const m = String(result.stdout || '').match(/windowModelKey=([a-f0-9]+)/);
  assert.ok(m, 'CLI did not report windowModelKey; stdout=' + result.stdout + ' stderr=' + result.stderr);
  return m[1];
}

function addInterruptionTrigger(dbPath) {
  const db = new DatabaseSync(dbPath);
  db.exec("CREATE TABLE resume_test_counter(n INTEGER NOT NULL); INSERT INTO resume_test_counter VALUES(0); CREATE TRIGGER resume_test_stop BEFORE INSERT ON echo_word_windows WHEN (SELECT n FROM resume_test_counter)=1 BEGIN SELECT RAISE(ABORT,'simulated interruption before second window'); END; CREATE TRIGGER resume_test_count AFTER INSERT ON echo_word_windows BEGIN UPDATE resume_test_counter SET n=n+1; END;");
  db.close();
}

function removeInterruptionTrigger(dbPath) {
  const db = new DatabaseSync(dbPath);
  db.exec('DROP TRIGGER resume_test_stop; DROP TRIGGER resume_test_count; DROP TABLE resume_test_counter;');
  db.close();
}

function show(name, result) {
  console.log(name + '_exit=' + result.status);
  if (result.stdout) console.log(name + '_stdout<<\n' + result.stdout.trim() + '\n>>');
  if (result.stderr) console.log(name + '_stderr<<\n' + result.stderr.trim() + '\n>>');
}

try {
  const baselineDb = path.join(ROOT, 'baseline.sqlite');
  const interruptedDb = path.join(ROOT, 'interrupted.sqlite');
  seed(baselineDb);
  seed(interruptedDb);

  const baselineRun = runCli(baselineDb);
  show('baseline_cli', baselineRun);
  assert.equal(baselineRun.status, 0, 'uninterrupted CLI baseline must succeed');
  const baselineKey = modelKeyOf(baselineRun);
  const baseline = inspect(baselineDb, baselineKey);
  assert.equal(baseline.rows.length, 2, 'fixture must produce exactly two windows');

  addInterruptionTrigger(interruptedDb);
  const interruptedRun = runCli(interruptedDb);
  show('interrupted_cli', interruptedRun);
  assert.notEqual(interruptedRun.status, 0, 'second-window trigger must interrupt the real CLI');
  assert.match(String(interruptedRun.stderr) + String(interruptedRun.stdout), /simulated interruption before second window/);
  const interruptedKey = modelKeyOf(interruptedRun);
  assert.equal(interruptedKey, baselineKey, 'fixture model key must stay stable across databases');
  const partial = inspect(interruptedDb, interruptedKey);
  assert.equal(partial.rows.length, 1, 'first window must remain committed before interruption');
  assert.equal(partial.rebuilding, true, 'interrupted rebuild marker must remain set');
  removeInterruptionTrigger(interruptedDb);
  console.log('partial_state=' + JSON.stringify({ committedWindows: partial.rows.length, rebuilding: partial.rebuilding }));

  const resumeRun = runCli(interruptedDb, ['--resume']);
  show('resume_cli', resumeRun);
  assert.equal(resumeRun.status, 0, 'standalone --resume must succeed');
  const resumed = inspect(interruptedDb, interruptedKey);
  assert.equal(resumed.rows.length, baseline.rows.length, 'standalone --resume skipped the interrupted word tail');
  assert.deepEqual(resumed.rows, baseline.rows, 'resumed windows must match uninterrupted rows and vector bytes');
  assert.equal(resumed.rebuilding, false, 'complete resume must clear rebuilding');

  const incrementalRun = runCli(interruptedDb, ['--incremental']);
  show('incremental_cli', incrementalRun);
  assert.equal(incrementalRun.status, 0, 'incremental verification must succeed');
  const incremental = inspect(interruptedDb, interruptedKey);
  assert.deepEqual(incremental.rows, baseline.rows, 'incremental pass must not change the repaired word');
  console.log(JSON.stringify({ ok: true, cliEntry: true, injectedFailureBeforeWindow: 2, baselineWindows: baseline.rows.length, resumedWindows: resumed.rows.length, incrementalStable: true }));
} finally {
  fs.rmSync(ROOT, { recursive: true, force: true });
}
