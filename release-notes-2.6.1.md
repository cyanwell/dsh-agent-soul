# AgentSoul v2.6.1 发布说明（2026-12-10）

> 聚焦**稳定性彻底止血、Web ↔ Rust 双端对齐互通、美学与壁纸/动效深度精修，以及合入社区 PR #50（安全与可靠性审计修复）& PR #51（手机端双向记忆同步）**。

---

## 核心亮点与修复清单

### 1. 彻底根治 AuraBot 配置回档与双端分裂（Single Source of Truth）
- **消除双目录漂移**：确立 4 级确定性 `resolveAurabotDataDir` 优先级（`<dataDir>/aurabot/config.json` 一经落盘永不跳槽），Core 启动早期即锁定全局唯一 `process.env.AURABOT_DATA_DIR`，并在全接口与桌面/Web 顶栏直接显式展示当前权威 `configPath`。
- **Rust 单一写盘权威**：取消桌面端并发双写 Node + Rust 竞态与静默吞错；修齐 `post_persona(activate=true)`、`post_groups_policy`、`post_title_filter` 写盘漏口，升级为唯一临时文件 + `sync_all()` + Windows 退避重试 `rename` + 写后回读校验；新增 `POST /api/aurabot/rust/api/reload` 热重载并透传真实 4xx/5xx 错误。
- **打通 `aurabot` 与 `aurabotqq`**：QQ / OneBot 一键打通成功后自动同步非密钥端点到统一 `aurabot/config.json`。

### 2. Web 端全面对齐 Rust 桌面端 & 双向实时互通（为未来云端部署打底）
- **统一导航与双端入口**：Web 顶栏对齐桌面端 7 大主导航（对话 / 灵境 / 团队 / 认知 / 记忆 / 事件 / 设置），补齐 20 主题分组快切、更新检测胶囊与 GitHub 脱敏反馈弹窗；`/aurabot` 直达新建的统一复用工坊 `aurabot-studio.js`，`/lumen` 直出统一顶栏，`/committee` 补齐回环 Token 注入，只读模式下 `/committee` 与 `/dejavu` 正常只读挂载。
- **四大核心页面像素级齐平**：
  - **对话工作台**：新增「肺活量 · 上下文水位条 + 一键换气整理」与亮/暗 20 主题高对比适配；
  - **认知工作台**：升级为 **DejaVu 3.0 × HMM 融合观察窗 + Always-On Intent v2.5 情绪池/传感器矩阵** 双子分页；
  - **记忆中枢**：新增 5 大关系类别可筛选 **分类天文星图** 与星体档案卡；
  - **主题中心与设置页**：4-Tab 主题中心（20 主题 / 在线商店 / 五维调色 / `.soultheme` & PR 投稿）、逐模型能力、换气与自主思考、4 引擎 TTS（含 BreezeBlue 试听），并实现 **Desktop ↔ Web 主题双向实时热同步**与 `motionMode` 枚举对齐。

### 3. 全栈代码 & UI/主题/壁纸/动效深度审计清剿
- **破解 DejaVu 既视感小样本死锁**：打破卡片数 $N \le 10$ 时的 Samuelson 不等式数学死锁（自适应小样本门控），冷启动回溯最近 200 条对话提炼种子，消除异常静默吞错。
- **桌面端 P0 缺陷修复**：修复「灵魂机制」页 `autonomy.quietHours` 类型失配导致的 HTTP 400 拒写；`open_trusted_external_url` 彻底废弃 `cmd /C start`，改用 Win32 `ShellExecuteW` 防命令注入与 `&` 截断；补齐 GitHub 主题 PR 传入 `manifest` 与 `config.json`/`desktop-prefs.json` 并发写锁和唯一临时名。
- **黑洞视界 / P3R / 动态壁纸 / 动效精修**：
  - 黑洞视界顶栏去旧照片断层、Stage 灵境舞台绘真黑洞去星屑、修复 `Ambient` 模式短路并增强瓷白水墨奇点对比度；
  - 动态壁纸新增托盘「退出动态壁纸」与唤回自动解绑防锁死、提升至 30fps 纯壁纸禅意视图、防双屏副屏最大化误杀、退出安全 `SetParent(null)`；
  - P3R 灵境舞台接入 4K 角色壁纸、6 款深色角色恢复专属色相 `scrim`、对齐 Web/桌面切角方向与斜切顶栏；
  - 根治全局 `SpringPool` 双倍速 double-tick Bug，优化 `MoodBorderBeam` 静息态、窄屏顶/底栏防撞车、GitHub 弹窗去双遮罩并恢复退场动画。

