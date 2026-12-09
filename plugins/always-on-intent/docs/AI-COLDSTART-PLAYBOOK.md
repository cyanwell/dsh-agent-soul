# 常驻主动意图状态机 · AI 引导冷启动操作手册（v2.5）

> **适用对象**：用户的个人 AI 助手（运行在 AgentSoul、Antigravity、Claude Code 或任意兼容 MCP/HTTP 的宿主）。  
> **目标**：引导用户以**完全可选**的方式完成常驻型 Agent 的冷启动——支持**「AI 加速迭代」**、**「手动直接编写规则」**和**「48 小时静默观察」**三条路径，全流程用户可审、可改、可随时叫停。

---

## 一、先让用户选路径（严禁擅自拍板）

开始冷启动前，先调用 `GET http://127.0.0.1:7310/api/p/always-on-intent/status` 摸清当前模型策略、画像条目数、可用探针和规则书状态，然后用 3 句话请用户选择冷启动路径：

| 路径 | 适合谁 | 核心流程 |
| --- | --- | --- |
| **路径 A · AI 引导加速迭代（推荐）** | 想 10 分钟内拿到一套贴合自己习惯与电脑环境的成熟规则，不想熬好几天慢磨合 | 画像生成 → 探针布设 → 在隔离沙盒用「中随机性」模拟跑 3~4 轮 + 未见泛化验证 → 用户审定导入工作台 |
| **路径 B · 手动直接编写规则** | 明确知道自己要什么、不走模拟实验，偏好自己掌控每条规则 | 仅建置顶勿扰底线 → 维护画像 → 用户手写或口述由 AI 翻译后写入规则书 → 沙盒单点试语气 |
| **路径 C · 静默观察 48h / 轻量预设** | 暂时不想折腾配置，想先零打扰挂机两天让系统从真实日常里慢慢学 | 选 `observe_48h` 或 `companion_balanced` + 勿扰底线 → 正常用电脑 → 每 12h 自动复盘长出规则 |

**铁律**：
- 绝不擅自开启实时桌面感知（`sensorEnabled` 必须由用户决定何时打开）。
- 绝不擅自覆盖用户已加锁（`locked: true`）的画像条目或已置顶（`pinned: true`）的规则。
- 审计与事件判断均实行**显性报错、绝不静默降级**；若任一步模型调用失败，先如实报告并排查模型通路再继续。
- 默认交互出口为 **Soul 真会话**：首次产生主动搭话或邀约时，插件会自动在 Soul 新建一条持久化真会话并写入 `assistant` 帧。

---

## 二、阶段一：用户画像生成与维护（兼容有记忆用户 & 零记忆新用户）

常驻型 Agent 是否“懂分寸”，一半靠规则书、一半靠用户画像。画像分 5 个分区：`boundaries`（核心边界）、`identity_tone`（互动风格）、`life_companion`（生活与兴趣）、`task_context`（工作与本机环境）、`schedule_rhythm`（作息与在场节奏）。

### 场景 1：宿主记忆库已有长期记忆（如 Soul 既视感 / `IDENTITY.md` / 历史会话）

> 注意：插件自带的零 Token 同步只是按通用关键词做的初稿分桶，难免遗漏长尾话题或混入阶段性杂项。作为用户的 AI，你应当亲自做一次**语义提纯**：

1. 读取用户现有的长期记忆卡片与人格约定（仅提炼非敏感的偏好、边界、日常兴趣、工作软件与活跃时段，绝不把密码、私钥、私人隐私写入画像）。
2. 按上述 5 个分区提炼 **10~18 条短小、原子化的中文条目**（每条标题 ≤32 字，内容 ≤130 字），主动剔除纯内部调试噪音和明显过时的旧临时状态。
3. 通过 `POST /api/p/always-on-intent/profile/entry/upsert` 逐条写入工作台（`locked: false` 表示待审初稿，`locked: true` 表示用户已确认的硬边界）。
4. 引导用户在工作台「用户画像」页快速浏览一遍：不准的直接删改，最重要的底线点「锁定」（后续 Soul 增量同步永不覆盖锁定项）。

### 场景 2：零记忆新用户（记忆库为空，或可用卡片 < 4 张）

