#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createHash } from 'node:crypto';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const fixtures = ['echo-golden-benchmark.json'];
const normalize = (v) => String(v).normalize('NFKC').replace(/\p{Cf}+/gu, '').replace(/\s+/gu, ' ').trim();
const digest = (v) => createHash('sha256').update(v).digest('hex');
const queries = new Set();
const corpus = new Set();
for (const name of fixtures) {
  const input = path.join(root, 'test', 'fixtures', name);
  const raw = JSON.parse(fs.readFileSync(input, 'utf8'));
  for (const row of raw.queries || []) if (typeof row?.query === 'string' && normalize(row.query)) queries.add(digest(normalize(row.query)));
  for (const row of [...(raw.corpus?.words || []), ...(raw.corpus?.moLedger || [])]) {
    if (typeof row?.text === 'string' && normalize(row.text)) corpus.add(digest(normalize(row.text)));
  }
}
if (!queries.size || !corpus.size) throw new Error('Synthetic fixture inputs produced an empty fingerprint set');
const output = {
  schema: 'agentsoul.echo-synthetic-index/v1',
  normalization: 'NFKC-strip-Cf-collapse-whitespace/v1',
  sourceFixtures: fixtures,
  queries: [...queries].sort(),
  corpus: [...corpus].sort(),
};
fs.writeFileSync(path.join(root, 'src', 'db', 'echo-synthetic-index.json'), JSON.stringify(output, null, 2) + '\n', { mode: 0o644 });
console.log(`Wrote synthetic fingerprint index (${queries.size} queries, ${corpus.size} corpus fingerprints)`);
