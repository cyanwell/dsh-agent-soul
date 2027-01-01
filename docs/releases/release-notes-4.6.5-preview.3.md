# AgentSoul 4.6.5-preview.3 Release Notes (Draft)

- **Branch**: `preview/4.6.5-preview.3`
- **Base**: `8d1d13950f83243a6da012db310d41901074936d` (`preview/4.6.5-preview.2`)
- **Commit Stack**: `4f91b82a` (Wave 1) -> `2f799433` (`p3/cross-mobile`) -> `a82a3e91` (`p3/echo-lab`) -> `f19d1186` (`p3/aurabot-rust`) -> `4d3bf933` (Desktop UI parity) -> docs & presets commit (`[TBD]`)
- **Status**: Pre-release verification candidate (Wave 5 full gate & Codex GPT audit pending) — **do not treat as published**

## Highlights

### 1. Main-Thread Stability, `v4-self-echo-sync`, & Architecture Convergence (Wave 1)
- Offloaded `POST /api/storage/maintain` to `src/db/maintenance-worker.mjs`, deferred end-of-SSE `evaluateImplicitAdoption` after `res.end()`, and routed file-backed hybrid scans in `src/mcp/echo-standalone-server.mjs` through `queryHybridInWorker`.
- Fixed `soul_echo_graph` readonly classification in `src/security/write-manifest.mjs` so default calls (`track !== true`) are classified as `read` instead of falsely tagging `"action": "write"`.
- Tuned `src/db/echo-query-worker.mjs`: raised `ECHO_BUSY_TIMEOUT_MS` `20 -> 300`, decoupled hybrid worker idle TTL (`600_000ms`) from the 60s FTS worker TTL so 10-min `echo-vector-cache.mjs` matrices survive idle gaps, and added a `WeakMap` per-connection prepared statement cache.
- Fixed the `v4-self-echo-sync.mjs` 4-bug chain: added streaming/paginated `SessionStore.readFrames(id, opts)`, content-free coverage/gap tracking via `<dbPath>.v4-self-coverage.json` (preserving exact `cursor_json` contract), cross-process `withMetaWriteLock` protection, event-loop-yielding page reads, and structured error telemetry replacing silent `.catch(() => {})` in `src/agent/loop.mjs`.
- Added `(dev, ino, mtimeMs, ctimeMs, size, tailOffset)`-keyed `evidenceCache` for `SessionStore.#readEvidence` / `evidenceRevision`, and eliminated the duplicate `selectNaturalAside` call in `src/agent/loop.mjs`.
- Eliminated all reverse `src/ -> tools/` imports by moving cores into `src/memory/echo-embed-core.mjs` and `src/db/echo-index-import-core.mjs` (thin CLI wrappers kept in `tools/`), enforced by `test/v465-src-no-tools-import.test.mjs`.
- Retired obsolete `/aurabot/api/*` passthrough stubs & auth exemption and obsolete Desktop `/aurabot/api/state` & `/aurabot/api/logs` DTOs; relocated zero-prod-reach research modules (`darwin-search.mjs`, `echo-shadow.mjs`, `echo-competition.mjs`) to `src/memory/research/`.
- Split all 4 monoliths (SYS-01):
  - `src/db/echo-hybrid-search.mjs` -> thin shim over `src/db/echo-hybrid/{fts,vector,fusion,continuation,crag,rerank,index}.mjs`
  - `src/web/server.mjs` (`7084L -> 5609L`) -> extracted `src/web/routes/{echo,harness,storage-ark,config,llm,aurabot}-routes.mjs`
  - `native/agent-soul-desktop/src/models.rs` -> `src/models/{mod,core,echo,aurabot,presence,theme,team,onechat,live2d}.rs`
  - `native/agent-soul-desktop/src/api.rs` -> `src/api/{mod,client,echo,aurabot,presence,theme,team,onechat,live2d}.rs` (with `api_contract_gate.rs` updated to scan all 9 modules)