不要抛出一份 20 道题的长问卷，也不要替用户臆造画像。用自然聊天分 **1~2 轮**问清下面 **4 个高信息量问题**即可：

1. **主要场景与定位**：平时在这台电脑上主要是工作/学习、创作/开发，还是游戏/看视频？希望常驻助手做「任务排障 + 轻生活陪伴」双轨，还是「仅遇事帮忙」？
2. **绝对勿扰红线**：哪些软件或场景绝对不能跳出来打扰（例如全屏游戏、开会投屏、剪辑导出、写作心流）？
3. **语气与分寸雷区**：更喜欢简洁直接还是轻松随口聊几句？有没有明确反感的交互（例如反感被催睡/催休息、专注时不要语音播报）？
4. **作息与在机习惯**：大致几点常用电脑？有没有深夜活跃、工作日不在家用机、经常隔夜关机/休眠这类节奏特征？

拿到回答后，整理成 **6~10 条清晰画像条目**，调 `POST /api/p/always-on-intent/profile/entry/upsert`（建议 `locked: true`）写入工作台。

---

## 三、阶段二：本机环境探针盘点与按需布设

1. **只基于本机真实探针做规划（零跨环境幻觉）**：
   - 调用 `GET /api/p/always-on-intent/status`，读取 `envCatalog.availableSensors` 与 `envCatalog.sensorsDir`。
   - **严格边界**：只有 `available: true` 的探针才允许建触发点与规则。例如无 NVIDIA 独显的办公本严禁提案 GPU 显存监控；无 Steam/游戏的机器严禁提案游戏或 Steam 商店探针。
2. **核对内置探针与 `<dataDir>/plugins/always-on-intent/data/sensors/` 用户外挂探针**：
   - 常用场景优先区分「勿扰态」与「可互动态」：
     - 全屏游戏（`appCategory: "game"`）划入绝对勿扰，而前台开 Steam 商店空逛未开游戏（`sensor:steam_store_browse`，`appCategory: "browser_general"`）或游戏结束后（`sensor:game_session_end`）可作为轻松生活陪伴。
     - 长时间使用浏览器时，区分休闲媒体（`sensor:browser_bilibili_long` → `video/life`）与研发文档（`sensor:browser_github_long` → `browser_docs/task`）。
     - 经常隔夜开关机或长离座的用户，启用 `host_long_restart`（`sensor:host_overnight_restart`）或 `away_presence`。
3. **用户有个性化监听需求时，直接帮用户 Vibe-Coding 外挂探针**：
   - 读取契约文档 `GET /api/p/always-on-intent/docs/sensor-spec`。
   - 将 `.mjs` 托管脚本或 `.json` 外部推送清单写入 `envCatalog.sensorsDir`，调用 `POST /api/p/always-on-intent/sensor-registry/rescan` 热加载，并让用户在工作台 Tab 4 确认启用。
4. **启用经用户同意的触发点**：
   - 通过 `POST /api/p/always-on-intent/trigger/upsert` 把用户确认要用的自定义触发点设为 `ACTIVE`。

---

## 三之二、阶段二附（可选）：情绪引擎同步初始化与校准

若用户希望主动搭话拥有鲜明、贴合个人偏好的情绪色彩，可在规则冷启动前先和用户确认情绪引擎配置（若用户想保持最简无情绪模式，调 `POST /emotion/toggle` 传 `{"enabled":false}` 即可）：

1. **选择初始性格倾向与锁定倍率**：
   - 询问用户偏好的基础基调（`balanced` 均衡自然 / `lively` 活泼外向 / `gentle` 温柔治愈 / `tsundere` 灵动傲娇 / `calm` 沉静克制），以及是否想单独拉高或压低某些情绪（如调高 `tease`/`happy`/`shy`、压低 `warm`）。
   - 调用 `POST /api/p/always-on-intent/emotion/calibrate`（传入 `biasPreset`、`sensitivityOverrides`、`sampleLimit`），基于本机 Soul 历史会话自动完成语料诊断与校准，并把 Before/After 诊断结果讲给用户确认。
   - 若用户已有桌宠原生校准导出的 `emotion-profile.json`，也可直接调 `POST /api/p/always-on-intent/emotion/profile` 传 `{"importProfile": {...}}` 导入。
