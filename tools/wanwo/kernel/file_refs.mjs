#!/usr/bin/env node
/**
 * kernel/file_refs.mjs — Zero-dependency Execution-Line File Reference Index
 *
 * Pure Node 22 built-ins (`node:fs`, `node:path`, `node:crypto`) with atomic
 * JSON persistence so it emits zero ExperimentalWarning and works identically
 * across Node 22+ and MCP stdio transports.
 *
 * Guarantees:
 * - Explicit `current` finalized-version flag never auto-replaced on loss/change
 * - Unauthorized objects/roots return uniform `not found` (no existence leak)
 * - Views never leak absolute filesystem paths or root base paths
 * - `organize` defaults to dry-run (max 25 entries, exit code 3 on partial reject)
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { randomUUID } from 'node:crypto';
import { fileURLToPath } from 'node:url';

const ID_RE = /^[a-zA-Z0-9][a-zA-Z0-9_.-]{0,79}$/;
const RESERVED_RE = /^(?:CON|PRN|AUX|NUL|COM[1-9¹²³]|LPT[1-9¹²³])(?:\.|$)/i;
const VALID_KINDS = new Set(['project', 'line', 'task']);

const idok = (x) => typeof x === 'string' && ID_RE.test(x);
const valid = (x, msg = 'invalid reference') => {
  if (!idok(x)) throw new Error(msg);
  return x;
};
const harmlessDisplay = (x) =>
  typeof x === 'string' && x.trim().length > 0 && x.length <= 150 && !/[\\/\x00-\x1f]/.test(x);
const notFound = () => {
  throw new Error('not found');
};
const ensure = (ok, msg) => {
  if (!ok) throw new Error(msg);
};
const idOf = (stat) => (stat.ino > 0n ? `${stat.dev}:${stat.ino}` : null);
const stampOf = (stat) => `${stat.size}:${stat.mtimeNs}`;
const inside = (base, candidate) => {
  const r = path.relative(base, candidate);
  return r !== '' && !path.isAbsolute(r) && r !== '..' && !r.startsWith(`..${path.sep}`);
};
const objKey = (n) => `${n.projectId}\0${n.kind}\0${n.objectId}`;
const linkKey = (fileId, n) => `${fileId}\0${objKey(n)}`;

function pieces(rel) {
  if (typeof rel !== 'string' || rel.length > 300 || path.isAbsolute(rel)) {
    throw new Error('invalid relative file');
  }
  const parts = rel.split(/[\\/]/);
  if (
    parts.some(
      (p) =>
        !p ||
        p === '.' ||
        p === '..' ||
        /[\x00-\x1f:<>|?*"\\]/.test(p) ||
        /[. ]$/.test(p) ||
        RESERVED_RE.test(p)
    )
  ) {
    throw new Error('invalid relative file');
  }
  return parts;
}

function inspectFile(root, rel) {
  try {
    const baseReal = fs.realpathSync.native(root.base);
    const bs = fs.statSync(baseReal, { bigint: true });
    if (!bs.isDirectory() || idOf(bs) !== root.sig || path.relative(root.base, baseReal) !== '') {
      return null;
    }
    let cur = baseReal;
    for (const part of pieces(rel)) {
      cur = path.join(cur, part);
      const ls = fs.lstatSync(cur, { bigint: true });
      if (ls.isSymbolicLink()) return null;
    }
    const real = fs.realpathSync.native(cur);
    if (!inside(baseReal, real)) return null;
    const s = fs.statSync(real, { bigint: true });
    const identity = idOf(s);
    if (!s.isFile() || !identity) return null;
    return { rel: path.relative(baseReal, real), identity, stamp: stampOf(s) };
  } catch (e) {
    if (e && e.message === 'invalid relative file') throw e;
    return null;
  }
}

function emptyStore() {
  return {
    schema: 'file-refs/1',
    objects: {}, // objKey -> { projectId, kind, objectId, grants: { role: bool } }
    roots: {},   // rootId -> { id, projectId, base, sig, active, grants: { role: bool } }
    groups: {},  // groupId -> { id, projectId, topic, currentFile, anchorKind, anchorId }
    files: {},   // fileId -> { id, groupId, rootId, label, version, rel, identity, stamp }
    links: {},   // linkKey -> { fileId, projectId, kind, objectId }
  };
}

function loadStore(dbPath, readOnly) {
  if (fs.existsSync(dbPath)) {
    const raw = JSON.parse(fs.readFileSync(dbPath, 'utf8'));
    if (raw && raw.schema === 'file-refs/1') return raw;
    throw new Error('invalid store schema');
  }
  if (readOnly) return emptyStore();
  return emptyStore();
}

function saveStore(dbPath, store) {
  const dir = path.dirname(path.resolve(dbPath));
  fs.mkdirSync(dir, { recursive: true });
  const tmp = path.join(dir, `.${path.basename(dbPath)}.${process.pid}.${randomUUID()}.tmp`);
  fs.writeFileSync(tmp, JSON.stringify(store, null, 2), 'utf8');
  fs.renameSync(tmp, dbPath);
}

export function openFileRefs(dbPath, { readOnly = false } = {}) {
  let store = loadStore(dbPath, readOnly);
  const persist = () => {
    if (readOnly) throw new Error('read-only store');
    saveStore(dbPath, store);
  };

  function checkObj(actor, n, write = false) {
    const o = store.objects[objKey(n)];
    if (!o || !Object.hasOwn(o.grants, actor) || (write && o.grants[actor] !== true)) notFound();
    return o;
  }

  function checkRoot(actor, rootId, write = false) {
    const r = store.roots[rootId];
    if (!r || !r.active || !Object.hasOwn(r.grants, actor) || (write && r.grants[actor] !== true)) {
      notFound();
    }
    return r;
  }

  function canRoot(actor, rootId) {
    const r = store.roots[rootId];
    return Boolean(r && r.active && Object.hasOwn(r.grants, actor));
  }

  function canLink(actor, fileId) {
    return Object.values(store.links).some((l) => {
      if (l.fileId !== fileId) return false;
      const o = store.objects[objKey(l)];
      return Boolean(o && Object.hasOwn(o.grants, actor));
    });
  }

  function getFile(fileId) {
    const f = store.files[fileId];
    if (!f) notFound();
    const g = store.groups[f.groupId];
    if (!g) notFound();
    return { f, g };
  }

  function statusOf(f, root) {
    const s = inspectFile(root, f.rel);
    if (!s || s.identity !== f.identity) return 'needs_relink';
    return f.stamp === s.stamp ? 'available' : 'changed';
  }

  function addObject(actor, n, grants) {
    if (actor !== 'policy-admin') notFound();
    ensure(VALID_KINDS.has(n.kind), 'invalid object kind');
    const p = valid(n.projectId);
    const id = valid(n.objectId);
    const cleanGrants = {};
    for (const [role, w] of Object.entries(grants || {})) {
      cleanGrants[valid(role)] = Boolean(w);
    }
    store.objects[objKey({ projectId: p, kind: n.kind, objectId: id })] = {
      projectId: p,
      kind: n.kind,
      objectId: id,
      grants: cleanGrants,
    };
    persist();
  }

  function allowRoot(actor, { id, projectId, base, grants }) {
    if (actor !== 'policy-admin') notFound();
    ensure(path.isAbsolute(base), 'allowed root requires an absolute directory');
    const real = fs.realpathSync.native(base);
    const st = fs.statSync(real, { bigint: true });
    const sig = idOf(st);
    ensure(st.isDirectory() && sig, 'stable root identity unavailable');
    for (const known of Object.values(store.roots)) {
      ensure(
        path.relative(known.base, real) !== '' && !inside(known.base, real) && !inside(real, known.base),
        'overlapping approved root'
      );
    }
    const cleanGrants = {};
    for (const [role, w] of Object.entries(grants || {})) {
      cleanGrants[valid(role)] = Boolean(w);
    }
    const rid = valid(id);
    store.roots[rid] = {
      id: rid,
      projectId: valid(projectId),
      base: real,
      sig,
      active: true,
      grants: cleanGrants,
    };
    persist();
  }

  function createGroup(actor, n, { topic }) {
    checkObj(actor, n, true);
    ensure(harmlessDisplay(topic), 'invalid topic');
    const groupId = randomUUID();
    store.groups[groupId] = {
      id: groupId,
      projectId: n.projectId,
      topic: topic.trim(),
      currentFile: null,
      anchorKind: n.kind,
      anchorId: n.objectId,
    };
    persist();
    return { groupId };
  }

  function planRegister(actor, n, { groupId, rootId, rel, label, version }) {
    checkObj(actor, n, true);
    const root = checkRoot(actor, rootId, true);
    const g = store.groups[groupId];
    if (!g || root.projectId !== n.projectId || g.projectId !== n.projectId) notFound();
    checkObj(actor, { projectId: g.projectId, kind: g.anchorKind, objectId: g.anchorId }, true);
    ensure(harmlessDisplay(label), 'invalid label');
    valid(version, 'invalid version');
    pieces(rel);
    const sample = inspectFile(root, rel);
    if (!sample) notFound();

    const existingVer = Object.values(store.files).find(
      (x) => x.groupId === groupId && x.version === version
    );
    if (existingVer) {
      if (
        existingVer.rootId === rootId &&
        existingVer.rel === sample.rel &&
        existingVer.identity === sample.identity &&
        existingVer.stamp === sample.stamp &&
        existingVer.label === label.trim() &&
        Boolean(store.links[linkKey(existingVer.id, n)])
      ) {
        return { existing: existingVer.id };
      }
      throw new Error('version conflict');
    }

    const dupRef = Object.values(store.files).find(
      (x) => x.rootId === rootId && (x.identity === sample.identity || x.rel === sample.rel)
    );
    if (dupRef) throw new Error('reference conflict');
    return { sample };
  }

  function register(actor, n, args) {
    const plan = planRegister(actor, n, args);
    if (plan.existing) return { fileId: plan.existing, changed: false };
    const fileId = randomUUID();
    store.files[fileId] = {
      id: fileId,
      groupId: args.groupId,
      rootId: args.rootId,
      label: args.label.trim(),
      version: args.version,
      rel: plan.sample.rel,
      identity: plan.sample.identity,
      stamp: plan.sample.stamp,
    };
    store.links[linkKey(fileId, n)] = {
      fileId,
      projectId: n.projectId,
      kind: n.kind,
      objectId: n.objectId,
    };
    persist();
    return { fileId, changed: true };
  }

  function link(actor, n, fileId) {
    checkObj(actor, n, true);
    const { f, g } = getFile(fileId);
    checkRoot(actor, f.rootId, true);
    if (g.projectId !== n.projectId || !canLink(actor, fileId)) notFound();
    store.links[linkKey(fileId, n)] = {
      fileId,
      projectId: n.projectId,
      kind: n.kind,
      objectId: n.objectId,
    };
    persist();
    return { fileId, linked: true };
  }

  function setCurrent(actor, n, fileId) {
    checkObj(actor, n, true);
    const { f, g } = getFile(fileId);
    const root = checkRoot(actor, f.rootId, true);
    if (g.projectId !== n.projectId || !store.links[linkKey(fileId, n)]) notFound();
    checkObj(actor, { projectId: g.projectId, kind: g.anchorKind, objectId: g.anchorId }, true);
    ensure(statusOf(f, root) === 'available', 'file is not available');
    g.currentFile = fileId;
    persist();
    return { groupId: g.id, currentFile: fileId };
  }

  function relink(actor, n, fileId, newRelative) {
    checkObj(actor, n, true);
    const { f, g } = getFile(fileId);
    const root = checkRoot(actor, f.rootId, true);
    if (g.projectId !== n.projectId || !store.links[linkKey(fileId, n)]) notFound();
    const s = inspectFile(root, newRelative);
    ensure(s && s.identity === f.identity && s.stamp === f.stamp, 'identity not confirmed');
    f.rel = s.rel;
    persist();
    return { fileId, state: 'available' };
  }

  function list(actor, n) {
    checkObj(actor, n);
    const matchingLinks = Object.values(store.links).filter(
      (l) => l.projectId === n.projectId && l.kind === n.kind && l.objectId === n.objectId
    );
    const groups = new Map();
    for (const l of matchingLinks) {
      const f = store.files[l.fileId];
      if (!f) continue;
      const g = store.groups[f.groupId];
      const root = store.roots[f.rootId];
      if (!g || !root || !root.active || root.projectId !== l.projectId) continue;
      if (!Object.hasOwn(root.grants, actor)) continue;
      if (!groups.has(g.id)) groups.set(g.id, { groupId: g.id, topic: g.topic, versions: [] });
      groups.get(g.id).versions.push({
        fileId: f.id,
        version: f.version,
        label: f.label,
        state: statusOf(f, root),
        current: g.currentFile === f.id,
      });
    }
    const out = [...groups.values()].map((g) => ({
      ...g,
      versions: g.versions.sort((a, b) => a.version.localeCompare(b.version)),
    }));
    return { groups: out };
  }

  function reverse(actor, fileId) {
    const { f, g } = getFile(fileId);
    if (!canRoot(actor, f.rootId) || !canLink(actor, fileId)) notFound();
    const links = Object.values(store.links)
      .filter((l) => {
        if (l.fileId !== fileId || l.projectId !== g.projectId) return false;
        const o = store.objects[objKey(l)];
        return Boolean(o && Object.hasOwn(o.grants, actor));
      })
      .map((l) => ({ projectId: l.projectId, kind: l.kind, objectId: l.objectId }))
      .sort((a, b) => a.kind.localeCompare(b.kind) || a.objectId.localeCompare(b.objectId));
    return { fileId, links };
  }

  function revokeRoot(actor, rootId) {
    if (actor !== 'policy-admin') notFound();
    const r = store.roots[rootId];
    if (!r || !r.active) notFound();
    r.active = false;
    persist();
    return { state: 'revoked' };
  }

  function organize(actor, items, { apply = false } = {}) {
    ensure(Array.isArray(items) && items.length > 0 && items.length <= 25, 'manifest must have 1-25 references');
    const planned = new Set();
    const KNOWN_ERRS = new Set([
      'invalid manifest entry',
      'not found',
      'version conflict',
      'reference conflict',
      'invalid relative file',
      'invalid label',
      'invalid version',
      'manifest duplicate',
    ]);
    const results = items.map((entry, i) => {
      try {
        const n = entry && entry.object;
        const f = entry && entry.file;
        ensure(n && f && typeof n === 'object' && typeof f === 'object', 'invalid manifest entry');
        if (apply) {
          const r = register(actor, n, f);
          return { entry: i + 1, status: r.changed ? 'indexed' : 'unchanged', fileId: r.fileId };
        }
        const r = planRegister(actor, n, f);
        if (!r.existing) {
          const keys = [
            JSON.stringify([f.groupId, f.version]),
            JSON.stringify([f.rootId, r.sample.identity]),
          ];
          if (keys.some((k) => planned.has(k))) throw new Error('manifest duplicate');
          keys.forEach((k) => planned.add(k));
        }
        return r.existing
          ? { entry: i + 1, status: 'unchanged', fileId: r.existing }
          : { entry: i + 1, status: 'would-index' };
      } catch (e) {
        const reason = e && KNOWN_ERRS.has(e.message) ? e.message : 'index operation failed';
        return { entry: i + 1, status: 'rejected', reason };
      }
    });
    const hasReject = results.some((r) => r.status === 'rejected');
    return { mode: apply ? 'apply' : 'dry-run', exitCode: hasReject ? 3 : 0, results };
  }

  return {
    addObject,
    allowRoot,
    createGroup,
    register,
    organize,
    link,
    setCurrent,
    list,
    reverse,
    relink,
    revokeRoot,
    reload: () => {
      store = loadStore(dbPath, readOnly);
    },
    close: () => {},
  };
}

function runSelfTest() {
  const assert = (cond, msg) => {
    if (!cond) throw new Error(`FILE_REFS_SELFTEST_FAILED: ${msg}`);
  };
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'filerefs-test-'));
  try {
    const dbPath = path.join(tmp, 'refs.json');
    const rootDir = path.join(tmp, 'approved');
    fs.mkdirSync(rootDir, { recursive: true });
    const f1 = path.join(rootDir, 'draft-v1.txt');
    const f2 = path.join(rootDir, 'draft-v2.txt');
    fs.writeFileSync(f1, 'alpha-v1', 'utf8');
    fs.writeFileSync(f2, 'alpha-v2', 'utf8');

    const idx = openFileRefs(dbPath);
    const obj = { projectId: 'demo', kind: 'line', objectId: 'index' };
    idx.addObject('policy-admin', obj, { editor: true, controller: false });
    idx.allowRoot('policy-admin', {
      id: 'demo-root',
      projectId: 'demo',
      base: rootDir,
      grants: { editor: true, controller: false },
    });

    const { groupId } = idx.createGroup('editor', obj, { topic: 'Sample Topic' });

    // Dry-run organize (max 25, partial reject -> exitCode 3)
    const dry = idx.organize('editor', [
      { object: obj, file: { groupId, rootId: 'demo-root', rel: 'draft-v1.txt', label: 'Draft One', version: 'v1' } },
      { object: obj, file: { groupId, rootId: 'demo-root', rel: '../escape.txt', label: 'Bad', version: 'v9' } },
    ]);
    assert(dry.mode === 'dry-run' && dry.exitCode === 3, 'dry-run partial reject exitCode 3');
    assert(dry.results[0].status === 'would-index' && dry.results[1].status === 'rejected', 'dry-run statuses');

    // Apply register v1 & v2, mark v1 finalized (`current`)
    const r1 = idx.register('editor', obj, { groupId, rootId: 'demo-root', rel: 'draft-v1.txt', label: 'Draft One', version: 'v1' });
    const r2 = idx.register('editor', obj, { groupId, rootId: 'demo-root', rel: 'draft-v2.txt', label: 'Draft Two', version: 'v2' });
    idx.setCurrent('editor', obj, r1.fileId);

    // Mutate v1 content -> state becomes `changed`, `current` flag stays on v1 (NO auto-replace!)
    fs.writeFileSync(f1, 'alpha-v1-modified-longer', 'utf8');
    const view1 = idx.list('controller', obj);
    const v1Row = view1.groups[0].versions.find((x) => x.version === 'v1');
    const v2Row = view1.groups[0].versions.find((x) => x.version === 'v2');
    assert(v1Row.state === 'changed' && v1Row.current === true, 'v1 changed but remains current');
    assert(v2Row.state === 'available' && v2Row.current === false, 'v2 does not auto-replace v1');

    // No absolute path leak in view
    const rawView = JSON.stringify(view1);
    assert(!rawView.includes(rootDir) && !rawView.includes('draft-v1.txt'), 'no path leak in view');

    // Missing file -> needs_relink, still current
    const f1Moved = path.join(rootDir, 'draft-v1-renamed.txt');
    fs.renameSync(f1, f1Moved);
    const view2 = idx.list('controller', obj);
    const v1Missing = view2.groups[0].versions.find((x) => x.version === 'v1');
    assert(v1Missing.state === 'needs_relink' && v1Missing.current === true, 'missing v1 flagged needs_relink');

    // Relink keeps fileId (re-register fresh unchanged content for strict stamp check)
    const f3 = path.join(rootDir, 'stable.txt');
    fs.writeFileSync(f3, 'stable-content', 'utf8');
    const r3 = idx.register('editor', obj, { groupId, rootId: 'demo-root', rel: 'stable.txt', label: 'Stable', version: 'v3' });
    const f3Moved = path.join(rootDir, 'stable-moved.txt');
    fs.renameSync(f3, f3Moved);
    const relinked = idx.relink('editor', obj, r3.fileId, 'stable-moved.txt');
    assert(relinked.fileId === r3.fileId && relinked.state === 'available', 'relink preserves fileId');

    // Unauthorized role gets uniform `not found`
    let deniedMsg = '';
    try {
      idx.reverse('intruder', r3.fileId);
    } catch (e) {
      deniedMsg = e.message;
    }
    assert(deniedMsg === 'not found', 'unauthorized reverse returns uniform not found');

    // Reverse lookup works for authorized role
    const rev = idx.reverse('controller', r3.fileId);
    assert(rev.links.length === 1 && rev.links[0].objectId === 'index', 'reverse lookup matches');

    // Revoke root hides all references cleanly
    idx.revokeRoot('policy-admin', 'demo-root');
    const viewAfterRevoke = idx.list('controller', obj);
    assert(viewAfterRevoke.groups.length === 0, 'revoked root hides entries');

    console.log(JSON.stringify({ ok: true, schema: 'file-refs/1', checks: 9 }));
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

function runCli(args) {
  const [dbPath, actor, cmd, arg1, arg2] = args;
  ensure(dbPath && actor && cmd, 'usage: file_refs.mjs <store.json> <actor> <cmd> [payload.json|id] [--apply]');
  const apply = args.includes('--apply');
  const idx = openFileRefs(dbPath, { readOnly: ['view', 'reverse', 'current'].includes(cmd) && false });
  const loadJson = (p) => JSON.parse(fs.readFileSync(p, 'utf8'));
  let out;
  if (cmd === 'bootstrap') {
    const data = loadJson(arg1);
    for (const o of data.objects || []) idx.addObject(actor, o.object, o.grants);
    for (const r of data.roots || []) idx.allowRoot(actor, r);
    out = { ok: true, cmd: 'bootstrap' };
  } else if (cmd === 'group') {
    const d = loadJson(arg1);
    out = idx.createGroup(actor, d.object, d.group);
  } else if (cmd === 'organize') {
    out = idx.organize(actor, loadJson(arg1), { apply });
  } else if (cmd === 'register') {
    const d = loadJson(arg1);
    out = idx.register(actor, d.object, d.file);
  } else if (cmd === 'link') {
    const d = loadJson(arg1);
    out = idx.link(actor, d.object, d.fileId);
  } else if (cmd === 'current') {
    const d = loadJson(arg1);
    out = idx.setCurrent(actor, d.object, d.fileId);
  } else if (cmd === 'view') {
    out = idx.list(actor, loadJson(arg1));
  } else if (cmd === 'reverse') {
    out = idx.reverse(actor, arg1);
  } else if (cmd === 'relink') {
    const d = loadJson(arg1);
    out = idx.relink(actor, d.object, d.fileId, d.newRelative);
  } else if (cmd === 'revoke') {
    out = idx.revokeRoot(actor, arg1);
  } else {
    throw new Error(`unknown command: ${cmd}`);
  }
  console.log(JSON.stringify(out));
  if (out && out.exitCode === 3) process.exitCode = 3;
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));
if (isMain) {
  const args = process.argv.slice(2);
  if (args.includes('--selftest')) {
    runSelfTest();
  } else {
    try {
      runCli(args);
    } catch (e) {
      console.error(JSON.stringify({ ok: false, error: e.message }));
      process.exitCode = 1;
    }
  }
}
