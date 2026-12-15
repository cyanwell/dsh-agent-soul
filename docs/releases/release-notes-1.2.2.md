# AgentSoul 1.2.2

## 这是 1.2.1 的修复版

1.2.2 修复了 1.2.1 引入的启动回归。

## 修复

- 启动期 schema 迁移包 try/catch：损坏库或库被锁时打印「迁移跳过：<原因>」并继续启动，不再 exit 1。1.2.0 在相同条件下可正常启动，1.2.1 属回归。
- 首启种子接通：首次启动创建 `hub/SELF.src.md`、`hub/USER.md`、`hub/MEMORY.md`、`ledger/02-墨.jsonl` 与目录骨架（此前 `bootstrapDataRoot` 全库无调用，首启 `data/` 只有 24KB）。
- 数据库路径统一到 `resolveMetaDbPath`：core / MCP / 状态页此前三处解析顺序不同（`indexDbPath` 多了 `soulRoot/00-记忆库` 分支），`libraryDir` 为空时可能指向不同库；现已收敛为单一实现。
- `rescan-selftests-path` 测试不再依赖仓库已存在 `_selftest_logs` 目录（干净 clone 上不再必红）。
- 打包排除 `*.bak*`、`_bloomtest.html`、`_t3d.html`：`tools/payload-policy.mjs` 供 release 复制过滤与 make-dist 载荷检查共用，命中即拒绝打包。此前 1.2.1 包内含 56 个 `.bak` 备份文件。
- 删除 `echo-live` 中 `windowRuns / windowFailures / lastWindow` 的重复声明。

## 换气可观测性

换气巡视的落盘记录新增只读诊断字段（每会话 `level/median/window/longTurns/unknownWhy/readError` 与顶层 `unknownReasons`），用于区分「读不出推理」与「确实没有长推理」；**未改动任何阈值与判定逻辑**。

## 已知限制

- 窗口检索首次 62 秒未复现验证。
- `Atomics.wait` 期间 `/api/health` 会被阻塞（当前 0.05–0.2s，上限 5s）。
- 换气尚未有一次成功的干预回执：生产 288 次巡视均为 no-hot，未进入干预分支。

## 验证

- 启动迁移三场景实测：坏库 `file is not a database`、锁库 `database is locked`、正常库迁移 14/14；三场景进程均正常退出。
- 节点 selftest：本轮未运行。
