# AgentSoul Unified Benchmark v4.0 Specification

**Exact 3,000-Question Six-Track Frozen Benchmark + Whole-Paper Zero-File-Read Pure Memory Reconstruction**

---

## 1. Benchmark Architecture & Six-Track Denominators (Exact 3,000 Questions)

Every track is frozen deterministically (`seed=42`) under `<CORPUS_ROOT>` (e.g. a dedicated non-system data volume outside `C:\`) with per-file SHA-256 checksums locked in `manifest.v4.json`. **Cross-track arithmetic averaging is strictly forbidden** — each track carries its own denominator, primary metric, and grading protocol.

| Track | Name | Exact Count | Source & Selection | Primary Protocol & Denominator Rules |
|---|---|---:|---|---|
| **T1** | `EN-LongMem` | **500** | Official `xiaowu0162/longmemeval-cleaned` (`longmemeval_s_cleaned.json`, full 500) | 6 official categories + 30 unanswerable (`_abs`) + stratified 101-question Full-Context anchor (`m=max(6, round(0.2*n))`, zero-based `floor(j*n/m)`). Report Effective Overall, Full Overall (`/500`), Common-Valid Net Gain (`Δpp`), Token Savings, and Abstention. |
| **T2** | `EN-MultiSession` | **1,986** | Official `snap-research/locomo` (`locomo10.json`, 10 conversations) | **1,540 Core** (Cat-1 `282` + Cat-2 `321` + Cat-3 `96` + Cat-4 `841`) + **446 Cat-5 Adversarial**. **Core and Cat-5 MUST NEVER be summed** into a single denominator. Cat-5 reports dual protocols: `regex16` & strict honest refusal without trap adoption. |
| **T3** | `CN-CausalChain` | **300** | Local `hive-memory-bench-main`: `chain` (`keys.json` 642 → **208** proportional stratified across 6 types, `seed=42`) + Main Novel Causal (`题目_主轮.json` + `cards/*.yaml` **92** full) | `chain` (208): **100% mechanical zero-LLM grading** on `value`, `state` (4-state: `active`/`retired`/`unresolved`/`absent`), `at_seq`, `chain`, `reason`. Novel (92): rubric + evidence card audit with anti-pattern penalties. |
| **T4** | `Local-Governance` | **80** | Local `test/fixtures/echo-golden-benchmark.json` (5 × 16 full) | 64 positive (`exact_symbol`, `stale_fact_override`, `negation_constraint`, `multihop_2hop`) + 16 negative (`negative_abstain`). Reports `Recall@5`, `MRR@10`, `StaleFactSuppressionRate`, `NegationTop1Acc`, `AbstainPrecision`, `P95LatencyMs`. |
| **T5** | `EN-UltraLong` | **80** | Official HuggingFace `Mohammadta/BEAM` (`100K` split, 20 ultra-long conversations, ~100K–128K context tier) | Equal-quota stratified sampling (`seed=42`) across all BEAM ability types (`abstention`, `contradiction_resolution`, `event_ordering`, `information_extraction`, `instruction_following`, `multi_session_reasoning`, `preference_following`, `summarization`, `temporal_reasoning`, `knowledge_update`). |
| **T6** | `Paper-Reconstruct` | **54** + E2E | Real arXiv HTML (`2410.10813v2` LongMemEval primary + `2405.14831v2` HippoRAG ~30% distractor, zero-OCR-loss MathML→LaTeX) | **54 structured verification questions** (6 dims × 9: D1 out-of-order section reorder, D2 formula zero-distortion recovery, D3 exact table number extraction, D4 cross-section multi-hop, D5 citation/anchor provenance w/ anti-contamination, D6 fabrication/cross-paper misattribution abstention) **+ Whole-Paper Zero-File-Read Reconstruction E2E task**. |
| **TOTAL** | — | **3,000** | 100% authentic public + local zero-privacy corpora | Frozen SHA-256 manifest + zero-privacy validator gate. |

---

## 2. Four-Tuple Reproducibility & Fairness Protocol

Every reported benchmark reading MUST bind the exact **four-tuple**:

1. **`system_config`**: exact system / arm identifier, retrieval path (FTS5 / Vector / Hybrid RRF / CRAG / `echoOpen`), hyperparameters, and architecture class (local-zero-LLM vs cloud).
2. **`dataset_and_mask`**: frozen `manifestSha256`, track ID, denominator, valid/excluded mask (no silent dropping or filling N/A with 0).
3. **`model_and_judge`**: exact answering model (if LLM-assisted), judge model & prompt version, temperature (`T=0`), or `mechanical_zero_llm`.
4. **`cost_and_latency`**: retrieval steps, `echoOpen` calls, injected tokens (same estimator across arms), and P50/P95 latency.

**Forbidden practices**:
- Summing LoCoMo Core (`1,540`) and Cat-5 (`446`) into a single accuracy percentage.
- Computing a single cross-track arithmetic average across T1–T6.
- Writing any local user paths (e.g. home/workspace absolute paths), credentials, or raw private PII into frozen manifests or public reports.

---

## 3. Whole-Paper Zero-File-Read Reconstruction Task (`paper-reconstruct-eval.mjs`)

### Anti-Cheat Sandbox Rules
1. Primary paper (`arXiv:2410.10813v2`, LongMemEval) and ~30% distractor slices (`arXiv:2405.14831v2`, HippoRAG) are sliced into non-overlapping semantic chunks (~300–600 tokens, preserving complete tables & LaTeX equations) and **completely shuffled across sections and time (`seed=42`)**.
2. Shuffled chunks are ingested into a brand-new isolated ECHO SQLite store under `<CORPUS_ROOT>/.sandbox/`.
3. **Zero file paths and zero hidden `chunkOrd` / `chunkId` order indices** are stored in the memory text or exposed to tested systems.
4. Tested systems **MUST NOT read any source file** — they may interact ONLY via the sandboxed read-only memory handle (`searchBm25`, `searchVector`, `searchEchoHybrid`, and for ECHO, verbatim `store.echoOpen(ptr)`).

### Five Objective Consistency Metrics (vs. Ground-Truth Primary Paper)

1. **`chunkCoverage`** $\in [0, 1]$:
   $$\text{chunkCoverage} = \frac{|\text{UniquePrimaryRecalled}|}{|\text{GoldPrimaryChunks}|}$$
   (strictly excludes distractor chunks).
2. **`orderKendallTau`** $\in [0, 1]$:
   Kendall-$\tau \in [-1, 1]$ over the recalled primary chunks' order relative to original reading order, linearly mapped via $(\tau + 1) / 2$ (reported alongside raw $\tau$; `0` if fewer than 2 primary chunks recalled).
3. **`charRougeL`** $\in [0, 1]$:
   Normalized character/atom-level LCS ROUGE-L F1 between the full reconstructed paper text and the ground-truth primary paper markdown.
4. **`formulaAndNumberFidelity`** $\in [0, 1]$:
   Mean of normalized LaTeX formula exact retention rate and exact quantitative number (decimals / percentages) zero-tolerance retention rate across the entire primary paper.
5. **`ptrProvenancePrecision`** $\in [0, 1]$ + Diagnostics:
   Fraction of emitted sections whose `ptr` resolves to the primary paper (`2410.10813v2`) AND whose text is verbatim-grounded in the stored memory word (zero hallucination, zero cross-paper mix-up). Accompanied by `contaminationRate` (distractor/invalid fraction, lower is better), `retrievalSteps`, `echoOpenCalls`, and `injectedTokens`.

---

## 4. Reproduction Commands

```powershell
# 1. Fetch & compile exact 3,000-question frozen benchmark v4.0 to <CORPUS_ROOT>
node benchmarks/v4/compile-v4-benchmark.mjs --corpus-root=<CORPUS_ROOT>

# 2. Validate exact 3,000 count, per-file SHA-256, unique IDs, and zero privacy leaks
node benchmarks/v4/validate-v4-corpus.mjs --corpus-root=<CORPUS_ROOT>

# 3. Run Whole-Paper Zero-File-Read Reconstruction (BM25 vs Dense-Vector vs AgentSoul ECHO)
node benchmarks/v4/paper-reconstruct-eval.mjs --corpus-root=<CORPUS_ROOT>

# 4. Run Offline Zero-Cost Deterministic Same-Ruler Baselines (T3 Chain 208 + T4 Golden 80 + T6 54 & Full Paper)
node benchmarks/v4/run-v4-baselines.mjs --corpus-root=<CORPUS_ROOT>

# 5. Run Benchmark v4.0 & Paper-Reconstruct unit tests
node --test test/v430-benchmark-v4-paper-reconstruct.test.mjs
```
