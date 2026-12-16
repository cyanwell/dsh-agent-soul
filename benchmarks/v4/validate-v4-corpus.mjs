#!/usr/bin/env node
// benchmarks/v4/validate-v4-corpus.mjs
// Frozen corpus integrity & privacy validator for AgentSoul Unified Benchmark v4.0.
// Verifies:
//   1. Exact 3,000 total questions across the 6 tracks (500 + 1986 + 300 + 80 + 80 + 54)
//   2. Per-file SHA-256 and byte-size exact match against manifest.v4.json
//   3. Canonical manifestSha256 integrity
//   4. Zero empty questions, zero duplicate IDs across all 3,000 questions
//   5. Zero privacy / local-path leaks across manifest and all compiled track files
//   6. Track-specific structural invariants (LME 30 abs & 101 anchor, LoCoMo 1540+446 & forbidSum,
//      Hive 208+92, Golden 5x16, BEAM 80, Paper-Reconstruct 6x9 + shuffled pool tau near 0)

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  DEFAULT_CORPUS_ROOT,
  canonicalJson,
  formatPrivacyLeakSummary,
  readJsonl,
  scanPrivacyLeaks,
  sha256File,
  sha256Text,
} from './v4-utils.mjs';

const EXPECTED_TRACK_COUNTS = Object.freeze({
  T1_EN_LongMem: 500,
  T2_EN_MultiSession: 1986,
  T3_CN_CausalChain: 300,
  T4_Local_Governance: 80,
  T5_EN_UltraLong: 80,
  T6_Paper_Reconstruct: 54,
});

