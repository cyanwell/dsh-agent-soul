// 资源占用（只读，2026-12-02）—— GET /api/resources
// ============================================================================
// ★ 为什么要有：作者的数据量（主库 12 GB、向量常驻约 520 MB、快照约 530 MB）写在 README 里，
//   但一个新用户装上之后，**自己这台机器**用了多少，没有任何地方能看到。
//   这里只读文件大小与进程内存，不读任何内容。估算公式与可调开关见 README「资源占用」一节。
// ★ 2026-12-02 复核修：
//   · 向量快照的位置与 echo-vector-snapshot.mjs 一致：meta.sqlite 同级的 vector-cache/
//     （以前写成 <dataDir>/vector-cache —— 记忆库不在 dataDir 时永远显示 0）；
//   · 去掉上一版加的常驻上限（AGENT_SOUL_ECHO_VECTOR_CACHE_MAX_MB）：超限时每次查询仍要临时建整张矩阵，
//     峰值内存一点没少，还多了每次一条 COUNT(*) —— 名不副实，撤掉；
//   · 这个口不要 token：路径里的用户目录换成 ~；目录遍历结果缓存 60 秒（会话目录可能有上万个文件）。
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

export function resourceView({ config, dbPath, env = process.env }) {
  const mem = process.memoryUsage();
  const cached = vectorCacheStats();
  const dataDir = config.dataDir;
  const dbBytes = fileSize(dbPath);
  const walBytes = fileSize(dbPath + '-wal');
  // ★ 第二轮复核修：图库与向量快照的位置跟 core 实际用的一致 —— 配了 echoLive.graphPath / SOUL_ECHO_GRAPH /
  //   echoLive.dbPath 时，以前这里照样按主库目录推算，看到的是 0 或 null。
  const echo = (config && config.echoLive) || {};
  const abs = (p) => resolvePath(String(p));   // 相对路径按安装根解析，与 core 一致
  const echoDb = echo.dbPath ? abs(echo.dbPath) : dbPath;
  const libDir = path.dirname(echoDb);
  const graph = env.SOUL_ECHO_GRAPH ? abs(env.SOUL_ECHO_GRAPH) : (echo.graphPath ? abs(echo.graphPath) : path.join(path.dirname(dbPath), 'echo-graph.db'));
  const graphBytes = fileSize(graph);
  return {
    ok: true,
    process: { rssMB: MB(mem.rss), heapUsedMB: MB(mem.heapUsed), externalMB: MB(mem.external) },
    vectorCache: {
      residentMB: cached.reduce((a, c) => a + (c.approxMB || 0), 0),
      matrices: cached.map((c) => ({ key: c.key.split('|')[0] === 'w' ? 'window' : 'word', rows: c.rows, approxMB: c.approxMB })),
      knobs: ['AGENT_SOUL_ECHO_VECTOR_CACHE=off', 'AGENT_SOUL_ECHO_VECTOR_SNAPSHOT=off'],
    },
    disk: {
      metaDb: { path: redactHome(dbPath), mb: dbBytes == null ? null : MB(dbBytes), walMB: walBytes == null ? null : MB(walBytes) },
      graphDb: { path: redactHome(graph), mb: graphBytes == null ? null : MB(graphBytes) },
      vectorSnapshot: { path: redactHome(path.join(libDir, 'vector-cache')), ...dirSizeCached(path.join(libDir, 'vector-cache')) },
      sessions: { path: redactHome(path.join(dataDir, 'sessions')), ...dirSizeCached(path.join(dataDir, 'sessions')) },
    },
    doc: 'README.md「资源占用」一节（随安装包分发）',
  };
}
