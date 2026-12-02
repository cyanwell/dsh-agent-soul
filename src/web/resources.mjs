// 资源占用（只读，2026-12-02）—— GET /api/resources
// ============================================================================
// 只读文件大小、Node 进程内存、常驻向量矩阵与 Rust 原生内核内存，不读任何用户内容。
// 所有路径均通过 redactHome 脱敏（~ 替换用户主目录），且跟随 core 实际配置路径。
import fs from 'node:fs';
import path from 'node:path';
import { vectorCacheStats } from '../db/echo-vector-cache.mjs';
import { redactHome } from '../util/redact-home.mjs';
import { resolvePath } from '../config.mjs';

const MB = (b) => Math.round((b / 1048576) * 10) / 10;

function fileSize(p) { try { return fs.statSync(p).size; } catch { return null; } }

/** 目录总大小；文件数到 maxFiles 就停（会话特别多时不卡住请求），并如实标记「没扫完」。 */
export function dirSize(dir, maxFiles = 20000) {
  let bytes = 0, files = 0, truncated = false;
  const stack = [dir];
  while (stack.length) {
    const d = stack.pop();
    let ents = [];
    try { ents = fs.readdirSync(d, { withFileTypes: true }); } catch { continue; }
    for (const e of ents) {
      const p = path.join(d, e.name);
      if (e.isDirectory()) { stack.push(p); continue; }
      if (files >= maxFiles) { truncated = true; break; }
      const s = fileSize(p);
      if (s != null) { bytes += s; files += 1; }
    }
    if (truncated) break;
  }
  return { exists: fs.existsSync(dir), bytes, mb: MB(bytes), files, truncated };
}

const DIR_TTL_MS = 60000;
const dirCache = new Map();   // dir → { at, value }
export function dirSizeCached(dir, { now = Date.now(), ttlMs = DIR_TTL_MS } = {}) {
  const hit = dirCache.get(dir);
  if (hit && now - hit.at < ttlMs) return { ...hit.value, cachedAt: new Date(hit.at).toISOString() };
  const value = dirSize(dir);
  dirCache.set(dir, { at: now, value });
  if (dirCache.size > 16) dirCache.delete(dirCache.keys().next().value);
  return value;
}

function readKernelView(kernel) {
  if (!kernel) {
    return { available: false, ready: false, pid: null, rssMB: null, built: false, sessions: 0, rows: 0, binPath: null };
  }
  let st = null;
  try { st = typeof kernel.status === 'function' ? kernel.status() : kernel; } catch { st = null; }
  if (!st || typeof st !== 'object') {
    return { available: false, ready: false, pid: null, rssMB: null, built: false, sessions: 0, rows: 0, binPath: null };
  }
  const rssRaw = typeof st.rssMB === 'number' ? st.rssMB : (typeof st.rssMb === 'number' ? st.rssMb : null);
  const rssMB = rssRaw != null && Number.isFinite(rssRaw) && (st.ready || rssRaw > 0)
    ? Math.round(rssRaw * 10) / 10
    : null;
  return {
    available: Boolean(st.available),
    ready: Boolean(st.ready),
    pid: st.pid ? Number(st.pid) : null,
    rssMB,
    built: Boolean(st.built),
    building: Boolean(st.building),
    sessions: Number(st.sessions || 0),
    rows: Number(st.rows || 0),
    binPath: st.binPath ? redactHome(st.binPath) : null,
  };
}

/**
 * 采集运行资源视图（同步只读；Lead 可直接挂到 GET /api/resources）。
 * @param {{ config: object, dbPath: string, kernel?: object|null, env?: object }} o
 */
export function resourceView({ config, dbPath, kernel = null, env = process.env }) {
  const mem = process.memoryUsage();
  const cached = vectorCacheStats();
  const dataDir = config && config.dataDir ? resolvePath(String(config.dataDir)) : '';
  const dbBytes = fileSize(dbPath);
  const walBytes = fileSize(dbPath + '-wal');
  const echo = (config && config.echoLive) || {};
  const abs = (p) => resolvePath(String(p));
  const echoDb = echo.dbPath ? abs(echo.dbPath) : dbPath;
  const libDir = path.dirname(echoDb);
  const graph = env.SOUL_ECHO_GRAPH
    ? abs(env.SOUL_ECHO_GRAPH)
    : (echo.graphPath ? abs(echo.graphPath) : path.join(path.dirname(dbPath), 'echo-graph.db'));
  const graphBytes = fileSize(graph);
  const kernelInfo = readKernelView(kernel);
  const sessionsDir = dataDir ? path.join(dataDir, 'sessions') : '';
  const vectorSnapDir = path.join(libDir, 'vector-cache');

  return {
    ok: true,
    process: {
      rssMB: MB(mem.rss),
      heapUsedMB: MB(mem.heapUsed),
      heapTotalMB: MB(mem.heapTotal),
      externalMB: MB(mem.external),
    },
    kernel: kernelInfo,
    vectorCache: {
      residentMB: cached.reduce((a, c) => a + (c.approxMB || 0), 0),
      matrices: cached.map((c) => ({ key: c.key.split('|')[0] === 'w' ? 'window' : 'word', rows: c.rows, approxMB: c.approxMB })),
      knobs: ['AGENT_SOUL_ECHO_VECTOR_CACHE=off', 'AGENT_SOUL_ECHO_VECTOR_SNAPSHOT=off'],
    },
    disk: {
      dataDir: { path: redactHome(dataDir), ...(dataDir ? dirSizeCached(dataDir) : { exists: false, bytes: 0, mb: 0, files: 0, truncated: false }) },
      metaDb: { path: redactHome(dbPath), mb: dbBytes == null ? null : MB(dbBytes), walMB: walBytes == null ? null : MB(walBytes) },
      graphDb: { path: redactHome(graph), mb: graphBytes == null ? null : MB(graphBytes) },
      vectorSnapshot: { path: redactHome(vectorSnapDir), ...dirSizeCached(vectorSnapDir) },
      sessions: { path: redactHome(sessionsDir), ...(sessionsDir ? dirSizeCached(sessionsDir) : { exists: false, bytes: 0, mb: 0, files: 0, truncated: false }) },
    },
    doc: 'README.md「资源占用」一节（随安装包分发）',
  };
}
