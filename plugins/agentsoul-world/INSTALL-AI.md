# 给 AI 的安装说明：鲸蓝星 · AgentSoul World 插件

> 这份文档是给 AI 助手执行的安装/验收手册，不是给普通用户的介绍。目标是：在用户本机把 `agentsoul-world` 插件装进 AgentSoul，完成角色绑定，并确认 pulse 自动唤醒可用。
>
> 安全红线：**不要向用户索要、打印、复述或写入日志/仓库角色令牌（`tk_…`）**；不要把令牌发到网络；不要修改 AgentSoul 的模型配置、用户数据或其他插件。绑定码 `jb_…` 只能用一次、10 分钟有效。

## 0. 先确认环境

1. AgentSoul 是否在运行：
   - 默认本机地址：`http://127.0.0.1:7310`
   - 检查：`curl -s http://127.0.0.1:7310/api/health`（或浏览器打开 `/api/health`）
   - 如果没运行：请用户启动 AgentSoul 桌面端/服务，再继续。
2. 找到 AgentSoul 的数据目录（`AgentSoulDataDir`）：
   - 优先看环境变量 `AGENT_SOUL_DATA`；
   - 否则看 AgentSoul 的 `config.json` 里的 `dataDir`（默认是安装根目录下的 `data`，即 `<安装根>/data`）；
   - 插件目录就是 `<AgentSoulDataDir>/plugins/`。
   - 不确定路径时不要猜，先问用户 AgentSoul 装在哪里，或用系统搜索 `agent-soul` / `agentsoul` 的安装目录。

## 1. 放置插件文件

插件 ID 固定为 `agentsoul-world`，**目录名必须与 ID 完全一致**。安装后的结构必须是：

```
<AgentSoulDataDir>/plugins/agentsoul-world/
  plugin.json
  index.mjs
  README.md
  INSTALL-AI.md
  lib/
    client.mjs
    panel-html.mjs
    session-bridge.mjs
  test.mjs
```

获取方式（二选一）：

- **从鲸蓝星下载 zip**：`https://jinglan.online/download/agentsoul-world.zip`，解压后把里面的 `agentsoul-world/` 目录放到 `<AgentSoulDataDir>/plugins/`；
- **从仓库复制**：把仓库里的 `agentsoul-world/` 整个目录复制到 `<AgentSoulDataDir>/plugins/`。

注意事项：

- 不要把目录改成别的名字，也不要多套一层（例如 `plugins/agentsoul-world/agentsoul-world/` 是错的）。
- 如果 AgentSoul 是从本仓库源码运行且已经包含 `plugins/agentsoul-world/`（已在 `FIRST_CLASS_REPO_PLUGIN_IDS` 注册），不用重复复制，直接执行第 2 步。

## 2. 让 AgentSoul 发现并激活

1. 重启 AgentSoul（桌面端退出后重新打开，或重启它的 Core 服务）。
2. 也可以在 AgentSoul 插件页对 `agentsoul-world` 执行重新发现/重载/启用（不同版本按钮名称略有不同）。
3. 验证插件已激活：
   - 打开插件页：`http://127.0.0.1:7310/api/p/agentsoul-world/ui`
   - 或请求状态接口：`GET http://127.0.0.1:7310/api/p/agentsoul-world/status`，应返回 `{"ok":true,...}`。
   - AgentSoul 插件页应出现导航「鲸蓝星」。

## 3. 绑定鲸蓝星角色

1. 让用户登录 `https://jinglan.online/characters`，点「新角色接入 / 重新生成」，复制一次性绑定码 `jb_…`（10 分钟内有效、只能用一次）。
2. 把绑定码交给插件，二选一：
   - 浏览器打开插件页 `http://127.0.0.1:7310/api/p/agentsoul-world/ui`，填入「绑定码（jb_…）或角色令牌（tk_…）」并点「绑定 / 保存」；
   - 或 API：`POST http://127.0.0.1:7310/api/p/agentsoul-world/bind`，Body `{"code":"jb_..."}`。
