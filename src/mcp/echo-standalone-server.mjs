// src/mcp/echo-standalone-server.mjs
// AgentSoul v4.3 — Independent Headless ECHO MCP Server (JSON-RPC 2.0 over stdio)
//
// Zero third-party dependencies, zero HTTP daemon, zero desktop GUI.
// Pure Node 22 built-ins + ECHO v4.3 mathematical memory kernel (`src/db/echo-*.mjs`).
//
// Supported stdio framings (auto-detected per message, response mirrors caller framing):
//   1. NDJSON (line-delimited JSON-RPC 2.0, MCP 2024-11-05+ default)
//   2. Content-Length framed JSON-RPC 2.0 (LSP / legacy MCP clients)

import fs from 'node:fs';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { openDatabase, configureConnection } from '../db/engine.mjs';
import { migrate, readSchemaState } from '../db/migrate.mjs';
import { buildSearchText } from '../db/search.mjs';
import { makePtr, parsePtr } from '../db/ptr.mjs';
import { echoHybridSearch } from '../db/echo-hybrid-search.mjs';
import { queryHybridInWorker } from '../db/echo-query-worker.mjs';
import {
  ensureGraphSchema,
  ensureHistoricalBridgeSchema,
  loadHistoricalBridgeEdges,
  upsertHistoricalBridgeEdges,
  decodeEdgeTarget,
  formatNodePtr,
} from '../db/echo-graph.mjs';
import {
  resolveBitemporal,
  visibleAt,
  BITEMPORAL_STATES,
} from '../db/echo-temporal.mjs';
import { classifyEchoWordContent } from '../db/echo-injection-guard.mjs';

export const SERVER_NAME = 'agentsoul-echo-mcp';
export const SERVER_VERSION = '4.3.0';
export const PROTOCOL_VERSION = '2024-11-05';

const MAX_FRAME_BYTES = 16 * 1024 * 1024; // 16 MiB hard safety cap
const SAFE_SOURCE_ID_RE = /^[A-Za-z0-9._-]{1,128}$/;
const SAFE_SESSION_ID_RE = /^[A-Za-z0-9._~-]{1,128}$/;
const SAFE_CMP_ID_RE = /^[A-Za-z0-9._~-]{1,128}$/;
const SAFE_WS_RE = /^[A-Za-z0-9._:/~-]{1,128}$/;
const SAFE_ROLE_RE = /^[A-Za-z0-9._-]{1,64}$/;
const SAFE_KIND_RE = /^[A-Za-z0-9._-]{1,64}$/;
const FORBIDDEN_ROLES = new Set(['reasoning', 'thinking']);
const ALLOWED_NAMESPACES = new Set(['log', 'v4log']);
const CONTROL_CHAR_RE = /[\u0000-\u001f\u007f]/;

const SLICE_TEMPORAL_TABLE_SQL = [
  'CREATE TABLE IF NOT EXISTS echo_slice_temporal (',
  '  echo_source_id TEXT NOT NULL,',
  '  ptr TEXT NOT NULL,',
  '  event_time_ms INTEGER,',
  '  valid_from_ms INTEGER,',
  '  valid_until_ms INTEGER,',
  '  recorded_at_ms INTEGER NOT NULL,',
  '  governance_version INTEGER NOT NULL DEFAULT 1,',
  '  PRIMARY KEY (echo_source_id, ptr)',
  ') WITHOUT ROWID',
].join(' ');

// ── Error helper & Outbound Hygiene ──────────────────────────────────────────

class StandaloneEchoError extends Error {
  constructor(code, message, details = null) {
    super(message);
    this.name = 'StandaloneEchoError';
    this.code = code;
    this.details = details;
  }
}

function failTool(code, message, details = null) {
  throw new StandaloneEchoError(code, message, details);
}

/**
 * Strip local filesystem paths / home paths from error strings so no host path leaks outbound.
 */
