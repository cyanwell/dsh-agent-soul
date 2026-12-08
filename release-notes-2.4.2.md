# AgentSoul 2.4.2

发布日期：2026-12-08

> **版本定位**：原生 Rust 主题中心与第 8 套旗舰主题 **`11 · 双子星猫（Gemini Starcat）`** 正式落位、随包内置 83 图层 `gemini-starcat.soulrig` 活体模型、SoulRig v5 Phase 1/2 镜像合入、以及 Aurabot 全局桥接与多端双向联邦上线。

---

## 核心变更

### 1. 原生 Rust 主题中心 & 第 8 套旗舰主题 `11 · 双子星猫（Gemini Starcat）`
- **原生 Rust 桌面端主题中心（`native/agent-soul-desktop/src/theme_center.rs`）**：
  - 旗舰设计系统扩充至 **8 套内置主题**，新增 **`11 · Gemini Starcat（双子星猫）`**（WCAG 2.1 AAA/AA+ 双轨对比度门禁、双星环极光色板、`StageWidgetStyle::StarcatConstellation` 专属舞台饰件、随包 2K 底图 `backdrop-2k.webp` 与立绘 `stage-mascot.png`）。
  - 新增 **5 轴混搭覆盖（`ThemeOverrides`）**（配色混合、表面材质与模糊、底图模式与透明度、动效档位、字号缩放与形象联动），支持 `desktop-prefs.json` 原子持久化与 `onyx()` 实时色板路由。
  - 新增原生 `egui` 主题中心（Hero WCAG 实时读数、8 主题画廊卡片、实时预览底栏 + `Esc` 无损还原、5 轴细调抽屉、JSON 剪贴板导入导出与舞台联动），接入「设置 → 主题中心」、顶栏入口、左栏 Hub 与 `Ctrl+K` 指令台，并支持非阻塞 `/api/themes` 同步。
- **Web 主题中心（`/themes`，`src/web/themes.mjs` & `themes.html`）**：
  - 声明式 `agentsoul.theme/v1` 后端（WCAG 2.1 对比度门禁、`state.json` 原子写、导入/导出、资产魔数校验与 `AGENT_SOUL_READONLY=1` 只读门禁）。
  - 零闪烁 `theme-engine.js`、5 套表面材质（`theme-surfaces.css`）与 8 套内置主题跨 AppShell / Aurora / Onyx / Echo / Galaxy / Settings 统一联动。

### 2. 随包 83 图层 `gemini-starcat.soulrig` 活体与 SoulRig v5 Phase 1/2 镜像
- **主题级 `.soulrig` 自动发现与加载（`native/agent-soul-desktop/src/stage/mod.rs`）**：
  - 随发行包内置 83 图层验证版 **`assets/v22/themes/gemini-starcat/gemini-starcat.soulrig`**（`3.47 MB`）。
  - 扩展 `StageController::load_for_theme_slug` 与 `sync_stage_controller_for_theme` 自动按优先级发现主题内活体资产（`.microrig > .avloop > .soulrig > stage-mascot.png`），切换「双子星猫」主题即可由纯 Rust `ActorKind::SoulRig` 驱动追视、口型与动作。
- **SoulRig v5 Phase 1 & Phase 2 镜像同步（`native/studio-rig/`）**：
  - 同步镜像 3D `ProxyHeadShell`、XPBD + 胶囊碰撞器、12 类猫耳/尾巴/花边语义、2.5D GLSL 330 NPR 渲染器，以及 Phase 2 三视图融合与 60–90 层分解流水线（`multiview.rs`）。

### 3. Aurabot 全局工具桥接与多端双向联邦
- **Aurabot 全局桥接（`src/aurabot/adapter/`、`src/adapters/mcp-tools.mjs`、`src/security/write-manifest.mjs`）**：
  - 打通 `ctx.provide`、`mount.mjs` `services.tools` 注入与动态 MCP 透传，并在 `write-manifest.mjs` 为 `aurabot_*` 工具补齐显式写权限声明与白名单守卫，严格锁定社交会话边界。
- **多端双向联邦路由（`src/federation/`、`plugins/agy-agent-soul-bridge/`）**：
  - 支持 Native / Aurabot / Antigravity 双向联邦路由、QQ 来源自动回程，以及 `agy-agent-soul-bridge` 信箱工作区自动发现与双轨投递。

### 4. 发版打包硬断言升级
- `tools/make-dist.mjs` 便携包自检清单新增 `assets/v22/themes/gemini-starcat/{backdrop-2k.webp,stage-mascot.png,gemini-starcat.soulrig}` 强制存在校验，确保 83 图层活体资产与新版 `AgentSoulNative.exe` 完整随包交付。

---

## 实测验收清单

- `native/agent-soul-desktop` `cargo test --release --offline`：**259 / 259 PASS**（含 `test_gemini_starcat_bundled_soulrig_v5_loads_and_steps`、8 主题 WCAG 门禁与 `APP_VERSION == "2.4.2"`）
- `AgentSoulNative.exe`（`v2.4.2`）`--self-check`：**11 / 11 PASS**（8 套旗舰主题 + WCAG 2.1 门禁通过）
- Node 专项回归（`themes` / `aurabot-global-bridge-tools` / `federation-multidevice-bidirectional` / `payload-policy` / `release-version-consistency`）：**全部 PASS**
- `findUserPathsInBinary`（全部自家二进制）：**0 hits**
- `.githooks/privacy-guard.mjs --staged` & 整包隐私检查：**0 violations**
