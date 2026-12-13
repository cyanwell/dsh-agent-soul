# RFC-01：AgentSoul v4.1 稳定性与三轨发行架构

- 状态：审计完成，待实现评审
- 范围：源码审计、修复设计、验证门禁与发行架构
- 约束：本 RFC 不修改任何现有业务源码或测试文件
- 基线：当前工作树源码；一手材料为 2026-12-13 全量总报告、4.0.1 QQ 故障报告、AuraBot 前缀缓存报告、Web 面板图片粘贴报告

## 0. 执行摘要

本轮检查到的四份原始报告共同指出了交付完整性问题：AuraBot 的 Outbox 被 Core 在租约入口拒绝且失败码没有完整保留，1M 上下文预算与固定帧读取上限脱节，4.0 前端移除了图片输入控件，ECHO OOV 锁与旧版召回结果不兼容，插件默认 effect 契约破坏旧插件，RSI 合成集指纹依赖发布包中不存在的测试夹具，测试门禁只覆盖 60/188 个文件且有测试进程挂死。

源码审计确认了几个关键事实。Rust 出站目前从共享 `presence_lease` 读取快照并组装 `instanceId`、`leaseEpoch`、`leaseHandle`，因而不能仅凭旧报告断言是 BOOT_INIT 的永久缓存。Rust HTTP 客户端在 403 分支把 Core 响应体丢弃，所以现有运行日志无法区分 Core 返回的 403 代码。Core 的 `src/presence/lease.mjs:365` 确有 `LEASE_OWNERSHIP_MISMATCH` 403 分支。综合报告中的手工当前租约 dispatch 成功与引擎调用失败，最强解释是引擎实际发送的租约三元组与 Core 当时持有的租约所有权不一致。需先落日志验证被拒请求实际字段摘要，再以唯一的 mismatch 刷新重试闭环。缺少被拒请求原文意味着 instanceId、epoch 与 handle 三者中具体哪一项不同仍需该诊断日志最终定案。

前缀缓存问题的修复必须改变“从尾部固定取 160 帧”的读取方法，而不改变 `frames.jsonl` 的追加历史、已有 summary 格式或老式内联 summary 兼容。无检查点时需读取从会话开头至尾部的全部必要对话帧；有检查点时从最新检查点边界读取检查点及之后的帧。压缩仍由 token 水位触发，读取截断不得先于检查点生成。

建议按以下顺序推进。先修复可观测性、租约恢复、插件契约、OOV 豁免和图片输入等直接用户故障，再加入完整测试门禁及 RSI 构建产物，最后切换三轨发行。稳定仓库只接收本机生产全真验通且 CI 全绿的提交。审计阶段不运行测试，不改业务源码和测试。

## 1. QQ 私聊与群聊 Outbox 403

### 1.1 源码事实与根因结论

相关位置：

- `native/agent-soul-kernel/src/aurabot_host.rs:260, 384-425, 703-716, 744-798, 833-900`：运行时持有共享 `PresenceLeaseState`，Core 租约响应写回运行时共享状态，且可快照读取。
- `native/agent-soul-kernel/src/aurabot_turn.rs:149-275`：组装 HTTP 请求、读取响应体并解析 Core 状态；非成功 HTTP 响应若没有可识别 `state`，最终只生成 `core_outbox_http_<status>`，未将 JSON `code`、`error` 保留到错误结果。
- `native/agent-soul-kernel/src/aurabot_turn.rs:388-400, 408-480`：`build_envelope` 读取 `presence_lease_snapshot()` 并交给 `CoreOutboxEnvelope`；发送路径有本地租约门禁，然后请求 Core。
- `native/agent-soul-aurabot/src/presence_bridge.rs:400-445, 622-680`：租约响应解析与 Outbox DTO 定义，三项租约字段随 envelope 序列化。
- `src/presence/http.mjs:1061-1135`：dispatch 路由校验总开关、通道、动作与租约，再进入 Outbox。
- `src/presence/lease.mjs:340-366`：租约缺失返回 `CHANNEL_LEASE_REQUIRED`，所有权句柄不匹配返回 HTTP 403 `LEASE_OWNERSHIP_MISMATCH`。
- `native/agent-soul-aurabot/src/http_api.rs:1257-1384`：本地 test-send 入口及结果日志。

