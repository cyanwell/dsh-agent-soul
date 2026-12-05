# 既视感 3.0（DejaVu）—— AgentSoul v4 记忆激活与新会话连续性插件

- **插件 ID**：`dejavu`
- **版本**：`3.0.0`
- **协议**：MIT（详见 [LICENSE](./LICENSE)）
- **依赖**：零第三方运行时依赖（纯 Node.js ESM + 内置 `node:sqlite`，可选复用 AgentSoul 本地 `models/bge-small-zh` 向量模型）

## 核心能力

1. **认识卡常驻召回（< 30ms）**
   - `FilterV2` 输入去噪过滤器：自动拦截系统注入、唤醒、读文件、短确认句、UUID、过短/过长噪声。
   - 本地 `BGE-small-zh` CLS 池化向量常驻内存 + `s1 / z-score` 双阈值显著度判据。
   - 双重去重：同回合工具循环去重 + 同会话同卡冷却（每张卡每会话最多轻提示一次）。
2. **G7 量化冲突状态机与异步提炼工人**
   - 直接复用 AgentSoul v4 内置 `llm` 服务（零独立凭据管理）。
   - 支持时间半衰期衰减、Anti-Drift 静默漂移守卫、向量同向校验、半满预警与不可变历史版本链（一键回滚）。
   - `topic_seeds` 两级孵化池：新长期话题跨 2 个不同会话复现后才自动转正为正式认识卡。
3. **既视感 3.0 · 新会话一次性记忆初始化（Arm-and-Fire）**
   - 默认常驻「待命」，绝不对每个新会话盲目注入。
   - 支持三种来源：**最近主会话热尾** / **指定认识卡跨会话原文链** / **指定历史主会话**，所见即所得预览并可装填前微调。
   - 四道防抢铁闸：SQLite `BEGIN IMMEDIATE` 原子消费锁 + 新会话真身判据 + 子代理/委员会首句拦截 + 可选目标宿主锁定（`antigravity` / `dsh` / `soul` / `any`）。
   - **与 Harness `<runtime_tail>`（PR #39）的双通道分工**：
     - **新会话初始化（`dejavuContinuity`）**：仅在首轮一次性注入并作为**普通对话历史上下文**（并入首轮 `user` 轮次，不进 `<runtime_tail>`、不升格为常驻 `system`），之后与其余对话历史完全等同，触发压缩检查点或预算裁剪时按普通历史正常压缩。
     - **认识卡主动推送（`dejavu-card`）**：通过 `ctx.registerTailProvider` 接入 Harness **`<runtime_tail>` 临时包尾**（每回合仅步骤 1 召回一次并整回合冻结，不落盘、不污染历史、零破坏前缀缓存，下一回合自动失效；旧版无此钩子的宿主自动兼容跳过）。
4. **自带 Web 面板 + 原生 GPU 工作台 + MCP 工具**
   - Web 面板：`GET /api/p/dejavu/ui`（及 `/dejavu` 兼容入口）。
   - MCP 只读工具：`dejavu_recall`、`dejavu_status`、`dejavu_cards`、`dejavu_continuity_status`、`dejavu_continuity_preview`。

## 安装方式

1. 将整个 `dejavu/` 目录复制到 AgentSoul v4 的用户插件目录：
   `<AgentSoulDataDir>/plugins/dejavu/`
2. 在插件工坊触发「发现插件」或重启 AgentSoul 核心，插件将自动激活。
3. （可选）如需自定义发言人标签或过滤前缀，可在 `<AgentSoulDataDir>/plugins/dejavu/data/config.json` 创建配置：

```json
{
  "userLabel": "用户",
  "assistantLabel": "助手",
  "extraNonHumanPrefixes": [],
  "worker": {
    "enabled": true,
    "intervalSec": 300,
    "idleMinutes": 15
  }
}
```

### 数据隔离与老版本平滑升级

- **全新安装**：默认将认识卡与初始化装填态写入 `<pluginDataDir>/dejavu.db`，与 AgentSoul 核心库彻底隔离。
- **老版本平滑升级**：若同数据目录下已有 `echo-graph.db` 且包含既有 `belief_cards` 表，插件会自动复用该表，零迁移、零丢卡。

## 可选宿主薄壳接入

- **DSH 宿主**：参考 `hosts/dsh/reflection.js`（零依赖，仅向本机 `127.0.0.1:7310` 发起 fail-open 请求）。
- **Antigravity 宿主**：参考 `hosts/antigravity/`（`PreInvocation` 钩子，合并新会话初始化与常规认识卡召回）。

## Day 0 冷启动工具

```bash
# 1. 扫描 ECHO 索引中的干净历史主会话段
node tools/bootstrap.mjs --scan --db <path/to/meta.sqlite> --out segments.json

# 2. 将审核后的认识卡 JSON 计算 CLS 向量并导入数据库
node tools/bootstrap.mjs --apply cards.json --db <path/to/meta.sqlite> --target <path/to/dejavu.db>
```

## 运行单测

```bash
node --test test/dejavu.test.mjs
```