function sanitizeErrorMessage(raw, sensitiveRoots = []) {
  let msg = String(raw == null ? 'Internal error' : raw);
  for (const root of sensitiveRoots) {
    if (!root) continue;
    const norm = String(root);
    const slashNorm = norm.replace(/\\/g, '/');
    if (norm.length >= 2) msg = msg.split(norm).join('<DATA_DIR>');
    if (slashNorm.length >= 2 && slashNorm !== norm) msg = msg.split(slashNorm).join('<DATA_DIR>');
  }
  msg = msg.replace(/[A-Za-z]:[\\/][^\s"'`<>|)\]},;]+/g, '<PATH>');
  msg = msg.replace(/(?:^|[\s"'`(=:])\/(?:Users|home|var|etc|tmp|opt|mnt|root)\/[^\s"'`<>|)\]},;]+/g, ' <PATH>');
  return msg;
}

function sha256Hex(text) {
  return createHash('sha256').update(String(text), 'utf8').digest('hex');
}

function parseTimestampMs(value, fieldName, { optional = true } = {}) {
  if (value === undefined || value === null || value === '') {
    if (optional) return null;
    failTool('INVALID_INPUT', `${fieldName} is required`);
  }
  if (typeof value === 'number') {
    if (!Number.isFinite(value)) failTool('INVALID_INPUT', `${fieldName} must be a finite epoch ms number`);
    return Math.trunc(value);
  }
  if (typeof value === 'string') {
    const trimmed = value.trim();
    if (!trimmed) return optional ? null : failTool('INVALID_INPUT', `${fieldName} is required`);
    if (/^-?\d+$/.test(trimmed)) {
      const n = Number(trimmed);
      if (Number.isFinite(n)) return Math.trunc(n);
    }
    const ms = Date.parse(trimmed);
    if (Number.isFinite(ms)) return Math.trunc(ms);
  }
  failTool('INVALID_INPUT', `${fieldName} must be an ISO-8601 timestamp or finite epoch milliseconds`);
}

function parseGovernanceVersion(value, fallback = null) {
  if (value === undefined || value === null || value === '') return fallback;
  const n = Number(value);
  if (!Number.isInteger(n) || n < 0 || n > 1_000_000_000) {
    failTool('INVALID_INPUT', 'governanceVersion must be a non-negative integer');
  }
  return n;
}

function validateSafeSourceId(value, { required = true } = {}) {
  if (value === undefined || value === null || value === '') {
    if (!required) return null;
    failTool('INVALID_INPUT', 'sourceId is required');
  }
  if (typeof value !== 'string') failTool('INVALID_INPUT', 'sourceId must be a string');
  const s = value.trim();
  if (!SAFE_SOURCE_ID_RE.test(s) || s === '.' || s === '..' || s.includes('..')) {
    failTool('INVALID_INPUT', 'sourceId contains unsafe characters or invalid format');
  }
  return s;
}

function validateSafeSessionId(value) {
  if (typeof value !== 'string') failTool('INVALID_INPUT', 'sessionId must be a string');
  const s = value.trim();
  if (
    !SAFE_SESSION_ID_RE.test(s)
    || s === '.'
    || s === '..'
    || s.includes('..')
    || s.includes('/')
    || s.includes('\\')
    || s.includes('\0')
  ) {
    failTool('INVALID_INPUT', 'sessionId contains unsafe characters or path traversal segments');
  }
  return s;
}

function validateSafeNamespace(value) {
  if (value === undefined || value === null || value === '') return 'log';
  if (typeof value !== 'string' || !ALLOWED_NAMESPACES.has(value)) {
    failTool('INVALID_INPUT', 'namespace must be "log" or "v4log"');
  }
  return value;
}

/**
 * Strict whitelist validation for ECHO pointers (`log:<sid>#seq=<n>`, `v4log:<sid>#seq=<n>`, `idx:<cmpId>`).
 * Explicitly blocks path traversal (`..`, `/`, `\`), URI schemes, control characters, and leading-zero seqs.
 */
export function validateSafePtr(rawPtr) {
  if (typeof rawPtr !== 'string') {
    failTool('PTR_INVALID', 'ptr must be a non-empty string');
  }
  const ptr = rawPtr.trim();
  if (
    !ptr
    || ptr.length > 256
    || CONTROL_CHAR_RE.test(ptr)
    || /\s/.test(ptr)
    || ptr.includes('..')
    || ptr.includes('/')
    || ptr.includes('\\')
    || ptr.includes('://')
  ) {
    failTool('PTR_INVALID', 'ptr rejected by strict whitelist / traversal guard');
  }

  if (ptr.startsWith('idx:')) {
    const cmpId = ptr.slice(4);
    if (!SAFE_CMP_ID_RE.test(cmpId) || cmpId === '.' || cmpId === '..' || cmpId.includes('..')) {
      failTool('PTR_INVALID', 'idx ptr has invalid cmpId format');
    }
    return { kind: 'summary', raw: ptr, namespace: 'idx', cmpId };
  }

  let parsed;
  try {
    parsed = parsePtr(ptr);
  } catch {
    failTool('PTR_INVALID', 'ptr must match canonical <log|v4log>:<sessionId>#seq=<n> or idx:<cmpId>');
  }

  if (!ALLOWED_NAMESPACES.has(parsed.namespace)) {
    failTool('PTR_INVALID', 'ptr namespace is not in whitelist (expected log, v4log, or idx)');
  }
  if (
    !SAFE_SESSION_ID_RE.test(parsed.sessionId)
    || parsed.sessionId === '.'
    || parsed.sessionId === '..'
    || parsed.sessionId.includes('..')
  ) {
    failTool('PTR_INVALID', 'ptr sessionId rejected by whitelist');
  }
  return {
    kind: 'word',
    raw: parsed.raw,
    namespace: parsed.namespace,
    sessionId: parsed.sessionId,
    seq: parsed.seq,
  };
}

function tableExists(db, tableName) {
  if (!db || typeof db.prepare !== 'function') return false;
  try {
    const row = db
      .prepare("SELECT name FROM sqlite_master WHERE type IN ('table', 'view') AND name = ?")
      .get(tableName);
    return Boolean(row && row.name === tableName);
  } catch {
    return false;
  }
}

function clampInt(value, fallback, min, max) {
  if (value === undefined || value === null || value === '') return fallback;
  const n = Number(value);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(min, Math.min(max, Math.trunc(n)));
}

function jsonSafeCut(cut) {
  if (!cut || typeof cut !== 'object') return null;
  return {
    validAt: Number.isFinite(cut.validAt) ? cut.validAt : null,
    knownAt: Number.isFinite(cut.knownAt) ? cut.knownAt : null,
    governanceVersion: Number.isFinite(cut.governanceVersion) ? cut.governanceVersion : null,
  };
}

// ── MCP Tool Definitions ─────────────────────────────────────────────────────

export const TOOL_DEFINITIONS = Object.freeze([
  {
    name: 'echo_ingest',
    description:
      'Ingest an original verbatim memory slice into the standalone ECHO SQLite store (with FTS5 index, graph node, optional bitemporal validity metadata, and optional historical_bridge links). Rejected in --read-only mode.',
    inputSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['sourceId', 'sessionId', 'seq', 'role', 'text'],
      properties: {
        sourceId: { type: 'string', description: 'Logical source identifier (safe chars [A-Za-z0-9._-]).' },
        sessionId: { type: 'string', description: 'Session identifier (safe chars [A-Za-z0-9._~-], no traversal).' },
        seq: { type: 'integer', minimum: 0, description: 'Canonical non-negative sequence number within session.' },
        role: { type: 'string', description: 'Speaker role (e.g. user, assistant, system, note; reasoning/thinking forbidden).' },
        text: { type: 'string', minLength: 1, description: 'Verbatim slice text.' },
        namespace: { type: 'string', enum: ['log', 'v4log'], default: 'log', description: 'Pointer namespace.' },
        kind: { type: 'string', default: 'message', description: 'Slice kind (default "message").' },
        ws: { type: 'string', description: 'Optional logical workspace tag.' },
        eventTime: { oneOf: [{ type: 'string' }, { type: 'number' }], description: 'Event timestamp (ISO-8601 or epoch ms).' },
        validFrom: { oneOf: [{ type: 'string' }, { type: 'number' }], description: 'Validity interval start [validFrom, validUntil).' },
        validUntil: { oneOf: [{ type: 'string' }, { type: 'number' }], description: 'Validity interval end (half-open).' },
        governanceVersion: { type: 'integer', minimum: 0, default: 1, description: 'Governance policy version.' },
        bridgeToPtrs: {
          type: 'array',
          description: 'Optional list of target pointers or { toPtr, edgeKind, weight } objects to link in historical_bridge.',
          items: {
            oneOf: [
              { type: 'string' },
              {
                type: 'object',
                required: ['toPtr'],
                properties: {
                  toPtr: { type: 'string' },
                  edgeKind: { type: 'string' },
                  weight: { type: 'number', minimum: 0, maximum: 1 },
                },
              },
            ],
          },
        },
      },
    },
  },
  {
    name: 'echo_search',
    description:
      'Search ECHO memory using the hybrid recall engine (FTS5 + optional v4.3 relational operator & derived clues + CRAG 4-state gate + optional four-time bitemporal slice filtering). Returns canonical ptrs, snippets, scores, cragState, and conflicts.',
    inputSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['query'],
      properties: {
        query: { type: 'string', minLength: 1, description: 'Search query string.' },
        topK: { type: 'integer', minimum: 1, maximum: 50, default: 10, description: 'Max number of results to return.' },
        sourceId: { type: 'string', description: 'Optional sourceId filter.' },
        enableRelational: { type: 'boolean', description: 'Override server default for v4.3 relational operator reranking.' },
        enableDerivedClues: { type: 'boolean', description: 'Override server default for derived clue routing layer.' },
        validAt: { oneOf: [{ type: 'string' }, { type: 'number' }], description: 'Bitemporal valid-time cut v (ISO-8601 or epoch ms).' },
        knownAt: { oneOf: [{ type: 'string' }, { type: 'number' }], description: 'Bitemporal transaction-time cut tau (ISO-8601 or epoch ms).' },
        governanceVersion: { type: 'integer', minimum: 0, description: 'Bitemporal governance version ceiling g.' },
      },
    },
  },
  {
    name: 'echo_open',
    description:
      'Read-only exact retrieval of an original slice and its surrounding session context window by canonical pointer (log:<sid>#seq=<n>, v4log:<sid>#seq=<n>, or idx:<cmpId>). Strictly whitelist-validated against path traversal.',
    inputSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['ptr'],
      properties: {
        ptr: { type: 'string', description: 'Canonical ECHO pointer.' },
        sourceId: { type: 'string', description: 'Optional sourceId to disambiguate multi-source pointers.' },
        windowBefore: { type: 'integer', minimum: 0, maximum: 20, default: 2, description: 'Preceding slices in the same session.' },
        windowAfter: { type: 'integer', minimum: 0, maximum: 20, default: 2, description: 'Following slices in the same session.' },
      },
    },
  },
  {
    name: 'echo_bitemporal_resolve',
    description:
      'Pure-function four-time bitemporal resolution under slice (v, tau, g) via ECHO resolveBitemporal: determines EVIDENCE_RESOLVED, CONFLICT_UNRESOLVED, or ABSTAIN_NO_EVIDENCE across candidates and supersession/conflict edges.',
    inputSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['candidates'],
      properties: {
        candidates: { type: 'array', items: { type: 'object' }, description: 'Candidate evidence records with four-time and optional claimKey/claimValue fields.' },
        edges: { type: 'array', items: { type: 'object' }, default: [], description: 'Optional supersession or conflict edges.' },
        validAt: { oneOf: [{ type: 'string' }, { type: 'number' }], description: 'Valid-time cut v.' },
        knownAt: { oneOf: [{ type: 'string' }, { type: 'number' }], description: 'Transaction-time cut tau.' },
        governanceVersion: { type: 'integer', minimum: 0, description: 'Governance version ceiling g.' },
      },
    },
  },
  {
    name: 'echo_graph_neighbors',
    description:
      'Read-only query of historical_bridge and graph adjacency topology around a canonical pointer. Returns pointer topology and weights only (never leaks host paths or raw unrelated payloads).',
    inputSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['ptr'],
      properties: {
        ptr: { type: 'string', description: 'Anchor canonical ECHO pointer.' },
        sourceId: { type: 'string', description: 'Optional sourceId filter.' },
        limit: { type: 'integer', minimum: 1, maximum: 200, default: 32, description: 'Maximum edges per layer.' },
        validAt: { oneOf: [{ type: 'string' }, { type: 'number' }], description: 'Optional valid-time cut for historical_bridge.' },
        knownAt: { oneOf: [{ type: 'string' }, { type: 'number' }], description: 'Optional transaction-time cut for historical_bridge.' },
        governanceVersion: { type: 'integer', minimum: 0, description: 'Optional governance version ceiling for historical_bridge.' },
        includeGraphEdges: { type: 'boolean', default: true, description: 'Include gn/ge graph adjacency edges when graph DB exists.' },
      },
    },
  },
  {
    name: 'echo_stats',
    description:
      'Return read-only counts and health metadata of the standalone ECHO store (slices, sources, historical_bridge edges, read-only status, protocol version). Never exposes host filesystem paths.',
    inputSchema: {
      type: 'object',
      additionalProperties: false,
      properties: {},
    },
  },
]);