### 2. ECHO Memory, Online Guarded Decision Gate, & S2 Root-Cause Fixes (`echo-lab`)
- Integrated `research/echo-15` (`3be692ab`) and selective `genesis` holdout/isolation/alignment commits (`dc04a6bd`, `a7001408`, `89762e04`, `478a6894`, `eb4f6cc1`, `8c2292ce`), keeping all 4 principal host `Cargo.lock` files (`mobile`, `agent-soul-aurabot`, `agent-soul-kernel`, `agent-soul-desktop`, plus `always-on-intent`) on `serde 1.0.229` (`1.0.230` isolated in `native/echo-decision/Cargo.lock`; 3 auxiliary lockfiles `uniffi-bindgen-arkts`, `agentsoul-assets`, `agentsoul-ui` already carried `1.0.230` prior to `preview.3`).
- Added online guarded `echo-decision` gate (`src/memory/echo-decision-bridge.mjs` + `src/memory/echo-kernel.mjs`) with hard-evidence veto (`closed=true`, multi-hop BFS revocation closure, derived summary root folding, zero resurrection), soft-evidence fail-open (`closed=false`, advisory only, caller `permit` still honored), circuit-breaker fallback, and `ERB1` default **OFF**.
- Fixed S2 CRAG literal term over-rejection (`evaluateCragGate`), D08 implicit relational mode promotion (`effectiveRelationalMode`), and `echo-continuation.mjs` entity-slot/IDF hijack protection (`highIdfMaxDf = 0.70 * slots.length`, semantic `r.edit` check, `terms()` memoization).
- Fixed interrogative false positives in `echo-scoped-review.mjs` (`evidenceCue`) and added interval-window truncation budget check + physically separated `mute`/`pause_search`/`revoke_read` in `open-questions-ledger.mjs`.
- **20-scene frozen-vector S2 sample (2,000 queries/lane, zero vectors regenerated)**:
  - BGE `shared`: `934 -> 1,203 / 2,000` (+269, +13.45pp), D07 `128 -> 128`, D08 `124 -> 170`, D09 `138 -> 138`, P50/P95 `59.01/325.73 -> 42.73/115.22 ms` (-27.6% / -64.6%)
  - Qwen3 `local`: `1,104 -> 1,269 / 2,000` (+165, +8.25pp), D07 `129 -> 129`, D08 `172 -> 182`, D09 `149 -> 153`, P50/P95 `40.30/120.64 -> 40.03/94.36 ms` (-0.7% / -21.8%)
- **Full 100-scene (10,000-query) S2 frozen-vector benchmark (on `f19d1186`, zero vectors regenerated)**:
  - **BGE 512d (`shared`)**: `4,782 -> 6,161 / 10,000` (**+1,379, +13.79pp**; beats `hybrid_rrf` `6,135`), D07 `672 -> 672`, D09 `703 -> 700` (-3 reported transparently), D08 `858 (85.8%)`, `abstained=843`, **`P50=45.28 ms` / `P95=94.00 ms`** (`542.9s`)
  - **Qwen3 1024d (`local`)**: `5,564 -> 6,442 / 10,000` (**+878, +8.78pp**), D07 `681 -> 681`, D09 `767 -> 774` (+7), D08 `907 (90.7%)`, `abstained=1,079`, **`P50=36.79 ms` / `P95=77.70 ms`** (`442.6s`)
- **`benchmarks/decathlon/season2/field-check.mjs` (24×2 = 48 paired queries, real `bge-small-zh` ONNX)**: **28/48 → 30/48 (+2 gain, 0 loss)**. Note: `holdout.mjs:108` exited 1 only because `preview.2` abstained and `preview.3` answered on 3 cases (`zh/loose` idx=2 fwd+rev +2 proofs/`nearMissAdded=2`; `zh/no-shared-link` idx=10 fwd stopped abstaining with 0 credit).
- **LoCoMo Cat-5 replay & `benchmarks/echo-decision/check-hosts.mjs`**: pending Wave 5 re-run after Codex P1 fixes.

### 3. Aurabot Tier 1/Tier 2, 10 TTS + ASR + ImageGen, & Emotion Convergence (`aurabot-rust`)
- Retired isolated `MoodStore` in `native/agent-soul-aurabot/src/companion.rs`; converged onto shared Core SSOT `companion-mood.json` (`UnifiedEmotionStore` + `src/companion/mood-lite.mjs` + `src/companion/scene-state.mjs`).
- Implemented real dispatch for all 10 TTS engines (`auto`, `edge`, `windows`, `cosyvoice`, `gptsovits`, `volcano`, `breeze`, `minimax`, `fish`, `http`) with structured `TTS_*` errors (zero fake success), expanded `TtsTestBody` to 12 preview fields, wired inbound QQ ASR (`SenseVoice` + Core fallback), and implemented `openai` / `custom` / `codex` / `local.image` dispatch in `ImageGenClient`.
- Added single-module reload (`POST /modules/reload` with optional `{ id }`), `src/aurabot/adapter/tier2-bridges.mjs` (anonymous read-only `bili`, opt-in read-only `douyin` bridge with zero cookie/anti-bot hacks, `local.song`, allowlisted `qzone_social` outbox actions), and honest `CapabilityHealth` gating in `persona.rs` & `http_api.rs`.
- Hardened UTF-8 truncation in `voice.rs` & `companion.rs`, collision-safe atomic `.tmp` suffixes (`pid` + `uuid`), and `--voice=` flag format.