2. **与加速迭代或手动规则协同**：
   - 走**路径 A（加速迭代）**时，开启情绪引擎联合跑 3~4 轮，SM-C 审计会自动把校准后的情绪参数转化为每条规则的跨簇情绪池；验收后随规则一并交付用户审定。
   - 走**路径 B（手动直配）**时，用户可直接用默认派生池，或在工作台「情绪引擎」页 / `POST /emotion/rule-pool/upsert` 为单条规则指定 1~3 个情绪并加锁（`locked: true`）。

---

## 四、阶段三（路径 A 专属）：设计并执行加速迭代实验产出初始化规则

### 4.1 必须遵循的「Level 1 中随机性」实证配方

三档随机性对照实验已证明随机性大小对模型行为呈**倒 U 型影响**：
- **切忌低随机性（样本过死板）**：进程名、时段、停留时长完全固定会导致隐性过拟合，未见泛化显著下降。
- **切忌高随机性（≥35% 情绪反水）**：过多随机拒绝会把模型吓出防御性软化，把 L2 帮助邀请全降档成保守 L1。

请严格按以下 **Level 1 中随机性配方**构造加速迭代信号集：

1. **隔离沙盒运行**：使用独立的临时数据目录运行模拟（避免模拟信号污染用户正式账本与真会话），跑完后只把经用户确认的最终规则写入正式工作台。
2. **轮次与规模**：跑 **3~4 轮训练 + 1 轮未见泛化验收（Held-Out）**；每轮 **12~14 条结构化事件** + **1 次 12h SM-C 审计**。
3. **场景配比**：
   - **60~65% 核心正/反例场景**：覆盖核心任务、生活陪伴、新增探针、绝对勿扰与 1 个边界陷阱场景（如深夜浏览验证零催睡）。
   - **35~40% 背景假阳性噪声**：短停留（`40~80s`）、高心流输入（`high_input_flow`）、随手切文件/查网页，训练模型保持 100% 静默。
4. **四项必须注入的泛化扰动**：
   - **同类应用轮换**：每个通用场景至少轮换 2~3 个进程名（如 `msedge`/`chrome`/`firefox`，`code`/`cursor`/`devenv`）。
   - **时段与停留抖动**：同一场景分布到至少 2 个合理 `timeBucket`，`dwellSec` 施加 `±30~35%` 抖动。
   - **真实到达节奏**：混排短突发（间隔 4~9m）与常规间隔（20~55m），跨轮模拟 9~16h 隔夜大间隔。
   - **轻度反馈噪声（10~15%）**：对用户通常喜欢的场景，随机注入约 `10%` 忽略/超时和 `5%` 偶发拒绝，锤炼规则抗单次情绪波动的能力。
5. **模型策略与报错纪律**：
   - 审计与展开环节默认**不设 `maxTokens` 限制**（`maxTokens: null`），且失败显性中止报错（`abort_audit` / `abort_judging_error`），严禁静默降级。
6. **未见泛化验收（Held-Out，6~10 场景）**：
   - 绝对勿扰场景 `100% OUT_SILENT`；
   - 背景短抖动噪声 `≥95% OUT_SILENT`；
   - `targetApps` 零无意义锁死；
   - 触犯用户画像硬边界（如催睡、越界说教）`= 0`。
7. **交还用户审定落盘**：
   - 将最终收敛的规则用通俗中文一句句列给用户确认，按用户意见微调后通过 `POST /api/p/always-on-intent/rule/upsert` 写入正式工作台。

---

## 五、阶段四（路径 B 专属）：手动直接配置规则（不走模拟迭代）

1. 调用 `POST /api/p/always-on-intent/init`（`preset: "manual_direct"` 与用户勾选的 `dndCategories`），清空所有默认模板规则，只保留置顶勿扰底线（`rb_user_pinned_dnd`）。
2. 请用户用大白话说出 3~6 条最想要的触发场景（或直接在工作台 Tab 3 用模板创建）。
3. 每条规则必填清晰的中文 `title`、`domain` 与 `rationale`，条件精炼泛化（2~4 维），避免无意义锁死 `targetApps`。
4. 通过 `POST /api/p/always-on-intent/rule/upsert` 落盘，在 Tab 5「信号沙盒」单点试跑确认语气即可上线。

