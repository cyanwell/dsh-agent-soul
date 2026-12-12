import assert from 'node:assert/strict';
import test from 'node:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { auditSplits, splitAuditCli } from '../tools/echo-rsi-audit-splits.mjs';

const t0 = '2026-12-12T23:59:59.999Z';
const old = '2026-12-12T11:00:00Z';
const after = '2026-12-13T09:00:00Z';
const future = '2026-12-14T09:00:00Z';
const marker = (index) => Array.from({ length: 32 }, (_, i) => String.fromCodePoint(0x3400 + index * 32 + i)).join('');

test('the strict split CLI finds all 225 planted cases and exits 1', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'rsi-splits-'));
  try {
    const splits = { dev: [], holdout: [], forward: [], adversarial: [] };
    const expected = [];
    let id = 0;
    const add = (kind, splitA, a, splitB, b) => {
      const left = `left-${id}`, right = `right-${id}`;
      splits[splitA].push({ id: left, ...a });
      splits[splitB].push({ id: right, ...b });
      expected.push({ kind, left, right });
      id += 1;
    };
    for (let i = 0; i < 45; i += 1) {
      add('cross_split_component', 'dev', { sessionId: `copy-${i}` }, 'holdout', { parentSessionId: `copy-${i}` });
      add('exact_duplicate', 'dev', { answer: `Ａ\u3000${marker(i)}\r\n` }, 'adversarial', { evidence: [{ text: `A ${marker(i)}` }] });
      const text = marker(i + 45);
      // One code point edit near the boundary leaves Jaccard >= 0.80.
      add('near_duplicate', 'holdout', { text }, 'adversarial', { text: text.slice(0, -1) + '\u2e80' });
      add('overlapping_window', 'dev', { documents: [{ documentId: `windows-${i}`, windowIndex: 4 }] },
        'holdout', { evidence: [{ docId: `windows-${i}`, windowOrd: 6 }] });
      const early = i % 3 === 0;
      const postSnapshot = i % 3 === 1;
      add('forward_cutoff', 'dev', { timestamp: old }, 'forward', {
        sessionStart: early ? t0 : after, asOf: after,
        ...(postSnapshot ? { evidence: [{ timestamp: future }] } : {}),
        ...(i % 3 === 2 ? { asOf: old } : {}),
      });
    }
    const file = path.join(tmp, 'splits.json');
    fs.writeFileSync(file, JSON.stringify({ T0: t0, splits }), 'utf8');
    const stdout = [];
    assert.equal(splitAuditCli([`--input=${file}`], { stdout: { write: (s) => stdout.push(s) } }), 1);
    const report = JSON.parse(stdout.join(''));
    assert.equal(report.ok, false);
    assert.equal(report.recordCount, 450);
    assert.equal(report.violationCount, report.violations.length);
    assert.equal(report.nearDuplicateCount, 45);

    for (const { kind, left, right } of expected) {
      const matching = report.violations.filter((v) => v.kind === kind);
      if (kind === 'cross_split_component') {
        assert.ok(matching.some((v) => [left, right].every((id) => v.members.some((m) => m.id === id))));
      } else if (kind === 'forward_cutoff') {
        assert.ok(matching.some((v) => v.record.id === right));
      } else {
        assert.ok(matching.some((v) => new Set([v.left.id, v.right.id]).has(left) && new Set([v.left.id, v.right.id]).has(right)),
          `Missed ${kind} for ${left} and ${right}`);
      }
    }
    assert.ok(report.violations.filter((v) => v.kind === 'near_duplicate').every((v) => v.jaccard >= 0.8));
    assert.ok(!JSON.stringify(report).includes(marker(0)), 'Do not print source text');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('Leave-Session-Out checks transitive components, including evidence document lineage', () => {
  const report = auditSplits({
    dev: [
      { id: 'parent', sessionId: 'session-a' },
      { id: 'child', parentSessionId: 'session-a', evidence: [{ documentId: 'written-doc' }] },
    ],
    holdout: [{ id: 'copy', sourceDocumentId: 'written-doc' }],
  });
  assert.deepEqual(report.violations.find((v) => v.kind === 'cross_split_component').members.map((r) => r.id),
    ['parent', 'child', 'copy']);
});

test('a query window cannot overlap its own indexed evidence window', () => {
  const result = auditSplits({ dev: [{ id: 'question', docId: 'record', windowIndex: 5,
    evidence: [{ docId: 'record', windowIndex: 7 }] }] });
  assert.deepEqual(result.violations.map((violation) => violation.kind), ['overlapping_window']);
});

test('clean splits return JSON and code 0, malformed UTF-8 and missing cutoff return an input error', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'rsi-clean-'));
  try {
    const dev = path.join(tmp, 'dev.json');
    const forward = path.join(tmp, 'forward.json');
    fs.writeFileSync(dev, JSON.stringify([{ sessionId: 'early', text: 'Cold archive verified.', timestamp: old }]), 'utf8');
    fs.writeFileSync(forward, JSON.stringify([{ sessionId: 'later', text: 'Quarterly daylight budget.', sessionStart: after, asOf: after,
      evidence: [{ text: 'Signed handover completed.', timestamp: after }] }]), 'utf8');
    let json;
    const output = { stdout: { write: (s) => { json = JSON.parse(s); } } };
    assert.equal(splitAuditCli(['--dev', dev, '--forward', forward, '--t0', t0], output), 0);
    assert.equal(json.violationCount, 0);
    assert.equal(splitAuditCli(['--forward', forward], output), 2);
    assert.match(json.error, /T0/);
    fs.writeFileSync(dev, Buffer.from([0xff]));
    assert.equal(splitAuditCli(['--dev', dev], output), 2);
    assert.equal(json.ok, false);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