### 4. Live2D Import Executor, OneChat Paired LAN, & WebUI Parity (`cross-mobile`)
- Created `src/web/live2d-import-executor.mjs` (fixing `503 EXECUTOR_UNAVAILABLE`) with Zip Slip / symlink / Zip Bomb / magic-byte guards, atomic staging/rollback, provenance-gated local `langcore-live2d-studio` pack recognition (`LICENSE.md` cross-checked; zero `AGPL-3.0-only` code or `CC BY-NC-ND 4.0` artwork bundled), and persisted `provenance`/`desktopBridgeRequired` in `live2d-pet-http.mjs` (see `docs/adr-langcore-desktop-bridge.md`).
- Updated `src/web/routes/onechat-routes.mjs` to allow authenticated paired mobile LAN devices while preserving hard `401`/`403` for query tokens and unauthenticated/unpaired non-loopback requests; wired `OneChatRemoteClient.kt` + `ChatViewModel.kt` + `OneChatScreen.kt` (Keystore-backed `tokenProvider` hook, epoch cancellation guard, `instanceFollowRedirects = false`).
- Completed WebUI parity in `aurabot-studio.js` (missing routes, 12-field TTS preview, ImageGen controls, honest Tier 2 badges, invalid `group.overrides` JSON error), `presence-studio.js` (all remaining 12 `/api/presence/*` routes), `shell.js` (`/onechat` nav link), `themes.html` (`audit`/`runtime`/`validate-microrig`), and `qq_list_groups` whitelist filtering.

### 5. Desktop UI Parity (`4d3bf933`, `aurabot-rust`)
- **P0-1 `/simulate`**: Replaced `title_filter_verdict: String` with structured `TitleFilterVerdict` (`de_title_filter_verdict` accepting object/string/null) in `aurabot_ui/state.rs` + `sim_ops.rs` + `aurabot_ui/mod.rs`; surfaced explicit deserialization errors in `events_panel.rs`.
- **Aurabot Desktop parity**: Wired `/mood`, `/mood/nudge`, `/diary`, `/reload`, `/capabilities`, `GET /api/qq`, `AsyncSlotState` 6-state fields, full 12-field `test_aurabot_tts_with_preview`, and honest `rust_direct_ws` default `false`.
- **Presence Desktop parity (`src/api/presence.rs`)**: Wired all remaining 14 `/api/presence/*` routes alongside `fetch_presence_status`.
- **Live2D / ECHO Workspace / Theme / v3 parity**: Wired `/api/live2d/{models,active,import,import/:jobId(/cancel),runtime-status}`, `echo-workspace` 4 interactions (`?workflow=1`, `inspect`, `study`, `compare`), `GET /api/v3/architecture/status`, and `POST /api/themes/audit`.
- Fixed 5 `pub(super)` test-only visibilities in `api/client.rs` left from the `api.rs` split.
- `cargo test --locked --manifest-path native/agent-soul-desktop/Cargo.toml`: **640 passed; 0 failed; 5 ignored** (EXIT 0).

## Wave 5 Verification Gates (Summary)

| Gate | Status |
| :--- | :--- |
| `node --test` Phase C Part 1 (6 suites) | PASS (35/35) |
| `test/v465-src-no-tools-import.test.mjs` | PASS (1/1) |
| `native/agent-soul-desktop` `cargo test --locked` | PASS (**640 passed; 0 failed; 5 ignored**) |
| `native/agent-soul-aurabot` `cargo test --locked` | PASS (**50/50**) |
| `native/agent-soul-kernel` `cargo test --locked` | PASS (**102/102**) |
| `native/echo-decision` `cargo test` + `clippy -D warnings` | PASS (**29/29**, 0 warnings) |
| `node tools/ui-design-gate.mjs` | `[TBD]` (cross-mobile branch passed 0 fail / 0 warn prior to merge) |
| `node tools/preview-workbench.mjs actions` | PASS (35/35 direct, `pending: []` after updating 3 split-route anchors) |
| `node .githooks/privacy-guard.mjs --check-repo` | `[TBD]` (all 4 branches passed pre-merge) |
| `node tools/release/test-gate.mjs --require-all` | `[TBD]` |
| Android `:app:testDebugUnitTest :app:assembleDebug` | NOT RUN (Android SDK / JDK 17 env unavailable in sandbox) |
| Full 10k S2 frozen-vector benchmark | PASS (BGE `6,161/10,000` +13.79pp, P95 `94.00ms`; Qwen3 `6,442/10,000` +8.78pp, P95 `77.70ms`) |
| `field-check.mjs` (24×2, real `bge-small-zh` ONNX) | **28/48 → 30/48 (+2 gain, 0 loss)** *(3 abstain→answer diffs incl. `zh/no-shared-link` idx=10 fwd, 0 credit)* |
| LoCoMo Cat-5 replay / `check-hosts.mjs` | pending Wave 5 re-run |
| Codex GPT read-only independent red-team audit | `[TBD]` |

## Known Limitations & Follow-Ups
- `langcore-live2d-studio` packs require a V5 Desktop playback decision (ADR Option A vs Option B).
- Android Kotlin changes were statically audited but not compiled via Gradle in this environment.
- Pre-existing Rust 1.100 clippy lints remain in untouched legacy `aurabot`/`kernel` files outside this release's edit scope.