### 4. 合入社区 PR #50（v2.6.0 审计加固）、PR #51（手机端双向记忆同步）与 PR #52（更新弹窗 SHA256 误报根治）
- **手机端双向记忆同步 (`agent-soul-memsync/v1`)**：新增手机通道 `/api/memory/status|export|import` 三条路由与配对页开关，内置出站/入站双脱敏防密钥、防回声、实例绑定、纪元变更保护与幂等导入。
- **更新弹窗 SHA256 误报彻底修复（PR #52 + 后端同源修复）**：后端 `update-checker.mjs` 在 `idle` / `downloading` 阶段将 `sha256Verified` 复位为 `null`（仅真失败时为 `false`）；桌面端更新弹窗在 `downloading` / `idle` 隐藏残留红字、`verifying` 始终正确显示「SHA256 校验中…」。
- **安全与打包全量加固**：主题商店 CSS 注入白名单、Windows 保留设备名拦截与 SHA256 强制校验；GitHub 协作预览内容哈希一致、异步非阻塞、单飞锁与 `stdin` 传正文；Always-On Intent / HPA 停用泄漏与 RPC 超时防 FIFO 错位；便携更新脚本 UTF-8 BOM 与重算 SHA256；分发包补全 `gsv.cpp/`，补丁包 `htmlpatch.zip` 递归纳入 `src/web/shared/`。

### 5. 实机打通与全链路穿透审计深度修补（Stable 定版）
- **根治换气 36K/50K 死循环 & 肺活量 0% 脱节**：
  - 取消 `DEFAULTS.context.maxTokens = 40000` 遗留硬截断（改默认 `null`、预算比 `0.90`），修复 `computeEffectiveContextBudget` 对 `maxTokens=65536` 的过度预留，使 128K 模型有效预算恢复至 ~97K、`deepseek-v4*` 正确识别 1M 窗口；
  - 增设最小历史体量、最小净省收益门槛与步间冷却，彻底杜绝 0-token 空压破坏 KV 缓存；每步热读 `config.context.*` 实时联动设置窗；
  - 统一后端 `/api/context/vitals`、桌面端底栏肺活量、右翼 Powertools 实时 Quota 与 Web 对话壳，切换会话 / 换气 / 回合结束即时刷新，彻底消灭「右翼 77K、下方 0%」错位；Web 设置页新增实时有效预算预览。
- **彻底修补向量分层半迁移（社区反馈）**：
  - 同目录存在 `vectors.sqlite` 时，词向量/句窗向量/模型登记与生产向量化脚本全部自动切换写入与读取 `vectors.sqlite`，彻底消除双库分裂；
  - `partially-tiered` 过渡态下提供带 `generation + content_hash` 严校的安全回退，严禁面板建议删除仍在服役的 `meta.sqlite` 向量表，并在 Web/ECHO 体检页给出三步安全迁移指引。
- **P3R 负空间立绘壁纸防裁头 + 双线程全异步零卡顿解码**：
  - 桌面端画廊卡片改完整 `contain` 不裁切（头顶到裙摆 100% 露出），全屏背景/灵境舞台/Web 背景竖图锁死顶部锚点 (`focus_y = 0.0` / `center top`) 绝不切头；
  - 缩略图与 4K 全图全面迁移至双后台异步解码线程（全图预缩放到 2560px + 连点跳过过期代际 + 上一帧无缝托底 + 单帧最多上传 2 张纹理），彻底消除快速切图卡顿与误报 `Core 离线`；
  - 补传 `AgentSoul-P3R-18-4K-Wallpapers.zip` 至 Release 附件并打通桌面端/后端下载协议（修复 `asset://` 误传 400）。
