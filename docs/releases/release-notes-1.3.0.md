# AgentSoul 1.3.0

AgentSoul v4 正式可用基座版本 —— 面向长期稳定运行、多平台宿主接入与社区合作开发的全面重整版本。

## 核心亮点

1. **Rust 原生内核深度重整与 WebView 性能解放（`native/agent-soul-kernel` v0.2.0）**
   - 全面切换 `parking_lot` 消除锁中毒 panic；解除 `overview` 读锁同步磁盘 IO 阻塞；采用 `Arc` 零双倍内存拷贝与 `pending_pushes` 队列确保并发建库不丢帧。
   - 实现与 JS 一致的中文 2-gram + 英文分词相关性打分，对齐 `SessionMeta` 字段；`diagnose.rs` 改为强类型流式解析 + RAII 释放 + 64 条 LRU 上限；显式 `--watch-stdin` 生命周期控制。
   - Node 端 `SessionStore` 新增 64MB 字节预算淘汰与尾部快读、`/api/organs` 2 秒单飞行缓存 + 并行 Rust 调度，彻底摆脱高内存与 12s 超时窘境。
   - 桌面壳 `AgentSoul.exe` 新增内置启动骨架页与 Windows JobObject 进程树联杀守护，杜绝白屏假死与孤儿进程。

2. **1.2.6 评审 P0/P1 全修复 & 白一花 9 处补丁全量落地**
   - 修复 `_docsize` 孤儿行掩盖缺失行、Anthropic 流式缺 `content_block_start` 吞字、`authStyle` 默认 `x-api-key`、`node:sqlite` 单入口架构（T2 PASS）、`echo-graph.mjs` 表名/健康探测、`portable.mjs` 空格/中文路径、7 处 `Math.max(...arr)` 栈溢出、`search-http.mjs` 缺 `import fs`。
   - 落地白一花 9 处生产补丁（`tailFrames` 默认 1000、`stripThinking` 防思考/摘要泄露、`promptContexts` 会话作用域隔离、`revalidateMs` + `retainOnly([])`、`stickers.collectFrom` / `randomFallback`）及 `engage.mjs` 清理泄漏。

3. **精选社区安全与工程加固（Co-authored-by: moanlixin）**
   - 隐私闸升级（`git -z` 中文路径、UTF-16 扫描、QQ 精准检测、保留本地动态规则）；手机 6 位一次性配对认证与 `host-guard` DNS 重绑定防护。
   - 同步引擎积压公平推进与写后提交游标；跨进程 `meta-lock` 协调 `index-autosync` 与 `echoLive` 写入；内置 Aurabot Native 稳健挂载与半挂载自动收尾；支持 Ollama / LM Studio / vLLM 本地模型免 Key。
   - 载荷白名单 `listPayloadFiles`、纯 POSIX `/` ZIP 条目断言、`SHA256SUMS.txt` 与可选 Authenticode 签名兼容。

4. **换气 S5 纯刹车边界 & 跨宿主安全红线**
   - 固化换气仅做停滞/死循环刹车（原创纯函数 `StallGuard` 工具死循环、文本周期复读与安全边界门控），绝不静默修改记忆/人格或混入长会话压缩。
   - 锁定跨宿主策略 `HOST_MUTATION_POLICY = 'read-only-proposal'`，严禁无人值守修改或重启外部宿主，仅输出只读诊断与人工审批提案。

5. **五平台宿主兼容基座（DSH / Antigravity / Claude Code / Codex / ZCode）**
   - 新增 `GET /api/harnesses`：本机自动探测、6 维能力矩阵与一键复制 MCP 配置（JSON / TOML / CLI）。
   - `ControlHub` 支持宿主能力声明矩阵，对不支持动作返回 `unsupported` 且不计入故障率；Antigravity 严格以 `transcript_full.jsonl` 为真源并标记 `host='antigravity'`。

6. **零构建「月曜星夜 × 墨曜玻璃」UI 重构 & 一镜到底双舞台（星系 ⇄ 可全动 Live2D）**
   - 彻底移除 24 个全屏 `filter: blur()` 显卡杀手节点与 20 秒冷启盲锁，补齐全部 6 个幽灵 CSS 变量，支持暗夜月曜 / 宣纸留白双主题。
   - 首页默认保持 3D 星系，顶栏一键一镜到底切换自研 36 切片 2.5D 可全动 Live2D 人物舞台（呼吸/发丝物理摆动/视线追踪/4 表情自然眨眼说话警觉/部位点击互动/6 维度推拉构图/角色导入热切换 + 预留 Cubism `.model3.json` 合作扩展插槽）。
   - 收敛并升级 6 大工作台（`/` `/chat` `/vital` `/echo` `/events` `/settings`）+ 3 步无脑首启向导（`/setup`）+ 手机配对管理（`/pairing`）。

7. **新老用户无脑安装与无损原地升级**
   - 双击 `AgentSoul-Setup-1.3.0.exe` 弹出极简墨曜图形安装向导：自动识别已安装旧版、升级前安全关闭旧进程、零损保留 `config.json` / DPAPI 密钥 / `data/` / `SELF.md`，并具备 `app/current.txt` 原子切换与失败自动回滚能力。
   - 根目录补齐 MIT `LICENSE` 与完整 `THIRD-PARTY-NOTICES.txt`。
