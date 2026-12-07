# AgentSoul 2.4.1

发布日期：2026-12-07

> **版本定位**：社区协作合流、Port `7310` 性能阻塞根治、Open Issues #43/#38 闭环，以及双仓协作规范与实测口径文档治理的稳定基线版本（面向所有协作者作为下一轮 PR 变基新基线）。

---

## 核心变更

### 1. 社区 PR #47 与 `dev` 成熟资产并入
- **合入 PR #47（`@moanlixin`，9 项已验证修复）**：
  - `studio-rig`（同步镜像至 `dsh-creative-studio`）：坏 `BlendLimit` 防 panic 与 `validate` 拒收、NaN `dt` 拦截防行为冻结、`elapsed` 升 `f64` 消除长时间运行停摆、手势槽交叉淡化 ±1.0 无空档与 14 处内置动作阶跃防闪现、动作层同层交叉淡出与离散参数过半切换；
  - 群聊事件合并窗口增加总时长硬上限（群 30s / 私聊 20s / 群被 @ 2s）并透传 `isMention`；
  - Aurabot 记忆检索按 `chatId` 隔离，杜绝跨群串话（向后兼容无 `chatId` 旧条目与 `qzone`）；
  - 网页形象资产响应加 `Content-Security-Policy: sandbox`、`X-Content-Type-Options: nosniff`，SVG 加 `Content-Disposition: attachment` 封堵同源存储型 XSS；
  - 插件热重载守卫拒绝借修改 `plugin.json` 从 `wasm` 降级至 `none` 或静默扩权。
- **合入 `echo` generation 0 会话名支持**：放宽 `tools/echo-live-sync.mjs` 会话文件名正则与版本号解析（`\.v([0-9]+)\.`）。
- **合入 Android 移动端底座 `mobile/`（9 commits）**：独立目录全自洽 Rust `soul-core` / `soul-llm` / `soul-ffi` + Kotlin/Compose 薄壳与 `mobile/UI-CONTRACT.md`。

### 2. Port `7310` 性能根治与 Control 桥修复
- **`soul_health` 零全量读盘快速通道（`src/adapters/mcp-tools.mjs`）**：彻底移除同步遍历全量会话调用 `SessionStore.load()` 导致的 40–55 秒主事件循环冻结，优先从 Rust kernel / 轻量元数据返回，2,200+ 会话下稳定 `< 20ms`。
- **`echo-live` 空源退避与写锁解耦（`src/organs/echo-live.mjs`）**：对空源（`E_NO_SESSIONS` / `E_UNEXPECTED`）启用 2m→5m→15m→30m 指数退避并在获取 `meta.sqlite.write.lock` 前做廉价目录签名预检，解耦 DSH 与 v4 源写锁生命周期。
- **`peer-watchdog-plugin` 异步化与节流（`src/plugins/peer-watchdog-plugin.mjs`）**：由每 30s 同步刷盘改为异步追加、里程碑节流与 2 MB 文件自动轮转。
- **`GET /api/sessions` 分页支持（`src/web/server.mjs`）**：支持 `?limit=` 与 `?offset=` 分页切片（不传参数保持向后兼容）。
- **`agy-agent-soul-bridge` 能力诚实声明（`plugins/agy-agent-soul-bridge/index.mjs`）**：按真实 `lsReady` 声明 `agy-session/deliver` 能力、状态变化主动重握手，并移除对 `UpdateConversation` 传 `prompt` 的无效调用。

### 3. Open Issues #43 / #38 闭环
- **#43**：补全 `plugins/dsh-agent-soul-bridge/package.json` `files[]` 中的 `soul-watchdog.mjs`、更新能力表文档；`src/organs/autonomy-host.mjs` 归一化 `session-` 前缀。
- **#38**：`src/db/echo.mjs` 与 `src/web/echo-query-http.mjs` 补齐 `v4log:` 指针在 `echo_words` 未命中时回退查 `frame_index` / `SessionStore` 原文，具备路径穿越防护与受众隔离校验。

### 4. 文档瘦身与多人协作规范落盘
- `README.md` 瘦身至清爽实测门面并清理所有偏高宣称；历史更新记录统一迁入 `CHANGELOG.md`，旧版发布说明归档至 `docs/releases/`，长篇专题拆至 `docs/BOOTSTRAP-PROMPTS.md`、`docs/ECHO-ARCHITECTURE.md`、`docs/RELEASE-GUIDE.md`。
- 落盘公开脱敏版 `CONTRIBUTING.md`，确立 `v4main` / `dev` 双分支守门机制、Rust-First 语言宪章、目录红绿灯与外部游戏插件适配契约。

---

## 实测验收清单

- `studio-rig`（AgentSoul）：**85 / 85 PASS**（库内 24 + 集成 61）
- 7310 性能与 Issues #43/#38 回归：**7 / 7 PASS**；聚合回归 **55 / 55 PASS**；`echo-live-selftest` **25 / 25 PASS**；`echo-mcp-selftest` **118 / 118 PASS**
- `release-version-consistency` + `payload-policy`：**PASS**
- `.githooks/privacy-guard.mjs --check-repo`：**0 violations**