报告提供了三项有区分力的运行证据。Core 使用数据目录中当前租约三元组手动 dispatch 成功并收到手机确认；AuraBot 调用同一接口时 403；同一 OneBot 通道的直发对照成功。Core Outbox 中没有命令记录，符合在租约校验阶段拒绝的执行顺序。Core 源码在 403 分支上的 `LEASE_OWNERSHIP_MISMATCH` 与这些证据吻合。报告同时提到 Core 重启会递增 epoch 并重签 handle，这会让旧快照失效。

**根因定案：** 失败发生在 dispatch 前的租约所有权校验，且当前 Core 实现给出了更精确的判断。`src/presence/lease.mjs:357-361` 中 runtime/instanceId 不匹配返回 409 `CHANNEL_LEASE_CONFLICT`，leaseEpoch 过旧返回 409 `LEASE_EPOCH_STALE`。只有在租约有效且这两项匹配后，`src/presence/lease.mjs:363-365` 才会因 `leaseHandle` 不匹配返回 HTTP 403 `LEASE_OWNERSHIP_MISMATCH`。所以报告中的 `core_outbox_http_403` 若来自该 Core 版本，真实不一致字段是 `leaseHandle`，并非缺字段或 instanceId/epoch 不匹配。最可能的运行原因是 Core 重签 handle 后 AuraBot 发出旧 handle，或本次 envelope 读取到的 lease snapshot 与构造/校验时读取的另一份状态不一致。Rust DTO 显式携带三项字段，排除“完全没有租约字段”的首选解释。Rust 当前在 `post_core_outbox_envelope` 丢掉响应体，因此旧日志只能证明 HTTP 403，无法回读 code；新增诊断后应要求实际 code 为 `LEASE_OWNERSHIP_MISMATCH` 并用短摘要确认 handle 更新。不得记录明文 leaseHandle 或 token。

### 1.2 精确修复设计

1. 在 `aurabot_turn.rs` 的 `post_core_outbox_envelope`，将响应状态和响应体统一解析为结构 `{ status, code, error }`。失败结果保留受限错误码，例如 `core_outbox_http_403:LEASE_OWNERSHIP_MISMATCH`。日志记录 `channelId`、chat 类型、epoch、instanceId 的短摘要、handle 的哈希前缀和 Core 返回码，不记录 token、明文 handle、用户正文或私人 ID。
2. 将当前静态快照转换成“发送前读取共享租约最新快照”。目前 `build_envelope` 已在构造命令时调用 `presence_lease_snapshot()`，保留该行为并确保文本、语音、图片、戳一戳等每种动作都不复用先前气泡的 envelope。三项必须来自同一个原子快照，不可分别读取锁状态。
3. 收到 Core 的明确 `LEASE_OWNERSHIP_MISMATCH` 时触发一次恢复：从 Core 的受保护租约同步/续租路径取得包含当前 `leaseHandle` 的权威租约，将完整租约原子写入共享状态，再为同一逻辑消息构造新 envelope 并重试一次。当前公开 lease view 明确不返回 handle，不能将公开 status endpoint 当作恢复接口。若现有 acquire/renew 无法在 handle 失配后安全返回当前句柄，应在 Core 增加仅本地认证、仅当前 Rust instance 可用的租约恢复动作并审计该动作。只允许明确 mismatch code 触发。不得对 `PRESENCE_DISABLED`、`CHANNEL_DISABLED`、token 错误或其他 403 重试。单次重试必须有计数上限，避免三条气泡各自无限重试。
4. 对已收到明确 HTTP 403 的请求，Core 已返回拒绝且没有入队，可安全做一次重试。连接超时、断连或 body 读取失败属于 `Unconfirmed`，禁止自动重发，以免重复投递。
5. Core 在 `src/presence/http.mjs:1061-1135` 增加拒绝审计事件。记录请求 channel、runtime、instanceId 摘要、epoch、拒绝码、时间和请求关联 ID。保持拒绝事件与成功 Outbox 分开查询，现有 `/api/presence/outbox` 的业务计数语义不变。Core 可在 mismatch 响应中返回当前 `expectedEpoch` 与 expected instanceId 摘要，绝不返回 handle。
6. 修正 test-send 结果语义。Core 返回 `state=sent` 时必须同时返回真实 OneBot `externalMessageId` 才能标记 `sent=true`。仅有本地 messageId、commandId 或“请求已接受”应报告 `queued` 或 `unconfirmed`。从 `http_api.rs:1257-1384` 到 `aurabot_turn.rs:233-260` 保持结果结构一致。

