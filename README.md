# AgentSoul

> **v4.2.9-preview.1 预览版（`v4main` 预览轨）**：面向超长任务的底座根治与 ECHO v4.3 数理进化双波合流——① **7310 主线程零阻塞与通道顺滑**：`echo-query-worker.mjs` 双槽分离（`hybrid` 常驻向量/白化槽 + `embedFallback` RPC 回调；独立 `fts` Worker 池默认 2.5s 硬终止自动重建），`soul_echo_search(fts)` 与 `/api/echo/search` 全量卸载并新增多词严格 AND→软 OR 降级；`grep_files`/`grep`/`glob` 升级 `rg` 优先 + 异步分片 12s 优雅截断并默认跳过重型目录（显式传 `data/...` 放行）；L1 自动反射设 2.5s 硬截止 + 后台预热 + `stageTimings` 归因；`echoStats` 默认剥离 500KB+ 原始 `cursorJson`；精确格式化守卫放行 `Format-List`/`Format-Table`/`--format`，`run_shell` 新增原生 `shell: "powershell"` UTF-16LE Base64 通道，系统静态提示注入当前版本与源码目录，FocusState 异步清理幽灵路径，`soul_context` 优先直读原生 `s_*` 会话真实水位；② **`tool_log_read` 四层零落空体系**：Rust 内核 `tool_store` 落地 `.idx` 跨进程增量热重载（半行安全）、Windows `MoveFileExW` 无空窗原子替换 `manifest.json` 及 `provider_call_id` 唯一前缀别名索引（多候选返 `409 AMBIGUOUS_CALL_ID`）；JS 侧加装 `durable: true` 折叠门闩、严禁截断 `ptr`、`tool_log_read` `foldPolicy: 'never'` 与同会话 `frames.jsonl` 可验证回退；③ **ECHO 全源覆盖、噪音净化与 HMM 双轨校准**：Per-Source 窗口模型回落 + `echo-vectors` 解除 `dsh` 假死锁 + `semantic_search` 窗向量 `MaxSim + 0.15*Top2` 平滑降级；`v4Prefixes` 纳入原生 `s_*` 与 `codex-` 并将 `summary`/`compaction.summary` 正式分流至 `echo_summaries`（带跨代 `cmpId` 消歧）；窗/图双侧默认过滤 `<SYSTEM_MESSAGE>`/纯 `[tool_calls]` 噪音并开放 `includeNonDialogue: true`；HMM 校准为 `dwell` + `fast-track` 双轨触发与强实体续接防误切；④ **ECHO v4.3 自驱动关系算子与五臂离线消融**：落地版本化先单位化软白化 + 双校准、零二次投影 `lookupProjectedWindowVector`、独立 Z 门控 + 3 通道正核 + $L_2$ Soft-Tropical Banach 收缩迭代 + Kahn 精确替代线性化 + 浅拷贝预算打包（默认灰度 `AGENT_SOUL_ECHO_RELATIONAL=off|shadow|on`）；新增 `--suite=v43-5arm` 零泄漏五臂消融（Hive 真实 23 章长文 holdout 上 E 相对 A `Recall@1: 0.180→0.220` +4.0pp、`MRR@10: 0.2546→0.2746` +2.0pp，4 项安全硬门全绿，同时诚实保留 PAC-Bayes 小样本未晋级判词与旧 4 臂字节确定性；独立红队 QA 1 P0 + 4 P1 + 6 P2 全清零）。
> **v4.2.8-preview.2 基础**：双引擎并发专家团队与微信/钉钉风格工作群聊全面打通——① **彻底根治 `codex exec resume` 多轮追问报错与真·多轮气泡对话**：重写 `_buildCliArgs(resume)` 严禁传入 `codex exec resume` 不支持的 `--color`/`-C`/`-s`/`--add-dir`（非 `bypassAll` 改用 `-c sandbox_mode` / `-c approval_policy`，末尾规范 `-- <SESSION_ID> <PROMPT>` 并加固空 `sessionId` fail-fast 与 `"-"` 防护；真机本机 `codex.exe` 两轮 `spawn + exec resume` 实测 `exitCode=0`、`user→assistant→user→assistant` 4 条气泡一次跑通），同步为 `CodexEngine` 落地脱敏持久化的 40 条多轮 `messages[]` 对话流；② **同时拉起 CLI 侧 + Soul 本体侧双引擎联合作战群**：新增 `POST /api/team/soul/spawn` 与 `POST /api/team/dual-spawn`（均纳入 `write-manifest.mjs` 并严守回环 + `X-Soul-Token` + 只读 + 密封盲审群 `403 COMMITTEE_SEALED` 门禁），支持一键并发拉起 Codex CLI 专家与 AgentSoul 原生会话分身（共享 ECHO 记忆、人格与书房）进同一联合作战群，`GET /api/team/instances/swarm/:id` 融合返回 `linkedCodexAgents` 与 `workers[].lastMessage`，`POST /api/team/codex/spawn` 支持 `swarmId` 实时绑群，群内追问支持精准 `@CLI`、`@Soul` 与 `@全体双引擎`（不静默跳过运行中 CLI 专家）；③ **微信/钉钉风格 IM 协作群聊与双聊天入口闭环**：Rust 桌面端将「团队」页升级为辨识度鲜明的 IM 工作群界面（左栏 34×34 圆角方形群头像 `厅/双/魂/CLI/议` + 呼吸在线点 + 最新消息预览 + 超紧凑 2 行三池微条，中栏 3 档发起工坊 + 居中入群/分工提示条 + 双引擎同流限宽 IM 气泡 + 底部 `@全体双引擎/@CLI/@Soul` 工具栏输入区，右栏分组「群信息」抽屉），与 1-on-1 主对话清晰区隔；同时新建 `src/tools/team-tools.mjs` 向主对话 `ToolRegistry` 注册 7 个原生团队工具（`team_dual_spawn` / `team_codex_spawn` / `team_soul_spawn` / `team_codex_council` / `team_codex_pipeline` / `team_steer` / `team_status`，6 个写工具全部写入 `SOCIAL_READONLY_DENY` 与 `PTC_WRITE_TOOLS` 守住只读/社交/PTC 红线），并在主对话顶栏新增「专家团队」快捷芯片，实现「主对话直接召唤团队 + 团队页直接开复杂任务」双入口互通（独立红队 QA 2 P0 + 6 P1 全部清零，Node 团队套件 **22/22** + Rust 桌面端全量单测零 warning 全绿）。
> **v4.2.8-preview.1 基础**：三大里程碑级融合与视觉质变——① **反重力 Codex 专家台 v3.0 × Swarm × 委员会「一体化团队作战群聊室」**：后端以纯 Node.js >=22 零第三方 npm 依赖原生落地 `src/team/{codex-engine,codex-cost-radar,codex-git-diff,codex-sessions}.mjs`（三池智能路由 `smart/auto/official/ssll/deepseek`、DeepSeek UTC+8 分时电价雷达 `0.5x/1x` 与省钱统计、5 大角色预设、单向无环容灾 DAG、卡顿看门狗与 384K 输出预算熔断、红蓝对抗议会、串联自动接力流水线、中文路径安全 Diff 抽屉、近 14 天 `~/.codex/sessions/` 历史会话打捞、凭据最小隔离脱敏与 Markdown 战报），并统一接入 `TEAM_KINDS = ['swarm','committee','codex']`、14 个 `/api/team/codex/*` 路由与 `soul-swarm` `createCodexAdapter`；Rust 原生 GPU 桌面端将团队指挥台、Codex 专家台与委员会审议融为一等**三栏响应式「团队作战群聊室」**（左栏频道 + 电价雷达 + 4 合 1 开群工坊，中栏统一成员气泡流 + 卡顿一键升 GPT + `@全体/@成员` 快捷输入舱，右栏可折叠成员名册 / 红绿源码 Diff / 原始终端与工具轨迹，委员会一键切换 14 态矢量 DAG 详图）；② **对话欢迎图构图自适应重构**：修复潮汐来信主题被本机青釉私享皮肤劫持顶替，保留 `TideLetterR2` 忠实左右分栏护脸裁切 + 48px 柔和渐变斜切；其余 11 套主题升级为「上方 16:9 完整宽屏剧照 + 下方横向 3 列快捷启程卡」永不切脸、永不裁断第 3 张卡，空会话态物理禁显 `↓ 回到底部` 浮钮并修齐工作区提示间距；③ **复活全站「七大表面材质工艺」真实物理与几何管线**：打通 `theme.rs → soul_gfx → stage_widgets → ui_kit → tide_r2 → theme_center`，磨砂玻璃 / 液态折射 / 宣纸乌丝（含右下朱砂微印） / 战术斜切（`[5,14,5,14]` 45° 斜切 + L 形校准角标） / 手账书签（虚线针脚 + 右上燕尾缎带） / 极光双线（双轨流光 + 四角微芒） / 纯色素面（零模糊零投影）全站含顶部三大 UI 预设卡立竿见影呈现截然不同质感，并补齐五维工坊实时光学样板预览卡与滑块间距（桌面端 **467/467**、Node 团队套件 **18/18** 全绿，独立红队 QA 守门 5 P0 + 5 P1 全部清零）。
> **v4.2.7-preview.2 基础**：基于 `v4.2.7-preview.1` 实机全链路排查与热修——① **根治 `TideArc` 全部记忆子页空白**（消除 `main.rs` 顶部返回条误用 `ui.horizontal_centered` 撑满 100% 屏高将 `3D 记忆星图` / `认知与情绪` / `既视感` / `日记` / `主动记忆` 等子页挤出视口的缺陷，改为固定 36px 通栏返回条 + 真朝左 `<` 矢量箭头，下方释放 >92% 视口全高自由滚动）；② **P3R 悬浮换魂色环智能避让 248px 蓝图侧栏**（在 `TideArc` 记忆档案与校准手册页自动停靠屏幕右缘，彻底消除左侧序号/导航遮挡）；③ **根治切换暗色旗舰主题仍停留在潮汐白纸与克莱因蓝**（旗舰主题「立即应用 / 实时试穿」自动清除旧 `palette_theme_id` 覆写，启动阶段自动净化存量 `desktop-prefs.json` 中跨主题残留的 `tide-letter-r2` 色板覆写）；④ **根治 Node Core `/api/status` 3.5s–34s 扫盘阻塞与 5000ms 超时风暴**（`status-data.mjs` 升级 60s TTL + Stale-While-Revalidate 单飞行后台刷新、`40-产物索引` 400 文件上限、`fsSweepStats` 超时压至 1200ms，`/api/status` 路由启用 5s/30s SWR；同步为六层遥测卡片补齐 `.truncate()` + 悬停全文杜绝长产物名向左溢出边框）；⑤ **实机细节打磨**（主题卡片工艺微饰裁切至按钮栏上方不再遮挡「立即应用」、首页暗色壁纸右上角 `- □ ×` 增加半透明衬底胶囊、聊天顶栏「会话栏」补齐左侧安全距；桌面端 **461/461**、Node 状态套件 **55/55** 全绿）。
> **v4.2.7-preview.1 基础**：五大深度重构与全栈减负——① **P0 卡死/卡顿与滚动溢出彻底终结**：斩断桌面端 `pendingCoreThemeIntent` + `tide-letter-r2` 404 触发的 0ms 无限 HTTP/重绘风暴（400/404/422 立即净化清除 intent、409/5xx 指数退避 `2s→5s→15s` 上限 3 次、Core 侧兼容兜底桌面独占色板 ID），消除插件页同步加载 Live2D 与悬停 144Hz 空转；修复 `echo_panel.rs` 宽屏 `vec2(body_width, 0.0)` 滚动压扁及 `TideArc` 记忆页 620px 拓扑硬叠挤压（切入子页整页切换满高滚动），补齐插件/联邦/委员会/团队/角色档案/蓝图侧栏全分辨率响应式折行与垂直滚动；② **全面继承 JOUSKA AAA 前端美学并推广至全十二曜**：落地无框自定义标题栏与 `- □ ×` 控制键（G-056 防键盘误触、四边四角缩放热区与拖曳/双击最大化）、7 域绘本级图文下拉抽屉、248px 海岸蓝图侧栏（领域大徽记、菱形时间轴、独立滚动与 25° 底角饰）、独立前景 Toast 浮层（G-059 零布局跳动）、角色档案标尺与人脸瞄准环、联邦居中 `SOUL HUB` 6 节点电路星图、主题中心三大 UI 预设展示卡，并参数化高对比（≥7:1）适配全十二旗舰主题；③ **全栈性能、内存/显存与包体大瘦身**：桌面端波形顶点减载 >90% 且静态 0 重算、大图 WebP 迁至后台异步解码、`TideLetterR2` 字体表浅克隆共享 `Arc<FontData>`（直省 52.8 MB RAM）、`/api/themes` 6s→60s 与 Events 页动静分离、TextureLruCache 预算压至 160 MiB + 四档帧率分级（0/30/60/144Hz）+ `lto="thin"`（`AgentSoulNative.exe` 从 25.03 MB 降至 **19.77 MB**）；Rust Kernel `IndexRow.lower` 改为空串零拷贝哨兵（纯中文/小写 0 堆分配，直省 75–90 MB RAM）；Node Core 补齐 SQLite PRAGMA、默认关闭 50ms 阻塞探针与 `fs.*Sync` 劫持（-1,200 次/分唤醒）、ONNX Embedder/Reranker 与 Float32 向量矩阵 10–12 分钟空闲自动卸载；分发载荷去重双份壁纸与裁剪 1,785 个 `@img/sharp` 等死肉文件（净减 **44.48 MB** 载荷）；④ **AuraBot（灵犀）参考图占位符 & 群聊工具全链路根治**：Rust 内核接入 `ssrf_mode` 并在 TUN/Fake-IP（`198.18.0.0/15`）下对 QQ 官方媒体 CDN 白名单安全放行（内网/回环/元数据仍严格封禁），补齐 `get_image` 本地白名单根目录、跨回合 15 分钟近期参考图队列、引用消息 `onebot.get_msg` 拉图、CQ 码解析、拉图失败显式提示与 `turn_ref_tokens` 防静默降级；Node Core 修复 `loop.mjs` 跳过 `execute` 工具导致 `qq_draw_image`/`qq_web_search` 报 `not registered` 及空回执，持久化 `FRAME.USER.images` 激活跨回合视觉记忆；⑤ **合入 PR #66**（安装器 `/RESTART` 自动重启）并收口 PR #63/#64（桌面端 **458/458**、AuraBot Rust **26/26**、Kernel `aurabot` **27/27**、Node 回归 **134/134** 全绿）。
> **v4.2.6-preview.1 基础**：四大内核级重磅跃进——① **ECHO × 换气纯数理内核重构与在线实装**：归档统一数学基础（`docs/v4/echo-huanqi-unified-math-kernel.md`）与零依赖原型（`benchmarks/v3/math-kernel-prototype.mjs`），上线生产模块 `src/db/echo-math-kernel.mjs`、`src/vctx/huanqi-math-packer.mjs`（2048d 平衡三进制位平面点积实测 **9.05×** 加速、**16×–19.98×** 压缩；22 阶 Chebyshev 热核最大误差 **`1.665e-16`**；单调次模联合打包 + 前缀字节稳定性 `1.0` + PAC-Bayes 离线防过拟合门禁），并将固定容量最小堆 Top-K（$O(N\log K)$）直接接入 ECHO 元数据向量检索（120k 候选 K=32 实测 **15.11ms vs 913.05ms = 60.44×** 加速且与全排序 100% 确定性一致）与混合检索 `mathKernelProvenance`；② **Soul Harness 三家大成 Wave 1 执行内核**：融合 DSH v0.3.0 / Codex / Antigravity 落地 `RunContextV1`、`ToolExecutor` 统一回执契约、独立 Verifier 强约束 `ReviewEngine`、PTC 稳定子键与单步续跑、断电恢复对账与 `leaseEpoch` 递增、零继承 `/side` 旁路分支、脱敏 Prompt Section Trace、快照绑定 Hunk 精准回滚与 Computer Use 人工审批队列（99/99 Harness 测试全绿）；③ **重构 UI 彻底分离、点击无响应根治与 UI 预设导入导出**：严分经典工作台与重构 UI（主题包携带重构 UI 预设时严格锁定不回跳经典、`F8` 仅切壳不改主题色板，修复自定义 TideArc 主题包首页点击入口卡死与无响应缺陷），主题中心新增 `.soultheme` v1.2 UI 预设 JSON 导入/导出/切换（含 6 项无头真实指针点击回归全绿）；④ **144Hz 游戏引擎级渲染与核心算法升级**：落地统一 `FrameScheduler`（活动路径 `6.944ms` = 144Hz，彻底清零 `16ms/33ms` 旧上限与 `1500ms/2000ms` 静止定时器，后台健康/主题轮询迁入异步任务并按响应指纹去重实现严格前景 0Hz 静止睡眠）、闭式解析阻尼弹簧（60Hz/144Hz 轨迹误差 `<1e-4` + 活跃集合）、2000 条变高聊天流 Fenwick Tree 视口虚拟化 + 零 `ChatEntry` 克隆 + 有界 Markdown AST 缓存（命中率 `>95%`）、SSE 游标解析与原子重绘去重合帧、纹理 LRU $O(\log C)$ 淘汰、ECHO 星图 `Arc<GraphTopologyResponse>` 零深拷贝 + 完整边指纹 + 大图 3D 八叉树 Barnes-Hut、Studio Rig / Live2D / Tide R2 持久缓冲复用及零开销可开关 `FrameTimeProfiler`（桌面端 446/446 + `studio-rig` 104/104 全绿）。
> **v4.2.5-preview.1 基础**：全十二曜统一落地「潮汐航线（`TideArc`）」沉浸全屏壳层与 1:1 Tide R2 五页体验——将 `DesktopShellMode::{Classic, TideArc}` 壳层与 12 套主题色板/壁纸彻底解耦（支持 P3R / 视界 / 宋韵等全十二曜启用弧形全屏导航、`1–7 / 方向键 / Enter` 直达、顶部极简浮条 `< 首页 | 页面 ∨`、海岸档案侧栏、角色档案与 ECHO 声波拓扑索引；`.soultheme` v1.2 新增可选 `shell_profile` 声明；主题中心一键切换并支持「切回原界面」）；地毯式根治全 12 主题切换 13 项缺陷（修复深色 P3R `选择工作区 ▼` 浅米黄底橙字串色、补齐 `.soultheme` 运行时 WCAG 门禁、拦截未安装商店主题试穿退化与身份覆盖、低功耗试穿禁点提示与完整恢复快照、P3R 换角清旧壁纸 slug 与卸载误激活、Core 远端快照 409 覆盖本地主题、F8 与主题中心状态同步、禁用态主题适配、P3R 壁纸定向失效缓存、Tide R2 展示字体热切与试穿壳还原，80/80 回归单测全绿）；正式吸收 DSH v0.3.0 调研落地独立 Computer Use 安全底座（`docs/v4/dsh-v030-cua-absorption-rfc.md`、`src/computer-use/` 6 模块与 7 个 `soul_cua_*` 工具，强制主控独占、零社交域暴露、敏感/提权窗口拒访、人工窗口白名单、`toggleMouse` 异常必抬起与全局急停，12/12 契约与本机只读冒烟通过）。
> **v4.2.4-preview.1 基础**：前端美学全量满血落地——100% 原汁原味复刻「潮汐来信 · Tide R2（海岸邮局）」7 张原版超清插画（3340×1884 海岸邮局白龙×鲸尾主视觉、近景红枫双角色、2:1 宽幅角色档案、透明底雕版主标题与深海蓝标牌衬底、海燕衔信徽章、3×2 版画六入口功能图集）及完整全屏首页 / 双角色档案 / 主题中心真插画预览；正式随包内置 HORIZON×P3R 全部 18 张高清双画风壁纸（9 角色 × 3200×1800 总攻击 / 1600×2400 负空间立绘，GPU 上传上限升至 3200px 并支持角色级回退），并清零 7 项视觉退化（消除 P3R 居中剧场偏右 34px、无框光刃去粗描边与动态高光芯、左侧色环与速切点击区扩容 ≥32px、ECHO/Committee/Events 11px 元信息提档至 CAPTION、Events 去卡片套娃、输入框闲置流光收敛）。
> **v4.2.3-preview.1 基础**：根治大库检索主线程卡死与 Harness 卡点误判「Core 离线」（ECHO 文件型检索全量卸载至后台 Worker、`/api/health` 纯内存 `<1ms` 极速化、桌面端引入「在线 / Core 繁忙高延迟 / 真离线」三态、灵犀续租抗抖动与 Outbox 16 MiB 媒体上限）；兑现 AuraBot 分身受控只读工具集（`qq_web_search`、`qq_painting_ledger`、`qq_inspect_painting`，并拦截 `[FOLDED_ARG]` 误传）。
> **v4.2.2-preview.1 基础**：完成 Wave 8D 灵犀跨语言群策略唯一契约收敛（`contracts/group-policy.v1.json`，Node/Rust 12 条 Golden Vectors 零漂移校验并保留 `legacy-v1` 兼容档）、落地低性能开销物理弹簧动效 Phase 2（顶栏滑动霓虹光棱、切页 `Full` 专属渐入、ECHO 星图悬停弹簧与静止零重绘彻底治理）及灵犀单轴事件脉冲时间线，同时上线 ECHO 双时态冲突/覆盖证据链（`temporalProvenance`）与离线确定性多臂消融 Runner（`benchmarks/v3/echo-ablation-runner.mjs`）。
> **v4.2.1-preview.1 基础**：打通移动端 ↔ PC Core 全链路 ACP/MEMSYNC 互联与桌面端手机配对 ACP 状态卡/热切换、上线零丢原话「换气检查点时间旅行（Checkpoint Diff & Rewind）」前后端闭环，并首发低性能开销物理弹簧微动效体系（滑动光刃指示器、六槽缓动与前景 Toast 弹入，静止 0 重绘）。
> **v4.2.0-preview.1 基础**：对齐 `mobile/` 0.4.0（FFI 18 + iOS + 鸿蒙）与 PC 端 `/api/acp/ws`、清零 PR #63/#64 与 Issue #60/#40、落地 ECHO v4.2 双时态/双语多跳/CRAG 软分层并清零 3 处数学反例、点亮 Wave 6 Harness v4 SQLite WAL 持久化装配，桌面端新增 ECHO 白盒归因抽屉、GeneVault/Isotropy 观测台、右翼「工程 / Runs」驾驶舱与六槽/dSB 实时透视条。
> **v4.1.2 稳定版摘要**：打通灵犀（Presence / AuraBot）Rust → Core Outbox 全链路出站契约，并全面沿用 Tide R2 × HORIZON×P3R 液璃典藏布局重整桌面端各视图顶部层级，消灭多层横幅叠罗汉。
> - **灵犀出站全链路闭环**：补齐 `CoreOutboxEnvelope.runtime`、在 `acquire/renew` 与出站构造时保底回填被公开视图隐藏的本地 `instance_id`、兼容解析 `payload.message` / `payload` 参数、对齐 `send_poke` 白名单与路由，并双侧透出顶层 `externalMessageId`，彻底根治 `core_outbox_http_403:CHANNEL_LEASE_REQUIRED` 及后续隐性断链。
> - **Tide R2 液璃布局全面减负**：全站引入单行 `40px` `compact_toolbar_header` 与右下前景浮层 Toast；设置页宽屏改为左 `196px` 固定目录 + 右侧独立滚动区，主题中心移除重复低功耗大横幅、折叠摘要条并按需展开 P3R 黄金双栏舞台，让主题大卡直占首屏；灵犀、记忆、团队、插件、体征统一收口紧凑单行顶条与等宽自适应摘要条。
> - **v4.1.1 基础**：清零 17 项跨端 P0/P1 真缺陷、落实 HORIZON × P3R 单层折射与高可读磨砂浮雕卡工艺，并确立 `dev → v4main → ASstable` 稳定发行轨。
> **v4.0.0 架构基础**：
> - **ECHO 记忆与换气内核（Wave 0–5）**：大库非阻塞工作线程与字节指纹增量快照、可证明换气前缀复用（真实 `AgentLoop` 回放 **`99.12%`** vs 旧模式 `55.71%`）、RSI M1/M2 防自反馈与 225/225 分区泄漏审计、自适应软白化 + 无量纲 Z-score CRAG（L0 误截率降至 **`0.0%`**）、精确作用域指针负边 + 经典确定性 Blume-Capel `dSB` 三态打包（60 子图净值相对 Greedy `+33.67%` / Knapsack `+9.41%`，同主题误伤率 `0.0%`）、`GeneVault` 只追加事务仓（9 类故障 × 100 次回滚 `100/100 PASS`）与离线 RSI 合并门禁，以及 **VCTX-100M** 零新增 LLM 工具虚拟上下文引擎（`100.00 MiB` 压测 Worker 扫描 `718.79 ms`、堆增量 `13.62 MB`、主线程 P99 `19.35 ms`）；同步公开数学基础文档 [`docs/v4/echo-mathematical-foundations.md`](docs/v4/echo-mathematical-foundations.md)。
> - **工程底座、多宿主与原生事件层（Wave 6–8）**：Harness v4.0 持久化 `TaskRun` / Worktree 隔离 / 独立审查循环与 RFC 8628 开发者工作台；5 主平台（Codex / Claude Code / Antigravity / OpenCode / Generic MCP）+ 2 兼容入口（DSH / ZCode）四态实测自接入与 Ed25519 一次性签署跨宿主协调；「**灵犀（`presence`）**」原生事件层跨进程通道租约防重连冲突与六层联动。
> - **开放视觉协议、Live2D 像素穿透桌宠与社区协作（Wave 9–10）**：`.soultheme` v1.1 免重编译动态原生主题运行时 + R1/R2/R3 自动视觉审核；Creative Studio v5 双引擎语义拆层、`qa_gate` 8 项自动化视觉门禁、`.soulrig v5` 与桌面端逐像素 Alpha 穿透桌宠；反馈弹窗原生拖放去 EXIF 截图/脱敏日志并由 `gh` CLI 一键发起 Issue / PR。

