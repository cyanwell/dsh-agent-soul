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

const ROOT = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-window-injected-mode-'));
const CLI = fileURLToPath(new URL('./echo-window-vectorize.mjs', import.meta.url));
const DB = path.join(ROOT, 'meta.sqlite');
const SRC = 'injected-mode-selftest';
const MODEL_DIR = path.join(ROOT, 'model');
const sha = (s) => createHash('sha256').update(String(s)).digest('hex');
fs.mkdirSync(path.join(MODEL_DIR, 'onnx'), { recursive: true });
fs.writeFileSync(path.join(MODEL_DIR, 'onnx', 'model_quantized.onnx'), 'test-model');
fs.writeFileSync(path.join(MODEL_DIR, 'tokenizer.json'), '{}');
fs.writeFileSync(path.join(MODEL_DIR, 'config.json'), '{}');

const fakeEmbedder = [
  'export const DEFAULT_MODEL_DIR = process.env.ECHO_TEST_MODEL_DIR;',
  "export function buildModelFingerprint(){return {modelId:'injected-mode-test',modelRevision:'r1',modelSha256:'" + 'a'.repeat(64) + "',tokenizerSha256:'" + 'b'.repeat(64) + "',configSha256:'" + 'c'.repeat(64) + "',queryPrefix:'',documentPrefix:'',maxInputChars:1024,truncation:'tail',pooling:'mean',dtype:'float32',normalized:true,dimension:4};}",
  "export async function createBgeEmbedder(){return {device(){return 'test';},async embedDocuments(texts){return texts.map((text)=>({vector:[1,text.length,text.charCodeAt(0),2]}));}};}"
].join('\n');
const loaderPath = path.join(ROOT, 'test-loader.mjs');
const loaderSource = [
  'const cliUrl=' + JSON.stringify(pathToFileURL(CLI).href) + ';',
  'const embedUrl=\'data:text/javascript,\'+encodeURIComponent(' + JSON.stringify(fakeEmbedder) + ');',
  "export async function resolve(specifier,context,nextResolve){if(specifier==='./echo-embed.mjs'&&context.parentURL===cliUrl)return {url:embedUrl,shortCircuit:true};return nextResolve(specifier,context);}"
].join('\n');
fs.writeFileSync(loaderPath, loaderSource);

function seed() {
  const store = openMetaStore({ path: DB, mode: 'readwrite' });
  store.migrate();
  store.ensureReady();
  const now = new Date().toISOString();
  const db = store.db;
  db.prepare('INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)')
    .run(SRC, 'D:/synthetic/injected-mode', 'echo-index/1', 'log', 1, 'committed', 0, '{}', 2, 0, 2, sha('source'), 128, now, now, 'echo-window-include-injected-selftest');
  const insert = db.prepare('INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)');
  const words = ['human content stays searchable.', 'Current runtime context. injected block.'];
  words.forEach((text, wordOrd) => insert.run(SRC, wordOrd, wordOrd + 1, now, 'session-a', 'w', wordOrd + 1, 0, 'log', 'assistant', 'text', text.length, 0, text, sha(text), wordOrd === 0 ? 'dialogue' : 'injection'));
  store.close();
}

function run(extra) {
  return spawnSync(process.execPath, ['--experimental-loader', pathToFileURL(loaderPath).href, CLI, '--db', DB, ...extra], {
    cwd: path.dirname(path.dirname(CLI)),
    encoding: 'utf8',
    maxBuffer: 8 * 1024 * 1024,
    env: { ...process.env, ECHO_TEST_MODEL_DIR: MODEL_DIR }
  });
}

function report(name, result) {
  const line = String(result.stdout || '').trim().split(/\r?\n/).slice(-1)[0];
  console.log(name + '=' + JSON.stringify({ exitCode: result.status, summary: line, error: String(result.stderr || '').trim().split(/\r?\n/).slice(-2).join(' | ') }));
}

function modelKey(result) {
  const hit = String(result.stdout || '').match(/windowModelKey=([a-f0-9]+)/);
  assert.ok(hit, 'missing model key: ' + result.stdout + ' ' + result.stderr);
  return hit[1];
}

function ords(key) {
  const db = new DatabaseSync(DB);
  const rows = db.prepare('SELECT word_ord FROM echo_word_windows WHERE echo_source_id=? AND model_key=? ORDER BY word_ord,window_ord').all(SRC, key);
  db.close();
  return [...new Set(rows.map((r) => Number(r.word_ord)))];
}

try {
  seed();
  const includedRun = run(['--include-injected']);
  report('include_injected_true', includedRun);
  assert.equal(includedRun.status, 0);
  const includedKey = modelKey(includedRun);
  assert.deepEqual(ords(includedKey), [0, 1]);

  const defaultRun = run(['--incremental']);
  report('include_injected_false', defaultRun);
  assert.equal(defaultRun.status, 0);
  const defaultKey = modelKey(defaultRun);
  assert.notEqual(defaultKey, includedKey, 'includeInjected modes reused one model/state key');
  assert.deepEqual(ords(includedKey), [0, 1], 'switching mode mutated the included vectors');
  assert.deepEqual(ords(defaultKey), [0], 'default mode should build its own human-only vectors');
  console.log(JSON.stringify({ ok: true, cliEntry: true, modelKeysDistinct: true, includedOrds: ords(includedKey), defaultOrds: ords(defaultKey) }));
} finally {
  fs.rmSync(ROOT, { recursive: true, force: true });
}
