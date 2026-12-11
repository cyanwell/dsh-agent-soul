# RFC · AgentSoul v3.3.0 超级进化与 v3.2.x 质量闭环总蓝图

> **文档性质**：正式架构立项与命题落盘书（先定案、后验真、再施工，绝不边想边写）  
> **日期**：2026-12-11  
> **基线版本**：AgentSoul `v3.2.0` + 官网 Open Memory Benchmark Kit `v2.0`（commit `1f5a4ce`）  
> **上游输入**：
> 1. 社区开发者基于 Benchmark Kit v2.0 协议的逐项口径对齐反馈（截图 3 项差异 + 官网中文平面 1 处标签微碰）
> 2. `AuraBot-认不出图的原因.md`（Rust `agent-soul-aurabot` 视觉/语音消费链断点溯源）
> 3. `AgentSoul-v3.2.0-顶栏错位反馈-2026-12-11.md`（`AgentSoulNative.exe` 原生自绘顶栏 5 项缺口与分组挤压）
> 4. `AgentSoul_3.2_三进制记忆融合企划书.md`（`ECHO-T0`：Rust 位切片三进制 Stage 0 + 精确 Float32 Stage 1 + `.tvec` 快照 + Hopfield 实时多跳）
> 5. `三进制确定性_Agent_Harness_架构设计说明书.md`（`T-Harness`：Prefix-Cache 友好 5 段式上下文编译 + `CompileManifest` + `FocusState` + HDC / 事件时间旅行）

---

## 一、评测体系 v2.0 社区对齐备忘与 v2.1 演进清单

### 1.1 官网前端 1 处极细视觉瑕疵（立即可修）
- **现象**：官网首页「中文长文 1,028 题」帕累托图中，`dsh-memu 1.3.1 99.5%` 文字左端 `"dsh-"` 轻微触碰 `灵枢 0.10.0` 的青绿圆点。
- **修法**：仅调整 `D:\AI\agentsoul-website\js\app.js` 中 `TEXT_OFFSETS.hive["dsh-memu-t1"]` 的 `<text>` 偏移与锚点（绝不移动任何 `<circle cx, cy>` 数据点），顺带随下一次小更新同步上线。

### 1.2 社区对齐反馈 3 项差异与协议立场

| # | 差异项 | 现状与成因 | 对齐策略与我方 v2.1 增强计划 |
|---|---|---|---|
| **1** | **LoCoMo-10 Cat-1~4 裁判提示词松紧不同** | 我方沿用 Mem0 论文（`arXiv:2504.19413`）原装裁判，确保与 Mem0 / Mem0-Graph / Zep / LangMem / RAG / OpenAI Memory 全部 8 条主流基线处于同一把尺子；社区自写 `JUDGE_CORE_SYS` 更严（通常低 1.5–3 pp）。 | ① 建议社区用套件内 `judge-prompts-and-metrics.mjs` 直接重判已有答案文件（免重跑答卷），即可公平入表；<br>② 同步建议社区用其严格裁判跑一条同模型 `Full-Context 28k` 锚点报 `%FC`，利用相对达成率天然消除裁判松紧差。 |
| **2** | **LoCoMo-10 Cat-5 对抗弃权（446 题）判法与旗舰档缺测** | 我方 v2.0 披露采用确定性英文正则 `isHonestAbstention()`（16 个拒答短语），且 ECHO 旗舰档该项诚实标 `null`（仅测了极速档 `74.89%`）。社区采用专门 LLM 裁判同时检测「是否拒答 + 是否复述陷阱词」，更严密。 | **采纳吸收**：<br>① 为 `ECHO v3.2 旗舰 (rerank)` 补跑 446 题 Cat-5，消除 `null` 空缺；<br>② v2.1 协议新增 **Cat-5 双口径并列**（确定性正则 + 防陷阱词复述 LLM 裁判），极速档与旗舰档同时报双口径。 |
| **3** | **同一系统在不同题库启用了不同写入架构** | 社区系统在 `LongMemEval_S` 为纯本地 `$0` 零云写（`local_zero_llm`, 95 档），但在 `LoCoMo-10` 离线调用了 `flash` 抽原子事实与常驻档案（`cloud_light_extract`, 45 档）。 | **坚持 v2.0「一档一行」铁律**：<br>同一系统开启/关闭离线云抽取本质上属于两个不同运行配置，应严格拆成两行独立录入（如 `*-zero-llm` 填 LongMemEval，`*-extract` 填 LoCoMo），绝不混标 `$0` 零写、绝不在雷达图上跨配置缝合。 |

