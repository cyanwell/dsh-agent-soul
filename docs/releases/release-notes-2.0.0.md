# AgentSoul 2.0.0

`2.0.0` 是 **AgentSoul v4 正式终极版（v4 Final）**，全面交付图记忆跨平台关系链网、四域无损分层存储、DSH 级 95–99% Prompt Prefix Cache、正式版 Harness 对话台（动态模型 + 5 档思考强度）、Soul Ark 灵魂方舟，以及拥有双世界主题与分层 Live2D 的纯原生 Rust GPU 桌面旗舰客户端 `AgentSoulNative.exe`。

特别感谢社区贡献者 `@moanlixin` 提交的 PR #37，已于本正式版中正式采纳并合入主线！

---

## 核心升级

### 1. 双世界原生 Rust GPU 旗舰桌面端（`AgentSoulNative.exe v2.0.0`）
- **两套完整世界观主题（UI 暗玻璃色板 + 宇宙/深海观测殿 + 舞台背景 + 5 态透明 Live2D 角色 + 差异化物理与粒子）**：
  - **墨曜蝶影 · Obsidian**：冰蓝渐紫长卷发、蓝紫晶蝶银链、墨曜天文书房与暖灯氛围、飞舞晶蝶群与月辉星盘；
  - **大肥鱼 · 深海鲸歌**：钴蓝波浪长发与弹性呆毛、鲸鳍耳与白围裙小蓝鲸、摇曳鲸尾、斜向深海丁达尔光束、晶莹气泡群与深海星潮观测殿；
  - 顶栏与设置画廊一键热切（300ms 丝滑交叉淡入），偏好自动持久化跨重启记住。
- **分层 Live2D 真实生命感三件套 + 主动记忆线索递送**：
  - 自然随机眨眼状态机（含 18% 偶发双眨）、流式回复实时口型能量驱动、柔和光标视线跟随；
  - 收到 HMM 主动记忆线索时由主题信使（晶蝶 / 小蓝鲸）递出可点击暗玻璃轻语气泡，点击直达 ECHO 原文。
- **系统托盘 + 全局 `Alt+Space` 灵犀极速唤起 + 迷你桌面伴随态**：
  - Win32 系统托盘常驻与全局 `Alt+Space` 跨窗极速唤起浮层（支持瞬间 ECHO 检索、双主题热切、伴随态切换与 7 大工作台直达）；
  - 迷你桌面伴随态（置顶精简 Live2D 舞台 + 一行速聊直连 Harness），工作时零打扰贴边伴随。
- **60FPS 交互式 3D 记忆星图 & 万行面板模块化重构**：
  - 将 10,637 行单体 `panels.rs` 拆分为 8 个清晰子模块（全部 `< 2,800` 行）；
  - ECHO 新增 **60FPS 交互式 3D 记忆星图**（360° 拖拽轨道旋转、滚轮缩放、鎏金 `mo_anchor` 恒星锚点、跨平台桥边流光、HMM 脉搏波纹、点击星点直开一手原文抽屉、试跑/实网织边一键触发）；
  - 同步落地 **HMM 候选《墨》一键审核队列** 与 **四域分层存储健康 & 无损库维护卡**。

### 2. DSH 级 95–99% Prompt Prefix Cache 与正式版 Harness 对话台对齐
- 彻底根治旧版 6 大缓存失效源：冻结静态前缀 `Slot ①+②+③`、规范排序 `tools[]`、Sticky Append-Only Epoch 替代每步滑动折叠、Anthropic 3 处原生 `cache_control: ephemeral` 断点、OpenAI/DeepSeek `stream_options: { include_usage: true }` 与 400 自动降级、精确拆分 `cacheRead / cacheWrite / cacheMiss / cacheHitRatio`；
- 原生对话台新增 **按供应商分组的模型选择器** + **5 档思考强度（关闭 / 轻 / 均 / 深 / 极 → `off / low / medium / high / max`）** + **99% 前缀缓存实时仪表盘** + **星枢 6 槽位能量分布条** + **多代理递归子任务树**。

### 3. 图记忆 v2 跨平台推理关系链网（Stage 1）
- 在现有 `echo-graph.db` 无损兼容前提下织入三类高信噪比异构桥边：`mo_anchor`（《墨》恒星锚点）、`semantic_bridge`（高余弦相似度跨会话语义桥）与 `co_entity`（强工程实体共现桥，自动过滤高频停用枢纽）；
- HMM 扩散全面升级为异构边权传导 + 2 跳跨平台联想，新增隐式采纳正反馈（强化节点调用与边权）、连续忽略软阻尼（永不删原文）以及候选《墨》自动提炼队列（`promise` 承诺类型死守人签双闸红线）。

### 4. 四域无损分层存储与可回滚迁移引擎（Stage 2）
- 确立四域长远存储架构：热库 `meta.sqlite`（含 External-Content FTS5 消冗余）+ 独立向量库 `vectors.sqlite`（int8 4× 量化粗排 + float32 精排两阶段无损检索 + 废弃 `model_key` 审计回收）+ 唯一真相源图库 `echo-graph.db`（退役旧双轨冗余表）+ 只读季度归档分片 `archive/echo-YYYYQ#.sqlite`（透明 `ATTACH` 检索）；
- 配套 `tools/migrate-tiered-storage.mjs`（`--dry-run` / `--shadow` / `--apply` / `--rollback`），冷备份 + 5 项全量对账门禁，任一异常自动 fail-closed 不碰原库。

### 5. 无打扰跨平台伴随闭环、Soul Ark 灵魂方舟与应急健康页（Stage 3）
- 保持 42 个核心 MCP 工具零增殖，仅在 HMM `loaded/updated` 时无打扰附着极简 `_hmmChain` 增量回执，`held` 严格零字节；增强 SnowLuma `5099` WebUI + Hook 超时诊断探针；
- 新增 **Soul Ark 灵魂方舟**（设置页专属迁徙中心 + `/api/ark/{export,verify,import}`），深度递归剥离敏感凭据 + 落盘前正则零泄露强拦截 + 全文件 SHA-256 完整性清单与预演恢复；
- 保留 `< 4KB` 极简应急健康页 `/health-ui`，全部桌面富交互由纯原生 `AgentSoulNative.exe` 承载。

---

## 附件清单
- `AgentSoul-Setup-2.0.0.exe` — Windows 图形/静默一键安装器（默认主程序：`AgentSoulNative.exe v2.0.0`）
- `AgentSoul-2.0.0-portable.zip` — Windows 完整便携包（含 `AgentSoulNative.exe v2.0.0`、`agent-soul-kernel.exe`、双世界透明立绘与舞台资源、以及完整运行时）
- `AgentSoul-2.0.0-htmlpatch.zip` — 轻量资源与应急页补丁包
- `SHA256SUMS.txt` / `SHA256SUMS-2.0.0.txt` — 全量构建产物 SHA-256 校验清单
