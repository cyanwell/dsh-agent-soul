#!/usr/bin/env node
// bin/echo-mcp.mjs
// Standalone Headless ECHO v4.3 MCP Server CLI (stdio JSON-RPC 2.0)
// Usage: node bin/echo-mcp.mjs --data-dir <dir> [--read-only] [--enable-relational] [--enable-derived-clues]

import path from 'node:path';
import {
  createStandaloneEchoMcpServer,
  SERVER_NAME,
  SERVER_VERSION,
  PROTOCOL_VERSION,
} from '../src/mcp/echo-standalone-server.mjs';

const HELP_TEXT = [
  `${SERVER_NAME} v${SERVER_VERSION} (MCP ${PROTOCOL_VERSION})`,
  'Headless standalone ECHO v4.3 mathematical memory kernel over stdio JSON-RPC 2.0.',
  'Zero third-party dependencies, zero HTTP daemon, zero desktop GUI.',
  '',
  'Usage:',
  '  node bin/echo-mcp.mjs [options]',
  '',
  'Options:',
  '  --data-dir <path>       Directory storing meta.sqlite and echo-graph.db',
  '                          (default: $AGENT_SOUL_ECHO_DATA_DIR or ./echo-data)',
  '  --read-only             Open SQLite databases strictly read-only; reject echo_ingest',
  '  --enable-relational     Enable ECHO v4.3 non-backtracking relational rerank by default',
  '  --enable-derived-clues  Enable derived clue pointer-routing layer by default',
  '  -v, --version           Print version and exit',
  '  -h, --help              Show this help message and exit',
  '',
  'Transport:',
  '  Auto-detects both NDJSON (line-delimited JSON-RPC 2.0) and Content-Length framing on stdin/stdout.',
  '  All diagnostic logs are written strictly to stderr.',
].join('\n');

export function parseCliArgs(argv) {
  const opts = {
    dataDir: process.env.AGENT_SOUL_ECHO_DATA_DIR || path.resolve(process.cwd(), 'echo-data'),
    readOnly: false,
    enableRelational: false,
    enableDerivedClues: false,
    help: false,
    version: false,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--help' || arg === '-h') {
      opts.help = true;
      continue;
    }
    if (arg === '--version' || arg === '-v') {
      opts.version = true;
      continue;
    }
    if (arg === '--read-only') {
      opts.readOnly = true;
      continue;
    }
    if (arg === '--enable-relational') {
      opts.enableRelational = true;
      continue;
    }
    if (arg === '--enable-derived-clues') {
      opts.enableDerivedClues = true;
      continue;
    }
    if (arg === '--data-dir') {
      const next = argv[i + 1];
      if (!next || next.startsWith('-')) {
        throw new Error('--data-dir requires a directory path argument');
      }
      opts.dataDir = path.resolve(next);
      i += 1;
      continue;
    }
    if (arg.startsWith('--data-dir=')) {
      const val = arg.slice('--data-dir='.length).trim();
      if (!val) throw new Error('--data-dir requires a non-empty directory path');
      opts.dataDir = path.resolve(val);
      continue;
    }
    throw new Error(`Unknown CLI argument: ${arg}`);
  }

  return opts;
}

function main() {
  let opts;
  try {
    opts = parseCliArgs(process.argv.slice(2));
  } catch (err) {
    process.stderr.write(`[${SERVER_NAME}] argument error: ${err.message}\n`);
    process.stderr.write(`Run "node bin/echo-mcp.mjs --help" for usage.\n`);
    process.exit(2);
  }

  if (opts.help) {
    process.stdout.write(`${HELP_TEXT}\n`);
    process.exit(0);
  }

  if (opts.version) {
    process.stdout.write(`${SERVER_NAME} ${SERVER_VERSION}\n`);
    process.exit(0);
  }

  let server;
  try {
    server = createStandaloneEchoMcpServer({
      dataDir: opts.dataDir,
      readOnly: opts.readOnly,
      enableRelational: opts.enableRelational,
      enableDerivedClues: opts.enableDerivedClues,
    });
  } catch (err) {
    process.stderr.write(`[${SERVER_NAME}] startup failed: ${err?.message || err}\n`);
    process.exit(1);
  }

  const shutdown = (code = 0) => {
    server.close().finally(() => process.exit(code));
  };

  process.once('SIGINT', () => shutdown(0));
  process.once('SIGTERM', () => shutdown(0));

  server.start();
}

main();
