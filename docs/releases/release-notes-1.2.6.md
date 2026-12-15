# AgentSoul 1.2.6

## 主要更新

1. **Rust 原生内核加速（`native/agent-soul-kernel`）**
   - 编译产出自包含 `bin/agent-soul-kernel.exe`（Axum + Tokio），通过本地 Keep-Alive 客户端 `src/native/kernel-client.mjs` 承接 `/api/overview`、`/api/organs`、`/api/diagnose`、`/api/sessions`、`/api/search` 与实时流式扫描；二进制不可用时自动平滑回退到非阻塞 JS 实现。
2. **多厂商 / 多协议嵌入式 LLM**
   - `src/llm/providers.mjs` + `src/llm/client.mjs` 支持 `openai`、`anthropic`、`gemini` 三协议、多厂商配置（`llm.providers`）、逐次调用指定 provider/model 及多模态图像输入；面板接口新增 `GET /api/llm/providers` 与 `GET /api/llm/models`。
3. **Aurabot 全权原生接管与 Antigravity 接入**
   - 默认运行模式 `native`（`src/aurabot/adapter/native-runtime.mjs`）直接绑定 v4 `SessionStore`、`AgentLoop`、`ToolRegistry` 与原子持久化工作区注册表，脱离对外部宿主桥接的强制依赖。
   - 新增 Antigravity 会话增量同步与状态 UI 多宿主呈现。
4. **隐私清理、自动脱敏 Git 代码闸与打包校验墙**
   - 重写通用模板 `seed/SELF.src.md`，清洗仓库内所有个人账号 ID、群号、昵称及本机绝对路径，并将个人开发目录外置至本机 `~/.config/agent-soul/dev-paths.json`。
   - 强化 `tools/payload-policy.mjs` 与打包器（`release.mjs` / `make-dist.mjs` / `package.mjs` / `verify-payload.mjs`），拦截 `_tmp-*`、日志、备份与运行时机密；升级 `.githooks/privacy-guard.mjs` 支持提交前自动脱敏与硬阻断校验。