从单一宿主解耦出来的**独立灵魂层运行时**——把会话原文、分层记忆检索、只追加账本、人格层与多端活体形象收归独立软件管理，通过标准协议接入任意 AI Harness。

| 分支 | 定位 | 状态 |
|---|---|---|
| `dev` | 核心协作者共创区（审查通过后按批合入 `v4main`） | 活跃开发中 |
| **`v4main`** | **预览主线** —— 受保护的 v4 集成基线，接收审查与 CI 通过的变更 | 候选验证中 |
| **`ASstable`** | **稳定发行轨** —— 从验收通过的 `v4main` 提交晋级，记录生产验收与制品摘要 | 按发布晋级 |
| `main` | v3 历史分支（寄生于单一宿主的旧插件形态，与 v4 不兼容） | 已停止维护 |

> 若 `git clone` 落到旧分支，请先切换：`git checkout v4main`。

### 适用场景与运行边界

- **推荐形态（Attached）**：搭配外部 AI Harness（DeepSeek Harness / Antigravity / Claude Code / Codex / ZCode）使用——宿主负责对话与工具执行，AgentSoul 负责跨会话原文留存、记忆检索、账本守卫与多端状态聚合。也支持独立运行内置 Harness 对话。
- **内嵌 LLM 依赖（核心功能必需）**：纯本地计算可完成收帧、建索引与账本门禁，但换气诊断、语义检索辅助与自主判断需要配置 LLM。支持 13+ 主流云端供应商（OpenAI / Anthropic / Gemini 三协议，推荐本机 DPAPI 加密存 Key），也支持 **Ollama / LM Studio / vLLM** 等本地模型免 Key 直连。
- **运行时要求**：Node.js `>= 22.23.4` 或 `24.x`（依赖内置 `node:sqlite` FTS5，后端**零第三方 npm 依赖**）；Rust 桌面端与内核随 Windows 发布包预编译分发。