- **AuraBot / SnowLuma 一键拉起、状态口径与语音全链路打通**：
  - 解除 `mount.mjs` 对 `AURABOT_NO_CONNECT` 的误锁，新增 SnowLuma 常见目录自动探测、`connectQqOneClick({ autoStartSnowluma: true })`、网关离线「启动 SnowLuma 网关」快捷按钮及改配置免重启热重连 QQ；
  - 明确区分 Rust 控制面与 Core 托管 QQ 消息面状态口径，不再在 standby 下误标已连通 QQ 为离线；
  - 统一兼容 Rust 扁平语音字段与 Node 嵌套语音结构（补通 `breeze` / `fish` / `volcano` / `minimax` 合成），修复 Web Edge 语速滑块 `-50..100` 报 400。
- **逐模型自定义配置、既视感 DejaVu 3.1.0、自主思考热生效与 `Core 离线` 防抖**：
  - 修复默认对话未传 `provider` 时 `LlmClient.resolveProfile()` 静默丢弃 `modelOverrides`、保存单模型/改自定义供应商清空其它模型覆写、`model` vs `defaultModel` 错位、桌面端未编辑模型被固化覆写及 24 条静默截断；
  - 升级内置 DejaVu 至 `3.1.0` 并修复插件加载器同版本号旧用户副本遮蔽官方修复（打破实机 0 命中死锁），`timeoutMs` 放宽至 3000ms，命中时发射轻量 `dejavu_hit` SSE 徽章事件；
  - `autonomy` 支持 `reconfigure()` 热启停与参数刷新无需重启；桌面端健康检查超时放宽至 6s 并新增连续 3 次失败防抖与活跃流式抑制，根治偶发抖动闪红 `Core 离线`。

### 6. 双端新手向导、台账与负空间精修、全仓测试 100% 绿灯与体检加固
- **AgentSoul 本体「5 步丝滑新手引导向导」（桌面端 + Web 双端齐平）**：
  - 覆盖「选主题 → 接通大模型并一键测试连通 → 五平台探测与 **①b 一键建记忆索引** → 常用能力速配 & 直达 AuraBot 4 步 QQ 向导 → 开启首句对话」完整闭环；首次无 Key 启动温和引导、老用户零打扰，底栏/顶栏常驻「新手向导」入口随时重开。
- **AuraBot 对齐原版「4 步极速新手引导」+ 极简分层**：
  - 总览页彻底取消只读死锁，可直接行内填写/一键自动读取并保存机器人 QQ、主人 QQ 与称呼；针对 `snowluma_hook_pending` 一步配齐「打开 SnowLuma WebUI (127.0.0.1:5099)」+ 重启 + 重新探诊；左侧导航分层降噪为「快速上手（4 项）+ 默认折叠的进阶工坊」。
- **唤醒台账（Waker）全链路修通与五视图实测闭环**：
  - 修复 `viewsOf()` 漏掉 `stage === 'pending'` 导致新入账记录隐身、桌面端拍板 `allow/skip` 与后端 `resume/hold/audit` 错位报 400、错误字段 `err`/`error` 失配等问题；补全持久化 `auditLog`、已拦截详情与拦截原因分栏展示、空视图快速跳转及右上角安全「演练唤醒」按钮。
- **P3R 负空间立绘壁纸高纯度纯色全身构图（桌面端 + Web 双端）**：
  - 加载时自动中位采样左右/顶边纯色铺满宽屏 + 3.2% 平滑羽化消除 1px 接缝 + 2:3 竖版人物完整全身 `contain` 缩放；灵境页动态定位中廊黄金净空带避免与右侧活体立绘撞脸，浅底角色自适应读字保护暗纱。
- **体检项修补与全仓 1,200+ 单测 / 门禁 100% 绿灯**：
  - 修复 `soul_persona` 绕过 `personaFilesOf()` 报 0 文件、人格层默认预算由 `80,000` 抬升至 `100,000`、`fs-slow.log` / `loop-stall.log` 增加 2 MB 原子滚动轮转、`events/store.mjs` 消除启动期双倍整读大文件；
  - `src/tools/registry.mjs` 补齐 `DEFAULT_DIGEST` 安全兜底、入库 `test/fixtures/npm-plugin/`、根治 `hpa-sandbox` worker 句柄泄漏挂死、修复 `server.mjs` `/tool-outputs` 凭据脱敏透传回退、`core-entry.mjs` 补齐 `--help`/`--version` 秒退、`migrate-tiered-storage.mjs` 封堵空样本门禁；
  - `tools/ui-design-gate.mjs` 零蚂蚁字红线扩展至 Web 与插件 UI 全站并彻底清零 258 处 `< 11px`。