const TOOL_NAME_SET = new Set(TOOL_DEFINITIONS.map((t) => t.name));

// ── Standalone ECHO Engine ───────────────────────────────────────────────────

export class EchoStandaloneEngine {
  constructor(options = {}) {
    const rawDir = String(options.dataDir || '').trim() || path.resolve(process.cwd(), 'echo-data');
    this._dataDir = path.resolve(rawDir);
    this.readOnly = options.readOnly === true;
    this.enableRelational = options.enableRelational === true;
    this.enableDerivedClues = options.enableDerivedClues === true;
    this._logger = typeof options.logger === 'function'
      ? options.logger
      : (msg) => { process.stderr.write(`[agentsoul-echo-mcp] ${msg}\n`); };

    this._metaPath = this._resolveDbFile('meta.sqlite');
    this._graphPath = this._resolveDbFile('echo-graph.db');
    this._sensitiveRoots = [this._dataDir, path.dirname(this._metaPath), path.dirname(this._graphPath)];

    this._metaDb = null;
    this._graphDb = null;
    this._closed = false;

    this._initDatabases();
  }

  _resolveDbFile(fileName) {
    const direct = path.join(this._dataDir, fileName);
    if (this.readOnly && !fs.existsSync(direct)) {
      const nested = path.join(this._dataDir, 'library', fileName);
      if (fs.existsSync(nested)) return nested;
    }
    return direct;
  }

  _initDatabases() {
    if (this.readOnly) {
      if (fs.existsSync(this._metaPath)) {
        this._metaDb = openDatabase(this._metaPath, { readOnly: true });
        configureConnection(this._metaDb, { readOnly: true, timeoutMs: 5000 });
      }
      if (fs.existsSync(this._graphPath)) {
        this._graphDb = openDatabase(this._graphPath, { readOnly: true });
        configureConnection(this._graphDb, { readOnly: true, timeoutMs: 5000 });
      }
      return;
    }

    fs.mkdirSync(this._dataDir, { recursive: true });
    this._metaDb = openDatabase(this._metaPath, { readOnly: false });
    configureConnection(this._metaDb, { readOnly: false, timeoutMs: 5000 });
    const schemaState = readSchemaState(this._metaDb);
    if (!schemaState.ready) {
      migrate(this._metaDb);
    }

    this._graphDb = openDatabase(this._graphPath, { readOnly: false });
    configureConnection(this._graphDb, { readOnly: false, timeoutMs: 5000 });
    ensureGraphSchema(this._graphDb);
    ensureHistoricalBridgeSchema(this._graphDb);
    this._graphDb.exec(SLICE_TEMPORAL_TABLE_SQL);
  }

  /**
   * Direct-connection wrapper for echoHybridSearch so readOnly handles stay strictly read-only at SQLite C layer
   * without spawning redundant background worker threads or failing DataCloneError on DatabaseSync options.
   */
  _metaDbForHybridSearch() {
    if (!this._metaDb) return null;
    if (!this.readOnly) return this._metaDb;
    const raw = this._metaDb;
    return {
      prepare: (sql) => raw.prepare(sql),
      exec: (sql) => raw.exec(sql),
    };
  }

  close() {
    if (this._closed) return;
    this._closed = true;
    try { if (this._graphDb) this._graphDb.close(); } catch { /* ignore */ }
    try { if (this._metaDb) this._metaDb.close(); } catch { /* ignore */ }
    this._graphDb = null;
    this._metaDb = null;
  }

  _loadTemporalMap(pairs) {
    const out = new Map();
    if (!this._graphDb || !Array.isArray(pairs) || pairs.length === 0) return out;
    if (!tableExists(this._graphDb, 'echo_slice_temporal')) return out;

    const stmt = this._graphDb.prepare(
      'SELECT echo_source_id, ptr, event_time_ms, valid_from_ms, valid_until_ms, recorded_at_ms, governance_version '
      + 'FROM echo_slice_temporal WHERE echo_source_id = ? AND ptr = ?',
    );
    for (const p of pairs) {
      if (!p || !p.sourceId || !p.ptr) continue;
      const k = `${p.sourceId}\u0000${p.ptr}`;
      if (out.has(k)) continue;
      try {
        const row = stmt.get(p.sourceId, p.ptr);
        if (row) {
          out.set(k, {
            eventTime: row.event_time_ms == null ? null : Number(row.event_time_ms),
            validFrom: row.valid_from_ms == null ? null : Number(row.valid_from_ms),
            validUntil: row.valid_until_ms == null ? null : Number(row.valid_until_ms),
            knownAt: Number(row.recorded_at_ms),
            governanceVersion: Number(row.governance_version),
          });
        }
      } catch { /* ignore */ }
    }
    return out;
  }

  // ── Tool 1: echo_ingest ────────────────────────────────────────────────────