---

## 核心能力与实测边界

### 五项核心护城河

1. **原文永久留存 + 门牌指针 + 检索前计数一致性闸**：会话原文以裸 JSONL（`frames.jsonl` / `index.jsonl`）持久化，所有检索结果均带可回溯门牌（`log:` / `v4log:` / `idx:` / `file:`）。检索前的一致性闸门执行**基础词表与 FTS5 影子表的行数计数及来源游标核对**（明确为计数与来源元数据对齐，**不逐条全表比对磁盘原文**），失配即 fail-closed 抛 `ECHO_INDEX_STALE`；最终返回给调用方的命中条目会在返回前核对对应门牌的当前原文，漂移则抛 `ECHO_VECTOR_STALE`。
2. **只追加账本 + 权限闸 + 宪章语义守卫**：生产《墨》主动记忆采用 SQLite `mo_ledger`（支持全局/账本只读态），`promise` 承诺类型强制双闸人工确认；工具守卫保持单调只否决与声明式 `L1/L2/L3` 能力门禁；**插件机制实测边界**：ESM 热重载核心提供作用域资源 LIFO 回收、路径穿越拦截与写路由内核鉴权，纯计算场景可选 `worker_threads + WebAssembly` 沙箱（`sandbox: 'wasm'`），并非全功能 OS 级隔离沙箱。
3. **单自我多宿主**：同一份人格、账本与记忆库独立常驻本地，通过 MCP 与轻量控制桥接服务 5 大开发宿主，并同步延伸至桌面原生端、Web 控制台与 Android 移动端（`mobile/`）。
4. **SELF 骨架/活体分离与包尾前缀缓存**：将静态人格与规则前缀冻结在头部，将运行态动态线索收拢至 `<runtime_tail>` 包尾以稳定 KV 前缀；包尾设计基准测试中相邻请求公共前缀实测约 **92%**（真实线上缓存命中率受模型商策略与会话内容影响）。
5. **纯 Rust 零闭源依赖形象引擎与合规生态**：自研纯 Rust 骨骼引擎 `studio-rig`（`.soulrig`）与四轨统一舞台（`.microrig` v2 局部差分微动 / `.avloop` / `SoulRig` / Clean-Room C-ABI 扩展槽），桌面与移动共用核心 crate。形象生态路线为 **SoulRig 默认 + 可选 VTube Studio 桥 + `psd2live` 互操作**，严守 Clean-Room 合规（绝不逆向 `.moc3`，尊重明确拒绝 AI 代理参与的开源项目）。