### 7. 整体信息架构（IA）重塑、热加载插件一键开面板、P3R 战术双栏舞台与图脉冲止噪
- **7 大正交主域（桌面端 ↔ Web 端 100% 同名同构）**：
  - 顶栏统一收拢为 **`对话` · `灵境` · `记忆` · `团队` · `AuraBot` · `插件` · `设置`**；
  - 彻底废除对话左栏底部杂乱的 6 键「扩展工作台 Hub」（释放垂直空间还给会话列表），正式将 `AuraBot` 从「事件」扶正、将 `插件` 晋升一级主域（同步消灭 Web 端 `/plugins` 零入口孤岛），收拢原 `认知`/`体征`/`委员会` 重影；
  - 桌面端顶栏右侧彻底瘦身：移除 11 主题圆点托盘与重复「主题中心」按钮，合为一颗「当前主题胶囊」（左键直达主题中心、右键快切主题）。
- **热加载插件卡片全量打通「一键打开面板」**：
  - 后端支持顶层 `ui`/`panelUrl`、路由自动探测 `/api/p/<id>/ui`、`aurabot` 适配插件自动映射，并为本机同源插件 HTML 面板自动幂等注入鉴权 Token（不再写操作 401）；
  - 桌面端与 Web 端插件卡片均提供主按钮「打开面板」（原生视图 / 社区 Web 面板），纯无 UI 后台插件提供「查看路由/工具」行内详情抽屉。
- **P3R 18×4K 壁纸速切 · 主机级黄金双栏舞台（桌面端 + Web 双端）**：
  - 合并去重原重复 3 遍的 P3R 壁纸画廊为唯一单屏双栏舞台：左 28% 九角色紧凑战术列表 + 顶栏 `16:9 总攻击风 | 2:3 负空间立绘` 双风切换 + 右 72% `LIVE STAGE PREVIEW` 高清实时预览（负空间竖图原生纯色无缝铺底、绝不切头）+ `↑↓ 选人 · Tab 切风 · Enter 应用` 快捷键。
- **ECHO 图脉冲线索（Graph Pulse / HMM）4 层止噪根治**：
  - 修复切词垃圾碎片与高频开发泛词黑名单，接入 `content_class='dialogue'` + 生产大库动态 DF 截断与 IDF 加权 + 克隆去重 + 逆度惩罚，斩断 2-hop 回声自激，增设独立有效词数 $\ge 2$ / 当前会话排除 / 原文重叠终审门禁，并修复话题切换阈值（`subgraphOverlap < 0.08`）与阻尼自动卸载，彻底杜绝推送风马牛不相及会话。

### 8. ECHO 下一代混合记忆检索（P0 + P1 硬件感知精排按需安装 + 80 题 Golden Benchmark）
- **P0 零新模型落地（增量延迟 ~5ms）**：
  - 新增三路动态权重 RRF 引擎（`echo-hybrid-search.mjs`：FTS5 精确词面 + 句窗语义向量 + 《墨》结构化账本，跨通道权威归一化）、零 LLM 成本 `Contextual Window Header`（编码带上下文头、`char_start/char_end` 严守零偏移）、CRAG 三态自纠偏门控（`high / ambiguous / abstain` 宁缺毋滥）、以及 Schema v15 只追加旁路表 `mo_ledger_supersede`（死守 `MO_APPEND_ONLY` 红线并防旧事实诈尸）；
  - 接入 `GET /api/echo/hybrid-search` 与 `soul_echo_search(mode="hybrid")`（保持 42 个 MCP 工具零增殖）。
