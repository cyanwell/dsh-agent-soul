# 智能体委员会（Agent Committee）—— AgentSoul v4 多智能体审议与 DAG 编排插件

- **插件 ID**：`agent-committee`
- **版本**：`0.4.2`
- **依赖插件**：`soul-swarm`
- **协议**：MIT（详见 [LICENSE](./LICENSE)）
- **依赖**：零第三方运行时依赖（纯 Node.js ESM）

## 核心能力

1. **三模式审议状态机 + Commit-Reveal 密封匿名讨论**
   - 支持 `blind_only`（纯盲审定案）、`blind_then_debate`（锚定盲审 + 分歧触发有限匿名讨论 + 终投）、`debate_then_vote`（盲立论 + 交叉质询 + 终投）。
   - 未封轮与决策前严格强制脱敏与别名隐藏（防锚定偏差、防时间侧信道、防提前窥票）。
   - 跨宿主 `actorToken` 签名凭证校验。
2. **AI 专家评审档案 + 本机 `SKILL.md` 预加载 + 双层返件格式**
   - 内置 5 类异种评审视角专家（`arch-reviewer` / `security-auditor` / `engineering-pragmatist` / `spec-critic` / `ux-reviewer`），支持在 `<pluginDataDir>/experts/*.json` 或 `config.json.experts` 热加载自定义专家档案，自由配对异构底模。
   - `skills[]` 支持显式 `SKILL.md` 路径或裸技能名自动发现，真实解析 YAML frontmatter 并按预算预加载核心方法论进入任务包（严格拦截非 `.md` 与凭据文件）。
   - 固定四票治理信封叠加可选专家深度载荷：`findings[]`（结构化分级缺陷，`critical` 触发分歧门控，`critical/high` 自动登记 Claim 供匿名质询）、`reportBody`（最高 24000 字 Markdown 报告侧车落盘，跨轮自动防失忆）、`artifacts[]`。
3. **三级权责编排 + 任务 DAG 写域互斥锁**
   - Tier 1（书记统筹与拍板汇报）→ Tier 2（责任委员督办与复核）→ Tier 3（执行工程师与零上下文独立审计员）。
   - 自动 Kahn 环检、路径穿越校验与 `writeScope` 并行写域互斥锁。
4. **0-Token 程序取证门与分级验收**
   - `quick-fix`（纯程序取证 + 测试命令验证直达 `DONE`）
   - `standard`（程序取证 + 零上下文独立审计 `CONFIRMED` 自动去重直达 `DONE`）
   - `architecture`（完整取证与审计证据包提交全员 `ACCEPTANCE`）
5. **只读监控面板 + 原生 GPU 监控台 + 21 个 MCP 工具**
   - Web 面板：`GET /api/p/agent-committee/ui`（及 `/committee`），含实时 SSE 推送、SVG 状态机图、DAG 拓扑、写域锁面板与决策后专家完整报告只读抽屉。
   - 只读 MCP 专家工具：`committee_experts`、`committee_read_reports`（密封态拒读，决策前匿名化）。
   - 只读 HTTP API：`GET /api/p/agent-committee/overview`、`GET /api/p/agent-committee/experts`、`GET /api/p/agent-committee/committees/:id`、`GET /api/p/agent-committee/committees/:id/reports/:memberId`、`GET /api/p/agent-committee/committees/:id/graph`、`GET /api/p/agent-committee/stream`。

## 安装方式

1. 确保 `soul-swarm` 已安装至 `<AgentSoulDataDir>/plugins/soul-swarm/`。
2. 将 `agent-committee/` 目录复制到 `<AgentSoulDataDir>/plugins/agent-committee/`。
3. （可选）在 `<AgentSoulDataDir>/plugins/agent-committee/data/config.json` 自定义默认用户称呼、本机技能搜索目录、自定义专家或工程师/审计员模型规格：

```json
{
  "userLabel": "用户",
  "skillInlineMode": "summary",
  "skillRoots": [],
  "defaultEngineerSpec": {
    "host": "dsh",
    "preset": "standard"
  },
  "defaultAuditorSpec": {
    "host": "dsh",
    "preset": "standard"
  }
}
```

## 运行单测

```bash
node --test ../test/committee.test.mjs ../test/v04-evolution.test.mjs ../test/ui-monitor.test.mjs ../test/experts.test.mjs
```