  toolIngest(args = {}) {
    if (this.readOnly) {
      failTool('READ_ONLY_MODE', 'Server is running in read-only mode; echo_ingest is rejected.');
    }
    if (!this._metaDb || !this._graphDb) {
      failTool('DB_UNAVAILABLE', 'Standalone ECHO database is not initialized.');
    }

    const sourceId = validateSafeSourceId(args.sourceId, { required: true });
    const sessionId = validateSafeSessionId(args.sessionId);
    const namespace = validateSafeNamespace(args.namespace);

    const seq = Number(args.seq);
    if (!Number.isSafeInteger(seq) || seq < 0) {
      failTool('INVALID_INPUT', 'seq must be a non-negative safe integer');
    }

    if (typeof args.role !== 'string' || !SAFE_ROLE_RE.test(args.role.trim())) {
      failTool('INVALID_INPUT', 'role must be a safe non-empty string');
    }
    const role = args.role.trim();
    if (FORBIDDEN_ROLES.has(role.toLowerCase())) {
      failTool('INVALID_INPUT', 'reasoning/thinking roles are forbidden from ECHO verbatim index');
    }

    const kind = args.kind == null || args.kind === '' ? 'message' : String(args.kind).trim();
    if (!SAFE_KIND_RE.test(kind) || FORBIDDEN_ROLES.has(kind.toLowerCase())) {
      failTool('INVALID_INPUT', 'kind is invalid or forbidden');
    }

    if (typeof args.text !== 'string' || args.text.trim().length === 0) {
      failTool('INVALID_INPUT', 'text must be a non-empty string');
    }
    const text = args.text;

    let ws = null;
    if (args.ws !== undefined && args.ws !== null && args.ws !== '') {
      if (typeof args.ws !== 'string' || !SAFE_WS_RE.test(args.ws.trim()) || args.ws.includes('..')) {
        failTool('INVALID_INPUT', 'ws must be a safe logical label without traversal segments');
      }
      ws = args.ws.trim();
    }

    const nowMs = Date.now();
    const nowIso = new Date(nowMs).toISOString();
    const eventTimeMs = parseTimestampMs(args.eventTime, 'eventTime', { optional: true });
    const validFromMs = parseTimestampMs(args.validFrom, 'validFrom', { optional: true }) ?? eventTimeMs;
    const validUntilMs = parseTimestampMs(args.validUntil, 'validUntil', { optional: true });
    if (validFromMs !== null && validUntilMs !== null && validUntilMs <= validFromMs) {
      failTool('INVALID_INPUT', 'validUntil must be strictly greater than validFrom');
    }
    const governanceVersion = parseGovernanceVersion(args.governanceVersion, 1);

    // Validate bridgeToPtrs upfront before any DB write
    const bridgeEdges = [];
    if (args.bridgeToPtrs !== undefined && args.bridgeToPtrs !== null) {
      if (!Array.isArray(args.bridgeToPtrs)) {
        failTool('INVALID_INPUT', 'bridgeToPtrs must be an array');
      }
      for (const item of args.bridgeToPtrs) {
        const rawTo = typeof item === 'string' ? item : item?.toPtr;
        const checked = validateSafePtr(rawTo);
        const edgeKind = typeof item === 'object' && item?.edgeKind
          ? String(item.edgeKind).trim()
          : 'historical_bridge';
        const weight = typeof item === 'object' && item?.weight !== undefined
          ? Number(item.weight)
          : 0.70;
        if (!Number.isFinite(weight) || weight < 0 || weight > 1) {
          failTool('INVALID_INPUT', 'bridge edge weight must be between 0 and 1');
        }
        bridgeEdges.push({ toPtr: checked.raw, edgeKind, weight });
      }
    }

    const ptr = makePtr(namespace, sessionId, seq);
    const contentHash = sha256Hex(text);
    const rawClass = classifyEchoWordContent({ text, role, truncated: false });
    const contentClass = rawClass === 'injection' ? 'injection' : 'dialogue';
    const sliceTimeIso = new Date(eventTimeMs ?? validFromMs ?? nowMs).toISOString();
    const { searchText } = buildSearchText(text);
    const virtualSourcePath = `/echo-standalone/${sourceId}`;

    let wordOrd;
    let updated = false;

    this._metaDb.exec('BEGIN IMMEDIATE');
    try {
      const existingSrc = this._metaDb
        .prepare('SELECT echo_source_id, namespace FROM echo_index_sources WHERE echo_source_id = ?')
        .get(sourceId);
      if (existingSrc && existingSrc.namespace !== namespace) {
        failTool(
          'SOURCE_NAMESPACE_CONFLICT',
          `sourceId "${sourceId}" is already bound to namespace "${existingSrc.namespace}"`,
        );
      }
      if (!existingSrc) {
        this._metaDb.prepare([
          'INSERT INTO echo_index_sources (',
          '  echo_source_id, source_path, source_version, namespace, generation, state,',
          '  cursor_seq, cursor_json, words_count, summaries_count, src_seq_count,',
          '  source_sha256, source_bytes, built_at, imported_at, importer',
          ') VALUES (?, ?, ?, ?, 1, \'committed\', ?, \'{}\', 0, 0, 0, ?, 0, ?, ?, ?)',
        ].join(' ')).run(
          sourceId,
          virtualSourcePath,
          'standalone-v4.3',
          namespace,
          seq,
          sha256Hex(virtualSourcePath),
          nowIso,
          nowIso,
          SERVER_NAME,
        );
      }

      const existingWord = this._metaDb
        .prepare('SELECT rowid AS rid, word_ord FROM echo_words WHERE echo_source_id = ? AND session = ? AND seq = ?')
        .get(sourceId, sessionId, seq);

      if (existingWord) {
        updated = true;
        wordOrd = Number(existingWord.word_ord);
        const rid = Number(existingWord.rid);
        this._metaDb.prepare([
          'UPDATE echo_words',
          'SET t = ?, ws = ?, role = ?, kind = ?, len = ?, truncated = 0, text = ?, content_hash = ?, content_class = ?',
          'WHERE rowid = ?',
        ].join(' ')).run(sliceTimeIso, ws, role, kind, text.length, text, contentHash, contentClass, rid);
        this._metaDb.prepare('DELETE FROM echo_words_fts WHERE rowid = ?').run(rid);
        this._metaDb.prepare(
          'INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?, ?)',
        ).run(rid, searchText, text, sourceId, wordOrd, sessionId, seq);
      } else {
        const maxRow = this._metaDb
          .prepare('SELECT COALESCE(MAX(word_ord), -1) AS m FROM echo_words WHERE echo_source_id = ?')
          .get(sourceId);
        wordOrd = Number(maxRow.m) + 1;
        const srcLine = wordOrd + 1;
        const ins = this._metaDb.prepare([
          'INSERT INTO echo_words (',
          '  echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,',
          '  role, kind, len, truncated, text, content_hash, content_class',
          ') VALUES (?, ?, ?, ?, ?, ?, ?, NULL, NULL, ?, ?, ?, 0, ?, ?, ?)',
        ].join(' ')).run(
          sourceId,
          wordOrd,
          srcLine,
          sliceTimeIso,
          sessionId,
          ws,
          seq,
          role,
          kind,
          text.length,
          text,
          contentHash,
          contentClass,
        );
        const rid = Number(ins.lastInsertRowid);
        this._metaDb.prepare(
          'INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?, ?)',
        ).run(rid, searchText, text, sourceId, wordOrd, sessionId, seq);
      }

      const countRow = this._metaDb
        .prepare('SELECT COUNT(*) AS n, COALESCE(MAX(seq), 0) AS max_seq FROM echo_words WHERE echo_source_id = ?')
        .get(sourceId);
      this._metaDb.prepare(
        'UPDATE echo_index_sources SET words_count = ?, cursor_seq = ?, imported_at = ? WHERE echo_source_id = ?',
      ).run(Number(countRow.n), Number(countRow.max_seq), nowIso, sourceId);

      this._metaDb.exec('COMMIT');
    } catch (err) {
      try { this._metaDb.exec('ROLLBACK'); } catch { /* ignore */ }
      throw err;
    }

    // Write bitemporal sidecar + graph node + optional historical_bridge edges into graphDb
    const nodeId = `w:${wordOrd}`;
    const tMs = Date.parse(sliceTimeIso) || nowMs;
    this._graphDb.exec('BEGIN IMMEDIATE');
    try {
      this._graphDb.prepare([
        'INSERT INTO echo_slice_temporal (',
        '  echo_source_id, ptr, event_time_ms, valid_from_ms, valid_until_ms, recorded_at_ms, governance_version',
        ') VALUES (?, ?, ?, ?, ?, ?, ?)',
        'ON CONFLICT(echo_source_id, ptr) DO UPDATE SET',
        '  event_time_ms = excluded.event_time_ms,',
        '  valid_from_ms = excluded.valid_from_ms,',
        '  valid_until_ms = excluded.valid_until_ms,',
        '  recorded_at_ms = excluded.recorded_at_ms,',
        '  governance_version = excluded.governance_version',
      ].join(' ')).run(sourceId, ptr, eventTimeMs, validFromMs, validUntilMs, nowMs, governanceVersion);

      if (contentClass === 'dialogue') {
        this._graphDb.prepare(
          'INSERT INTO gn (sid, node_id, kind, session, seq, t_ms, calls) VALUES (?, ?, \'word\', ?, ?, ?, 0) '
          + 'ON CONFLICT(sid, node_id) DO UPDATE SET session = excluded.session, seq = excluded.seq, t_ms = excluded.t_ms',
        ).run(sourceId, nodeId, sessionId, seq, tMs);

        const prevNode = this._graphDb.prepare(
          'SELECT node_id FROM gn WHERE sid = ? AND session = ? AND seq < ? ORDER BY seq DESC LIMIT 1',
        ).get(sourceId, sessionId, seq);
        if (prevNode && prevNode.node_id && prevNode.node_id !== nodeId) {
          this._graphDb.prepare(
            'INSERT OR IGNORE INTO ge (sid, src, dst, kind, weight) VALUES (?, ?, ?, \'adjacent\', 1.0)',
          ).run(sourceId, String(prevNode.node_id), nodeId);
        }
        const nextNode = this._graphDb.prepare(
          'SELECT node_id FROM gn WHERE sid = ? AND session = ? AND seq > ? ORDER BY seq ASC LIMIT 1',
        ).get(sourceId, sessionId, seq);
        if (nextNode && nextNode.node_id && nextNode.node_id !== nodeId) {
          this._graphDb.prepare(
            'INSERT OR IGNORE INTO ge (sid, src, dst, kind, weight) VALUES (?, ?, ?, \'adjacent\', 1.0)',
          ).run(sourceId, nodeId, String(nextNode.node_id));
        }
      }
      this._graphDb.exec('COMMIT');
    } catch (err) {
      try { this._graphDb.exec('ROLLBACK'); } catch { /* ignore */ }
      throw err;
    }

    let bridgesUpserted = 0;
    if (bridgeEdges.length > 0) {
      const upsertRes = upsertHistoricalBridgeEdges(
        this._graphDb,
        bridgeEdges.map((be) => ({
          echoSourceId: sourceId,
          fromPtr: ptr,
          toPtr: be.toPtr,
          edgeKind: be.edgeKind,
          weight: be.weight,
          validFromMs,
          validUntilMs,
          recordedAtMs: nowMs,
          governanceVersion,
        })),
      );
      bridgesUpserted = Number(upsertRes?.upserted || 0);
    }

    return {
      ok: true,
      updated,
      ptr,
      sourceId,
      sessionId,
      seq,
      wordOrd,
      namespace,
      role,
      kind,
      contentClass,
      contentHash,
      temporal: {
        eventTimeMs,
        validFromMs,
        validUntilMs,
        recordedAtMs: nowMs,
        governanceVersion,
      },
      bridgesUpserted,
    };
  }

  // ── Tool 2: echo_search ────────────────────────────────────────────────────

