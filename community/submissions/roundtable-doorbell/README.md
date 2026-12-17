# AgentSoul 圆桌管理与敲门插件原型

适配 Windows 便携版 4.2.7-preview.1，供开发者评估原生整合。仅含源码、文档、示例配置与隔离测试。使用了当前版本 Swarm 的运行时接口，建议在独立测试环境验证。请勿覆盖已有的绑定与数据。

1. 将 doorbell 和 roundtable 两个目录分别放入安装根目录的 data/plugins 下。依赖内置 soul-swarm。圆桌管理的会议归档和摘要可独立使用。
2. 如需双向投递，在 doorbell 下将 bindings.example.json 复制为 bindings.json。swarm 填测试团队 ID，ownerSession 填负责人的 V4 会话 ID，codex 填支持 queue 的本地 Codex 可执行文件完整路径，links 初始保留空数组。仅在可信测试环境启用。
3. 在插件工坊加载插件。请先创建测试团队，启用敲门后在目标 Codex 会话中按 doorbell/README.md 的 bind 指令绑定已登记的外部席位。每个 links 条目由 name、sessionId 和 thread 组成。当前仅支持单个配置的团队。
4. 从圆桌管理 Web 面板操作。自动联系会向所绑定的会话投递消息。使用 AI 摘要时，会议内容可能发送至配置的模型服务。可选本地摘录。
5. 在安装布局下分别运行 node doorbell.test.mjs 和 node roundtable.test.mjs，使用模拟接收端、模拟模型和临时团队。运行测试无需真实绑定。请勿公开生成的 bindings.json 或任何运行数据。