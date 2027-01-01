# ADR: `langcore-live2d-studio` Desktop Viewer Bridge & License Boundary

- **Status**: Proposed (decision deferred to V5; safe provenance-gated adapter landed in `4.6.5-preview.3`)
- **Date**: 2027-01-01
- **Scope**: `src/web/live2d-import-executor.mjs`, `src/web/live2d-pet-http.mjs`, `native/agent-soul-desktop/src/live2d.rs`, `native/agent-soul-desktop/src/soulrig_stage.rs`

## Context

During `4.6.5-preview.3`, we evaluated integrating AI-girl Live2D character packs from `https://github.com/Misakago/langcore-live2d-studio` into AgentSoul's Live2D pipeline. Two hard constraints were identified before implementation:

1. **License boundary (`docs/ui-constitution-v1.md` Rule 5 Hard Gate C)**
   - Upstream code (`Misakago/langcore-live2d-studio`) is licensed under **`AGPL-3.0-only`**, which is incompatible with direct bundling inside AgentSoul.
   - Upstream character packs under `public/characters/` (DeepSeek 娘 "溟月", Grok, Qwen, 语核酱, etc.) are licensed under **`CC BY-NC-ND 4.0`** (NonCommercial + NoDerivatives) or creator-specific fan-artist terms. AgentSoul **MUST NOT** bundle, derive, or redistribute these assets in git or release archives.
2. **Format / Renderer mismatch**
   - Upstream packs use Schema v2 (`rig.json` + `pack.json` + 39–47 pixel-aligned RGBA PNG layers) targeting a custom TypeScript/WebGL2 `4×4 cubic Bézier` FFD + stencil `clipBy` + `Physics3` runtime.
   - Rust Desktop (`native/agent-soul-desktop/src/live2d.rs` and `soulrig_stage.rs`) supports `.soulrig` / `.microrig` / portrait slices and does **not** ship a WebGL2 FFD renderer or AGPL runtime code.

## Decision Landed in `4.6.5-preview.3`

- **Zero bundling**: No `AGPL-3.0-only` code and no `CC BY-NC-ND 4.0` artwork are added to the repository or release artifacts.
- **Provenance-gated local-pack importer**: `src/web/live2d-import-executor.mjs` (`detectLangcorePack`) accepts **only** user-supplied local packs containing `rig.json`, `pack.json`, `parts/*`, and a mandatory `LICENSE.md` recording `{ license, sourceUrl, author }`.
  - `NON_REDISTRIBUTABLE_LICENSE_RE` is cross-checked against **both** the declared `pack.json` license field and the raw `LICENSE.md` text so a conflicting permissive declaration cannot downgrade a restricted pack.
  - Imported packs are staged atomically with Zip Slip / symlink / Zip Bomb / extension / magic-byte guards and rollback on error, and persist `redistributionAllowed: false`, `localOnly: true`, `desktopBridgeRequired: true`, and sanitized `provenance` into `catalog.json`.

## V5 Options for Rust Desktop Playback

| Option | Description | Trade-offs |
| :--- | :--- | :--- |
| **A. Isolated local WebGL2 viewer bridge** | Render user-supplied local packs inside an isolated external/webview bridge process with zero bundling and explicit user-supplied runtime boundary. | Fastest path to full visual fidelity for Schema v2 FFD + `Physics3`; requires IPC bridge, separate runtime lifecycle, and careful license isolation if any external player is referenced. |
| **B. Clean-room native SoulRig IR adapter** | Implement a clean-room parser converting Schema v2 layer/deformer metadata into AgentSoul's native `SoulRig` / `MicroRig` IR for rendering inside `soulrig_stage.rs`. | Best native GPU/0Hz-idle integration and zero external runtime; higher engineering cost and must verify whether converting a `CC BY-NC-ND` pack at runtime stays strictly local, non-persistent, and non-redistributed (NoDerivatives caution). |

## Consequences

- `4.6.5-preview.3` unblocks local Live2D imports (fixing the prior `503 EXECUTOR_UNAVAILABLE` gap) while maintaining strict copyright compliance.
- Rust Desktop UI honestly surfaces `desktopBridgeRequired: true` until V5 selects Option A or Option B.
- All code and release gates remain free of `AGPL-3.0-only` code and `CC BY-NC-ND 4.0` assets.