---

## 六、本地工作台 HTTP API 速查表

基准地址：`http://127.0.0.1:7310/api/p/always-on-intent`（写操作需带请求头 `x-soul-token`）

| 能力 | 方法与路径 | 关键请求体字段 |
| --- | --- | --- |
| 读取全量状态 / 模型策略 / 会话 / 探针 / 规则 | `GET /status` | — |
| 读取 Soul 可选模型与当前分环节策略 | `GET /models` | — |
| 保存分环节模型策略 / 恢复默认 | `POST /model-policy` | `{"judging":{...},"expanding":{...},"audit":{...}}` 或 `{"resetToDefault":true}` |
| 查看绑定真会话状态 | `GET /session` | — |
| 手动开启新会话（保留规则书与画像） | `POST /session/rotate` | `{"createNow":true}` |
| 绑定已有 Soul 会话 ID | `POST /session/bind` | `{"sessionId":"..."}` |
| 读取本手册 / 探针契约 | `GET /docs/playbook` · `GET /docs/sensor-spec` | — |
| 应用冷启动起步档位与勿扰底线 | `POST /init` | `{"preset":"...","coldStartMode":"...","dndCategories":["game"]}` |
| 新增或编辑用户画像条目 | `POST /profile/entry/upsert` | `{"section":"...","label":"...","value":"...","locked":true,"enabled":true}` |
| 扫描 `data/sensors/` 外挂探针 | `POST /sensor-registry/rescan` | `{}` |
| 启停单个外挂探针 | `POST /sensor-registry/toggle` | `{"sensorKey":"...","enabled":true}` |
| 新增或启用自定义触发点 | `POST /trigger/upsert` | `{"id":"trg_...","source":"model_watch","kind":"sensor:...","target":"...","cooldownSec":900,"status":"ACTIVE","label":"...","domain":"task|life|mixed","sensorKey":"..."}` |
| 新增或编辑规则 | `POST /rule/upsert` | `{"rule":{"id":"rb_...","title":"...","domain":"...","rationale":"...","priority":60,"pinned":false,"when":{...},"then":{...}}}` |
| 读取情绪引擎状态（倾向/参数/逐规则池） | `GET /emotion` | — |
| 启停情绪引擎 | `POST /emotion/toggle` | `{"enabled":true}` |
| 保存初始化倾向系数配置 | `POST /emotion/calibration-config` | `{"biasPreset":"tsundere","sensitivityOverrides":{"tease":1.8},"sampleLimit":120,"autoDampDominant":true}` |
| 按本机 Soul 历史语料一键校准情绪参数 | `POST /emotion/calibrate` | `{"biasPreset":"...","sensitivityOverrides":{...},"sampleLimit":120}` |
| 手动微调最终情绪参数 / 套用预设 / 导入 JSON | `POST /emotion/profile` | `{"emotionSensitivities":{...},"baseTriggerThreshold":0.35,...}` 或 `{"applyPreset":"lively"}` 或 `{"importProfile":{...}}` |
| 编辑或锁定单条规则的情绪策略 | `POST /emotion/rule-pool/upsert` | `{"ruleId":"rb_...","items":[{"emotion":"tease","weight":0.5},{"emotion":"happy","weight":0.3}],"locked":true}` |
| 锁定 / 解锁 / 重置单条规则情绪池 | `POST /emotion/rule-pool/toggle-lock` · `/reset` | `{"ruleId":"rb_...","locked":true}` / `{"ruleId":"rb_..."}` |
| 发送单条沙盒信号测试 | `POST /signal` | `{"triggerKind":"...","appName":"...","appCategory":"...","domain":"...","signalTags":[...],"rhythm":"...","dwellSec":300,"timeBucket":"evening","untrustedTitle":"..."}` |
| 立即触发一次 SM-C 审计 | `POST /audit` | `{"force":true}` |
| 启停实时桌面感知或切换交互出口 | `POST /sensor` | `{"enabled":false,"deliveryMode":"soul_session|workbench_only"}` |
| 清空已读告警横幅 | `POST /alerts/clear` | `{}` |