### 1.3 回归测试与验收红线

- Rust 单测：最新共享租约生成的 envelope 三字段来自一个快照；租约 renew 后下一气泡使用新 epoch/handle；多种出站动作都遵守此规则。
- Rust HTTP 测试：伪 Core 返回 403 JSON 时，记录稳定 code/error；响应解析不泄露令牌、handle 或消息内容。
- 重试测试：只有 `LEASE_OWNERSHIP_MISMATCH` 刷新并重试一次；第二次 mismatch 停止并返回失败；其他 403 不重试；Unconfirmed 不重试。
- Core 测试：ownership mismatch 在 Outbox 建单前留下审计记录；响应字段不含 handle；正确租约仍可 dispatch。
- test-send 集成验收：私聊和群聊各进行真 OneBot 投递，Core 返回的 `externalMessageId` 非空并与下游回执对应。`delivered=true` 不能由本地生成 ID 推断。
- 红线：任何 403 仍只记录状态码；重试超过一次；不确定结果自动重发；泄漏凭据；或 test-send 无真实外部消息 ID 却报成功，均拒绝合入。

## 2. 1M 上下文的前缀缓存稳定性

### 2.1 源码核查

- `src/agent/loop.mjs:1478-1497` 读取配置的帧数和压缩水位，`2385` 把 `maxFrames` 固定抬到至少 160。
- `src/agent/context-manager.mjs:1200-1256` 的 `selectActiveWindowFrames` 能正确识别带 `coveredToSeq` 的 append-only 检查点，也兼容没有 `coveredToSeq` 的旧 summary。
- `src/agent/context-manager.mjs:2978-2996` 将 `maxFrames` 变成 `fetchLimit`，并调用 `store.recent(sid, fetchLimit)`，之后才定位检查点。
- `src/agent/context-manager.mjs:3058-3089` 依据 token 水位和历史 token 量触发检查点压缩。
- `src/agent/context-manager.mjs:1039-1083` 的 prefix 指纹比较会把历史首条变异视为缓存断点。

因此，压缩实现有检查点边界，但检查点选择只能看到固定尾窗。尚无 summary 且会话帧数超过 160 时，窗口左端每轮向右移动，造成更早历史被静默丢弃并使首个历史用户消息变化。对 1M 窗口，报告给出的预算约 906,854 token，0.72 水位约 652,935 token，远超固定帧数能够承载的上下文。用户可见症状中的 `history_user_mutated` 与这个读取顺序吻合。

### 2.2 算法改动设计

采用“检查点优先边界读取”，不改原始帧、不迁移数据、不改 summary 协议：

