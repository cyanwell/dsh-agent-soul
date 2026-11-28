import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';

export function echoWindowLockPath(dbPath) {
  return path.resolve(String(dbPath || '') + '.echo-window-vectorize.lock');
}

function readRecord(file) {
  try { return { record: JSON.parse(fs.readFileSync(file, 'utf8')) }; }
  catch (error) {
    if (error && error.code === 'ENOENT') return { record: null, missing: true };
    if (error instanceof SyntaxError) return { record: null, corrupt: true };
    return { record: null, error };
  }
}

function pidAlive(value) {
  const pid = Number(value);
  if (!Number.isSafeInteger(pid) || pid <= 0) return false;
  try { process.kill(pid, 0); return true; }
  catch (error) { return error && error.code === 'EPERM'; }
}

function writeExclusive(file, record) {
  let fd = null;
  try {
    fd = fs.openSync(file, 'wx');
    fs.writeFileSync(fd, JSON.stringify(record), 'utf8');
    fs.closeSync(fd);
    return { ok: true };
  } catch (error) {
    if (fd !== null) { try { fs.closeSync(fd); } catch { /* ignore */ } }
    if (error && error.code === 'EEXIST') return { exists: true };
    return { ok: false, error };
  }
}

function liveOwner(file) {
  const current = readRecord(file);
  if (current.error) return { blocked: true, reason: 'lock-unreadable' };
  if (current.record && pidAlive(current.record.pid)) {
    return { blocked: true, reason: 'already-running', pid: Number(current.record.pid) };
  }
  return { blocked: false, current };
}

export function acquireEchoWindowLock(dbPath) {
  const lockPath = echoWindowLockPath(dbPath);
  const nonce = crypto.randomUUID();
  const record = { pid: process.pid, nonce, acquiredAt: new Date().toISOString() };
  let created = writeExclusive(lockPath, record);
  if (created.ok) return { ok: true, lockPath, nonce, pid: process.pid };
  if (!created.exists) return { ok: false, reason: 'lock-create-failed', error: String(created.error?.message || created.error) };

  const first = liveOwner(lockPath);
  if (first.blocked) return { ok: false, reason: first.reason, pid: first.pid };

  const reaperPath = lockPath + '.reaper';
  const reaper = writeExclusive(reaperPath, { pid: process.pid, nonce, acquiredAt: new Date().toISOString() });
  if (!reaper.ok) return { ok: false, reason: reaper.exists ? 'stale-recovery-busy' : 'stale-recovery-lock-failed' };
  try {
    const again = liveOwner(lockPath);
    if (again.blocked) return { ok: false, reason: again.reason, pid: again.pid };
    if (again.current && again.current.error) return { ok: false, reason: 'lock-unreadable' };
    fs.rmSync(lockPath, { force: true });
  } catch (error) {
    return { ok: false, reason: 'stale-lock-removal-failed', error: String(error?.message || error) };
  } finally {
    try { fs.rmSync(reaperPath, { force: true }); } catch { /* fail closed on the next acquisition */ }
  }

  created = writeExclusive(lockPath, record);
  if (created.ok) return { ok: true, lockPath, nonce, pid: process.pid };
  if (!created.exists) return { ok: false, reason: 'lock-create-failed', error: String(created.error?.message || created.error) };
  return { ok: false, reason: 'already-running' };
}

export function verifyEchoWindowLock(dbPath, nonce, ownerPid) {
  const lockPath = echoWindowLockPath(dbPath);
  const current = readRecord(lockPath);
  const record = current.record;
  const pid = Number(ownerPid);
  if (!record || current.error || !nonce || record.nonce !== String(nonce) || Number(record.pid) !== pid || !pidAlive(pid)) {
    return { ok: false, reason: 'lock-owner-mismatch' };
  }
  return { ok: true, lockPath, pid };
}

export function releaseEchoWindowLock(lock) {
  if (!lock || !lock.lockPath || !lock.nonce) return false;
  const current = readRecord(lock.lockPath);
  const record = current.record;
  if (!record || record.nonce !== lock.nonce || Number(record.pid) !== Number(lock.pid)) return false;
  try { fs.rmSync(lock.lockPath); return true; }
  catch { return false; }
}