### 实测能力概览

| 维度 | 当前基线（实测口径） | 详见文档 |
|---|---|---|
| **MCP 工具面** | **42 个**核心工具（34 个 `soul_*` + 8 个 `qq_*`）+ 插件动态扩展 | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| **ECHO 记忆与数学基础** | 4 层索引 + `echo-graph.db` / `ge_conflict` 负边侧表 + 软白化 Z-score CRAG + `GeneVault` 只追加版本仓 + VCTX-100M 零新工具虚拟上下文 | [docs/ECHO-ARCHITECTURE.md](docs/ECHO-ARCHITECTURE.md) · [数学基础](docs/v4/echo-mathematical-foundations.md) |
| **核心器官与事件层** | `autonomy` · `compaction` · `context` · `huanqi`（dSB 三态打包） · `ledger` · `presence`（灵犀） · `soul-ark` · `waker` | [docs/已知限制.md](docs/已知限制.md) |
| **宿主兼容与跨宿主协调** | 5 主平台（Codex / Claude Code / Antigravity / OpenCode / Generic MCP）+ 2 兼容（DSH / ZCode），四态实测验真与 Ed25519 审批协调 | [docs/BOOTSTRAP-PROMPTS.md](docs/BOOTSTRAP-PROMPTS.md) |
| **依赖形态** | Node 后端零第三方 npm 依赖 + 纯 Rust 原生内核/桌面端/形象引擎 | [CONTRIBUTING.md](CONTRIBUTING.md) |

---

## 快速安装与 5 分钟上手

### 1. 下载与启动（Windows x64）

前往 GitHub Releases 获取最新发行版：  
👉 **https://github.com/cyanwell/dsh-agent-soul/releases/latest**

- **图形安装（推荐）**：运行 `AgentSoul-Setup-<ver>.exe`（无需管理员权限，默认装至 `%LOCALAPPDATA%\Programs\AgentSoul`）。原地升级或卸载**均保留**原有 `config.json`（含 DPAPI 加密凭据）与 `data/` 会话、索引及账本数据。
- **绿色便携**：解压 `AgentSoul-<ver>-portable.zip` 后，以**当前登录用户身份**运行 `AgentSoulNative.exe`（`SYSTEM` 身份无法解密 DPAPI Key）。如需关闭启动期 24 小时版本检查提示，设环境变量 `AGENT_SOUL_NO_UPDATE_CHECK=1`。

### 2. 配置模型并验证可用性

1. 首次启动打开 `http://127.0.0.1:7310/setup`（或桌面端「设置 → 模型接入」），填入云端 API Key（推荐保存为本机 DPAPI 密文）或指向本地 Ollama / LM Studio / vLLM 服务。`config.json` 中 `llm` 段典型配置如下：
   ```json
   {
     "llm": {
       "protocol": "openai",
       "model": "deepseek-chat",
       "baseUrl": "https://api.deepseek.com",
       "apiKeyRef": "dpapi:deepseek-official"
     }
   }
   ```
   > 凭据引用优先级：`dpapi:<id>`（推荐，Windows DPAPI 加密）或 `env:<ENV_NAME>`（环境变量），不建议明文写入 `apiKey`。
2. 调用健康检查确认真实可用（**不要只看 `llmReady`**——它只证明 Key 解得开，`llmUsable: true` 才证明最近一次真实调用成功；若 `llmUsable: false` 且 `llmLastError` 含 `402`，表示账户余额不足）：
   ```powershell
   Invoke-WebRequest http://127.0.0.1:7310/api/health -UseBasicParsing
   ```
   ```json
   {
     "llmReady": true,
     "llmUsable": true,
     "llmLastError": null
   }
   ```

### 3. 接入你的 AI 宿主

- **Antigravity / Claude Code / Codex / ZCode**：在设置页自动探测本机宿主、查看能力矩阵并一键复制对应 MCP 配置。
- **DeepSeek Harness (DSH)**：需在 DSH 侧安装本仓库 `plugins/` 下的 `dsh-agent-soul-bridge` 与 `dsh-mcp-hub`（详见 [`plugins/README.md`](plugins/README.md)），并可将 [`docs/BOOTSTRAP-PROMPTS.md`](docs/BOOTSTRAP-PROMPTS.md) 中的新用户/老用户迁移提示词直接复制给宿主会话自动完成装配与建库。
- **源码运行与自检（开发者）**：
  ```bash
  npm start                 # 启动本地 7310 Core
  npm test                  # 运行 Node 单元、契约与打包策略测试
  npm run privacy:check     # 运行隐私与凭据零泄露门禁
  npm run build:kernel      # 编译 Rust 本地内核（native/agent-soul-kernel）
  npm run build:desktop     # 编译 Rust 原生桌面端（native/agent-soul-desktop）
  ```
- 如需接入 OneBot（QQ 通道）、查看启动脚本避坑或执行本机发版打包，请查阅 [`docs/RELEASE-GUIDE.md`](docs/RELEASE-GUIDE.md)。

---

## 界面与多端形态

| 端形态 | 实现与定位 | 核心内容 |
|---|---|---|
| **原生桌面端**（默认主程序） | `native/agent-soul-desktop` → `AgentSoulNative.exe`（Rust `eframe/egui` + OpenGL 3.3 SDF，无 WebView 依赖，支持 CPU 回退） | **7 栏工作台**（灵境 / 对话 + 活体舞台 / 记忆 / 团队 / 灵犀事件层 / 插件 / 设置含 Live2D 与桌宠）+ `.soultheme` v1.1 动态开放主题 + 逐像素 Alpha 穿透桌宠 + 拖放附件反馈弹窗 |
| **Web 控制台**（回退/浏览器访问） | `src/web/`（零构建静态页，监听 `http://127.0.0.1:7310`） | `/lumen` 星系、`/dashboard` 概览、`/organs` 器官、`/echo` 回声、`/yantai` 账本、`/waker` 台账、`/settings` 设置 |
| **Android 移动端** | `mobile/`（纯 Rust 核心 `soul-core` / `soul-llm` / `soul-ffi` + UniFFI + Kotlin/Compose 薄壳） | 所有账本闸门、审批、密钥与回合语义收归 Rust 核心，UI 严格遵循 [`mobile/UI-CONTRACT.md`](mobile/UI-CONTRACT.md) 8 条红线 |