1. 增加按 session 获取最新合格 checkpoint 序号的轻量索引查询。合格定义与 `selectActiveWindowFrames` 相同，排除 `kind=dejavu-continuity`，支持 `coveredToSeq` 与旧 summary。
2. 若有 checkpoint，从其 checkpoint frame 开始读取所有 `seq > coveredToSeq` 的帧，再调用现有窗口选择与协议修复逻辑。旧式 summary 从 summary 自身开始读取并保留其后的帧。
3. 若没有 checkpoint，从会话第一条对话帧读取至尾部，绝不以 `maxFrames` 截断。为避免单次全量扫描的存储成本，提供批量游标分页读取，分页只影响 IO，不改变最终帧集合和排序。
4. `maxFrames` 继续作为每批读取的建议页大小、压缩规划批量大小或兼容性配置，不得作为发给模型的历史硬截断上限。老配置仍可解析，但其含义不再导致历史丢失。
5. 加载完整活动帧后再估算实际输入 token。达到 watermark 时按既有 `compactNativeSession` 生成 checkpoint，然后重新从新 checkpoint 边界读取并装配。本轮若仍无法压缩则显式报告预算不可满足，不能静默滑窗。
6. 保持 `selectActiveWindowFrames` 对 tool-call/result 配对、孤立 TOOL_RESULT 清理、summary 兼容的行为。前缀缓存保持头部稳定，直到合法 checkpoint 建立新 epoch。对 checkpoint 后新增内容只追加。

### 2.3 测试设计与验收红线

- 无 summary、161 帧及 1 万帧的会话：准备历史首帧在每轮都保留，直到 watermark 触发 checkpoint。验证帧读取分页边界无缺漏、重复或乱序。
- 1M budget 场景：构造报告中的 65 万 token 级负载，确认固定 160 帧不改变输入起点；到达水位先压缩，再产生新的稳定 prefix epoch。
- 新格式 checkpoint 与老式 inline summary：输出与当前 `selectActiveWindowFrames` 语义一致，旧 summary 仍作为历史起点。
- 加入 tool-call、tool-result、系统帧和会话帧的边界，验证活动历史保留完整且不存在孤立 TOOL_RESULT 起始。
- 验收：checkpoint 生成之前不得因帧数上限丢失任何对话帧；缓存稳定性测试连续轮次首个历史帧与 fingerprint 头部一致；原始追加记录数及顺序不变。超过输入预算且压缩无法完成必须明示错误状态。

## 3. Web 面板图片粘贴、拖拽与选图

### 3.1 回归范围与源码位置

当前 `src/web/shell.html` 的 composer 保留 `textarea#inp`、发送和中止入口，但未找到 `btnPickImg`、`imgFile`、`imgBar`、`pendingImages`、`IMG_MAX`、paste 或 drop 图片处理逻辑。历史问题报告定位到 v3.3.0 图片链路 DOM 在旧 shell 的 1388-1391 行、JS 在 3003-3044 行、payload 在 3088 行。当前后端仍有图片解析：`src/web/server.mjs:289` 定义 `parseImages`，`5096-5101` 解析请求并生成 turnImages，`5254-5276` 传入上下文；上下文装配在 `src/agent/context-manager.mjs:1979`，AuraBot 适配在 `src/aurabot/adapter/native-runtime.mjs:1168`。这说明回归发生于 Web UI 入参，而不是后端能力删除。

旧版桌面安装路径 `<INSTALL_DIR>/app/3.3.0/src/web/shell.html` 在评审环境中不可直接读取，因此迁回清单基于一手问题报告附带的 3.3.0 原始实现摘录和当前 shell composer 核查，不声称已对旧文件逐行 diff。实施时应以仓库 v3.3.0 tag 作为最后一次逐行复核来源。

### 3.2 迁回设计

迁入 `src/web/shell.html` 的完整链路如下：