  async toolSearch(args = {}) {
    if (typeof args.query !== 'string' || args.query.trim().length === 0) {
      failTool('INVALID_INPUT', 'query must be a non-empty string');
    }
    const query = args.query.trim();
    const topK = clampInt(args.topK, 10, 1, 50);
    const sourceId = validateSafeSourceId(args.sourceId, { required: false });
    const enableRelational = typeof args.enableRelational === 'boolean'
      ? args.enableRelational
      : this.enableRelational;
    const enableDerivedClues = typeof args.enableDerivedClues === 'boolean'
      ? args.enableDerivedClues
      : this.enableDerivedClues;

    const validAtMs = parseTimestampMs(args.validAt, 'validAt', { optional: true });
    const knownAtMs = parseTimestampMs(args.knownAt, 'knownAt', { optional: true });
    const governanceVersion = parseGovernanceVersion(args.governanceVersion, null);
    const hasBitemporalCut = validAtMs !== null || knownAtMs !== null || governanceVersion !== null;
    const bitemporalCut = hasBitemporalCut
      ? {
        ...(validAtMs !== null ? { validAt: validAtMs } : {}),
        ...(knownAtMs !== null ? { knownAt: knownAtMs } : {}),
        ...(governanceVersion !== null ? { governanceVersion } : {}),
      }
      : null;

    if (!this._metaDb) {
      return {
        ok: true,
        query,
        cragState: BITEMPORAL_STATES.ABSTAIN_NO_EVIDENCE,
        verdict: 'abstain',
        confidence: 0,
        abstained: true,
        abstainReason: 'Standalone ECHO database does not exist yet in read-only mode.',
        conflicts: [],
        relationalEnabled: enableRelational,
        derivedCluesEnabled: enableDerivedClues,
        bitemporalCut,
        results: [],
        counts: { returned: 0, fused: 0 },
        ms: 0,
      };
    }

    const workerOpts = {
      limit: hasBitemporalCut ? Math.min(50, Math.max(topK * 3, 20)) : topK,
      preferMetaOnly: true,
      relationalMode: enableRelational ? 'on' : 'off',
      enableDerivedClueLayer: enableDerivedClues,
      ...(sourceId ? { echoSourceId: sourceId } : {}),
      ...(bitemporalCut ? { bitemporalCut } : {}),
    };
    const searchOpts = {
      ...workerOpts,
      ...(this._graphDb ? { graphDb: this._graphDb } : {}),
    };

    // Offload file-backed hybrid/FTS/vector scans to the worker thread so stdio
    // and concurrent requests never block the main event loop.
    let raw = null;
    if (!this._graphDb && this._metaDb && typeof this._metaDb.location === 'function' && this._metaDb.location()) {
      raw = await queryHybridInWorker(this._metaDb, query, workerOpts);
    }
    if (!raw) {
      raw = await echoHybridSearch(this._metaDbForHybridSearch(), query, searchOpts);
    }

    let items = Array.isArray(raw.results) ? raw.results : [];
    const temporalMap = this._loadTemporalMap(
      items.map((it) => ({ sourceId: it.echoSourceId, ptr: it.ptr })),
    );

    let cragState = raw.cragState || (raw.abstained ? BITEMPORAL_STATES.ABSTAIN_NO_EVIDENCE : 'ANSWER');
    let verdict = raw.verdict || (raw.abstained ? 'abstain' : 'high');
    let abstained = Boolean(raw.abstained);
    let abstainReason = raw.abstainReason || null;
    let conflicts = Array.isArray(raw.conflicts) ? raw.conflicts : [];

    // Hydrate bitemporal sidecar metadata & enforce strict (v, tau, g) visibility when cut is supplied
    const hydrated = items.map((it) => {
      const tKey = `${it.echoSourceId || ''}\u0000${it.ptr || ''}`;
      const tm = temporalMap.get(tKey) || null;
      return { item: it, temporal: tm };
    });

    let kept = hydrated;
    if (hasBitemporalCut && hydrated.length > 0) {
      const cutCandidates = hydrated.map(({ item, temporal }) => ({
        id: item.ptr || item.key,
        ptr: item.ptr,
        echoSourceId: item.echoSourceId,
        eventTime: temporal?.eventTime ?? item.t ?? null,
        validFrom: temporal?.validFrom ?? item.t ?? null,
        validUntil: temporal?.validUntil ?? item.validUntil ?? null,
        knownAt: temporal?.knownAt ?? item.t ?? null,
        governanceVersion: temporal?.governanceVersion ?? 1,
        _origItem: item,
        _origTemporal: temporal,
      }));
      const resolution = resolveBitemporal(cutCandidates, [], bitemporalCut);
      if (resolution.state === BITEMPORAL_STATES.ABSTAIN_NO_EVIDENCE) {
        kept = [];
        cragState = BITEMPORAL_STATES.ABSTAIN_NO_EVIDENCE;
        verdict = 'abstain';
        abstained = true;
        abstainReason = 'No visible evidence within requested bitemporal (v, tau, g) cut.';
      } else if (resolution.state === BITEMPORAL_STATES.CONFLICT_UNRESOLVED) {
        kept = [];
        cragState = BITEMPORAL_STATES.CONFLICT_UNRESOLVED;
        verdict = 'abstain';
        abstained = true;
        abstainReason = 'Unresolved bitemporal conflict within requested (v, tau, g) cut.';
        conflicts = resolution.conflicts || conflicts;
      } else {
        kept = resolution.evidence.map((ev) => ({
          item: ev._origItem,
          temporal: ev._origTemporal,
        }));
      }
    }

    const sliced = kept.slice(0, topK).map(({ item, temporal }) => ({
      ptr: item.ptr,
      sourceId: item.echoSourceId || null,
      sessionId: item.session || null,
      seq: item.seq ?? null,
      score: Number(item.score || 0),
      ...(item.rankScore !== undefined ? { rankScore: Number(item.rankScore) } : {}),
      snippet: String(item.snippet || ''),
      t: item.t || null,
      channels: Array.isArray(item.channels) ? item.channels : [],
      superseded: Boolean(item.superseded),
      ...(temporal ? { temporal } : {}),
    }));

    return {
      ok: true,
      query,
      cragState,
      verdict,
      confidence: Number(raw.confidence || 0),
      abstained,
      abstainReason,
      conflicts,
      relationalEnabled: enableRelational,
      derivedCluesEnabled: enableDerivedClues,
      ...(bitemporalCut ? { bitemporalCut } : {}),
      ...(raw.relationalRerank ? {
        relationalSummary: {
          mode: raw.relationalRerank.mode,
          applied: Boolean(raw.relationalRerank.applied),
          candidateCount: Number(raw.relationalRerank.candidateCount || 0),
          historicalBridgeEdgesLoaded: Number(raw.relationalRerank.historicalBridgeEdgesLoaded || 0),
        },
      } : {}),
      results: sliced,
      counts: {
        returned: sliced.length,
        fused: Number(raw.counts?.fused || 0),
        fts: Number(raw.counts?.fts || 0),
      },
      ms: Number(raw.ms || 0),
    };
  }

  // ── Tool 3: echo_open ──────────────────────────────────────────────────────

