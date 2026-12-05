// Append-only event ledger & atomic serialized state store + private run sidecar artifacts.
// Single writer, atomic tmp+rename with .bak fallback, zero writes to user business cwd.
import { appendFile, copyFile, mkdir, readFile, rename, writeFile } from 'node:fs/promises';
import path, { join } from 'node:path';

const MAX_SEEN_KEYS = 5000;

function sanitizeSegment(seg, fallback = 'default') {
  const s = String(seg || '').trim().replace(/[^a-zA-Z0-9._-]/g, '_');
  return s && s !== '.' && s !== '..' ? s : fallback;
}

export function createStore(dataDir) {
  const dir = String(dataDir || join(process.cwd(), 'data', 'agent-committee'));
  const eventsPath = join(dir, 'events.jsonl');
  const statePath = join(dir, 'state.json');
  const backupStatePath = join(dir, 'state.json.bak');
  const logPath = join(dir, 'committee.log');
  const runsRoot = join(dir, 'runs');
  const seen = new Set();
  let ledgerSeq = 0;
  let hydrated = false;
  let hydratePromise = null;
  let writeTail = Promise.resolve();

  async function ensure() {
    await mkdir(dir, { recursive: true });
  }

  async function hydrateSeen() {
    if (hydrated) return;
    if (hydratePromise) return hydratePromise;
    hydratePromise = (async () => {
      try {
        const raw = await readFile(eventsPath, 'utf8');
        const lines = raw.trim().split('\n').filter(Boolean);
        ledgerSeq = lines.length;
        const slice = lines.length > MAX_SEEN_KEYS ? lines.slice(-MAX_SEEN_KEYS) : lines;
        for (const line of slice) {
          try {
            const env = JSON.parse(line);
            if (env && env.dedup_key) seen.add(String(env.dedup_key));
          } catch { /* ignore malformed historical line */ }
        }
      } catch { /* events file does not exist yet */ }
      hydrated = true;
    })();
    return hydratePromise;
  }

  function rememberKey(key) {
    seen.add(key);
    if (seen.size > MAX_SEEN_KEYS) {
      const oldest = seen.values().next().value;
      if (oldest !== undefined) seen.delete(oldest);
    }
  }

  async function appendEvent(env) {
    await hydrateSeen();
    if (seen.has(env.dedup_key)) return false;
    rememberKey(env.dedup_key);
    await ensure();
    ledgerSeq += 1;
    const stamped = { ...env, ledger_seq: ledgerSeq };
    await appendFile(eventsPath, JSON.stringify(stamped) + '\n', 'utf8');
    return true;
  }

  async function log(line) {
    try {
      await ensure();
      await appendFile(logPath, new Date().toISOString() + ' ' + String(line) + '\n', 'utf8');
    } catch { /* log must never break the flow */ }
  }

  function saveState(state) {
    const payload = (state && typeof state === 'object')
      ? { ...state, sourceSeq: ledgerSeq }
      : state;
    const snapshot = JSON.stringify(payload, null, 2);
    const job = writeTail.then(async () => {
      await ensure();
      const tmpPath = `${statePath}.tmp-${process.pid}-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
      await writeFile(tmpPath, snapshot, 'utf8');
      try {
        await copyFile(statePath, backupStatePath);
      } catch { /* primary state may not exist yet */ }
      await rename(tmpPath, statePath);
    });
    writeTail = job.catch(() => {});
    return job;
  }

  async function loadState() {
    for (const p of [statePath, backupStatePath]) {
      try {
        const parsed = JSON.parse(await readFile(p, 'utf8'));
        if (parsed && typeof parsed === 'object') return parsed;
      } catch { /* fall through to backup or null */ }
    }
    return null;
  }

  function resolveRunPath(committeeId, relPath) {
    const safeCid = sanitizeSegment(committeeId, 'unknown');
    const normRel = path.posix.normalize(String(relPath || '').replace(/\\/g, '/')).replace(/^\/+/, '');
    if (!normRel || normRel === '.' || normRel.startsWith('..') || normRel.includes('/../')) {
      throw new Error('illegal run artifact path: ' + String(relPath));
    }
    const base = path.resolve(runsRoot, safeCid);
    const full = path.resolve(base, normRel);
    if (!full.startsWith(base + path.sep) && full !== base) {
      throw new Error('run artifact path escapes sandbox: ' + String(relPath));
    }
    return full;
  }

  async function writeRunArtifact(committeeId, relPath, content) {
    const full = resolveRunPath(committeeId, relPath);
    await mkdir(path.dirname(full), { recursive: true });
    const text = typeof content === 'string' ? content : JSON.stringify(content, null, 2);
    const tmpPath = `${full}.tmp-${process.pid}-${Date.now()}`;
    await writeFile(tmpPath, text, 'utf8');
    await rename(tmpPath, full);
    return full;
  }

  async function readRunArtifact(committeeId, relPath) {
    try {
      const full = resolveRunPath(committeeId, relPath);
      return await readFile(full, 'utf8');
    } catch {
      return null;
    }
  }

  function getLedgerSeq() {
    return ledgerSeq;
  }

  return {
    dir,
    eventsPath,
    statePath,
    backupStatePath,
    logPath,
    runsRoot,
    appendEvent,
    log,
    saveState,
    loadState,
    resolveRunPath,
    writeRunArtifact,
    readRunArtifact,
    getLedgerSeq,
  };
}