---

## 仓库目录结构

```text
agent-soul/
├── src/                    # 本地 7310 Core（Node ESM 零第三方依赖）
│   ├── agent/              #   Harness 上下文管理、回合循环与换气停滞刹车
│   ├── adapters/           #   MCP 工具、控制通道与宿主/出站适配
│   ├── cognitive/          #   原生融合认知与 HMM 记忆脉冲
│   ├── db/                 #   SQLite meta / vectors / echo-graph / mo_ledger
│   ├── federation/         #   跨平台联邦协作总线、Ed25519 配对与一次性审批协调
│   ├── harness/            #   Harness v4.0 TaskRun / Worktrees / Review / Watchdog / PTC
│   ├── memory/             #   EchoMemoryKernel / GeneVault / 离线 RSI / dSB 换气打包
│   ├── organs/             #   autonomy / compaction / ledger / soul-ark / waker
│   ├── presence/           #   灵犀原生事件层（跨进程租约、统一 Envelope 与六层联动）
│   ├── team/               #   原生融合智能体团队与专家委员会
│   ├── vctx/               #   VCTX-100M 零新工具虚拟上下文（分页、路标树、仲裁、MMU）
│   └── web/                #   Web 控制台、主题 v1.1 审核、Live2D 接口与 HTTP/SSE 服务
├── native/                 # Rust 原生组件（Rust-First 演进主力）
│   ├── agent-soul-desktop/ #   原生 GPU 桌面端（soul_gfx / stage / workspace）
│   ├── agent-soul-kernel/  #   Tokio + Axum 高性能本地 IO/检索/反代内核
│   └── studio-rig/         #   纯 Rust 零 C 依赖 2D 骨骼形象引擎（与 Creative Studio 镜像同步）
├── mobile/                 # Android 移动端（Rust soul-core/soul-ffi + Kotlin Compose 薄壳）
├── plugins/                # 宿主桥接插件（DSH / Antigravity）与内置扩展插件
├── tools/                  # 索引同步、打包发布与 *-selftest / verify-* 验证工具
├── test/                   # Node 单元/集成/契约与打包门禁测试
├── docs/                   # 架构说明、装配指南、发布手册与历史 release notes 归档
├── seed/ & sql/            # 首启脱敏人格模板与 SQLite Schema
├── CHANGELOG.md            # 完整历史版本变更记录
└── CONTRIBUTING.md         # 开源协作规范、Rust-First 宪章与合规红线
```

---

## 协作开发与社区生态

欢迎通过 Issue、PR 或设计/生态协作参与共建，完整规范见 [**`CONTRIBUTING.md`**](CONTRIBUTING.md)：

- **双分支与模块领地**：`v4main` 为受保护稳定发行主线（PR 过 6 项硬闸门合入）；`dev` 为核心协作者自治共创区（Push 前须完成 5 步自审、声明板块与目录且通过 `privacy-guard --check-repo`）。
- **Rust-First 路线**：新核心能力、客户端、移动端与形象引擎统一采用 Rust；历史 Node 层冻结维护（只修不膨、逐步下沉）；UI 壳层保持薄壳。
- **外部游戏与合规红线**：预留 `plugins/games/<game-id>/` 工厂注入解耦契约（世界事件与现实账本 `mo_ledger` 严格隔离、禁止静默写注册表与二进制入仓）；全仓严守 Clean-Room 合规，不逆向闭源格式，尊重拒绝 AI 代理参与的开源项目。

---

## 最新版本摘要

### 4.1.1 全栈 P0/P1 深度清零与 HORIZON×P3R 液璃工艺全站落地（2026-12-14）

- **灵犀通道健康自愈与租约收敛（Rust Kernel）**：入站 OneBot `Meta` 心跳/生命周期帧与周期 `get_login_info()` 联合自愈 `ws_online` 并实时同步 `transportConnected`；WS 断连立即真实上报离线；建连前 TCP 预探 + 租约单飞互斥，根治未建连租约空转递增与误报 `offline`（`agent-soul-kernel` 70/70 单测全绿）。
- **全栈 11 项 Node Core & Web P0/P1 根治**：`/api/dev/gh/status` 接入真实 Windows 多路径 `gh.exe` 探测；`devAccountSvc` 接入 DPAPI SecretStore 持久化与邮箱激活通路；插件商店支持离线/下架安全卸载并消除 HTTP 200 假绿；双轨更新（`ASstable` / `v4main`）全链路透传；补齐 `write-manifest` / `auth` v4.1 路由白名单与探针真实数据；修复换气 `compactRatio` 参数错位、多会话预算串台、编码工具动态 `ctx.workspace`、`sessionPresets` 持久化、自净游标分页与 `shell.html` 历史图片回放/纯图发送/非 HTTPS 指纹降级（新增 10 项回归 + 12 套件 82/82 全绿）。
- **桌面端交互排障与 HORIZON×P3R 液璃全站精调**：解除开发者模式死锁与开关假绿、补齐 10 项操作回执与错误 Toast、Windows 安装器支持 UAC `ShellExecuteW("runas")` 且更新退场强制停止托管 Core；全站折射压限 `<= 0.06`、内层卡片统一关闭二次折射改高可读磨砂浮雕面、全站顶栏与子页签拆除“框中框”统一无框 2px 光刃、左侧换魂安全区扩至 `68px`、重配 `09 GLM` 墨炭翠玉独立色相并规范 9 大旗舰模型正式名、重构双核光纤拓扑与 32px 紧凑供应商胶囊带、纹理 LRU 提至 `384 MiB`（390/390 全绿）。

### 4.1.0 稳定性修复、开发者生态装配与全量发布门禁（2026-12-14）

- **稳定修复与四项 PR 合入**：闭环处理 AuraBot Core 租约拒绝和错误码丢失、超大上下文固定帧截断、Web 图片输入恢复、ECHO OOV 旧版召回兼容及插件 effect 默认值兼容；修正 Golden 80 历史指标口径，并加入 RSI 合成索引构建、全量测试门禁和 CI。四项合入覆盖稳定性修复、图片交互、基准与发布门禁。
- **开发者账户与本机调试工作台**：设置页新增设备码账户流程、最高级调试权限状态、只读诊断探针、脱敏诊断包预览、`gh` 接入指引、dev/PR 动态和共创交流区。Core 使用统一 `X-Soul-Token` 请求头、loopback 与 `SOUL_READONLY` 门禁；离线交流内容明确标注为本地示例。
- **插件社区商店**：新增目录读取、Manifest/能力/审计契约复核和需用户确认的 PluginHost 受控动作。没有可信发布索引时回退到不可安装的本地示例，不运行外部脚本。
- **前端设计包吸收**：整理 Tide、JOUSKA 与 Visual Design Playbook 的设计交接、跨端主题 Token、实际视觉证据、授权与验收边界，沿用现有 Rust/Web 主题系统，不将未授权字体或素材打入发行包。
- **基准与稳定发行轨**：统一权威基准采用 AgentSoul 记忆基准 v3.0；发行晋级路径为 `dev → v4main → ASstable`，稳定仓需通过全量门禁与本机生产验收后再晋级。

### 4.0.1 灵犀全链路打通、全站 P0/P1 实测热修与 ECHO 软白化 CRAG 连续性修复（2026-12-13）

- **灵犀（`presence`）原生事件层与桌面端全链路打通**：修复桌面端 `PresenceStatusResponse.brand` 与 `EventsIngressView.last_error` 双 DTO 对象反序列化报错；统一 Rust/Node 通道 ID 为 `qq_onebot`（消除 `onebot:snowluma` 400 刷屏死循环）并补齐 `transportConnected` 实时上报与 `preferredOwner` 主权仲裁；Web 灵犀页对齐 `/api/questions`；Rust Kernel 启动消费 `snowluma.auto_start` 并放宽 `server.mjs` 代理超时至 15s；修复旧 AuraBot 迁移丢白名单群 / `ownerLevel` 归零 / 截断 `/v1` 路径 4 处偏差并收口 `GET /api/aurabot` 脱敏。
- **全站 P0/P1 路由与降级热修**：修复 `GET /api/huanqi/panel` 无外部 Bridge 时抛 HTTP 500（改为优雅降级扫描原生会话帧并返回 200）；解除 `core-entry.mjs` 对 Wave 7 `/api/federation/jobs*` 的 503 截胡；修复桌面端一键重启 Core（对齐 `/api/system/restart-core`）、Swarm 单体操作、RustKernel 检索与双核看护 4 处路由错位。
- **ECHO 软白化 CRAG 连续性修复**：消除 `echo-hybrid-search.mjs` 软白化下 `vecPart` 在 `topZ < 2.6` 处的 `0.578 → 0` 阶跃清零误杀，完整保留 `geometryZLock` 双锁拦截不变量。

### 4.0.0 全栈架构正式大版本：ECHO 公理化与离线 RSI、VCTX-100M、Harness v4.0、5+ 宿主 Ed25519 协调、灵犀事件层、`.soultheme` v1.1 与像素穿透桌宠（2026-12-13）

