# Portable Workflow Kernel (v3.0)

Clean, zero-external-dependency protocol kernel implementing the V9.1 workflow circuit (`workflow.json` + `bindings.json` + `contract.json`) and engineering-kit 0.4.5 safety primitives.

## Design Boundaries

- **Pure Standard Library**: Python 3.10+ stdlib only; `file_refs.mjs` uses Node 22 built-in modules only.
- **No Private Coupling**: Zero hard-coded local user paths, credentials, personal data, or project-specific policies.
- **Fail-Closed & Non-Escalating**:
  - `external_dispatch = false`, `auto_publish = false`
  - `provisional` drafts never count as `verified`
  - `grants_permission` is always `False` on memory recall results
  - Audit PASS never substitutes for explicit owner authorization
  - Transport reconnect signals never trigger automatic retries
- **Attribution**: See [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

## Modules

| Module | Purpose |
| --- | --- |
| `workflow_engine.py` | Loads `workflow.json` / `bindings.json` / `contract.json` as the single source of truth; enforces 4-tier reporting, transitions, P7 non-author audit, P8/P9 delivery gates, line-splitting, and two-stage join. |
| `alignment.py` | `E02 / E20 / E27 / E03` readback, explicit-stop precedence, and isolated cross-process recovery. |
| `scheduler.py` | `E04–E22` reversible early-branch scheduling (`serial` / `wait` / `early`), mismatch single-branch rework, simultaneous revocation precedence, and early-subset selector. |
| `handoff.py` | SQLite WAL 4-state handoff recovery ledger (`NO_RECORD`, `LOCAL_EFFECT_FOUND`, `ACK_VERIFIED`, `RECONCILE_ONLY`). |
| `assign_router.py` | Step-scoped minimal work-packet assembler (`work-packet/2`), readback verifier, and pure multi-window quota endpoint selector (`dispatch=false`). |
| `research_engine.py` | `R01–R24` & `M01–M11` method router (`D-*` extensions allowed), runtime 8-signal anomaly triage/pivot, and `R14/B33` archive completeness audit. |
| `blueprint.py` | `work-map/1` milestone dependency & independent review blocker projector + duplicate-conflict decision consolidator. |
| `memory_guard.py` / `recall.py` | Default-disabled guarded memory recall with replacement shadowing, full derivation-DAG lineage check, and `grants_permission=False`. |
| `file_refs.mjs` | Zero-dependency execution-line file reference index with explicit non-auto-replacing `current` finalized version flag. |
| `runtime.py` | Unified `WanwoKernel` facade, safe `team-board/1` row projector, and public-layer cleanliness checker. |
