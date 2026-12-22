# acp-harness — AgentSoul v4 通用标准 ACP v1 多后端接入插件

遵循 AgentSoul **HPA v1.2** 插件架构规范的零依赖通用 **ACP v1 (Agent Client Protocol)** 适配插件。
无需另开独立前端，直接将所有支持标准 ACP v1 的 CLI / Agent 后端接入 AgentSoul 默认会话。

## 核心特性
- **多后端统一接入**：内置自动只读探测常用标准 ACP v1 后端（`antigravity` / `claude-code` / `codex` / `gemini-cli` / `opencode`），并支持通过 `<pluginDataDir>/backends.json` 或 `acp_register_backend` 工具零代码添加任意自定义 ACP v1 后端。
- **直接融入 Soul 默认会话**：所有可用 ACP 后端的模型自动并入 Soul 默认模型下拉框；流式正文、思考链、工具调用、图片附件、运行中 Steer 与优雅中止全部走 Soul 原生 `/api/turn` 与 `/api/harness/*` 通道。
- **统一权限档位与审批闭环**：完全跟随 Soul 核心设置页「新会话默认权限档位」及默认对话窗会话权限选择器（`default` / `accept-edits` / `auto` / `plan`），外部后端的 `session/request_permission` 与 `elicitation/create` 请求自动通过 Soul 统一的待答卡片（`/api/questions` + `/api/answer`）呈现并实时放行。
- **记忆与安全**：回合内容原样落盘进 Soul 真会话并纳入 ECHO 记忆与检索；全程仅走官方标准 stdio JSON-RPC 2.0，不接触、不存储任何外部登录凭据或 token。

## 自定义 ACP v1 后端配置示例
在插件数据目录 `<pluginDataDir>/backends.json` 中追加（或调用 `acp_register_backend`）：

```json
{
  "backends": [
    {
      "id": "my-acp-agent",
      "name": "My ACP Agent",
      "command": "my-agent-bin",
      "args": ["acp"],
      "enabled": true
    }
  ]
}
```

## 开源致谢 (Acknowledgments)
本插件的 ACP v1 协议状态机、配置分类归一化（`thought_level -> effort`、`mode -> permission`）、
多后端 Profile 注册表以及 Windows 原生子进程环境净化思路，参考了开源项目
[anywhere-labs/Agents-Anywhere](https://github.com/anywhere-labs/Agents-Anywhere)（Apache-2.0 License）的 ACP Runtime 架构设计。