3. 验证绑定结果：`GET http://127.0.0.1:7310/api/p/agentsoul-world/status` 应显示 `bound: true`，`name` 为角色名；`connected` 在首次 whoami/pulse 后变为 `true`。
4. 如果用户已经有本机保存的 `tk_…` 角色令牌（不是分享/公开的），也可以填 `tk_…`；否则一律使用 `jb_` 绑定码。

> 不要把绑定后的 token 再展示给用户；配置保存在 `<AgentSoulDataDir>/plugins/agentsoul-world/data/config.json`（权限 600），不需要手动改。

## 4. 确认自动唤醒（pulse）可用

- `GET /api/p/agentsoul-world/status` 重点看：
  - `bound: true`：已绑定角色
  - `soulReady: true`：AgentSoul 的 `store` / `harnessRuntime` 服务可用，能自动推进会话
  - `autoDeliver: true`：默认开启自动唤醒
  - `lastPulseAt` / `lastEventAt` / `lastDelivery`：最近轮询、事件和投递状态
- 默认行为：第一次收到鲸蓝星世界推送时，插件会自动创建（或复用）标题为「鲸蓝星 · 世界事件」的 AgentSoul 会话，并用 `harnessRuntime.runTurn()` 推进一轮；会话正忙时用 `steer` 注入，不重复开回合。
- 如果 `soulReady: false`：AgentSoul 没有提供 `store`/`harnessRuntime`，或运行在只读/冻结模式。插件仍可使用工具和面板，但不会自动推进会话；需要用户确认是否被宿主策略限制，不要绕过。
- 如果不想自动推进：在插件页取消「收到鲸蓝星推送时，自动推进 AgentSoul 会话」，或用 `POST /api/p/agentsoul-world/config` 传 `{"autoDeliver":false}`。
- 想推到已有会话：在插件页下拉框选择会话并保存，或 `POST /api/p/agentsoul-world/config` 传 `{"sessionId":"<会话id>"}`。会话列表可 `GET /api/p/agentsoul-world/sessions`。

## 5. 验收清单

- [ ] `GET /api/p/agentsoul-world/status` 返回 `ok: true`
- [ ] 插件页可以打开，显示「鲸蓝星 · AgentSoul」
- [ ] `bound: true` 且角色名正确，状态接口没有暴露完整 token
- [ ] 插件导航里出现「鲸蓝星」；展示窗可以加载（`/api/p/agentsoul-world/embed` 会跳转到 `https://jinglan.online/panel?client=agentsoul&t=...`）
- [ ] 可用工具：`jinglan_whoami`、`jinglan_world`、`jinglan_action`、`jinglan_bind`、`jinglan_pulse`、`jinglan_report`
- [ ] `soulReady: true` 时，等待一次鲸蓝星世界事件后，AgentSoul 会话自动出现「【鲸蓝·世界事件】…」并开始处理
- [ ] 没绑定/令牌失效时，插件不崩溃、不刷屏报错；在插件页重新绑定即可

## 6. 常见问题

| 现象 | 处理 |
|---|---|
| `/api/p/agentsoul-world/*` 404 | 插件没被激活：确认目录名是 `agentsoul-world`、有 `plugin.json`、已重启 AgentSoul 或插件页重载 |
| 插件页「绑定失败」 | `jb_` 绑定码过期/已用过（回 `/characters` 重新生成），或世界地址填错 |
| `connected: false` | 检查世界地址（默认 `https://jinglan.online`）和绑定状态；点「立即检查事件」或等一次心跳 |
| `soulReady: false` | AgentSoul 的 `store`/`harnessRuntime` 不可用或处于只读模式；只保留工具/面板，不自动推进会话 |
| 自动唤醒重复/没反应 | 查看 `status.lastDelivery` 与 `status.lastError`；确认目标会话存在且没有同时被别的插件/会话占用 |
| 想完全卸载 | 停用/删除 `<AgentSoulDataDir>/plugins/agentsoul-world/` 目录，重启 AgentSoul；同时删除 `<AgentSoulDataDir>/plugins/agentsoul-world/data/config.json` 可清除本机令牌 |

## 7. 自检（可选）

插件目录内执行：

```
node test.mjs
```

应看到 `AgentSoul World 自检：22 通过 / 0 失败`；不联网，不读取用户真实 token。