#!/usr/bin/env node
// Thin CLI wrapper around src/db/echo-index-import-core.mjs
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { EXIT, EchoImportRefusal, runImport } from '../src/db/echo-index-import-core.mjs';

export * from '../src/db/echo-index-import-core.mjs';

function main() {
  const argv = process.argv.slice(2);
  const json = argv.indexOf('--json') !== -1;
  let receipt;
  let exitCode = EXIT.ok;
  try {
    receipt = runImport(argv);
  } catch (err) {
    if (err instanceof EchoImportRefusal) {
      receipt = { ok: false, code: err.code, message: err.message, detail: err.detail, attemptId: err.attemptId || null, commit: null, commitId: null, authority: null };
      exitCode = err.exit;
    } else {
      receipt = { ok: false, code: 'INTERNAL', message: String(err && err.stack ? err.stack : err), attemptId: err && err.attemptId || null, commit: null, commitId: null, authority: null };
      exitCode = EXIT.io;
    }
  }
  process.stdout.write((json ? JSON.stringify(receipt) : JSON.stringify(receipt, null, 2)) + '\n');
  process.exitCode = exitCode;
}

if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url))) main();