- DOM：`imgBar` 预览条、隐藏的 `input#imgFile`，以及 `btnPickImg` 选择图片按钮。保持当前 composer 布局、`btnSend`、`btnAbort` 与键盘行为。
- CSS：缩略图容器、图片缩略图、移除按钮、数量提示、拖入态及窄屏换行规则。图片预览必须可见且可键盘操作，按钮有可访问名称。
- JS 状态与渲染：`pendingImages`，`IMG_MAX = 6`，`IMG_MAX_BYTES = 4 * 1024 * 1024`，统一的 `addImageFiles`、安全读取/压缩、错误提示、`renderImgBar` 和删除单图逻辑。
- 选图：`imgFile.change` 调用同一 `addImageFiles`，完成后清空 input value，允许再次选择同一文件。
- 粘贴：从 `clipboardData.items` 收集 `kind=file` 且 MIME 为 `image/*` 的 File，再合并 `clipboardData.files`。使用文件内容或类型去重，避免同一图片在两处出现时重复添加。只有确认存在图片时才 `preventDefault`，文本粘贴保持原生行为。
- 拖拽：composer 处理 `dragover` 并接收 `drop` 的 `dataTransfer.files`，只消费图片；非图片文件不得阻断正常文本输入。拖入时显示视觉态。
- 提交：在现有 `/api/turn` payload 增加 `images` 数组，沿用后端接受的 `{ mimeType, data }` 格式。请求失败保留 pending 图片以便重试，成功后清空状态。
- 校验：总数不超过 6 张，每张解码前检查文件大小不超过 4 MiB。拒绝空文件、非 image MIME、超限文件和解码失败，提示具体原因。服务端仍需维持独立校验。

### 3.3 回归测试与验收红线

- 浏览器 UI 自动化覆盖按钮选图、重复选择同一图、`clipboardData.items`、仅有 `clipboardData.files`、二者同时含同一文件、拖放、多文件、非图片、空文件、单张超 4 MiB、第 7 张、请求失败保留和成功后清空。
- 检查 payload 中图片 MIME 与 base64 内容可被后端解析，文本消息和无图消息行为不变。
- 红线：粘贴仅依赖 items；`files` 路径漏图；超限静默截断；提交时丢图片；图片失败导致文本粘贴被吞；或前端校验被误当作服务端安全边界，均不验收。

## 4. P0/P1 债务清理与发布门禁

### 4.1 插件工具契约与无审批器阻塞

当前 `src/tools/registry.mjs:187-200` 只为已识别 AgentSoul 工具推断 effects；未知或第三方工具原样保留。`224-249` 在 require-approval 时若没有 approver 会维持拒绝结果，但并未在审批入口表达清晰的即时 deny；执行结果仍可在 `349-377` 以 `TOOL_APPROVAL_REQUIRED` 返回。报告指出旧插件没有 effect 声明时因此被门禁阻断，`test/plugin-host.test.mjs` 的未配置审批路径曾等待约 90 秒。

改动设计：插件注册适配层在调用策略评估前为旧契约未声明 effect 的工具显式填充 `{ mutating: false, external: false }`，同时保留原始“effect 是否由插件声明”的 provenance。声明了 effect 的工具严格按声明分类；模型调用风险高的 built-in、MCP 和外部工具继续使用各自策略，不套用兼容默认值。无审批器时在 `evaluatePolicy` 检测到 require-approval 后立即生成确定的 deny verdict，不等待工具 handler，也不建立审批 Promise。

测试：旧插件无 effect 可执行其只读行为；新插件声明 mutating/external 时仍需审批；审批器批准和拒绝分别准确；缺审批器在短时间内稳定 deny，带取消 signal 也及时完成；插件隔离和审计日志中的 effect provenance 正确。

验收红线：无审批器路径挂起超过 1 秒；无 effect 工具误判为外部写操作；已声明危险 effect 被兼容默认覆盖；或无审批直接运行危险工具，均阻断发布。

### 4.2 OOV 锁恢复两个豁免

当前 `src/db/echo-hybrid-search.mjs:3166-3174` 的 `strongSymbol` 被算出，但 `locks.oovLock` 的唯一豁免是 `rerankProb >= 0.85` 且不是无向量 Hopfield。报告将这一行变更和黄金集召回 100% 到 82.8% 的回退关联起来。需恢复的安全例外为 `!strongSymbol` 和 `!verifiedQuotedBridge`，并保持对低覆盖普通查询的 OOV 锁。

建议条件逻辑为：OOV 锁只在专词覆盖不足且既没有高可信 cross-encoder 放行，也没有强精确符号证据，亦没有经验证的引号桥接命中时触发。`verifiedQuotedBridge` 必须沿用现存证据路径构造，禁止由原始用户文本自行标志。任何例外均在 `signals`/`locks` 输出里审计。