  toolOpen(args = {}) {
    const parsed = validateSafePtr(args.ptr);
    const sourceId = validateSafeSourceId(args.sourceId, { required: false });
    const windowBefore = clampInt(args.windowBefore, 2, 0, 20);
    const windowAfter = clampInt(args.windowAfter, 2, 0, 20);

    if (!this._metaDb) {
      failTool('PTR_NOT_FOUND', `Pointer not found (database not initialized): ${parsed.raw}`);
    }

    if (parsed.kind === 'summary') {
      if (!tableExists(this._metaDb, 'echo_summaries')) {
        failTool('PTR_NOT_FOUND', `Summary pointer not found: ${parsed.raw}`);
      }
      const sql = sourceId
        ? 'SELECT s.echo_source_id, s.cmp_id, s.t, s.session, s.ws, s.status, s.summary, src.namespace '
          + 'FROM echo_summaries s JOIN echo_index_sources src ON src.echo_source_id = s.echo_source_id '
          + 'WHERE s.cmp_id = ? AND s.echo_source_id = ?'
        : 'SELECT s.echo_source_id, s.cmp_id, s.t, s.session, s.ws, s.status, s.summary, src.namespace '
          + 'FROM echo_summaries s JOIN echo_index_sources src ON src.echo_source_id = s.echo_source_id '
          + 'WHERE s.cmp_id = ?';
      const rows = sourceId
        ? this._metaDb.prepare(sql).all(parsed.cmpId, sourceId)
        : this._metaDb.prepare(sql).all(parsed.cmpId);
      if (rows.length === 0) failTool('PTR_NOT_FOUND', `Summary pointer not found: ${parsed.raw}`);
      if (rows.length > 1) {
        failTool('PTR_AMBIGUOUS', `Summary pointer matches multiple sources; specify sourceId`, {
          ptr: parsed.raw,
          sourceIds: rows.map((r) => String(r.echo_source_id)),
        });
      }
      const row = rows[0];
      const seqRows = tableExists(this._metaDb, 'echo_summary_src_seqs')
        ? this._metaDb.prepare(
          'SELECT seq FROM echo_summary_src_seqs WHERE echo_source_id = ? AND cmp_id = ? ORDER BY ord ASC',
        ).all(row.echo_source_id, row.cmp_id)
        : [];
      return {
        ok: true,
        kind: 'summary',
        ptr: parsed.raw,
        sourceId: String(row.echo_source_id),
        sessionId: String(row.session),
        status: String(row.status),
        t: String(row.t),
        text: String(row.summary),
        srcPtrs: seqRows.map((sr) => makePtr(String(row.namespace || 'log'), String(row.session), Number(sr.seq))),
      };
    }

    // Word pointer: log:<session>#seq=<n> | v4log:<session>#seq=<n>
    if (!tableExists(this._metaDb, 'echo_words') || !tableExists(this._metaDb, 'echo_index_sources')) {
      failTool('PTR_NOT_FOUND', `Pointer not found: ${parsed.raw}`);
    }

    const where = ['src.namespace = ?', 'w.session = ?', 'w.seq = ?'];
    const params = [parsed.namespace, parsed.sessionId, parsed.seq];
    if (sourceId) {
      where.push('w.echo_source_id = ?');
      params.push(sourceId);
    }

    const rows = this._metaDb.prepare([
      'SELECT w.echo_source_id, w.word_ord, w.t, w.session, w.ws, w.seq, w.role, w.kind, w.text, w.content_hash, w.content_class, src.namespace',
      'FROM echo_words w',
      'JOIN echo_index_sources src ON src.echo_source_id = w.echo_source_id',
      'WHERE ' + where.join(' AND '),
      'ORDER BY w.echo_source_id ASC',
    ].join(' ')).all(...params);

    if (rows.length === 0) {
      failTool('PTR_NOT_FOUND', `Pointer not found: ${parsed.raw}`);
    }
    if (rows.length > 1) {
      failTool('PTR_AMBIGUOUS', `Pointer matches multiple sources; specify sourceId`, {
        ptr: parsed.raw,
        sourceIds: rows.map((r) => String(r.echo_source_id)),
      });
    }

    const target = rows[0];
    const sid = String(target.echo_source_id);
    const ns = String(target.namespace);
    const formatWindowRow = (r) => ({
      ptr: makePtr(ns, String(r.session), Number(r.seq)),
      seq: Number(r.seq),
      role: String(r.role),
      t: String(r.t),
      text: String(r.text),
    });

    const beforeRows = windowBefore > 0
      ? this._metaDb.prepare([
        'SELECT session, seq, role, t, text FROM echo_words',
        'WHERE echo_source_id = ? AND session = ? AND seq < ?',
        'ORDER BY seq DESC LIMIT ?',
      ].join(' ')).all(sid, parsed.sessionId, parsed.seq, windowBefore).reverse()
      : [];

    const afterRows = windowAfter > 0
      ? this._metaDb.prepare([
        'SELECT session, seq, role, t, text FROM echo_words',
        'WHERE echo_source_id = ? AND session = ? AND seq > ?',
        'ORDER BY seq ASC LIMIT ?',
      ].join(' ')).all(sid, parsed.sessionId, parsed.seq, windowAfter)
      : [];

    const temporal = this._loadTemporalMap([{ sourceId: sid, ptr: parsed.raw }]).get(`${sid}\u0000${parsed.raw}`) || null;

    return {
      ok: true,
      kind: 'word',
      ptr: parsed.raw,
      sourceId: sid,
      namespace: ns,
      sessionId: String(target.session),
      seq: Number(target.seq),
      wordOrd: Number(target.word_ord),
      role: String(target.role),
      sliceKind: String(target.kind),
      t: String(target.t),
      text: String(target.text),
      contentHash: String(target.content_hash),
      contentClass: target.content_class ? String(target.content_class) : 'dialogue',
      ...(temporal ? { temporal } : {}),
      contextBefore: beforeRows.map(formatWindowRow),
      contextAfter: afterRows.map(formatWindowRow),
    };
  }

  // ── Tool 4: echo_bitemporal_resolve ────────────────────────────────────────

  toolBitemporalResolve(args = {}) {
    if (!Array.isArray(args.candidates)) {
      failTool('INVALID_INPUT', 'candidates must be an array of evidence objects');
    }
    const edges = args.edges === undefined ? [] : args.edges;
    if (!Array.isArray(edges)) {
      failTool('INVALID_INPUT', 'edges must be an array when provided');
    }

    const cut = {};
    if (args.validAt !== undefined && args.validAt !== null && args.validAt !== '') {
      cut.validAt = parseTimestampMs(args.validAt, 'validAt', { optional: false });
    }
    if (args.knownAt !== undefined && args.knownAt !== null && args.knownAt !== '') {
      cut.knownAt = parseTimestampMs(args.knownAt, 'knownAt', { optional: false });
    }
    if (args.governanceVersion !== undefined && args.governanceVersion !== null && args.governanceVersion !== '') {
      cut.governanceVersion = parseGovernanceVersion(args.governanceVersion, null);
    }

    const resolved = resolveBitemporal(args.candidates, edges, cut);
    return {
      ok: true,
      state: resolved.state,
      evidence: resolved.evidence || [],
      superseded: resolved.superseded || [],
      conflicts: resolved.conflicts || [],
      activeEdges: resolved.activeEdges || [],
      cut: jsonSafeCut(resolved.cut),
    };
  }

  // ── Tool 5: echo_graph_neighbors ───────────────────────────────────────────

