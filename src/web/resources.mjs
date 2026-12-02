// 资源占用（只读，2026-12-02）—— GET /api/resources
// ============================================================================
// ★ 为什么要有：作者的数据量（主库 12 GB、向量常驻约 520 MB、快照约 530 MB）写在 README 里，
//   但一个新用户装上之后，**自己这台机器**用了多少，没有任何地方能看到。
//   这里只读文件大小与进程内存，不读任何内容。估算公式与可调开关见 README「资源占用」一节。
import fs from 'node:fs';
import path from 'node:path';
import { vectorCacheStats, vectorCacheCapInfo } from '../db/echo-vector-cache.mjs';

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

export function resourceView({ config, dbPath }) {
  const mem = process.memoryUsage();
  const cached = vectorCacheStats();
  const dataDir = config.dataDir;
  const dbBytes = fileSize(dbPath);
  const walBytes = fileSize(dbPath + '-wal');
  const graph = path.join(path.dirname(dbPath), 'echo-graph.db');
  return {
    ok: true,
    process: { rssMB: MB(mem.rss), heapUsedMB: MB(mem.heapUsed), externalMB: MB(mem.external) },
    vectorCache: {
      residentMB: cached.reduce((a, c) => a + (c.approxMB || 0), 0),
      matrices: cached.map((c) => ({ key: c.key.split('|')[0] === 'w' ? 'window' : 'word', rows: c.rows, approxMB: c.approxMB })),
      ...vectorCacheCapInfo(),
      knobs: ['AGENT_SOUL_ECHO_VECTOR_CACHE_MAX_MB', 'AGENT_SOUL_ECHO_VECTOR_CACHE=off', 'AGENT_SOUL_ECHO_VECTOR_SNAPSHOT=off'],
    },
    disk: {
      metaDb: { path: dbPath, mb: dbBytes == null ? null : MB(dbBytes), walMB: walBytes == null ? null : MB(walBytes) },
      graphDb: { path: graph, mb: fileSize(graph) == null ? null : MB(fileSize(graph)) },
      vectorSnapshot: dirSize(path.join(dataDir, 'vector-cache')),
      sessions: dirSize(path.join(dataDir, 'sessions')),
    },
    doc: 'README.md「资源占用」一节（随安装包分发）',
  };
}