> **待补充**：对方反馈标题写有「存在差异的 4 个点」，当前截图仅露出 1–3，第 4 点待收到后补录本节。

---

## 二、v3.2.x 一线体验止血清单（高优、明确可闭环）

### 2.1 修复 #1：打通 AuraBot Rust 多模态直传通道（对齐原版模型设置，告别假开关）
- **根因定位（已 100% 实证）**：
  - SnowLuma → OneBot → `native/agent-soul-aurabot/src/chat/inbound.rs` 已经完整解析并保存了 `images`、`stickers`、`records`（`InboundMediaSegment` 含 `file / url / summary / sub_type / emoji_id`）；
  - 但 `images` / `stickers` 仅写入 `Vec` 后全仓**无任何消费点**；`config.rs` 的 `model.vision` / `vision_model` 在 UI 能填能存能回写，但在请求构造路径上 **0 处读取**，导致用户填写后完全无效。
- **架构设计（拒绝多模型过度工程，对齐原版 AuraBot 单模型多模态直传）**：
  1. **对齐原版 AuraBot 模型选用与视觉设置**：不引入冗余的「主模型 + 视觉副模型转述」多模型链路——现代模型普遍原生支持多模态，只需对齐原版 AuraBot 的模型配置体验，让用户直接在 AuraBot 设置里选用支持多模态的会话模型并正确启用 `model.vision`（同时审计清理或对齐冗余无效的 `vision_model` 空壳输入框，彻底消灭“填了没反应的假开关”）。
  2. **媒体拉取、缓存与安全护栏**：在 `agent-soul-aurabot` 新增 `media_fetch` 模块，读取 `InboundMediaSegment.url`（兼容本地文件 / HTTP(S)），强制校验：
     - 体积上限（默认单图 `<= 6 MB`，单条消息最多 `3` 张，防大图 OOM）；
     - 超时控制（默认 `5s`，失败优雅降级为原占位符 `[图片]` / `[动画表情]` 并记入运行日志，不阻塞对话）；
     - MIME 白名单（`image/png`, `image/jpeg`, `image/webp`, `image/gif`）+ 按 URL/内容哈希做短期本地内存缓存（同张表情包复用不重复拉取）+ 防 SSRF 校验（放行 QQ/OneBot 媒体源）。
  3. **多模态直传 OpenAI 兼容 `messages`**：
     - 当 `model.vision == "on"` 或 `model.vision == "auto"` 且当前所选 AuraBot 会话模型支持视觉（对齐 `src/llm/providers.mjs` `inputModalities` + 用户自定义多模态开关）时，直接把拉取的图转 `data:image/...;base64,...`，拼为标准 `{ type: "image_url", image_url: { url } }` 内容块随文本一并传给当前会话模型；
     - `model.vision == "off"` 或所选模型未开启多模态时保留原占位符，且 UI 明确提示当前会话模型是否已启用视觉能力；
     - 语音 `records` 若暂不接 STT，在 UI 显式标注「语音转写暂未接入（预留）」。
- **验收标准（Pass Gate）**：
  - 给 AuraBot 发普通图片 + QQ 动画表情包，配置好支持多模态的会话模型后能直接看懂图意并自然回复；
  - 关闭视觉开关或图片下载失败/超限时优雅降级且运行日志可溯源，单元测试 100% 绿灯。

### 2.2 修复 #2：修复 `AgentSoulNative.exe` 原生壳顶栏错位与导航缺失
- **根因定位（已 100% 实证）**：
  - 原生壳在 `native/agent-soul-desktop` 中自绘顶栏，与 Web 端 `as-topbar` 出现两处漂移：
    1. 左侧导航组仅 5 项（`对话 / 灵境 / 记忆 / 团队 / AuraBot`），**缺少 `插件` 和 `设置`**（Web 端为完整 7 项）；
    2. 当前主题名（如 `星语猫娘`）紧贴在 `AuraBot` 后、与 `/极简模式 / 铺满全宽 / 悬浮桌宠 / Core / 仪表盘` 挤成一条无间隙胶囊，左右组之间缺少弹性留白与视觉分隔，导致主题名像“第 6 个导航页”。
- **修法**：
  1. 审计 `native/agent-soul-desktop` 顶栏源码，对齐 Web 端完整 **7 项导航**（`对话 / 灵境 / 记忆 / 团队 / AuraBot / 插件 / 设置`），并统一窄窗溢出折叠策略；
  2. 严格拆分为**左（品牌 + 7 项导航）— 中（弹性留白 `allocate_space` / `with_layout(right_to_left)`）— 右（独立工具组：带调色板图标的主题切换胶囊 + 极简/全宽/桌宠 + Core 状态 + 仪表盘 + 更多）**，消除一切粘连；
  3. 同步覆盖 21 套主题（重点验 `gemini-starcat`、`p3r-reload`、`horizon-porcelain`、`minimal-white`）与 `1280×720` / `1920×1080` 两种窗口宽度截图验收。