- **ECHO 记忆引擎公理化升级与可证明换气（Wave 0–4）**：
  - **大库止血 & 协议稳态（Wave 0）**：窗口快照按源/模型/维度字节摘要 SHA-256 增量校验、只读混合检索与 L0 冷启动迁入独立 `echo-query-worker.mjs`（独占写锁下事件循环零长阻塞、优雅降级 `ECHO_QUERY_BUSY`）、工具调用按 `turnId + step` 精准配对与发送前就地修复；
  - **可证明换气 & 防自反馈 RSI M1/M2（Wave 1）**：真实 `AgentLoop` 10 轮 30 请求回放验证缓存感知模式跨轮前缀复用率 **`99.12%`**（旧模式 `55.71%`）且 `20/20` 逐字节无损回查；助手回复仅记诊断不污染默认权重（1,000 轮 `0` 隐式写回），Darwin 改为提案 + HMAC-SHA256 候选绑定票据发布，W1-C 评测分区泄漏审计检出 `225/225` 注入泄漏；
  - **软白化几何帧 & 无量纲 Z-score CRAG（Wave 2）**：低秩主轴谱压缩 + 自适应阻尼 + WASM SIMD 加速（512d 复用帧投影 `0.0048 ms/条`），L0 默认先验提分替代盲目短路使 80 题误截率降至 **`0.0%`**，纯 Hopfield 禁豁免 OOV 硬锁；
  - **精确作用域指针负边 & Blume-Capel dSB 三态打包（Wave 3）**：物理隔离侧表 `ge_conflict` 与 `append_only` 免疫将同主题无辜原话误伤率由 `100%` 降至 **`0.0%`**；经典确定性 36 步 `dSB` 打包器（非量子）在 60 子图消融中相对 Greedy 净值 **`+33.67%`** / Knapsack **`+9.41%`**，硬预算超窗显式返 `INFEASIBLE_HARD_BUDGET`；公开数学公理与边界分析见 [`docs/v4/echo-mathematical-foundations.md`](docs/v4/echo-mathematical-foundations.md)；
  - **`GeneVault` 只追加事务仓 & 离线 RSI（Wave 4）**：不可变 `RecallSnapshot` 版本束、SHA-256 哈希链日志、跨进程租约锁与 `expectedActiveEpoch` CAS（9 类故障 × 100 次安全回滚 **`100/100 PASS`**、`0` 混读）；6 类离线确定性提案器、严格 A6 反数据窥探消融与硬拒合成基准的独立合并门禁。
- **VCTX-100M 零新工具虚拟上下文引擎（Wave 5）**：
  - 零新增 LLM 工具（`addedLlmTools === 0`），通过 `corpus:` 门牌、`realpath` 防逃逸、跨块/多行 PEM 脱敏、`64 KiB` 不可突破输出硬顶、零 LLM 脱值路标树、两阶段预算仲裁（30 轮 `0` 溢出）与 128 MiB RAM / 512 MiB 磁盘 LRU MMU 处理百兆语料；真实 `100.00 MiB` 压测 Worker 扫描 `718.79 ms`、堆增量 `13.62 MB`、主线程 P99 `19.35 ms`。
- **Harness v4.0、5+ 宿主 Ed25519 协调与灵犀事件层（Wave 6–8）**：
  - **Harness v4.0（Wave 6）**：SQLite WAL 持久化 `TaskRun` 与 SHA-256 检查点冷启动对账、Git Worktree 隔离、文件写域锁、独立审查修复循环、Project Hooks、Watchdog 监督与 RFC 8628 开发者工作台；
  - **多宿主自接入与跨宿主协调（Wave 7）**：`GET /api/harnesses?apiVersion=2` 覆盖 5 主平台 + 2 兼容入口四态实测验真，支持版本化自接入提示词、Ed25519 公钥配对、RFC 8785 修订哈希签名、一次性单消费审批账本与隔离 9 字节 `BRIDGE_OK` 闭环验收；
  - **灵犀（`presence`）原生事件层（Wave 8）**：无损迁移并剥离明文密钥、跨进程 CAS 通道租约根治双运行时冲突、统一 Envelope 与原始字节 Webhook HMAC 防重放，六层联动 Outbox / Waker / 认知情绪 / 跨宿主协调并兼容 `/api/aurabot/*`。
- **`.soultheme` v1.1 动态开放主题、Creative Studio v5 视觉门禁、像素穿透桌宠与拖放反馈 PR（Wave 9–10 + 社区协作）**：
  - **`.soultheme` v1.1（Wave 9）**：桌面端 `theme_runtime_v11.rs` 解除编译期 `ThemeId` 限制，支持自定义字体、静态净化 SVG 图标与 `sceneSlots` 场景插槽免重编译运行，配套 R1（含 `border.default >= 1.65:1`）/ R2 / R3 自动视觉审核与事务化导入回滚；
  - **Creative Studio v5 & 像素穿透桌宠（Wave 10）**：`studio-rig` 新增双引擎语义拆层接口（Nano Banana 3 契约 + 本地 See-Through 兜底）、8 项自动化视觉 `qa_gate` 与 `.soulrig v5`；统一 `AvatarPackageManifest` 接口与桌面端 `pet_hit_mask.rs` 逐像素 Alpha 命中穿透浮窗及「Live2D 与桌宠」7 区段设置页；
  - **反馈拖放附件 & `gh` CLI 一键 Issue/PR**：桌面反馈弹窗支持直接拖放截图/日志/补丁，自动执行字节级 EXIF/XMP 剥离、魔数/SVG/Zip Slip 拦截与文本脱敏，预览内容哈希联动校验后通过 `gh` CLI 零 shell 注入一键发 Issue 或 Fork PR。

### 3.3.0 ECHO-T0 三进制记忆加速内核、换气 v3.1 逻辑 5 段式 CCP 上下文编译、Hopfield 灰度多跳与 AuraBot 多模态直传（2026-12-11）

- **ECHO-T0 三进制记忆加速内核（Wave 1–2，Rust `agent-soul-kernel v0.6.0`）**：
  - 经真实 `477,949` 行 512d `bge-small-zh-v1.5` 生产库双轨验真定案：采用 `Centered`（全局均值拔除）+ 固定随机符号 FWHT 正交旋转 + 库端 1-Trit 位平面与行缩放 + 查询端 2-Level Asymmetric 双三进制平面 + Stage 1 只读 `memmap2` `.f32mmap` 精确余弦精排，实测 **15.5×** 常驻内存压缩（`933.5 MB → 60.2 MB`），`γ*=0.75 / M=6144` 轨 A 真实非对称查询达到 **`R@20 = 100.00%`（2,400/2,400 零漏检） / `R@100 = 99.85%` / `NDCG@20 = 1.000000`**；
  - 落地 `native/agent-soul-kernel/src/ternary_index.rs`（动态 64 维对齐支持 512d/1024d、运行时 `AVX2+POPCNT+FMA` 三档分发、`.tvec` 5-trits/byte 紧凑快照与 $\mathbb{F}_3[x]$ CRC、Windows 无锁不可变代次文件切换、`Base + DeltaTail` 增量同步与免 SQL 流式 Compaction）及 `/kernel/echo/ternary/{search,sync,status,invalidate}` 路由；
  - 新增 Node 侧二进制帧客户端 `src/db/echo-ternary-client.mjs`（默认 `AGENT_SOUL_ECHO_TERNARY=auto`、100ms 硬超时、3 次失败进 15s 断路器、`strictMode()` 自动旁路、内核离线零 `stderr` 无感回落同步检索，严守 `ECHO_WINDOW_STALE` 交付前校验）。
- **换气（HuanQi）v3.1 × 逻辑 5 段式上下文编译协议（CCP v1.0，Wave 3）**：
  - 修复 3 处 Prefix-Cache 击穿点：默认升级 `cache-aware-turn-fold`（5 轮跨回合前缀复用率对比实测从 `59.5%` 提升至 `100.0%`）、`step-masker.mjs` 新增 `batchStride=3` 分批遮蔽、历史检查点 `summary` 转为 `role: 'user'` + `[CHECKPOINT_CONTEXT]`（全 Provider 0 中间 `system`、0 连续 `user`）；
  - 新增 `context-compiler.mjs`（逻辑 5 段 `S0 StaticCore / S1 FocusState / S2 CompiledMemory / S3 HotDialog / S4 CurrentInput` × 物理缓存最优顺序）、`$0` 零云端维护 `focus-state.mjs`（硬封顶 400 tokens、永不裁 `pinned`）与 `<2KB` 零正文 `compile-manifest.mjs`（会话侧车滚动落盘、绝不写 `meta.sqlite`），新增 5 条 `/api/harness/focus*` & `/api/harness/manifests` 路由并补齐防路径穿越与只读门禁。
- **Modern Hopfield 实时一步多跳灰度通道（Wave 4）**：
  - 在 `src/db/echo-hybrid-search.mjs` 新增独立第 5 路 `hopfield` 通道（默认关闭，支持 `AGENT_SOUL_ECHO_HOPFIELD=on` 灰度开启），用于补足未建图冷窗期跨会话 2-hop 语义桥；严格落实 4 条 CRAG 零污染铁律（`vectorScore` 恒填原始查询余弦 `rawQueryCos`、`hopfieldWeight=0.14`、不计入 `independentSources` 多路共振、不豁免 CRAG OOV 硬锁）。
