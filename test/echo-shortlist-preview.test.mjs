import test from 'node:test';
import assert from 'node:assert/strict';
import {
  compileQueryCoverage, compileShortlistScorers, computeDirectedInheritance, extractInformationUnits,
} from '../src/memory/echo-information-inheritance.mjs';

const fixtures = [
  '之前的版本是 v1.4.0。原计划仍然有效。',
  '更正，端口 7055 改为 8000。原计划仍然有效。',
  '原计划仍然有效。原计划仍然有效。禁止自动发送。端口 7055。',
  'port 7055 -> 8000. Never send automatically. 原计划仍然有效。',
  'tool "write" | ok=false. 付款已撤回。tool "read" | ok=true.',
  'open docs/demo.md using ID-314. Set the status to pending.',
  '原计划仍然有效。更新为 v1.4.1。允许自动发送。原计划仍然有效。',
  '会议改至 2026-03-01。请不要再问。'.repeat(90) + '端口 8000。',
  '⚑ 12 ÷ 3 = 4', '原计划仍然有效。', '',
].map(text => ({text}));

test('A shared shortlist preserves per-document deductions and clause positions', () => {
  for (const neutral of [false, true]) {
    const query = extractInformationUnits(neutral ? '会议端口和版本' : '禁止自动发送，版本不是 v1.4.0');
    const independent = compileQueryCoverage(query, {
      skipReverse: true, maxTextChars: 12000, neutralQueryPropositions: neutral,
    });
    const {coverage, revision} = compileShortlistScorers(query, neutral);
    for (const doc of fixtures) {
      revision(fixtures[0], doc);
      assert.deepEqual(coverage(doc.text), independent(doc.text));
    }
    for (const doc of [...fixtures].reverse()) {
      assert.deepEqual(coverage(doc.text), independent(doc.text));
    }
  }
});

test('Revision comparisons preserve conflicts and support across every order and a replacement', () => {
  const {revision} = compileShortlistScorers('当前计划');
  function compare(a,b) {
    const options = {maxTextChars:1200,skipReverse:true};
    const expected = computeDirectedInheritance(
      extractInformationUnits(a.text, options), extractInformationUnits(b.text, options), options,
    );
    assert.deepEqual(revision(a,b), {inheritance:expected.inheritance, C:expected.C});
  }
  for (const a of fixtures) for (const b of fixtures) compare(a,b);
  const edited = {text:'port 7055'};
  compare(fixtures[1],edited);
  edited.text = 'port 7055 -> 8000';
  compare(fixtures[1],edited);
});