---

## 三、AgentSoul v3.3.0 超级进化架构评审：三进制融合与 Harness 升级

> **核心指导原则（单一真相源 + 实证先于代码）**：  
> 不被漂亮概念冲昏头脑，也不固步自封。对两份三进制文档做**外科手术式分层拆解**：区分「立即实证落地的核心引擎」「分波次吸收的高价值 Harness 特性」以及「明确克制、绝不推倒重来的红线」。

### 3.1 决策矩阵：吸收什么 vs 验真什么 vs 克制什么

| 层级 | 来源特性 | 裁决 | 核心理由与 AgentSoul 适配改造点 |
|---|---|---|---|
| **核心引擎 (Wave 1–2)** | `ECHO-T0`：Rust SIMD 位切片三进制 Stage 0 粗排 + 精确 Float32 Stage 1 精排 | **强烈立项（先 Phase 1 真库验真）** | 直击 ECHO 21 万→百万句窗的 3 大物理天花板（413–826 MB 内存、8.7s 冷启动、308ms 扫描），且不破坏 `meta.sqlite`、`echo-integrity`、《墨》与 CRAG。**必须补齐两处关键源码改造（见 3.2）**。 |
| **核心引擎 (Wave 2)** | `ECHO-T0`：`.tvec` 紧凑快照（`3^5 < 2^8` + $\mathbb{F}_3[x]$ CRC） | **强烈立项** | 严格定位为**纯派生可丢弃加速缓存**，文件头强绑定 `source_generation` + `model_key` + `dim` + `row_count`，把 8.7s 冷启动压到 `< 80ms`，绝不引入双真相源。 |
| **核心增强 (Wave 3)** | `T-Harness`：Prefix-Cache 友好 **5 段式上下文编译协议（CCP）** + **`CompileManifest`** + **`FocusState`** | **强烈吸收进换气 v3.1** | 与我方现有换气 v3.0 天然互补：稳定前缀前置大幅提升 DeepSeek 自动缓存命中率（直接省钱）；`CompileManifest` 让每轮注入了哪些记忆槽/多少 Token 100% 可回溯，根治“脏注入不可见”黑箱。 |
| **实验探索 (Wave 4)** | `ECHO-T0`：Modern Hopfield 一步多跳实时扩展（补 `echo-graph` 冷窗期） | **灰度实验 + 基准门禁** | 很有想象力，但存在拉起泛化噪声导致抗骗/弃权分下滑的风险。必须做成可控实验开关，在 **Golden 80 + Hive 1,028 + LongMemEval + LoCoMo** 全套基准实测「多跳增益 > 0 且误报/抗骗不退化」才转默认。 |
| **谨慎待验 (Backlog)** | `T-Harness`：HDC 字符 k-gram / 三元组位切片通道 | **后置对比验证** | 我方已有 FTS5 + 《墨》双时态账本，在中文与精确符号召回上已非常强（Golden 80 100%）。HDC 作为零 Embedding 精确补充是否有净增益，需后续拿同库 A/B 数据说话，不预先硬塞。 |
| **明确克制（不做）** | `T-Harness`：用独立 `events.tlog / ckpt.tbin` 替换 `meta.sqlite`；或在写入时引入云端 LLM 强制抽三元组 | **坚决拒绝替换** | ① `meta.sqlite` + SQLite `mo_ledger` 是跨宿主（AGY/DSH/QQ/Desktop）全忆底座，绝不推倒重造；<br>② **纯本地 `$0` 零云写（`local_zero_llm`, 95 分档）** 是 ECHO 在国际基准上的核心差异化王牌，绝不引入云端写费破坏定位。时间旅行（`Rewind / Fork`）如要做，应挂在 Harness 会话树层而非推翻底层记忆库。 |

### 3.2 对 `ECHO-T0` 企划书的两处关键工程补丁（源码级实测视角）

原企划书写得非常克制务实，但在落地到 AgentSoul `v3.2.0` 真实代码库前，必须先补齐两个在原稿里容易踩坑的硬工程细节：

