import fs from 'node:fs';
import path from 'node:path';
import { appRoot } from '../config.mjs';

const DEFAULT_META_DB = 'meta.sqlite';

/** Resolve the one metadata database path shared by core, MCP, and status reads. */
export function resolveMetaDbPath(cfg) {
  const override = String(process.env.AGENT_SOUL_META_DB || '').trim();
  if (override) return path.resolve(override);

  const c = cfg || {};
  const memory = c.memory || {};
  const file = memory.indexFile || DEFAULT_META_DB;
  if (memory.libraryDir) return path.join(memory.libraryDir, file);

  const soulRoot = c.soul && c.soul.root || '';
  const soulLibraryFile = path.join(soulRoot, '00-记忆库', file);
  if (soulRoot && fs.existsSync(soulLibraryFile)) return soulLibraryFile;

  return path.join(c.dataDir || path.join(appRoot(), 'data'), file);
}

export function indexDbPath(cfg) {
  return resolveMetaDbPath(cfg);
}

export function resolveEchoDb(config, dataDir) {
  const c = Object.assign({}, config || {}, { dataDir: (config && config.dataDir) || dataDir });
  const override = String(process.env.AGENT_SOUL_META_DB || '').trim();
  const libraryDir = c.memory && c.memory.libraryDir;
  const soulRoot = c.soul && c.soul.root;
  const soulLibraryFile = path.join(soulRoot || '', '00-记忆库', (c.memory && c.memory.indexFile) || DEFAULT_META_DB);
  if (!override && !libraryDir && !c.dataDir && !(soulRoot && fs.existsSync(soulLibraryFile))) return null;
  return resolveMetaDbPath(c);
}