测试必须同时复跑 `test/v4-w2-zscore-crag-and-l0.test.mjs`、`test/v4-w2-audit-fixes.test.mjs` 和黄金 80 题同 fixture。指标要求 Golden 80 ≥98.4%，`AbstainPrecision=100%`，Wave 2 所有拒答、安全隔离、Hopfield 无向量阻断和 quoted-bridge 验证不变量全绿。普通 OOV 负例仍必须 abstain。任何一项指标回退都不能以平均分掩盖。

### 4.3 RSI 合成索引构建期生成

`src/db/echo-evolution.mjs:1177-1198` 的 `loadBuiltinSyntheticSets` 在运行时读取 `../../test/fixtures/echo-golden-benchmark.json` 和 `echo-golden-mini.json`。生产发布包通常不含 `test/fixtures`，读取异常被静默吞掉，导致防合成集作弊检查空转。

在构建流程读取受版本控制的两个 fixture，规范化文本，与现有 `normalizeCanonicalText` 和 `textSetFingerprint` 规则一致，生成 `src/db/echo-synthetic-index.json`。产物仅含查询与 corpus 的规范化哈希/最小集合签名、算法 schema 版本和生成来源版本，不复制私人数据、凭据或不必要原始语料。发布构建验证该文件存在、JSON schema 正确且 hash 数量非零。生产代码从生成索引读取，不访问 test 路径；开发环境也使用同一索引以避免环境差异。构建失败必须 fail closed。

测试：构建产物对 fixture 变化可重复更新；发布包中删除 `test/` 仍能发现已知合成集与 overlap；损坏/缺失索引阻断构建并有明确错误；真实样例低重叠不误报。

验收红线：生产代码静默回退为空集合；构建缺少索引仍发包；或把原始私人 query/corpus 写入生成文件。

### 4.4 188 个测试文件与 CI

总报告统计仓库有 188 个 `test/*.test.mjs`，既有报告口径只跑了 60 个。曾有 28 个红测，另有被排除的 `plugin-host.test.mjs` 4 个红测并导致 90 秒后进程不退出。先修挂死根因和真实回归，再固定全量测试分母。环境条件测试须显式标注和隔离，不能从全量命令中无记录移除。

测试分层：

1. 必跑单元/契约层：`node --test test/*.test.mjs` 覆盖全部 188 文件，进程超时设为合理上限并保存每个文件退出码。挂死测试应单独报告失败而非吞掉。
2. 集成层：需本机服务、模型、网络、数据库或 OneBot 的测试，通过统一 `TEST_ENV` capability 标签注册。CI 对可模拟依赖使用 mock/fixture，具备条件的 runner 增跑真集成。
3. 环境条件层：明确列出缺少何种服务/模型/系统权限以及对应跳过原因。新增跳过必须审查，任何新增跳过不得改变全量文件数或静默成功。
4. 质量复现层：Golden 80、Wave 2 安全不变量、RSI 发布包测试、上下文缓存 fixture、图片 UI 自动化、AuraBot fake Core 租约矩阵。

`.github/workflows/ci.yml` 设计：PR 上运行 Node 支持版本矩阵、格式/静态检查、全量 188 文件测试、核心 ECHO 与租约测试、生产包 smoke。每日或发布候选 workflow 运行长耗时基准、构建发布包后移除测试目录、检查 RSI synthetic index、Rust workspace tests 与编译。对集成测试标注 required capabilities，环境不具备时生成独立的 `environment-limited` 结果，不得冒充完整 green。主线保护要求 CI 必须绿、review 通过，发布 tag 只能从通过的 commit 创建。

门禁报告必须列出发现文件数、执行文件数、跳过数、用例数、失败数、超时数、环境限制数和提交 SHA。红线为 188/188 被分类且可追溯、无挂死、无未解释失败；发布所需必跑集零失败。报告中的“全绿”必须覆盖实际工作流声明的完整必跑集合。

### 4.5 文档、工具与发布工程债务

