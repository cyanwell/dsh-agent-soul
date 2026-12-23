#!/usr/bin/env node
// tools/sync-ion-tokens.mjs
// Compatibility wrapper delegating to tools/sync-theme-tokens.mjs (in-repo SSOT).

import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { DEFAULT_REPO_ROOT, runThemeTokenSync } from './sync-theme-tokens.mjs';

function parseArgs(argv) {
  let checkOnly = false;
  let rootDir = DEFAULT_REPO_ROOT;
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--check') checkOnly = true;
    else if (arg === '--root' && argv[i + 1]) {
      rootDir = path.resolve(argv[i + 1]);
      i += 1;
    }
  }
  return { checkOnly, rootDir };
}

function isDirectRun() {
  if (!process.argv[1]) return false;
  const self = path.resolve(fileURLToPath(import.meta.url)).toLowerCase();
  const entry = path.resolve(process.argv[1]).toLowerCase();
  return self === entry;
}

if (isDirectRun()) {
  const { checkOnly, rootDir } = parseArgs(process.argv.slice(2));
  const res = runThemeTokenSync({ rootDir, checkOnly });
  if (!res.ok) process.exitCode = 1;
}

export { runThemeTokenSync };