1. **硬细节 ①：动态维度支持（绝不能写死 512 维）**
   - `v3.1.1+` 本机高配已经全面启用 **`Qwen3-Embedding-0.6B`（1024 维）**，低配仍支持 `bge-small-zh-v1.5`（512 维）及潜在 768 维模型。
   - 因此 `ternary_index.rs` 与 `.tvec` 文件头必须按 `(db_path_hash, model_key, dim)` 独立分片，支持任意 `64` 整数倍维度（`words = dim / 64`：512d = 8×`u64` / 128 B，1024d = 16×`u64` / 256 B）：
     - 对 21.1 万条 **1024d Qwen3** 向量：Float32 常驻需 **~826 MB**，位切片三进制仅占 **~53 MB**（同样 **15.6×** 内存压缩！），`.tvec` 落盘约 **43.3 MB**。
   - **同时修正一个容易忽略的点**：Qwen3-0.6B 与 bge-small 的各维度分布偏度可能不同，Phase 1 实测必须对 **512d 和 1024d 两个模型分别拟合最优稀疏阈值 $\gamma^*$ 与过采样窗口 $M \in \{2048, 4096\}$**。

2. **硬细节 ②：破解「Stage 1 精确 Float32 怎么既省内存又 `< 2ms`」的真实 IO 陷阱**
   - 如果 Stage 1 拿着 Stage 0 选出的 2048 个候选 ID 去 SQLite 执行 `SELECT vec FROM window_vectors WHERE id IN (...)`，SQLite 2048 次 B-Tree 随机点查往往需要 **10–30 ms**，会直接吞掉 Stage 0 的速度红利；而如果把 Float32 全常驻内存，又无法兑现 413–826 MB → 26–53 MB 的省内存目标。
   - **正确解法（双派生缓存协同）**：
     - 在 `<libraryDir>/ternary-cache/` 下并行维护一对**纯派生可丢弃文件**：
       1. `<model_key>.tvec`：紧凑 5-trits/byte 三进制索引，启动 `< 80ms` 解包进 Rust 内存位切片池（26–53 MB），供 Stage 0 SIMD `POPCNT` 全量粗扫（`< 1.5 ms`）；
       2. `<model_key>.f32mmap`：按连续行号 `row_idx` 紧密排列的只读 `Float32` 二进制镜像，Rust 侧通过 `memmap2` 只读映射（不主动 `mlock`），Stage 1 按 `row_idx * dim * 4` 做 2048 次定长偏移直接切片点积（零 SQL、零堆分配、OS 页缓存自动管理冷热页），既守住低常驻内存，又把 Stage 1 稳稳压进 `< 1.0 ms`！
     - 两份文件均强绑定同一 `source_generation` + `row_count` + `model_key`，任一代次不匹配或损坏即 fail-closed 瞬间回落旧路径并后台异步重建。

---

## 四、分波次施工路线与验收门禁（Execution Roadmap）

### Wave 0：止血与收口（`v3.2.1` 小稳定补丁，1–2 天）
- [ ] **官网微修**：修正中文 Hive 帕累托图 `dsh-memu` 标签轻碰 `灵枢` 圆点，并规划 v2.1 Cat-5 旗舰档补测（正则 + LLM 双口径）。
- [ ] **AuraBot 视觉闭环**：打通 `agent-soul-aurabot` `images / stickers` 下载、缓存与双通路（主模型原生多模态 + 独立 `vision_model` 转述），UI 清晰状态化，消灭假开关。
- [ ] **Native 顶栏修复**：补齐 `AgentSoulNative.exe` 完整 7 项导航与左右弹性分组，21 主题多分辨率截图验收。
- **Wave 0 门禁**：本地实测给 AuraBot 发图/表情包真能看懂 + Native 顶栏 7 项对齐无挤压 + 独立 QA 复检通过。

### Wave 1：ECHO-T0 科学验真先行（不写一行 Rust 之前先拿真数据说话）
- [ ] 编写 `tools/bench-ternary-recall.mjs`，直接在我方真实生产库上分别评测：
  - `bge-small-zh-v1.5 (512d)`
  - `Qwen3-Embedding-0.6B (1024d)`
- [ ] 网格扫描 $\gamma \in [0.5, 0.9]$ 与过采样窗口 $M \in \{1024, 2048, 4096\}$，输出完整实测报告：
  - **硬过关门槛**：Float32 精确 Top-100 重合率 **$\ge 99.5\%$**（Top-20 重合率 **$\ge 99.8\%$**）；
  - 若某模型在 $M=2048$ 未达标，直接定案采用 $M=4096$ 或双阈值策略，绝不带着猜测进 Rust 阶段。