| 债务与位置 | 精确设计 | 验收红线 |
|---|---|---|
| `CHANGELOG.md:21,33` 与总报告中的黄金集指标矛盾 | 修复 OOV 后从同一 Golden 80 fixture 自动生成或引用单一指标来源。记录旧 82.8% 与修复后实测值，禁止仍写 100.0% | 同版本文档与复现输出不一致即拒发 |
| `docs/echo-mathematical-foundations.md` 分类说明 | 在“理论结果、经验假设、工程启发式”处增加三行分类表，逐项列出定义、可证范围和验证方法。保留已有数学推导 | 启发式阈值写成数学定理即拒审 |
| `tools/bench-public-runner.mjs` | 增加仓库可执行的 `tools/runners/hive-memory-bench.local.mjs`，公开 runner 默认调用本地可复现适配器，同时允许显式传入外部 runner。fixture、版本和参数打印进结果 | 干净克隆无法运行或结果未标记 runner 版本即不合格 |
| `native/agent-soul-kernel/src/main.rs` CLI | 实现 `--help` / `-h`、版本和非法参数退出码。help 不启动服务，未知参数不得静默启动内核 | help 触发监听端口或未知参数返回成功启动即拒发 |
| ledger 输出中的 `ledger truncated` | 检查摘要生成、限长和格式化调用链，面向用户返回显式截断标记、已展示数/总数和分页游标；机器输出保持可判定状态 | 日志被误当完整账本、截断无告警或分页重复漏项 |
| 多处分散 `clampInt` | 先列出现有定义与边界调用，再统一公共实现，明确 NaN、Infinity、字符串、负值和上下界的规则，分阶段迁移调用点 | 边界语义变化未有表驱动回归覆盖 |
| tag 混用 | 源码仓与稳定仓所有新 tag 统一 `vMAJOR.MINOR.PATCH`。旧 tag 保留，更新器兼容解析旧格式，并只对新 tag 强制规范 | 同一 release 多种别名或更新检查漏掉旧版本 |

## 5. 三轨开发与稳定发行

### 5.1 仓库和分支职责

- `cyanwell/dsh-agent-soul`：共创和开发仓。`dev` 接收日常合并、社区贡献与功能开发。`v4main` 是预览主线，保护分支，只接收审查通过且 CI 通过的 PR 或受控同步。发布候选可以带 `vX.Y.Z-preview.N` tag 或 GitHub Pre-release。预览包标记 Preview channel。
- `cyanwell/ASstable`：新建独立稳定仓，面向用户的稳定发行历史。稳定仓不直接接受日常开发 PR，不从最新 dev 自动同步。只接受从指定 `v4main` commit 经过本机生产全真验通、全量必跑 CI 全绿、打包审计完成的晋级提交。同步时记录上游仓 URL、源 commit SHA、CI run、生产验收版本、artifact SHA256 与审批人。
- 稳定版本号遵循 `vMAJOR.MINOR.PATCH`。Preview 使用清楚区分的预览版本，例如 `v4.1.0-preview.3`，Stable 使用 `v4.1.0`。两仓 Release 标题、标签、更新 feed 和安装包 channel 字段必须一致。

### 5.2 同步脚本与晋级闸门

仓库内增加只负责治理的脚本，例如 `tools/release/promote-stable.ps1` 和 `tools/release/sync-preview.ps1`。脚本写入 `tools/release/`，不修改业务运行时配置。

`dev → v4main` 同步检查：工作树干净、源分支和目标分支存在、无冲突、CI 状态通过、目标分支不落后于待合并提交；以 PR 或可审核 merge commit 更新，禁止强推保护主线。

`v4main → ASstable` 晋级检查：