- **Wave 0 一线止血与 Darwin 每周自动进化持久化**：
  - **AuraBot 纯 Rust 多模态直传**：打通 `onebot.rs` `get_image` + `media.rs` 严格魔数/GIF 多帧/防 SSRF 下载 + `chat/hub.rs` 回复时按需拉图 + `aurabot_turn.rs` 对齐 `chatModels` 路由并拆出 `dynamicContext` 保前缀缓存 + `native-runtime.mjs` 消费 `visionMode (auto|on|off)` 与模型拒图自动降级重试，并清理双端无效假 `visionModel` 输入框；
  - **Native 桌面端顶栏重构**：引入 4 档 `TopBarDensity` + 实测宽三区槽位分配，完整展示 7 项导航（`对话 / 灵境 / 记忆 / 团队 / AuraBot / 插件 / 设置`），多分辨率零挤压零遮挡；
  - **Darwin-ECHO 每周自动进化持久化**：持久化 `darwin-policy.json` 并支持跨重启/关机到期补跑调度。

### 3.2.0 ECHO v3.2 硬化与真机 ONNX Reranker 唤醒、情绪认知全链路接通、按需增强版 PTC + Preset 体系与 JOUSKA 液璃典藏原生化（2026-12-11）

- **ECHO v3.2 全面硬化、真机 ONNX Reranker 唤醒与 Layer 0 确定性减法**：清零 11 项 P0/P1 漏洞（`AGENT_SOUL_READONLY` 零写穿透、14 条遗漏路由对齐 `write-manifest`、多源向量化遍历、LRU 矩阵缓存、单飞防 OOM 锁）；无需 `npm install` 直接复用内置运行库唤醒本机 `bge-reranker-v2-m3` + 标准 SentencePiece 分词 + `210/350` 双段拼接 + 30ms 强符号快轨；修复 4 处读路径真伤（L0 收窄、锚点级防株连废止、CRAG OOV 硬锁与强向量豁免、硬核/弱书名号 2-hop 分层防抢跑）；新增 Layer 0 确定性工具压缩与模板降权（`echo-tool-compact.mjs`）及公共模型下载器（`model-downloader.mjs`，4 个重灾模块净减 524 行重复代码）。80 题 Golden 全满贯 **100%**，蜂巢 552 多跳无精排 `Top-1` 跃升至 **92.8% / Top-3 98.7%**。
- **情绪认知（Always-On Intent v2.5）彻底接通**：对齐 JS Fallback 与 Rust 3 条种子规则，新增首次自动冷启动与存量 83 字节空 `rulebook.json` 平滑复苏；修复 `desktop-sample` 空体假绿（真实单次探测失败返 HTTP 422）与默认规则池锁定 400 报错；打通 `AgentLoop.turn → EventBus → EmotionEngine → SSE` 实时 Valence/Arousal 阻尼演化闭环；Rust 原生桌面端补齐冷启动引导卡、传感器开关、气质预设、规则行内启停删除与近期对话情绪演化轨。
- **按需增强版 PTC 引擎 + 5 套原生 Harness Preset**：新增 `soul_ptc_exec` + `soul_ptc_catalog` 按需双工具（平时所有原生工具照常直连一步一回头，需要批量/并发聚合时按需调起，零常驻签名 Token 税）；落地 Worker Thread + `node:vm` 双层隔离沙箱（VM 内部参数纯值收敛 + 宿主桥接零异常穿透，阻断 `process/fetch/require/constructor` 与宿主 Error 原型链逃逸）、支持 `Promise.all` 并发、`checkpoint()` 实时流进度条、`abortRun()` 早停、五重硬熔断与凭据脱敏、单调权限收敛；内置 `yanqing-all` / `yanqing-standard` / `yanqing-distill` / `yanqing-coder` / `yanqing-social-readonly` 5 套 Preset + 自定义持久化，桌面端与 Web 顶栏同步上线 Preset 切换胶囊与按需 PTC 开关。
- **JOUSKA HORIZON×P3R 液璃典藏 6 项原生实装 + 双端 UX 缺陷根治**：集成全新液璃星鲸图标（EXE/任务栏/托盘/灵动岛全覆盖）、18×4K 双画风壁纸零配置发现、HORIZON 无框光刃灵动岛、左侧 01–09 旗舰模型换魂色环/攻立速切/纯矢量四角星一键纯赏壁纸（`Esc` 恢复）、320ms 棱镜虹光斜扫与输入框角色流光束、以及全站居中/全宽液璃剧场切换（完整保留纯白极简低功耗模式 0 GPU 浪费）；彻底修复桌面端 `Core > Desktop` 版本横幅 SemVer 误报降级乌龙（并在 `make-dist.mjs` 焊死双版本一致性硬门禁）与用户气泡 `[复制][引用]` 远距断层自动隐藏问题。

### 3.1.1 Qwen3-Embedding-0.6B 旗舰向量底座与 15.6 GB 生产库 25.5× 极速热缓存（2026-12-11）

- 高配设备新增可选 1024 维 `Qwen3-Embedding-0.6B` ONNX INT8 按需一键升级（双 `model_key` 零覆盖共存、后台增量建窗、随时无损切回），修复 `echo-vector-cache.mjs` 缓存键为规范化 `dbPath`，使 15.6 GB 生产库热召回从 `10.1s` 降至 `397ms`（25.5× 提速）。

### 3.1.0 ECHO v3.1 脏库可逆自净与元认知盲区地图、AuraBot 纯 Rust 全灭虫与 Harness 原生会话体验升级（2026-12-11）

- **ECHO v3.1 记忆卫生与元认知三大新能力**：落地历史脏库三分类可逆自净（注入面 `injection` / 二手群聊转录 `secondhand_transcript` / 重复《墨》`duplicate_mo`，原话永不删除、隔离随时一键可逆恢复）、条件级负路由（`notApplicableWhen` / `applicableWhen` 细粒度上下文拦截）与元认知盲区地图（`self_check` 自动统计弃权高频主题并支持标记已补齐），Desktop Rust 与 Web 双端「ECHO 神经观测台」同步上线可视化与一键治理面板。
- **AuraBot 纯 Rust 全灭虫与 Harness 原生会话栏**：完成 AuraBot Rust 侧全链路缺陷清零，原生桌面端对话工作台新增 Harness 原生会话栏与自动会话标题生成，并合入社区协作与工程修复 PR #53–#57。

### 3.0.1 Darwin-ECHO 离线进化自包含评测器热修（2026-12-11）

- **彻底修复点击「离线 6 代进化」报错 `runEvolutionCycle requires evaluateGenomeFn`**：新增 100% 纯 `src/db/` 自包含双源评测器 `src/memory/darwin-evaluator.mjs`（仓库环境自动跑 80 题 Golden Benchmark，便携生产端自动启用内置 5 类精选语料，零 `tools/` 依赖、零外网、零残留），接入 `src/memory/echo-kernel.mjs` 实测 `POST /api/echo/darwin/evolve` 返回 `200 OK` 并正常晋升进化基因。

### 3.0.0 ECHO v3.0 神经记忆进化内核、换气 v3.0 虚拟内存、双端神经观测台与全页真机零假绿稳定版（2026-12-11）

- **ECHO v3.0 神经记忆内核与四路融合检索**：新增 POSIX/端口/命名等价精确符号识别、Entity-Bridge 2-Hop 第 4 路多跳通道、泛词 IDF + CRAG 三态弃权门控与跨表级联废止链（80 题 Golden Benchmark：Recall@5 `51.6% → 92.2%`、2-Hop 多跳 `25% → 100%`、负样本弃权 `100%`）；统一记忆总线 `EchoMemoryKernel` 落地 L0/L1/L2 反射弧分级唤起（L0 `P95=0.286ms`）、回合反馈自然选择与默认关闭不烧额度的 Darwin-ECHO 权重进化（手动或显式开启、单轮上限 20 题）。
- **换气（HuanQi）v3.0 虚拟内存上下文引擎**：落地 Cache-Aware 步级无损观察遮蔽（低水位 `<96KB` 严格 append-only 保 95%–99% Prompt Prefix KV Cache 零击穿；高压水位保留最近 3 步完整原文、五重白名单硬免疫，将更早大只读输出零 LLM 成本折为不可变门牌 `v4log:<sid>#seq=<N>`），配套三层虚拟内存水位模型（`prefixLocked / hotWorking / warmPointer`）与 ECHO 双向分页契约。
- **双端交互精修、模块化拆分与零假绿真机验收**：抽离 `src/memory/index.mjs` 统一域门面与 `huanqi-routes.mjs` / `system-v3-routes.mjs`；Desktop Rust 与 Web 双端同步上线三段式换气肺活量条、工具卡片一键「无损回页」胶囊、连续换气横幅智能合并与第 8 记忆子页「🧬 神经观测台 v3」；彻底清零双端新手向导 3 处假绿隐患、`/settings` 首屏假脏浮条与窄屏导航错位、索引同步警告噪音及 `/chat`/`/plugins` 折行截断问题。

### 2.6.1 AuraBot 单一真相源零回档、Web ↔ Rust 双端对齐互通、黑洞视界/P3R/壁纸/动效深修、既视感死锁根治与手机双向记忆同步（2026-12-10）