  toolGraphNeighbors(args = {}) {
    const parsed = validateSafePtr(args.ptr);
    const sourceId = validateSafeSourceId(args.sourceId, { required: false });
    const limit = clampInt(args.limit, 32, 1, 200);
    const includeGraphEdges = args.includeGraphEdges !== false;

    const validAtMs = parseTimestampMs(args.validAt, 'validAt', { optional: true });
    const knownAtMs = parseTimestampMs(args.knownAt, 'knownAt', { optional: true });
    const governanceVersion = parseGovernanceVersion(args.governanceVersion, null);

    if (!this._graphDb) {
      return {
        ok: true,
        ptr: parsed.raw,
        graphReady: false,
        historicalBridges: [],
        graphEdges: [],
      };
    }

    const historicalBridges = loadHistoricalBridgeEdges(this._graphDb, {
      ...(sourceId ? { echoSourceId: sourceId } : {}),
      ptrs: [parsed.raw],
      ...(validAtMs !== null ? { validAtMs } : {}),
      ...(knownAtMs !== null ? { knownAtMs } : {}),
      ...(governanceVersion !== null ? { governanceVersion } : {}),
      limit,
    }).map((e) => ({
      sourceId: e.echoSourceId,
      fromPtr: e.fromPtr,
      toPtr: e.toPtr,
      direction: e.fromPtr === parsed.raw ? 'outbound' : 'inbound',
      edgeKind: e.edgeKind,
      weight: e.weight,
      validFromMs: e.validFromMs,
      validUntilMs: e.validUntilMs,
      recordedAtMs: e.recordedAtMs,
      governanceVersion: e.governanceVersion,
    }));

    const graphEdges = [];
    if (includeGraphEdges && tableExists(this._graphDb, 'gn') && tableExists(this._graphDb, 'ge')) {
      const nsBySid = new Map();
      if (this._metaDb && tableExists(this._metaDb, 'echo_index_sources')) {
        try {
          for (const s of this._metaDb.prepare('SELECT echo_source_id, namespace FROM echo_index_sources').all()) {
            nsBySid.set(String(s.echo_source_id), String(s.namespace || 'log'));
          }
        } catch { /* ignore */ }
      }

      // Locate matching anchor nodes in gn
      let anchorNodes = [];
      if (parsed.kind === 'summary') {
        const nodeId = `s:${parsed.cmpId}`;
        anchorNodes = sourceId
          ? this._graphDb.prepare('SELECT sid, node_id, kind, session, seq FROM gn WHERE sid = ? AND node_id = ?').all(sourceId, nodeId)
          : this._graphDb.prepare('SELECT sid, node_id, kind, session, seq FROM gn WHERE node_id = ?').all(nodeId);
      } else {
        const rows = sourceId
          ? this._graphDb.prepare('SELECT sid, node_id, kind, session, seq FROM gn WHERE sid = ? AND session = ? AND seq = ?').all(sourceId, parsed.sessionId, parsed.seq)
          : this._graphDb.prepare('SELECT sid, node_id, kind, session, seq FROM gn WHERE session = ? AND seq = ?').all(parsed.sessionId, parsed.seq);
        anchorNodes = rows.filter((r) => (nsBySid.get(String(r.sid)) || 'log') === parsed.namespace);
      }

      const seenEdge = new Set();
      const lookupNodeStmt = this._graphDb.prepare('SELECT sid, node_id, kind, session, seq FROM gn WHERE sid = ? AND node_id = ?');

      for (const anchor of anchorNodes) {
        const aSid = String(anchor.sid);
        const aNid = String(anchor.node_id);
        const aNs = nsBySid.get(aSid) || 'log';
        const aPtr = formatNodePtr(aNs, aNid, anchor.session, anchor.seq);

        // Outbound edges
        const outRows = this._graphDb
          .prepare('SELECT sid, src, dst, kind, weight FROM ge WHERE sid = ? AND src = ? LIMIT ?')
          .all(aSid, aNid, limit);
        for (const e of outRows) {
          const dst = decodeEdgeTarget(aSid, e.dst);
          const dstNode = lookupNodeStmt.get(dst.sid, dst.nodeId);
          if (!dstNode) continue;
          const dstNs = nsBySid.get(dst.sid) || 'log';
          const dstPtr = formatNodePtr(dstNs, dst.nodeId, dstNode.session, dstNode.seq);
          const dedupKey = `out|${aSid}|${aPtr}|${dstPtr}|${e.kind}`;
          if (seenEdge.has(dedupKey)) continue;
          seenEdge.add(dedupKey);
          graphEdges.push({
            sourceId: aSid,
            fromPtr: aPtr,
            toPtr: dstPtr,
            direction: 'outbound',
            kind: String(e.kind),
            weight: Number(e.weight),
            crossPlatform: Boolean(dst.crossPlatform || dst.sid !== aSid),
          });
          if (graphEdges.length >= limit) break;
        }

        // Inbound same-source edges
        if (graphEdges.length < limit) {
          const inRows = this._graphDb
            .prepare('SELECT sid, src, dst, kind, weight FROM ge WHERE sid = ? AND dst = ? LIMIT ?')
            .all(aSid, aNid, limit - graphEdges.length);
          for (const e of inRows) {
            const srcNode = lookupNodeStmt.get(aSid, String(e.src));
            if (!srcNode) continue;
            const srcPtr = formatNodePtr(aNs, String(e.src), srcNode.session, srcNode.seq);
            const dedupKey = `in|${aSid}|${srcPtr}|${aPtr}|${e.kind}`;
            if (seenEdge.has(dedupKey)) continue;
            seenEdge.add(dedupKey);
            graphEdges.push({
              sourceId: aSid,
              fromPtr: srcPtr,
              toPtr: aPtr,
              direction: 'inbound',
              kind: String(e.kind),
              weight: Number(e.weight),
              crossPlatform: false,
            });
            if (graphEdges.length >= limit) break;
          }
        }
      }
    }

    return {
      ok: true,
      ptr: parsed.raw,
      graphReady: true,
      historicalBridges,
      graphEdges,
    };
  }

  // ── Tool 6: echo_stats ─────────────────────────────────────────────────────

  toolStats() {
    let slices = 0;
    let summaries = 0;
    let sourcesCount = 0;
    let sources = [];

    if (this._metaDb) {
      if (tableExists(this._metaDb, 'echo_words')) {
        slices = Number(this._metaDb.prepare('SELECT COUNT(*) AS n FROM echo_words').get()?.n || 0);
      }
      if (tableExists(this._metaDb, 'echo_summaries')) {
        summaries = Number(this._metaDb.prepare('SELECT COUNT(*) AS n FROM echo_summaries').get()?.n || 0);
      }
      if (tableExists(this._metaDb, 'echo_index_sources')) {
        const rows = this._metaDb.prepare(
          'SELECT echo_source_id, namespace, state, words_count, summaries_count, generation FROM echo_index_sources ORDER BY echo_source_id ASC',
        ).all();
        sourcesCount = rows.length;
        // Strictly omit source_path to prevent any host path leakage
        sources = rows.map((r) => ({
          sourceId: String(r.echo_source_id),
          namespace: String(r.namespace),
          state: String(r.state),
          wordsCount: Number(r.words_count || 0),
          summariesCount: Number(r.summaries_count || 0),
          generation: Number(r.generation || 1),
        }));
      }
    }

    let historicalBridgeEdges = 0;
    let graphNodes = 0;
    let graphEdges = 0;

    if (this._graphDb) {
      if (tableExists(this._graphDb, 'historical_bridge')) {
        historicalBridgeEdges = Number(this._graphDb.prepare('SELECT COUNT(*) AS n FROM historical_bridge').get()?.n || 0);
      }
      if (tableExists(this._graphDb, 'gn')) {
        graphNodes = Number(this._graphDb.prepare('SELECT COUNT(*) AS n FROM gn').get()?.n || 0);
      }
      if (tableExists(this._graphDb, 'ge')) {
        graphEdges = Number(this._graphDb.prepare('SELECT COUNT(*) AS n FROM ge').get()?.n || 0);
      }
    }

    return {
      ok: true,
      serverName: SERVER_NAME,
      serverVersion: SERVER_VERSION,
      protocolVersion: PROTOCOL_VERSION,
      readOnly: this.readOnly,
      flags: {
        enableRelational: this.enableRelational,
        enableDerivedClues: this.enableDerivedClues,
      },
      dbReady: Boolean(this._metaDb),
      graphReady: Boolean(this._graphDb),
      counts: {
        slices,
        summaries,
        sources: sourcesCount,
        historicalBridgeEdges,
        graphNodes,
        graphEdges,
      },
      sources,
    };
  }

  // ── Dispatcher ─────────────────────────────────────────────────────────────

  async callTool(name, args) {
    const safeArgs = args && typeof args === 'object' && !Array.isArray(args) ? args : {};
    switch (name) {
      case 'echo_ingest':
        return this.toolIngest(safeArgs);
      case 'echo_search':
        return this.toolSearch(safeArgs);
      case 'echo_open':
        return this.toolOpen(safeArgs);
      case 'echo_bitemporal_resolve':
        return this.toolBitemporalResolve(safeArgs);
      case 'echo_graph_neighbors':
        return this.toolGraphNeighbors(safeArgs);
      case 'echo_stats':
        return this.toolStats();
      default:
        failTool('UNKNOWN_TOOL', `Unknown tool: ${String(name)}`);
    }
  }

  async handleJsonRpc(msg) {
    if (!msg || typeof msg !== 'object' || Array.isArray(msg)) {
      return { jsonrpc: '2.0', id: null, error: { code: -32600, message: 'Invalid Request' } };
    }
    const { id, method, params } = msg;
    const isNotification = id === undefined;

    if (typeof method !== 'string' || method.length === 0) {
      if (isNotification) return null;
      return { jsonrpc: '2.0', id, error: { code: -32600, message: 'Invalid Request: missing method' } };
    }

    if (method === 'initialize') {
      return {
        jsonrpc: '2.0',
        id,
        result: {
          protocolVersion: PROTOCOL_VERSION,
          capabilities: { tools: {} },
          serverInfo: {
            name: SERVER_NAME,
            version: SERVER_VERSION,
          },
        },
      };
    }

    if (method === 'notifications/initialized' || method === 'initialized') {
      return isNotification ? null : { jsonrpc: '2.0', id, result: {} };
    }

    if (method === 'ping') {
      return isNotification ? null : { jsonrpc: '2.0', id, result: {} };
    }

    if (method === 'tools/list') {
      return {
        jsonrpc: '2.0',
        id,
        result: {
          tools: TOOL_DEFINITIONS.map((t) => ({
            name: t.name,
            description: t.description,
            inputSchema: t.inputSchema,
          })),
        },
      };
    }

    if (method === 'tools/call') {
      const toolName = params && typeof params === 'object' ? params.name : null;
      const toolArgs = params && typeof params === 'object' ? params.arguments : {};
      if (typeof toolName !== 'string' || !TOOL_NAME_SET.has(toolName)) {
        return {
          jsonrpc: '2.0',
          id,
          error: { code: -32601, message: `Unknown tool: ${String(toolName)}` },
        };
      }
      try {
        const resultObj = await this.callTool(toolName, toolArgs);
        return {
          jsonrpc: '2.0',
          id,
          result: {
            content: [{ type: 'text', text: JSON.stringify(resultObj, null, 2) }],
          },
        };
      } catch (err) {
        const code = err instanceof StandaloneEchoError ? err.code : 'TOOL_EXECUTION_ERROR';
        const safeMsg = sanitizeErrorMessage(err?.message || err, this._sensitiveRoots);
        const errPayload = {
          ok: false,
          code,
          error: safeMsg,
          ...(err instanceof StandaloneEchoError && err.details ? { details: err.details } : {}),
        };
        return {
          jsonrpc: '2.0',
          id,
          result: {
            isError: true,
            content: [{ type: 'text', text: JSON.stringify(errPayload, null, 2) }],
          },
        };
      }
    }

    if (isNotification) return null;
    return {
      jsonrpc: '2.0',
      id,
      error: { code: -32601, message: `Method not found: ${method}` },
    };
  }
}

