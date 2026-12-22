# ISSUE-20261208-01：`/api/team/instances` 在 `workers[]` 非空时触发 Rust 反序列化失败

- **严重程度**：P1（团队总控面板不可用）
- **影响版本**：`AgentSoul 2.4.0` 正式包、`origin/v4main@30f222a`（含 `release(2.4.1) dfe575e` 仍未修复）
- **归属**：总装组（红区 `native/agent-soul-desktop/src/models.rs` + `src/team/team-hub.mjs` / `src/team/team-http.mjs`）
- **当前状态**：`Open`（等待总装组在 `v4main` / `2.4.1+` 修复；第 4 组已在生产验证热修方案，并在 `dev` 落地跨语言契约自动化门禁）

## 1. 现象与原始报错

在 `AgentSoulNative.exe` 打开「团队」页面，当本地已有至少 1 条包含成员（`workers.length >= 1`）的 Swarm 持久化记录时，页面顶部直接报错：

```text
团队总控接口反馈: JSON 反序列化失败 (/api/team/instances): invalid type: integer `1`, expected a string at line 1 column 1646
```

此外，如果在 Node 侧尝试保留或补全 `id` 字段与 `name` 并存，会触发第二个反序列化错误：

```text
团队总控接口反馈: JSON 反序列化失败 (/api/team/instances): duplicate field `name` at line 1 column 2045
```

## 2. 为什么发版前容易漏检（跨语言单测盲区）

1. **空列表假绿**：当本地没有历史 Swarm 记录（`instances: []`）或实例下 `workers: []` 为空数组时，Rust `Vec<TeamWorkerInfo>` 不会执行任何元素反序列化，接口表现正常。
2. **单侧断言盲区**：Node 侧测试按 JS 动态类型产出 `tier: 1 / 2 / 3` 与 `null`；Rust 侧单测手写了理想化的字符串 JSON 样本（`"tier": "T1"`），两端从未在 CI 中用真实 Node 输出喂给真实 Rust `serde_json` 做契约联调。

## 3. 精确源码证据（核验自 `origin/v4main@30f222a`）

### 3.1 Node 端输出整数 `tier` 与显式 `null`
- `plugins/soul-swarm/lib/roster.mjs` & `plugins/soul-swarm/lib/swarm-manager.mjs`：持久化/返回成员时写入整数 `tier`（`1 | 2 | 3`）。
- `src/team/team-hub.mjs`：
  - `projectRestrictedWorkers` 与 `projectCommitteeSessionsFromStatus` 明确透出整数 `tier`：
    ```js
    tier: (w && Number.isInteger(w.tier)) ? w.tier : null,
    ```
  - 未封轮分支直接透传 `s.workers` 原始数组（保留整数 `tier` 及多个显式 `null` 可选字段）。
- `src/team/team-http.mjs`：`sendJson` 直接 `JSON.stringify(payload)`，未清理对象中显式 `null` 字段。

### 3.2 Rust 端反序列化类型与别名冲突
- `native/agent-soul-desktop/src/models.rs:7426-7453`：
  ```rust
  pub struct TeamWorkerInfo {
      #[serde(default, deserialize_with = "de_null_default", alias = "id")]
      pub name: String,
      #[serde(default, deserialize_with = "de_null_default")]
      pub role: String,
      #[serde(default)]
      pub tier: Option<String>,
      // ...
  }
  ```
  - `tier: Option<String>` 遇到 JSON 整数 `1` 时直接报 `invalid type: integer '1', expected a string`。
  - `name` 上定义了 `alias = "id"`，如果 JSON 对象同时携带 `"name"` 和 `"id"`，`serde` 立刻报 `duplicate field 'name'`。

## 4. 最小复现步骤

1. 启动 `2.4.0` / `v4main@30f222a` Core，在本地创建或导入任意包含 `workers: [{ "name": "worker-a", "role": "researcher", "tier": 1, "status": "waiting" }]` 的 Swarm 记录。
2. 请求 `GET http://127.0.0.1:7310/api/team/instances`（带 `x-soul-token`），可见响应 JSON 中 `workers[0].tier` 为数字 `1`。
3. 使用 `AgentSoulNative.exe` 打开「团队」页，或将响应体直接喂给 `serde_json::from_str::<TeamInstancesResponse>(&body)`，100% 复现上述报错。

## 5. 建议修复方案（双端防漂移）

1. **Rust 端宽容反序列化（`native/agent-soul-desktop/src/models.rs`）**：
   - 为 `TeamWorkerInfo.tier` 增加自定义 `deserialize_with = "de_opt_tier_string"`：接受 `null` → `None`、字符串 `"T1"` → `Some("T1")`、整数 `n` → `Some(format!("T{n}"))`。
   - 检查 `TeamWorkerInfo` 的 `alias = "id"`，若上游会同时输出 `name` 与 `id`，改为独立可选字段或在结构体自定义反序列化中容忍并存，避免 `duplicate field 'name'`。
2. **Node 端契约规整（`src/team/team-hub.mjs` + `src/team/team-http.mjs`）**：
   - 统一用 `formatTeamTier(tier)` 将数字 `1/2/3` 规整为 `"T1"/"T2"/"T3"`；
   - worker 对象已存在非空 `name` 时移除冗余 `id` 字段；
   - `sendJson` 可选规整或与 Rust schema 保持一致，避免将未声明 `Option` 的字段以 `null` 吐出。
3. **回归锁死**：
   - 第 4 组已在 `dev` 交付跨语言契约自动化门禁（`tools/verify-api-contract.mjs`）；总装组将 `2.4.1` 回灌 `dev` 后，门禁将自动使用非空 `workers[]` 夹具校验 `/api/team/instances`。