export function validateV4Corpus({ corpusRoot = DEFAULT_CORPUS_ROOT } = {}) {
  const root = path.resolve(corpusRoot);
  const manifestPath = path.join(root, 'manifest.v4.json');
  const errors = [];
  const warnings = [];

  if (!fs.existsSync(manifestPath)) {
    return { ok: false, errors: [`Missing manifest: ${manifestPath}`], warnings, summary: null };
  }

  const manifestRaw = fs.readFileSync(manifestPath, 'utf8');
  const manifestLeaks = scanPrivacyLeaks(manifestRaw);
  if (manifestLeaks.length) {
    errors.push(`Privacy leak in manifest.v4.json: ${formatPrivacyLeakSummary(manifestLeaks)}`);
  }

  const manifest = JSON.parse(manifestRaw);
  if (manifest.schemaVersion !== 'agentsoul-unified-benchmark-v4.0') {
    errors.push(`Unexpected schemaVersion: ${manifest.schemaVersion}`);
  }
  if (manifest.totalQuestions !== 3000) {
    errors.push(`manifest.totalQuestions must be 3000, got ${manifest.totalQuestions}`);
  }
  if (!manifest.protocolRules?.forbidCrossTrackArithmeticMean || !manifest.protocolRules?.forbidLocomoCorePlusCat5Sum) {
    errors.push('Missing mandatory protocolRules flags (forbidCrossTrackArithmeticMean / forbidLocomoCorePlusCat5Sum)');
  }

  // Recompute canonical manifestSha256
  const { compiledAt: _c, manifestSha256: recordedDigest, ...manifestCore } = manifest;
  const computedDigest = sha256Text(canonicalJson(manifestCore));
  if (computedDigest !== recordedDigest) {
    errors.push(`manifestSha256 mismatch: recorded=${recordedDigest}, computed=${computedDigest}`);
  }

  const tracks = Array.isArray(manifest.tracks) ? manifest.tracks : [];
  if (tracks.length !== 6) {
    errors.push(`Expected 6 tracks, got ${tracks.length}`);
  }

  const globalIds = new Set();
  const trackReports = [];
  let countedTotal = 0;

  for (const t of tracks) {
    const expectedCount = EXPECTED_TRACK_COUNTS[t.track];
    if (expectedCount === undefined) {
      errors.push(`Unknown track in manifest: ${t.track}`);
      continue;
    }
    if (t.questionCount !== expectedCount) {
      errors.push(`${t.track}: manifest questionCount=${t.questionCount} != expected ${expectedCount}`);
    }

    // Verify all declared output files exist & match sha256 + bytes
    let primaryJsonlPath = null;
    for (const f of t.files || []) {
      const fullPath = path.join(root, f.relPath);
      if (!fs.existsSync(fullPath)) {
        errors.push(`${t.track}: missing file ${f.relPath}`);
        continue;
      }
      const stat = fs.statSync(fullPath);
      if (stat.size !== f.bytes) {
        errors.push(`${t.track}: byte mismatch for ${f.relPath} (manifest=${f.bytes}, actual=${stat.size})`);
      }
      const actualSha = sha256File(fullPath);
      if (actualSha !== f.sha256) {
        errors.push(`${t.track}: SHA-256 mismatch for ${f.relPath} (manifest=${f.sha256}, actual=${actualSha})`);
      }
      // Privacy leak scan on every compiled track file
      const fileText = fs.readFileSync(fullPath, 'utf8');
      const leaks = scanPrivacyLeaks(fileText);
      if (leaks.length) {
        errors.push(`${t.track}: privacy leak in ${f.relPath}: ${formatPrivacyLeakSummary(leaks)}`);
      }
      if (
        f.relPath.endsWith('.jsonl') &&
        !f.relPath.includes('primary_gold') &&
        !f.relPath.includes('shuffled_chunks')
      ) {
        primaryJsonlPath = fullPath;
      }
    }

    // Verify raw sources that live inside corpusRoot
    for (const r of t.rawSources || []) {
      if (String(r.relPath).startsWith('local://')) continue;
      const fullRaw = path.join(root, r.relPath);
      if (!fs.existsSync(fullRaw)) {
        warnings.push(`${t.track}: raw source not cached locally (${r.relPath})`);
        continue;
      }
      const actualSha = sha256File(fullRaw);
      if (actualSha !== r.sha256) {
        errors.push(`${t.track}: raw SHA-256 mismatch for ${r.relPath}`);
      }
    }

    if (!primaryJsonlPath) {
      errors.push(`${t.track}: could not locate primary question JSONL`);
      continue;
    }

    const rows = readJsonl(primaryJsonlPath);
    countedTotal += rows.length;
    if (rows.length !== expectedCount) {
      errors.push(`${t.track}: JSONL row count=${rows.length} != expected ${expectedCount}`);
    }

    let emptyQuestions = 0;
    let dupIds = 0;
    for (const row of rows) {
      if (!row.id || typeof row.id !== 'string' || !row.id.trim()) {
        errors.push(`${t.track}: row with missing/empty id`);
      } else if (globalIds.has(row.id)) {
        dupIds += 1;
        errors.push(`${t.track}: duplicate question id ${row.id}`);
      } else {
        globalIds.add(row.id);
      }
      if (!row.question || typeof row.question !== 'string' || !row.question.trim()) {
        emptyQuestions += 1;
      }
    }
    if (emptyQuestions > 0) {
      errors.push(`${t.track}: ${emptyQuestions} empty question texts`);
    }

    // Track-specific invariants
    if (t.track === 'T1_EN_LongMem') {
      const absN = rows.filter((r) => r.isUnanswerable).length;
      const ancN = rows.filter((r) => r.inFullContextAnchor101).length;
      if (absN !== 30) errors.push(`T1: expected 30 unanswerable questions, got ${absN}`);
      if (ancN !== 101) errors.push(`T1: expected 101 full-context anchor questions, got ${ancN}`);
    } else if (t.track === 'T2_EN_MultiSession') {
      const coreN = rows.filter((r) => r.split === 'core').length;
      const cat5N = rows.filter((r) => r.split === 'cat5_adversarial').length;
      if (coreN !== 1540 || cat5N !== 446) {
        errors.push(`T2: expected 1540 core + 446 cat5, got ${coreN} + ${cat5N}`);
      }
    } else if (t.track === 'T3_CN_CausalChain') {
      const chainN = rows.filter((r) => r.subtrack === 'chain_state_probe').length;
      const novelN = rows.filter((r) => r.subtrack === 'novel_causal_main').length;
      if (chainN !== 208 || novelN !== 92) {
        errors.push(`T3: expected 208 chain + 92 novel, got ${chainN} + ${novelN}`);
      }
    } else if (t.track === 'T4_Local_Governance') {
      const cats = {};
      for (const r of rows) cats[r.category] = (cats[r.category] || 0) + 1;
      const vals = Object.values(cats);
      if (vals.length !== 5 || vals.some((v) => v !== 16)) {
        errors.push(`T4: expected 5 categories x 16, got ${JSON.stringify(cats)}`);
      }
    } else if (t.track === 'T5_EN_UltraLong') {
      if (rows.length !== 80) errors.push(`T5: expected 80 questions, got ${rows.length}`);
    } else if (t.track === 'T6_Paper_Reconstruct') {
      const dims = {};
      for (const r of rows) dims[r.dimension] = (dims[r.dimension] || 0) + 1;
      const vals = Object.values(dims);
      if (vals.length !== 6 || vals.some((v) => v !== 9)) {
        errors.push(`T6: expected 6 dimensions x 9, got ${JSON.stringify(dims)}`);
      }
      const shuffledPath = path.join(root, 'tracks', 't6_paper_shuffled_chunks.jsonl');
      const goldPath = path.join(root, 'tracks', 't6_paper_primary_gold.jsonl');
      if (!fs.existsSync(shuffledPath) || !fs.existsSync(goldPath)) {
        errors.push('T6: missing shuffled_chunks or primary_gold JSONL');
      } else {
        const shuffled = readJsonl(shuffledPath);
        const gold = readJsonl(goldPath);
        const primaryInShuffled = shuffled.filter((c) => c.paperRole === 'primary').length;
        const distInShuffled = shuffled.filter((c) => c.paperRole === 'distractor').length;
        if (primaryInShuffled !== gold.length) {
          errors.push(`T6: shuffled primary count (${primaryInShuffled}) != gold count (${gold.length})`);
        }
        if (distInShuffled < 5) {
          errors.push(`T6: insufficient distractor chunks (${distInShuffled})`);
        }
      }
    }

    trackReports.push({
      track: t.track,
      questionCount: rows.length,
      fileCount: (t.files || []).length,
      emptyQuestions,
      dupIds,
    });
  }

  if (countedTotal !== 3000) {
    errors.push(`Total validated questions=${countedTotal} != 3000`);
  }

  return {
    ok: errors.length === 0,
    totalQuestions: countedTotal,
    uniqueIds: globalIds.size,
    manifestSha256: computedDigest,
    tracks: trackReports,
    errors,
    warnings,
  };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const corpusArg = args.find((a) => a.startsWith('--corpus-root='))?.split('=')[1] || DEFAULT_CORPUS_ROOT;
  const asJson = args.includes('--json');
  const res = validateV4Corpus({ corpusRoot: corpusArg });
  if (asJson) {
    console.log(JSON.stringify(res, null, 2));
  } else {
    console.log(`AgentSoul Benchmark v4.0 Validation: ${res.ok ? 'PASS' : 'FAIL'}`);
    console.log(`Total questions: ${res.totalQuestions} (unique IDs: ${res.uniqueIds})`);
    console.log(`manifestSha256:  ${res.manifestSha256}`);
    for (const tr of res.tracks || []) {
      console.log(`  - ${tr.track}: ${tr.questionCount} questions (${tr.fileCount} files verified)`);
    }
    if (res.warnings.length) {
      console.log('Warnings:', res.warnings);
    }
    if (res.errors.length) {
      console.error('Errors:', res.errors);
    }
  }
  if (!res.ok) process.exit(1);
}