### Wave 2：Rust `agent-soul-kernel` 三进制引擎落地（`v3.3.0-alpha`）
- [ ] 新增 `native/agent-soul-kernel/src/ternary_index.rs`（动态维度 64 维对齐 + SIMD `POPCNT` + `3^5<2^8` 查表编解码 + $\mathbb{F}_3[x]$ CRC + `memmap2` `.f32mmap` Stage 1 精排）。
- [ ] 在 `native/agent-soul-kernel/src/main.rs` 注册 `/echo/ternary/sync`、`/echo/ternary/search`、`/echo/ternary/status`。
- [ ] Node 侧新增 `src/db/echo-ternary-client.mjs`（超时 `> 50ms` 或 kernel 离线零感回落）并在 `echo-window-search.mjs` 挂灰度开关 `AGENT_SOUL_ECHO_TERNARY`。
- **Wave 2 门禁**：21 万条冷加载 `< 80 ms`、单次粗排+精排总延迟 `< 3 ms`、常驻内存降幅 `> 85%`、`npm test` + `Golden 80` + `Hive 1,028` 成绩零退化、强制 kill kernel 无感回落零报错。

### Wave 3：换气 v3.1 吸收 `T-Harness` 精华（`v3.3.0-beta`）
- [ ] 落地 **Prefix-Cache 友好 5 段式上下文编译（CCP）**：稳定系统指令/工具定义 → `FocusState`（目标/约束/活跃文件）→ 动态召回记忆 → 热区近期对话 → 当前轮，实测 DeepSeek `cache_hit_tokens` 命中率提升。
- [ ] 落地 **`CompileManifest` 可审计清单**：每轮落盘注入的记忆 `ptr/slot_id`、各段 Token 消耗与 Prompt 哈希，桌面端观测台可直接查看“这一轮模型究竟看到了什么”。

### Wave 4：Hopfield 实时多跳实验 + 国内外基准复跑（`v3.3.0` 正式版）
- [ ] 在 `echo-hybrid-search.mjs` 接入 Modern Hopfield 一步多跳灰度开关，实测冷窗期（未建图新记忆）多跳增益与抗骗/弃权副作用；达标才转正。
- [ ] 补跑 **ECHO v3.3 全套国内 + 国际基准**（含 LoCoMo Cat-5 旗舰档双口径），经独立 Reviewer #2 审计后同步更新官网与 Benchmark Kit v2.1。

---

## 五、项目架构拍板决策（2026-12-11 定案）

1. **三进制工程补丁与红线**：**全部通过**——同步动态适配 **512d (`bge-small`) 与 1024d (`Qwen3-Embedding-0.6B`)**；Stage 1 精确 Float32 走只读 `.f32mmap`（绝不回 SQLite 随机点查）；坚持 Phase 1 真库先验真（`>= 99.5%`）、绝不替换 `meta.sqlite`、绝不引入强制云写费。
2. **AuraBot 认图路线**：**不做复杂多模型转述，对齐原版 AuraBot 单模型多模态设置**，直接打通当前所选多模态会话模型的 `image_url` 直传并清理/对齐假开关；Native 顶栏错位确认修复。
3. **推进节奏与评测时机**：
   - 先派 3 路独立专家团完成全量源码级方案审计与详细工程规划（确认零遗漏、零踩坑）；
   - 随后 **Wave 0（v3.2.1 止血）** 与 **Wave 1（三进制真库数学验真）** 并行启动；
   - **LoCoMo Cat-5 旗舰档 446 题暂不单独补跑**，统一留待 **v3.3 完整迭代收工后一次性全量复测国内 + 国际全套基准**。


---

## 六、三路专家源码级方案审计定稿（2026-12-11 补充）

> 由 3 位独立只读源码审计专家（`ECHO-T0 引擎与生产库` / `CCP 上下文编译与换气 v3.1` / `Wave 0 AuraBot 视觉 + Native 顶栏 + 官网`）逐行核实真实源码与 `15.74 GB` 生产库后定稿。以下 **12 条硬约束与源码级改法** 成为全波次施工与 QA 守门的强制依据。

