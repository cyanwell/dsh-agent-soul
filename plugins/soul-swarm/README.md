# Soul Swarm —— AgentSoul v4 通用多路并发底座插件

- **插件 ID**：`soul-swarm`
- **版本**：`0.4.1`
- **协议**：MIT（详见 [LICENSE](./LICENSE)）
- **依赖**：零第三方运行时依赖（纯 Node.js ESM）

## 核心能力

1. **统一多宿主执行适配器**
   - `dsh`（通过 AgentSoul ControlHub 桥接，支持按需创建/销毁子会话、scoped tools 与免费挂起）
   - `antigravity`（通过 `agy-agent-soul-bridge` 投递与回收）
   - `soul`（AgentSoul 原生会话运行时）
   - `external`（外部/人工或自定义宿主占位）
2. **协作板与花名册（`board.jsonl` + `roster`）**
   - 分频道消息板、自动 `@mention` 路由唤醒、并发槽排队与按需热切换模型。
3. **三道硬护栏 + 7 类行为监督监视器**
   - 并发上限（默认 6，硬上限 12）、层级嵌套深度上限（默认 3）、单成员轮次与 token 预算保护。
   - 内置行为监督看门狗（推理死循环、工具重试空转、输出停滞、超时无响应等 `attention` 告警）。
4. **共享服务与接口**
   - 导出共享服务 `swarm`（供 `agent-committee` 等上层编排插件依赖）。
   - 提供 10 个 MCP 工具（`swarm_create` / `swarm_add` / `swarm_status` / `swarm_post` / `swarm_board` / `swarm_wake` / `swarm_switch_model` / `swarm_kill` / `swarm_ack` / `swarm_inspect_trace`）。
   - 只读 HTTP 路由：`GET /api/p/soul-swarm/overview`、`GET /api/p/soul-swarm/swarms/:id`。

## 安装方式

将 `soul-swarm/` 目录复制到 `<AgentSoulDataDir>/plugins/soul-swarm/`，触发插件发现或重启 AgentSoul 核心即可激活。

## 运行单测

```bash
node --test ../test/swarm.test.mjs ../test/watchdog.test.mjs
```
