/**
 * 零外部依赖的 node:sqlite 封装（自带 WAL、busy_timeout 与只读保护）。
 */

import fs from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';

export function openSqlite(dbPath, { mode = 'readwrite', busyTimeoutMs = 15000 } = {}) {
  const readOnly = mode === 'readonly';
  if (!readOnly) {
    const dir = path.dirname(path.resolve(dbPath));
    fs.mkdirSync(dir, { recursive: true });
  }
  const db = new DatabaseSync(dbPath, { readOnly });
  try {
    db.exec(`PRAGMA busy_timeout = ${Math.max(1000, Math.floor(Number(busyTimeoutMs) || 15000))}`);
    if (!readOnly) {
      db.exec('PRAGMA journal_mode = WAL');
      db.exec('PRAGMA synchronous = NORMAL');
    }
  } catch { /* 只读库或瞬态锁忽略 pragma 异常 */ }
  return db;
}