### 6.1 `ECHO-T0` 三进制引擎（Wave 1 & Wave 2）排雷与定案
1. **严守同步契约**：`src/db/echo-window-search.mjs:226` 的 `searchWindowVectors()` 为同步函数，多处 selftest 同步调用。**禁止改为 `async`**，统一新增 `searchWindowVectorsAsync()`，仅在 `src/db/echo-hybrid-search.mjs:1243` 与 `src/adapters/mcp-tools.mjs:459` 两个 `async` 热路径接入，失败瞬间回落同步版。
2. **本机生产库实测规模修正（`<soulRoot>/00-记忆库/meta.sqlite`，15.74 GB，无独立 `vectors.sqlite`）**：
   - `echo_word_windows` 复合主键 `(echo_source_id, word_ord, window_ord, model_key)`，向量均已 L2 归一化；
   - **512d `bge-small-zh` 活跃句窗已达 `477,949` 行**（Float32 常驻 **934 MB** → 位切片三进制仅 **58.3 MB**，`.tvec` **~47.8 MB**）；
   - **1024d `Qwen3-Embedding-0.6B` 当前仅 `2,637` 行**（且含 5.0% `injection` 面行）——Phase 1 脚本须标记 `UNDER_SAMPLED_CORPUS` 并增测等效比例窗口 $M_{\text{ratio}} = \lceil N \cdot r \rceil$（$r \in \{0.5\%, 1\%, 2\%\}$），且建议增量补至 $\ge 50,000$ 行完成 1024d 终审。
   - **引擎必须同时兼容 `meta.sqlite` 单库与 `vectors.sqlite` 分库**，且按 4 元组 `(canonical_db_path_sha256, echo_source_id, model_key, dim)` 独立分片、**不物理丢弃 `injection`/`quarantined` 行**（保持可逆恢复与 `includeInjected:true`），Node 交付前继续执行 `assertFreshRows` 守住 `ECHO_WINDOW_STALE` 契约。
3. **Rust 运行时 CPUID 动态分发（必做）**：本机 `x86_64-pc-windows-gnu` 默认 `target_feature` **不含 `popcnt`/`avx2`/`fma`**。必须在 `ternary_index.rs` 用 `is_x86_feature_detected!` 做 3 档运行时分发（`avx2+popcnt+fma` → `popcnt` → scalar）+ const-generic `dim=512 (8×u64)` / `dim=1024 (16×u64)` 特化展开，确保零退化且可跨机分发。
4. **Windows 无锁代次文件 & 离线依赖确认**：`memmap2 = "0.9.12"` 与 `rusqlite = "0.37.0"` **均已在本地 `~/.cargo/registry` 缓存，零联网风险**。磁盘改用不可变代次文件 `gen_<gen_id>_<nonce>.{tvec,f32mmap}` + 原子替换 `CURRENT` + `Arc<IndexGeneration>` 无锁读 + `Drop` 先 `drop(mmap)` 后删旧文件 + `orphan_gc` 后台兜底，彻底根治 `ERROR_SHARING_VIOLATION`。
5. **跨进程增量同步（`Base + DeltaTail`）**：因 `tools/echo-window-vectorize.mjs` 在独立子进程写入，不依赖进程内回调。搜索携带 `(sourceGeneration, revision, rebuildRevision)`，仅 `revision` 前进且行数等式校验通过时增量拉入内存 `DeltaTail`（上限 `1024` 行，AVX2 全扫 `< 0.1ms`），满 1024 行后后台**流式拷贝旧 `.f32mmap` + 追加 `delta`** 写新代次快照（免重读 15GB SQLite）。
6. **二进制帧通信与 Selftest `stderr` 红线**：统一路由前缀 `/kernel/echo/ternary/{search,sync,status,invalidate}`；`/search` 请求采用 `[meta_len:u32 LE][meta_json][pad][query_f32 LE]` 二进制帧（1024d ~4.3KB，loopback 往返 0.25–0.5ms、零舍入误差）；Node 侧 50ms 超时 + 3 次失败 15s 断路器 + `strictMode()` 自动旁路；**降级时严禁向 `stderr` 打印 `ECONNREFUSED`/`error`**（防止触发 `tools/run-selftests-gate.mjs:125` 误报）。
7. **Hopfield 实时多跳（Wave 4）CRAG 防污染铁律**：作为独立第 5 路 `hopfield` 灰度通道（默认关），仅 `semantic` / 多跳且 1-hop 种子 `vectorScore >= 0.55` 时触发；写入候选的 `vectorScore` **必须填原始查询余弦 `rawQueryCos`**（严禁填扩展向量余弦），不计入 `independentSources` 多路共振，不豁免 CRAG OOV 硬锁。