1. 指定唯一源 commit SHA，确认其为 `v4main` 当前祖先且预览包版本对应。
2. CI 必跑工作流全部通过，测试清单、分类与环境限制报告归档。
3. 在本机生产环境使用真实构建包完成最小全真验收，包括首次安装、升级、数据保留、Core 与 AuraBot 租约出站、真 `externalMessageId`、Web 图像粘贴、回滚和卸载检查。验收记录不得包含 token、账号 ID、私人消息或本机路径中的个人信息。
4. 构建稳定产物并生成 SHA256SUMS，确认无 test fixture、开发密钥、本机配置或未授权私人数据。
5. 脚本在 ASstable 创建晋级 PR 或从上游指定 commit 制作受审 merge commit。CI 再次对稳定仓执行，所有 required checks 通过后，创建正式 `v*` tag 和 Stable Release。
6. 归档 promotion manifest，包括 source SHA、stable SHA、checks、artifact hashes、版本与时间。严禁脚本自动跳过红灯或覆写既有 tag。

只有不可变的通过记录和经过检查的产物才可晋级。回滚通过在稳定仓发布新的修复版本或回退提交完成，不重写已发布 tag。

### 5.3 Release 与更新协议

Stable 和 Preview 使用独立 Release 标记与 feed。客户端分别配置 `updateChannel=stable|preview`，默认 Stable。官网可提供两个明确入口，桌面端可单独选择通道。检查更新请求携带 channel、当前版本和平台，不携带账号凭据、设备标识或私人对话数据。

更新元数据包含 `channel`、`version`、`tag`、`publishedAt`、`minimumUpdaterVersion`、平台 artifact URL、SHA256、签名信息、notes URL。客户端只接受所选 channel 的版本，拒绝降级安装，除非用户明确选择回滚包。Preview 版本永不作为 Stable feed 的更新候选。Stable 仓 feed 只读取 ASstable 的正式 Release；Preview feed 只读取 dsh-agent-soul 的 Pre-release。

下载后验证签名与 SHA256，再安装。签名密钥不写入仓库或本地构建脚本，使用受保护的发布环境 secret。RSS/GitHub API 更新源不可用时保留当前版本并明确显示检查失败，不能误报“已是最新”。

### 5.4 发行验收红线

- 没有全量必跑 CI 和本机真实生产验收记录，不晋级 ASstable。
- 生产验收的真实下游消息没有 `externalMessageId`，QQ 私聊或群聊未收到消息，不晋级。
- Stable 安装包含开发密钥、凭据、本机配置、私人信息或测试夹具，不发布。
- Stable/Preview 更新通道混淆、feed 无 SHA256/签名校验、或稳定版本回滚需要重写既有 tag，不发布。
- `dev` 的变化不得绕过 `v4main` 预览审查直入 ASstable。

## 6. 建议实施顺序

1. 先补齐 Outbox Core 错误码与拒绝审计，再实现 mismatch 单次租约恢复和真实 externalMessageId 验收。
2. 插件兼容和无审批器快速 deny、OOV 双豁免、图片粘贴链路作为直接回归修复同步实施。
3. 调整上下文检查点优先分页算法，并以无检查点长会话和 1M token 测试证明缓存前缀稳定。
4. 修复 188 文件测试全量挂死与红测，建立必跑分类和 CI。测试总数变化时自动更新检查清单。
5. 增加 RSI 构建期索引，确保无测试目录的实际发布包仍能执行防作弊检测。
6. 完成文档和运维债务后，建立 dev/v4main 与 ASstable 的同步、晋级、签名、feed 双通道，再发布 v4.1 稳定版。

## 7. 审计边界与证据记录

本 RFC 逐项核对了四份一手报告对照的当前源码入口。QQ 报告中被拒请求没有 Core 审计记录，因此无法从历史日志单独验证三项租约字段究竟哪一项失配。RFC 将“所有权不一致”定为最可能且与 Core 403 分支、手动 dispatch 对照吻合的根因，并把响应体解析和摘要审计列为上线前定案步骤。图片旧版完整文件在指定桌面路径不可读，v3.3.0 逐行 Git 比较也因当前环境缺少可调用 git 命令而无法完成，迁回清单依据原始缺陷报告中记录的旧版片段。其余版本数字、全量测试结论和现象来自提供的一手报告，实施前应在目标 commit 上复跑。

本阶段未执行测试，也未修改任何业务源码或测试文件。唯一计划写入的文件是本 RFC。