- **P1 硬件感知精排推荐与按需下载（安装包 0 体积增量）**：
  - 新增 `echo-reranker.mjs` 与 `/api/echo/reranker/{status,install,cancel,uninstall}`：非阻塞探测本机 CPU/RAM/GPU 并智能分档推荐（高配独显/大内存主推 `BAAI/bge-reranker-v2-m3` ONNX DirectML GPU 优先自动回落 CPU；中配推 `bge-reranker-base`；低配纯 P0 零下载），白名单防 SSRF + 国内镜像流式进度；
  - 桌面端 `setup_wizard.rs` 与 Web 端 `setup.html` 第 3 步双端同步接入硬件推荐与一键按需安装卡片。
- **80 题 Golden Benchmark 自动评测集（`tools/echo-golden-benchmark.mjs`）**：
  - 覆盖精确符号 / 旧事实覆写 / 否定约束 / 2-hop 多跳 / 负样本弃权 5 大类各 16 题；实测对比 Legacy 纯向量基线：`Recall@5` `51.6% → 82.8% (+31.3pp)`、`MRR@10` `35.0% → 70.4% (+35.4pp)`、`旧事实压制率` `18.8% → 62.5% (+43.8pp)`、`否定 Top-1` `37.5% → 100.0% (+62.5pp)`、`负样本弃权精度` `0.0% → 81.3% (+81.3pp)`，`P95Latency = 8.6ms`。
- **Darwin-ECHO 三级神经反射弧、微观适应度自然选择与 LLM 判官权重竞争进化**：
  - 新增 `echo-reflex.mjs`（L0 脊髓反射弧实测 `P95 = 0.312ms` / L1 杏仁核直觉 `~4.1ms` / L2 海马体按需深潜）与 `echo-fitness.mjs`（严守「全忆永不删」红线：立功自动晋升 L0，连续无视/废止自动沉降回冷全忆库闭嘴）；
  - 新增 `echo-evolution.mjs` 与 `tools/darwin-echo-evolve.mjs`：80 题客观硬分 + LLM 判官正反双序盲评（100% 防位置偏置、强脱敏、默认零偷偷烧钱）双闸门晋级 + 20 代原子回滚；8 代竞争进化实测把 `Recall@5` 进一步推升至 **`90.6% (+39.0pp vs Legacy)`**、`FalseAbstainRate` 降至 `6.25%`；
  - 新增开源架构全景文档 [`docs/ECHO-Architecture-Overview.md`](docs/ECHO-Architecture-Overview.md)。

---

## 分发附件与 SHA-256 校验清单

| 文件名 | 用途 | 字节数 | SHA-256 |
|---|---|---|---|
| `AgentSoul-2.6.1-portable.zip` | 绿色便携完整版（含原生 Rust 桌面端 + Rust 内核 + 模型 + 20 主题） | `167,805,118` (160.0 MB) | `4b17ca117258c6328f937a5fc698287c2df8921e25eba952501dfb005cb48509` |
| `AgentSoul-Setup-2.6.1.exe` | Windows 图形安装/原地升级程序（保留既有配置与数据） | `167,988,436` (160.2 MB) | `e7234ef20d0063ab4053b6cd2f346467802b396e900a7f96a7fb524dc2e57af8` |
| `AgentSoul-2.6.1-htmlpatch.zip` | 轻量前端界面热补丁包（含 `shared/` 与 `themes/`） | `837,138` (818 KB) | `753184bb140e15797696934b6fbd8e8619cee678a22f17c07c0a435d5e11a4f3` |
| `AgentSoul-P3R-18-4K-Wallpapers.zip` | P3R 9 角色 18 张 4K 超清扩展壁纸包（主题中心可按需一键下载） | `79,457,721` (75.8 MB) | `77944105f94300f989fab0ec48468921858131a4354cf0a82b628c8c290e4763` |
| `SHA256SUMS.txt` / `SHA256SUMS-2.6.1.txt` | 校验和清单（注：未配置 Authenticode 代码签名证书） | `453` | `6b925e7797aa2bfd4427543bec0100a7e8b3800203aa9d48864fbe789fd45160` |

---

## 升级说明
- 原地升级与卸载均**严格保留**原有 `config.json`（含 DPAPI 凭据）、`data/` 会话/索引/账本与 `workspace/`。
- 便携版用户可直接通过底栏「检查更新」原地无痛热升级，或下载 `AgentSoul-2.6.1-portable.zip` 解压覆盖；图形安装包运行 `AgentSoul-Setup-2.6.1.exe`。