### 6.2 `T-Harness` 上下文编译 CCP & 换气 v3.1（Wave 3）排雷与定案
1. **必须修复的 3 处 P0 Prefix-Cache 击穿点**：
   - **`turn-fold` 每回合原地改写历史工具帧**（`context-manager.mjs:59-60, 457-499`）→ 升级默认 `prefixCacheMode` 为 **`cache-aware-turn-fold`**（累计工具字符 `< 64KB` 延迟折卷保 append-only，跨线一次性批量折卷）；同时 `step-masker.mjs` 引入 `batchStride = 3` 分批遮蔽避免超 96KB 后步步击穿。
   - **Pure-Rust AuraBot 把动态心情 + 记忆召回塞进 `systemPrompt` / Slot ③**（`aurabot_turn.rs:565-610`）→ 拆出独立 `dynamicContext` 走 `<runtime_tail>`，让 QQ 聊天前缀命中率从 ~0% 拉升至 `>= 80%`（可顺带提前至 Wave 0 随 AuraBot 一并改完！）。
   - **检查点 `summary` 用 `role: 'system'` 插在历史中间**（`context-manager.mjs:1663-1679`）→ 改为 `role: 'user'` + `[CHECKPOINT_CONTEXT]`，同步更新 `:1997` `leadingCheckpoints` 保护逻辑，彻底消除 Anthropic/Gemini 顶层 `system` 污染与严格模板 400。
2. **逻辑 5 段 × 物理缓存最优拓扑（关键架构修正）**：
   - 逻辑/预算/Manifest 严格按 `S0 StaticCore / S1 FocusState / S2 CompiledMemory / S3 HotDialog / S4 CurrentInput` 5 段统计；
   - **物理发送顺序严格按变化频率升序**：`[S0 唯一 system + 排序 tools] → [S3 热窗历史 (append-only)] → [S4 当前轮输入] → [<runtime_tail>: S1 FocusState + S2 统一编译记忆块(整轮冻结)]`，避免每轮变化记忆击穿后方数万 Token 对话缓存。
3. **落盘与兼容铁律**：
   - `CompileManifest` 落会话侧车 `<sessionDir>/compile-manifests.jsonl`（2MB 滚动、单条 `< 2KB`、零正文脱敏、LRU 32×20，绝不写 `meta.sqlite`）；
   - `FocusState` 落 `<sessionDir>/focus.json`（`$0` 零云端 LLM 维护：首轮/线索提炼目标 + `HIGH_SURPRISE`/`HARD_CONSTRAINT`/`墨` L0 自动同步硬约束 + 工具轨迹 LRU 8 个活跃文件 + 手工置顶 API，渲染硬封顶 `400 tokens`）；
   - 保护 `assembleSixSlotMessages` 与 `computeWorkingSetBreakdown.version === 'huanqi-vm/3.0'` 既有单测断言 100% 不退化。

### 6.3 Wave 0 止血精确施工蓝图（AuraBot 视觉 + Native 顶栏 + 官网微瑕）
1. **AuraBot 视觉单模型直传与模型选用对齐（4 处断点全通）**：
   - `native/agent-soul-aurabot/src/onebot.rs:569` 新增 `get_image` API；
   - `native/agent-soul-aurabot/src/media.rs` 新增严格魔数识别（PNG/JPG/GIF/WEBP）、GIF 多帧检测、逐跳防 SSRF 下载（保留 `198.18.0.0/15` fake-ip，单图 8MB / 回合 12MB / 上限 8 张）、`url → file → get_image` 链；
   - `chat/hub.rs:210-272, 428-456` + `aurabot_host.rs:1030` 透传合桶去重后的 `media_segments`（**仅在 `execute_turn_once` 真正回复时才下载**，群聊水图零开销）；
   - `aurabot_turn.rs:635-661` 重写 `resolve_model_override` 对齐原版 `chatModels.{privates,groups,privateDefault,groupDefault}` + `reasoningEffort`，并在 `:721` 传入 `images` 与 `visionMode`（顺带把 `mood_line` + 记忆召回拆入 `dynamicContext` 根治缓存击穿）；
   - `src/web/server.mjs:3981` 放宽 `/api/internal/aurabot/turn` `readBody` 上限至 `24MB`；`src/aurabot/adapter/native-runtime.mjs:927-1130` 消费 `visionMode (auto|on|off)`、provider 未就绪打 warn、遇模型 400 拒图自动去图重试一次；
   - 删除 Native `aurabot_ui/model_media.rs:111-135` 与 Web `aurabot-studio.js:1628-1632` 中的假 `visionModel` 输入框（后端保留字段反序列化兼容旧配置）。
   - **本机生产配置待确认项**：`<repo>/data/aurabot/config.json` 当前写 `model.provider = "deepseek-exclusive"`，但 `<repo>/config.json` 登记的 provider id 为 `ssll`（`deepseek-v4.1-flash`）与 `deepseek-official`（`deepseek-chat`），需对齐以消除静默回退。