- **彻底根治 AuraBot 配置回档与双套分裂**：锁定全进程唯一 `AURABOT_DATA_DIR`（防双目录漂移），确立 Rust Kernel 为单一写盘权威（取消桌面端并发双写与静默吞错），补齐人设激活/群防/鱼头衔过滤落盘与 Windows 重试原子重命名，新增 `POST /api/aurabot/rust/api/reload` 与 `configPath` 全链路透明展示，并打通 QQ/OneBot 一键连接端点同步。
- **Web 端不再退役 · 与 Rust 桌面端双端对齐互通**：Web 顶栏重构为与桌面端一致的 7 大主导航 + 20 主题分组快切 + 更新胶囊 + GitHub 脱敏反馈弹窗；新建统一复用组件 `aurabot-studio.js`（`/aurabot` 与 `/events` 直连单一 Rust 真相接口）；升级 4-Tab 主题中心、对话壳「肺活量 + 一键换气」、认知双子分页（DejaVu × HMM + Always-On Intent 情绪池）、5 类关系分类天文星图与设置页，并实现 **Desktop ↔ Web 主题双向实时热同步**。
- **黑洞视界 / P3R / 动态壁纸 / 一镜到底动效全盘精修**：修复黑洞视界顶栏贴旧照片断层、Stage 舞台缺真黑洞与 `Ambient` 短路问题，强化瓷白水墨奇点对比度；解锁壁纸挂载托盘退出与唤回自动解绑、提升壁纸至 30fps 纯壁纸禅意视图并防双屏误杀；补齐 P3R 舞台 4K 壁纸、6 款深色角色专属 `scrim` 与 Web/桌面切角对齐；修复全局 `SpringPool` 双倍速 double-tick Bug、桌面「灵魂机制」`autonomy.quietHours` 400 拒写、以及 DejaVu 既视感小样本 Samuelson 数学死锁。
- **合入社区重磅 PR #50 & #51（安全加固 + 手机端记忆同步 `agent-soul-memsync/v1`）**：合入主题商店 CSS 注入/Windows 保留名/SHA256 强制门禁、GitHub 协作预览内容哈希一致/异步防冻结/stdin 正文、Always-On/HPA 停用泄漏修复、`ShellExecuteW` 防命令注入、`config.json` 并发写锁、便携更新 UTF-8 BOM、`gsv.cpp/` 与 `htmlpatch` 打包补全，以及手机通道双向脱敏《墨》记忆同步协议与配对页开关。

### 2.6.0 十一曜旗舰美学与四分页主题商店、HPA 插件架构、Always-On 主动意图情绪引擎、GitHub CLI 协作反馈与桌面动态壁纸挂载（2026-12-10）

- **十一曜原生主题体系 + GPU 引力黑洞着色器 + P3R 9 角色 18×4K 动态切换**：在既有 8 套原生旗舰主题上正式实装社区大师美学三件套——`P3R Reload`（午夜电青斜切风 + 按需动态读取 9 角色 18×4K 壁纸与对角线斜切转场）、`Horizon Porcelain`（视界瓷白光学内棱镜玻璃）与 `Horizon Void`（GLSL 330 Core 事件视界引力黑洞 + 吸积盘涡流，含 CPU 高精回退）；全 11 主题 × 5 级表面 100% 通过 WCAG 2.1 AA/AAA 对比度门禁。
- **四分页主题中心工作台 + 在线社区商店 + 情绪流光边框 + Win32 动态壁纸挂载**：升级主题中心为「旗舰十一曜 / 在线社区商店 / 五维深度工坊 / 打包投稿与 PR 发布」四分页；支持无脑拉取 `v4main` 主题商店清单、10 秒实时试穿（`Esc` 无痕还原）、一键安装/卸载与按需下载 4K 扩展资源；新增阅读场景自动降暗背景（`<= 0.20`）、联动实时情绪状态的绕边流光边框（`MoodBorderBeam`），以及吸收自 HORIZON（MIT）的 Win32 `WorkerW` 桌面动态壁纸层挂载（兼容 Win10/Win11 24H2，全屏窗口遮挡自动 0% GPU 休眠）。
- **合并 `dev` 核心架构突破（HPA v1.2 + Always-On Intent v2.5 + GSV.CPP 按需语音接入）**：完整合入 6 模块 HPA 插件架构与热重载生命周期、一等原生插件 `always-on-intent v2.5.0`（Rust 确定性状态机 + 1,228 行可维护情绪池 + 桌面端「认知 → 主动意图与情绪池」原生工作台），并同步 `core-guard` / `echo-live` / `peer-watchdog` 稳定性修复；`gsv.cpp` 语音合成保留接口与按需一键安装脚本（`gsv.cpp/install-gsv.ps1`），绝不预装大模型撑胖安装包。
- **内置 GitHub CLI (`gh`) 社区协作引擎 & UI 美学自动化门禁**：底栏新增「反馈 / 提 Issue」入口，自动收集并经 `privacy-guard` 双重脱敏的诊断快照供用户预览确认后，通过本机 `gh` CLI 一键创建带标签 Issue 或提交社区主题 PR（未安装/未登录 `gh` 时自动优雅降级至浏览器预填链接）；新增 `tools/ui-design-gate.mjs` 美学反模式自动化扫描门禁。

### 2.5.0 原生 8 主题一镜到底美学升级、AuraBot 纯 Rust 吸收与事件层工坊、无痛更新、Harness 精细配置与社区皮肤中心（2026-12-09）

- **原生 8 主题美学精修 & 一镜到底动效（含共享坐标镜头推移）**：全量清零 27 个 Rust 文件硬编码漏色并补齐 8 主题 × `surface_0..=surface_4` 全表面 WCAG 2.1 AA 门禁；打通 `FontRole` 7 档与 `font_scale`（0.85x–1.35x）缩放；全仓 56 处动效 100% 接入 `MotionMode`（`Off` 零多余重绘）；移除 160ms 切 Tab 纯色黑幕，落地「灵境 ↔ 对话右翼」Live2D 共享坐标镜头推移（`HeroStageMorphState` + `RectSpring`）、全站 L2 模态 `ModalPop` 渐进景深与 240ms 平滑换肤。
- **彻底退役「星系（Galaxy）」& 根治社区 P0 Bug**：将 Rust Kernel 行数、宿主管线接入数、联邦星网在线数与手动遥测刷新无损迁入「灵境」；根治便携版 Kernel 指标快照假死、ECHO 面板三行 `无读数`、`Capability` 长文本撑爆弹窗黑屏及 `freshness` / `ledger` 回显缺陷。
- **AuraBot 纯 Rust 转写吸收 & 事件层 Soul 化原生工坊**：新增零外网依赖纯 Rust 核心库 `native/agent-soul-aurabot/`（7,639 行，含 RFC6455 WS、OneBot v11 双通道/断线补发、`leak-guard` 防泄露清洗与 SQLite 账本）并挂载进常驻微内核 `agent-soul-kernel`；桌面端事件层落地 6 组 16 视图 Soul 原生「AuraBot 工坊」，彻底消灭外部浏览器外跳。
- **无痛检测更新 + Harness 逐模型精细自定义 + 换气设置与肺活量微条 + 社区皮肤中心 (`themes/`)**：底栏常驻版本更新入口与启动单次温和提醒（SHA256 校验 + 便携版原地热替 / 手动打开目录双模式）；支持逐模型视觉开关（含传图门禁）、上下文窗口、MaxTokens 与思考强度挡位预选；开放全部 27 项换气/水位/自治/ECHO 参数与对话区「肺活量」呼吸微条；顶层 `themes/` 建仓并支持 `.soultheme` 一键打包、一键生成 `v4main` PR 投稿包及 `.microrig` 活体校验。

完整历史版本变更见 [`CHANGELOG.md`](CHANGELOG.md)。

---

## 文档索引

| 文档 | 内容说明 |
|---|---|
| [`CHANGELOG.md`](CHANGELOG.md) | 完整历史版本变更记录（含 v4.0.0 里程碑与实测口径注记） |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | 双分支模型、6 大协作域、游戏插件契约、Rust-First 宪章与合规红线 |
| [`docs/v4/echo-mathematical-foundations.md`](docs/v4/echo-mathematical-foundations.md) | ECHO 记忆系统的纯数学公理化理论、几何边界与反例构造 |
| [`docs/BOOTSTRAP-PROMPTS.md`](docs/BOOTSTRAP-PROMPTS.md) | 新用户从零装配 & v3 老用户渐进迁移宿主提示词 |
| [`docs/ECHO-ARCHITECTURE.md`](docs/ECHO-ARCHITECTURE.md) | ECHO 四层检索、两套向量模型、性能实测与 `echo-graph.db` 图记忆架构 |
| [`docs/RELEASE-GUIDE.md`](docs/RELEASE-GUIDE.md) | 启动脚本避坑、本机部署、分发包构建、GitHub Release 与自检工具 |
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | 解耦架构与多宿主协议设计原则 |
| [`mobile/UI-CONTRACT.md`](mobile/UI-CONTRACT.md) | Android 移动端 Rust FFI 契约与 UI 层 8 条不可逾越红线 |
| [`plugins/README.md`](plugins/README.md) | DSH 侧必需插件安装与三条接线判据 |
| [`docs/已知限制.md`](docs/已知限制.md) | 已确认限制清单、触发条件与实测记录 |
| [`docs/releases/`](docs/releases/) | 历史各版本单版 Release Notes 归档 |

---

## 开源许可

[MIT](LICENSE)
