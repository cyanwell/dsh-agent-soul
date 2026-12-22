# ISSUE-20261208-02：DejaVu 3.0 宿主 Hook 未携带 `x-soul-token`，在 `2.4.x` 鉴权下静默 `401`

- **严重程度**：P1（跨对话 DejaVu 卡片沉淀与连续性注入在生产环境静默失效）
- **影响版本**：`AgentSoul 2.4.0` 正式包、`origin/v4main@30f222a`（含 `release(2.4.1) dfe575e` 仍未修复）
- **归属**：总装组 / DejaVu 插件维护
- **当前状态**：`Open`（等待总装组或插件维护线修复）

## 1. 现象

在 `2.4.0` 启用本地回环鉴权（`src/web/auth.mjs`）后，所有对 `POST /api/dejavu/*` 的写请求必须携带有效的 `x-soul-token` 请求头，否则 Core 返回 `401 Unauthorized`。
但插件仓库自带的宿主 Hook 未发送 `x-soul-token`，且捕获非 `2xx` 后静默 fail-open，用户无明显报错感知，导致：
- Antigravity 侧 `pre-invocation` 无法从 `/api/dejavu/inject` 或相关接口正常读写；
- DSH 侧 `reflection.js` 写回反思/事件时被 Core 拒绝（`401`）。

## 2. 精确源码证据（核验自 `origin/v4main@30f222a`）

1. `plugins/dejavu/hosts/antigravity/pre-invocation.mjs`：
   ```js
   const res = await fetch(url, {
     method: 'POST',
     headers: { 'Content-Type': 'application/json' },
     body: JSON.stringify(body),
   });
   ```
   未读取 `process.env.AGENT_SOUL_TOKEN` 或 `<AGENT_SOUL_HOME>/data/token.txt`，也未设置 `x-soul-token`。
2. `plugins/dejavu/hosts/dsh/reflection.js`：
   同样仅携带 `Content-Type: application/json`，未携带 `x-soul-token`。

## 3. 最小复现步骤

1. 启动带 `data/token.txt` 的 `AgentSoul 2.4.0` / `v4main@30f222a` Core。
2. 直接触发 `plugins/dejavu/hosts/antigravity/pre-invocation.mjs` 或 `plugins/dejavu/hosts/dsh/reflection.js`。
3. 观察 Core HTTP 访问日志或 Hook `res.status`，可见请求返回 `401`。

## 4. 建议修复方案

在两个宿主 Hook 中增加轻量的运行时 token 解析 helper（零硬编码绝对路径、绝不打印 token）：
1. 优先读取 `process.env.AGENT_SOUL_TOKEN`；
2. 若未设置，根据 `process.env.AGENT_SOUL_HOME`（或 Hook 目录向上推导应用根目录）读取 `<root>/data/token.txt` 并 `trim()`；
3. 若解析到非空 token，在 `fetch` headers 中附加 `'x-soul-token': token`；
4. 补充对应 Node 单测，验证在 `auth.mjs` 启用 token 校验时 Hook 请求能返回 `200` 而非静默 `401`。