2. **Native 桌面端顶栏重构（`native/agent-soul-desktop/src/main.rs:5273-6419`）**：
   - 根因确认：7 项导航都在，但灵动岛与标准顶栏两条分支对右侧宽度低估 220–250px，导致 `Layout::right_to_left` 逆向穿透直接遮住「插件」「设置」并让主题胶囊贴在 `AuraBot` 后；
   - 改为 4 档 `TopBarDensity`（`Wide / Medium / Compact / UltraCompact`）+ `painter.layout_no_wrap` 实测宽 + 纯几何三区槽位 `compute_topbar_slots(bar, left_w, center_w, right_w, min_gap)` + `allocate_new_ui` 独立槽位裁剪 + 主题胶囊 `max_text_w = 76px` 截断，并补 `cargo test -p agent-soul-desktop` 多分辨率（`1024/1280/1366/1920` × `1.0/1.25`）几何防重叠单测。
3. **官网中文平面标签微修（`<websiteRepo>/js/app.js:1071-1076`）**：
   - `dsh-memu-t1` 由 `{ dx: -20, dy: 12 }` 调至 `{ dx: -18, dy: 23 }`，`lingshu-t3` 调至 `{ dx: -12, dy: -6 }`（不动任何圆心，距圆底留 `+3.6px` 净空且 leader 线不穿圆）。


---

## 七、Wave 1 真库数学验真定案（2026-12-11 实测证据）

> 评测脚本：`tools/bench-ternary-recall.mjs`（严格只读 `<soulRoot>/00-记忆库/meta.sqlite`，内置 Bit-Exact & FWHT 正交保内积自检 PASS；轨 A = 120 条真实非对称中文问句经 DirectML 现场编码；轨 B = 120 条 Leave-Session-Out）。

### 7.1 为什么朴素 `1-Trit + M=2048` 必须废弃（重大真库发现）
- 真实 `477,949` 行 512d `bge-small-zh-v1.5` 存在严重**锥心各向异性与极端离群维**：全库均值模长 `||mean_vec|| = 0.7987`（无关向量平均余弦高达 **`0.6379`**，63.8% 能量为零区分力公共直流分量），且单维 `d11` 均值 `-0.4323` 独占 18.7% 总能量（96.2% 向量含 `|v| > 0.35` 尖峰）。
- 朴素 `1-Trit Pure POPCNT` 在 47.8 万行轨 A 真实非对称查询下 **全线 FAIL**：`M=2048` 仅 `R@100=92.57% / R@20=96.96%`，即使拉到 `M=8192` 仍仅 `R@100=98.93%`。

### 7.2 Wave 2 正式锁定算法：`Centered + FWHT + 1-Trit 库端 + 2-Level Asymmetric Query`
- **精确排序恒等式**：$\langle q, x_i \rangle = \langle q, \bar{\mu} \rangle + \langle P q, P(x_i - \bar{\mu}) \rangle$，离线拔除均值 $\bar{\mu}$（文件头仅 2–4 KB）+ 随机符号快速 Walsh-Hadamard 正交旋转 $P$（种子 `0x51a7c0de`，零矩阵存储），库端保留 **1-trit 位平面** + 每行 1 个最小二乘缩放 `f32`（47.8 万行总常驻仅 **60.2 MB**，对比 `933.5 MB` Float32 仍达 **15.5× 压缩**）。
- **查询端**：1 次 FWHT（`< 2 μs`）+ **2-Level Asymmetric 双三进制平面**（`2×hi + 1×lo`，库端 0 字节增量，内层纯 SIMD `POPCNT`）。
- **477,949 行 512d 轨 A 真实非对称查询实测成绩（硬门禁全绿通关）**：
  - `γ* = 0.75`，`M = 6144`（仅全库 `1.29%`）：**`R@100 = 99.85%`（p05 99.0%, min 97.0%）｜`R@20 = 100.00%`（2,400/2,400 零条漏检！）｜`R@10 = 100.00%`｜`NDCG@20 = 1.000000`｜`maxGap20 = 0.000000`**。
  - 自适应过采样窗口定案：`M(N) = clamp(max(2048, ceil(0.013 * N)), 2048, 8192)`。
- **1024d `Qwen3-Embedding-0.6B`**：当前 `2,637` 行初测同样大幅受益（锥心均值 `0.6626` 且无极端尖峰），正在后台增量补建至 `50,000+` 句窗，补完后立即复跑 `bench-ternary-recall.mjs` 锁定 1024d 最终 `(γ*, M*)`。