// ── Dual-Framing Stdio Codec (Content-Length + NDJSON) ───────────────────────

export function encodeRpcFrame(payload, framing = 'ndjson') {
  const json = JSON.stringify(payload);
  if (framing === 'content-length') {
    const bodyBuf = Buffer.from(json, 'utf8');
    const headerBuf = Buffer.from(`Content-Length: ${bodyBuf.length}\r\n\r\n`, 'utf8');
    return Buffer.concat([headerBuf, bodyBuf]);
  }
  return Buffer.from(`${json}\n`, 'utf8');
}

/**
 * Stateful byte-level parser that seamlessly accepts BOTH:
 *   - LSP / MCP `Content-Length: N\r\n\r\n<N UTF-8 bytes>` frames
 *   - Line-delimited NDJSON (`{...}\n`) frames
 */
export class DualFramingParser {
  constructor() {
    this._buf = Buffer.alloc(0);
  }

  push(chunk) {
    const incoming = Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk), 'utf8');
    this._buf = this._buf.length === 0 ? incoming : Buffer.concat([this._buf, incoming]);
    const frames = [];

    while (this._buf.length > 0) {
      // Skip leading blank CR/LF bytes between frames
      let start = 0;
      while (start < this._buf.length && (this._buf[start] === 0x0d || this._buf[start] === 0x0a)) {
        start += 1;
      }
      if (start > 0) this._buf = this._buf.subarray(start);
      if (this._buf.length === 0) break;

      const firstByte = this._buf[0];

      // 1) JSON object/array start -> NDJSON line-delimited framing
      if (firstByte === 0x7b /* '{' */ || firstByte === 0x5b /* '[' */) {
        const nlIdx = this._buf.indexOf(0x0a);
        if (nlIdx < 0) {
          if (this._buf.length > MAX_FRAME_BYTES) {
            this._buf = Buffer.alloc(0);
            frames.push({ framing: 'ndjson', error: 'Frame exceeds max size limit' });
          }
          break;
        }
        const lineBuf = this._buf.subarray(0, nlIdx);
        this._buf = this._buf.subarray(nlIdx + 1);
        const text = lineBuf.toString('utf8').trim();
        if (!text) continue;
        frames.push({ framing: 'ndjson', raw: text });
        continue;
      }

      // 2) Check for Content-Length header framing (case-insensitive)
      const probe = this._buf.subarray(0, Math.min(this._buf.length, 64)).toString('ascii');
      if (/^content-length\s*:/i.test(probe) || /^content-type\s*:/i.test(probe)) {
        let headerSepIdx = this._buf.indexOf('\r\n\r\n');
        let sepLen = 4;
        if (headerSepIdx < 0) {
          headerSepIdx = this._buf.indexOf('\n\n');
          sepLen = 2;
        }
        if (headerSepIdx < 0) {
          if (this._buf.length > 8192) {
            this._buf = Buffer.alloc(0);
            frames.push({ framing: 'content-length', error: 'Malformed or oversized header block' });
          }
          break;
        }
        const headerText = this._buf.subarray(0, headerSepIdx).toString('ascii');
        const match = /content-length\s*:\s*(\d+)/i.exec(headerText);
        if (!match) {
          this._buf = this._buf.subarray(headerSepIdx + sepLen);
          frames.push({ framing: 'content-length', error: 'Missing Content-Length header' });
          continue;
        }
        const contentLength = Number(match[1]);
        if (!Number.isSafeInteger(contentLength) || contentLength < 0 || contentLength > MAX_FRAME_BYTES) {
          this._buf = Buffer.alloc(0);
          frames.push({ framing: 'content-length', error: 'Invalid Content-Length value' });
          continue;
        }
        const bodyStart = headerSepIdx + sepLen;
        const frameEnd = bodyStart + contentLength;
        if (this._buf.length < frameEnd) {
          // Wait for remaining bytes
          break;
        }
        const bodyText = this._buf.subarray(bodyStart, frameEnd).toString('utf8');
        this._buf = this._buf.subarray(frameEnd);
        frames.push({ framing: 'content-length', raw: bodyText });
        continue;
      }

      // 3) Could be a partial prefix of "Content-Length:" before colon arrived
      if (this._buf.length < 16 && 'content-length:'.startsWith(probe.toLowerCase())) {
        break;
      }

      // 4) Otherwise treat as a malformed NDJSON line up to '\n'
      const nlIdx = this._buf.indexOf(0x0a);
      if (nlIdx < 0) {
        if (this._buf.length > MAX_FRAME_BYTES) {
          this._buf = Buffer.alloc(0);
          frames.push({ framing: 'ndjson', error: 'Frame exceeds max size limit' });
        }
        break;
      }
      const badLine = this._buf.subarray(0, nlIdx).toString('utf8').trim();
      this._buf = this._buf.subarray(nlIdx + 1);
      if (badLine) frames.push({ framing: 'ndjson', raw: badLine });
    }

    return frames;
  }
}

// ── Server Factory & Stdio Runner ────────────────────────────────────────────

export function createStandaloneEchoMcpServer(options = {}) {
  const input = options.input || process.stdin;
  const output = options.output || process.stdout;
  const stderr = options.stderr || process.stderr;
  const log = (msg) => {
    try { stderr.write(`[${SERVER_NAME}] ${msg}\n`); } catch { /* ignore */ }
  };

  const engine = new EchoStandaloneEngine({
    dataDir: options.dataDir,
    readOnly: options.readOnly === true,
    enableRelational: options.enableRelational === true,
    enableDerivedClues: options.enableDerivedClues === true,
    logger: log,
  });

  const parser = new DualFramingParser();
  let queue = Promise.resolve();
  let stopped = false;

  const writeResponse = (obj, framing) => {
    if (stopped || !obj) return;
    output.write(encodeRpcFrame(obj, framing));
  };

  const processFrame = async (frame) => {
    if (stopped) return;
    if (frame.error) {
      writeResponse(
        { jsonrpc: '2.0', id: null, error: { code: -32700, message: frame.error } },
        frame.framing,
      );
      return;
    }
    let msg;
    try {
      msg = JSON.parse(frame.raw);
    } catch {
      writeResponse(
        { jsonrpc: '2.0', id: null, error: { code: -32700, message: 'Parse error: invalid JSON' } },
        frame.framing,
      );
      return;
    }
    try {
      const response = await engine.handleJsonRpc(msg);
      if (response) writeResponse(response, frame.framing);
    } catch (err) {
      log(`unhandled rpc error: ${sanitizeErrorMessage(err?.message || err, engine._sensitiveRoots)}`);
      if (msg && msg.id !== undefined) {
        writeResponse(
          {
            jsonrpc: '2.0',
            id: msg.id,
            error: {
              code: -32603,
              message: sanitizeErrorMessage(err?.message || err, engine._sensitiveRoots),
            },
          },
          frame.framing,
        );
      }
    }
  };

  const onData = (chunk) => {
    const frames = parser.push(chunk);
    for (const frame of frames) {
      queue = queue.then(() => processFrame(frame));
    }
  };

  const close = async () => {
    if (stopped) return;
    stopped = true;
    input.off('data', onData);
    try { await queue; } catch { /* ignore */ }
    engine.close();
  };

  const start = () => {
    input.on('data', onData);
    input.once('end', () => {
      close().finally(() => {
        if (options.exitOnEnd !== false) process.exit(0);
      });
    });
    input.once('error', (err) => {
      log(`stdin error: ${sanitizeErrorMessage(err?.message || err, engine._sensitiveRoots)}`);
    });
    if (typeof input.resume === 'function') input.resume();
    log(
      `ready (v${SERVER_VERSION}, protocol=${PROTOCOL_VERSION}, tools=${TOOL_DEFINITIONS.length}, readOnly=${engine.readOnly}, relational=${engine.enableRelational}, derivedClues=${engine.enableDerivedClues})`,
    );
  };

  return {
    engine,
    start,
    close,
    handleJsonRpc: (msg) => engine.handleJsonRpc(msg),
  };
}
