#!/usr/bin/env node
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { acquireEchoWindowLock, echoWindowLockPath, releaseEchoWindowLock, verifyEchoWindowLock } from '../src/organs/echo-window-vectorize-lock.mjs';

const SELF = fileURLToPath(import.meta.url);

if (process.argv[2] === '--lock-child') {
  const dbPath = process.argv[3];
  const mode = process.argv[4];
  const delayMs = Number(process.argv[5]) || 0;
  const lock = acquireEchoWindowLock(dbPath);
  if (!lock.ok) process.exit(2);
  if (mode === 'hold') {
    setTimeout(() => { releaseEchoWindowLock(lock); process.exit(0); }, delayMs);
  } else {
    releaseEchoWindowLock(lock);
    process.exit(0);
  }
} else {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-window-lock-selftest-'));
  const dbPath = path.join(root, 'meta.sqlite');
  const lockPath = echoWindowLockPath(dbPath);
  const runChild = (mode, delayMs = 0) => new Promise((resolve, reject) => {
    const child = spawn(process.execPath, [SELF, '--lock-child', dbPath, mode, String(delayMs)], { stdio: 'ignore', windowsHide: true });
    child.on('error', reject);
    child.on('close', (code) => resolve(code));
  });
  const waitForChildLock = async () => {
    const until = Date.now() + 3000;
    while (Date.now() < until) {
      try {
        const record = JSON.parse(fs.readFileSync(lockPath, 'utf8'));
        if (Number(record.pid) !== process.pid) return record;
      } catch { /* child has not published its lock yet */ }
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    throw new Error('child lock was not published');
  };

  try {
    const parentLock = acquireEchoWindowLock(dbPath);
    assert.equal(parentLock.ok, true, 'first process acquires lock');
    assert.equal(acquireEchoWindowLock(dbPath).ok, false, 'same-process duplicate is rejected');
    assert.equal(verifyEchoWindowLock(dbPath, parentLock.nonce, process.pid).ok, true, 'inherited owner proof verifies');
    assert.equal(verifyEchoWindowLock(dbPath, 'wrong', process.pid).ok, false, 'wrong owner proof is rejected');
    assert.equal(await runChild('once'), 2, 'second process cannot acquire an active lock');
    assert.equal(releaseEchoWindowLock(parentLock), true, 'owner releases lock');
    assert.equal(fs.existsSync(lockPath), false, 'released lock file is removed');

    const holder = new Promise((resolve, reject) => {
      const child = spawn(process.execPath, [SELF, '--lock-child', dbPath, 'hold', '300'], { stdio: 'ignore', windowsHide: true });
      child.on('error', reject);
      child.on('close', (code) => resolve(code));
    });
    const childRecord = await waitForChildLock();
    assert.notEqual(Number(childRecord.pid), process.pid, 'lock owner is the other process');
    assert.equal(acquireEchoWindowLock(dbPath).ok, false, 'parent cannot overlap a live child');
    assert.equal(await holder, 0, 'child exits cleanly');
    assert.equal(fs.existsSync(lockPath), false, 'child exit releases lock');

    fs.writeFileSync(lockPath, JSON.stringify({ pid: 0, nonce: 'stale' }), 'utf8');
    const recovered = acquireEchoWindowLock(dbPath);
    assert.equal(recovered.ok, true, 'stale owner lock is safely reclaimed');
    assert.equal(releaseEchoWindowLock(recovered), true, 'recovered lock releases');

    console.log('echo-window-vectorize-lock-selftest: 12 assertions passed');
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
}
