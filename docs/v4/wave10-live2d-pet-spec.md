# Wave 10 规格审计：Creative Studio 工业级拆层、Live2D 接口与桌宠浮窗

本次只读检查确认分支为 `v4-dev`。工作区已有 Wave 7–9 的未提交变更，我没有修改仓库文件。仓库中未找到 `studio_rig_project` 目录；下文按现有 `native/studio-rig`、`native/agent-soul-desktop` 和 `src/web` 结构设计 Wave 10。

代码里已经有不少拆层、渲染、物理和浮窗能力。因此，规格先区分现有基础与真正缺失的集成层。你提供的 2026 上游项目和 Nano Banana 3 能力作为设计输入处理；本次检查没有独立验证这些外部项目或服务的接口与授权方式。

## 1. 当前卡点根因审计

| 领域 | 代码现状 | 根因与差距 |
|---|---|---|
| 拆层质量 | `decompose.rs` 已定义 `IndustrialV3`、云端补图数据结构、分部位提示模板、图像标准化、Alpha 去边、辅助层配准和 PSD 构建入口。[decompose.rs:49](native/studio-rig/src/decompose.rs:49) [decompose.rs:145](native/studio-rig/src/decompose.rs:145) [decompose.rs:246](native/studio-rig/src/decompose.rs:246) [decompose.rs:310](native/studio-rig/src/decompose.rs:310) [decompose.rs:417](native/studio-rig/src/decompose.rs:417) | 当前云端数据模型是有限的补图槽位，例如刘海移除、张嘴参考和辅助区域；主流程消费已传入的图像数据。代码没有证明它能直接调用 Nano Banana 3，也没有看到带任务生命周期、批次重试、供应商错误分类的 API 适配层。语义分层仍由本地规则从单张图像推断，分割错误会传递到 PSD 和绑定。 |
| 像素对齐与净边 | 输入限制为单边最多 8192、总量最多 64MP，标准画布最高 2048；代码有 alpha fringe 清理和辅助图配准。[decompose.rs:19](native/studio-rig/src/decompose.rs:19) [decompose.rs:651](native/studio-rig/src/decompose.rs:651) [decompose.rs:417](native/studio-rig/src/decompose.rs:417) | 存在配准与净边算法，不代表每层都通过像素级质量检验。当前公开报告结构和入口没有给出逐层缝隙率、白边溢色率、轮廓偏移或返修闭环。重采样至 2048 也会限制高分辨率角色纹理的细节保留。 |
| PSD 与语义输出 | 有标准 PSD 写出、图层语义分类及自动绑定。[decompose.rs:508](native/studio-rig/src/decompose.rs:508) [autorig.rs:404](native/studio-rig/src/autorig.rs:404) | 现有代码路径能产出 PSD 和 Rig 文档，但没有看到一个版本化的逐层语义清单契约，供两个拆层后端、QA、编辑器和返修任务共同使用。 |
| 网格质量 | 网格生成包括轮廓三角化、Alpha 覆盖分析和未覆盖区域补片。[mesh.rs:117](native/studio-rig/src/mesh.rs:117) [mesh.rs:1279](native/studio-rig/src/mesh.rs:1279) [mesh.rs:1395](native/studio-rig/src/mesh.rs:1395) | 生成器有覆盖处理，但未看到交付前统一检测 UV 越界、三角形自交、网格翻转和形变后撕裂的自动 QA Gate。 |
| 遮罩渲染 | 渲染器已有 R8 Alpha Coverage Mask FBO，并支持 mask 与 invert mask。[gl_renderer.rs:1](native/studio-rig/src/gl_renderer.rs:1) [gl_renderer.rs:1776](native/studio-rig/src/gl_renderer.rs:1776) | 当前实现已有 Alpha 遮罩基础，规格不应再把“从零补 stencil”列为根因。需要针对眼睛剪裁确认现有蒙版资产、渲染顺序、边缘羽化与不同 OpenGL 后端行为，并补自动视觉回归。 |
| 2.5D 与物理 | 渲染器有 2.5D NPR 管线；Rig IR 有 Warp、Rotation、PhysicsGroup；自动绑定包含参数与网格规则。[gl_renderer.rs:1](native/studio-rig/src/gl_renderer.rs:1) [ir.rs:1](native/studio-rig/src/ir.rs:1) [autorig.rs:404](native/studio-rig/src/autorig.rs:404) | 根因是现有模块缺少 Wave 10 目标的整合验收，例如头部柱面/球面转角与颈肩、躯干、头发协同变形，以及在多个视角下检测撕裂。不能据此断言现有变形和弹簧阻尼都不存在。 |
| 绑定与 QA | 自动绑定已声明眼部与嘴部遮罩、嘴型参数和物理参数；网格与求值模块也支持 mask。[autorig.rs:9](native/studio-rig/src/autorig.rs:9) [eval.rs:46](native/studio-rig/src/eval.rs:46) | 缺少串联“拆层 → 绑定 → 视觉检查 → 单层返修 → 再检查”的工业门禁。当前看到的是生成与运行模块，不是有拒绝发布能力的验收编排器。 |
| 文件格式 | IR schema 是 `soulrig.ir.v1`，二进制容器版本是 1.0，文件 magic 为 `SOULRIG1`。[ir.rs:15](native/studio-rig/src/ir.rs:15) [container.rs:23](native/studio-rig/src/container.rs:23) [container.rs:24](native/studio-rig/src/container.rs:24) | `.soulrig v5` 应是应用/资产包格式的显式新版本和迁移约定，不能只把现有 v1 IR 容器改名。需定义兼容读取、版本标记和可选互通包。 |
| AgentSoul 载体 | 原生舞台可从本地发现 `.soulrig`，后台从 Creative Studio Core 同步并热加载。[soulrig_stage.rs:1](native/agent-soul-desktop/src/soulrig_stage.rs:1) | 已有 SoulRig 接入路径，但检查到的接口不能证明它覆盖 `.microrig v4`、通用 WebGL2 rig 和传统 Live2D 的统一资产描述、能力协商及用户设置。 |
| 设置页 | 设置子页当前包含模型与核心、主题、主机、配对、灵魂方舟、通知，没有 Live2D 子页。[settings_panel.rs:102](native/agent-soul-desktop/src/settings_panel.rs:102) | 模型导入、拆层引擎、视线、TTS 口型、情绪映射及渲染功耗档位应进入统一设置配置和 API，而非分散在舞台状态或主题资源选择中。 |
| 桌宠窗口 | 已有独立透明、无边框、置顶、无任务栏视口，支持鼠标穿透切换和人物区域拖拽/互动。[main.rs:7701](native/agent-soul-desktop/src/main.rs:7701) [main.rs:7788](native/agent-soul-desktop/src/main.rs:7788) [main.rs:7830](native/agent-soul-desktop/src/main.rs:7830) [main.rs:7890](native/agent-soul-desktop/src/main.rs:7890) | 当前穿透是整窗 `MousePassthrough` 状态切换，并非依据逐像素 Alpha 自动判定透明区穿透、角色区接收鼠标。现有自适应帧率活跃时为 16ms，静默穿透时为 100ms，普通静默约 66ms，即约 10–15fps。[main.rs:535](native/agent-soul-desktop/src/main.rs:535) [main.rs:8335](native/agent-soul-desktop/src/main.rs:8335) 显存估算基础在 stage GL 公用代码中，但未见桌宠专用 GPU 硬预算、全屏应用自动隐藏或老板键的完整策略。 |
| 线程与窗口隔离 | 主程序通过共享状态桥接主 UI 和桌宠视口。[main.rs:481](native/agent-soul-desktop/src/main.rs:481) | 规格需要把 Core 调用、模型加载、TTS 和逐帧渲染解耦，避免昂贵工作进入 UI 更新回调。需要为锁等待、后台请求取消和窗口关闭后的资源回收设门禁。 |

## 2. Creative Studio 工业级管线升级

目标是把现有纯 Rust 拆层与绑定能力纳入一个带版本化输入输出、后端切换和自动验收的工作流。新增部分建议落在 Creative Studio 项目中的拆层插件、项目编排和 QA 模块，并让 `native/studio-rig` 提供稳定的核心契约；具体 Studio 项目目录需在实现时按真实仓库结构定位。

### 2.1 双引擎语义拆层

统一输入为角色原图、颜色空间、画布尺寸、可选面部关键点、遮挡约束和用户提示。统一输出为：

- 保持源画布尺寸和坐标原点的分层 RGBA 图像。
- 标准 PSD，图层名称、顺序、偏移、混合模式、可见性和 Alpha 与语义清单一致。
- `manifest.json`，包含 schema 版本、源图哈希、各层 ID、语义类型、前后遮挡关系、锚点、置信度、生成后端、配准变换、Alpha 处理记录和 QA 结果。
- 单层返修记录，明确失败项、修复提示、输入层版本和新输出哈希。

**Nano Banana 3 主后端插件**

1. 将角色按区域和语义分批，使用固定画布、明确的锁定区域与遮挡约束，避免每批次产生不同缩放、裁切或角色漂移。
2. 每批输出带原图坐标变换和目标区域掩码的结果。合成器拒绝无法回映到原图坐标的输出。
3. 后端把遮挡补全作为显式操作，记录被补全的区域与源层，而不是将补全像素混入无法追溯的整张图。
4. 对 RGBA 进行 Alpha 净边和边缘去色溢处理，按前景色延拓 RGB，再保留真实 Alpha；报告改动像素比例和边缘色差。
5. 对供应商超时、拒绝、限流、输出不完整和低配准置信度定义可重试与回退行为。密钥由 Core/凭据服务持有，插件日志不得记录凭据或完整私有图像内容。

**本地 See-Through / 分割兜底**

1. 后端接口与云端一致，允许设置离线优先或云端优先。
2. 使用现有 `decompose.rs` 本地处理、Alpha 净边、配准和 PSD 能力作为可复用基础，而非另起一套不兼容数据模型。
3. 本地后端必须报告模型版本、设备类型、置信度与限制。低置信层进入人工复核或 QA 返修，不应伪装成通过。
4. 每个项目可固定后端策略、模型版本和提示模板，确保可复现。

### 2.2 QA Gate Engine

门禁以逐层和整模型两级运行。QA 结果存入清单并供 UI 展示。硬门禁失败时禁止导出发布包，并生成定点返修任务。

| 门禁项 | 机检定义 | 初始验收阈值建议 |
|---|---|---|
| Z-order | 语义遮挡关系构成有向图，检查循环、冲突、缺少父层；与 PSD draw order 对照 | 关系图无环；所有必需遮挡约束满足 |
| Alpha 缝隙 | 在预定义头转/肢体动作采样点渲染，比较接缝区域背景可见像素占比 | 关键轮廓接缝可见率 ≤ 0.1%；眼口区域为 0 |
| 白边与溢色 | 在 Alpha 边缘环带统计高亮边像素比例及边缘 RGB 与前景估色差 | 白边像素率 ≤ 0.2%；边缘色差 P95 ≤ 12/255 |
| 面部锚点 | 检查左右眼中心、眼框、瞳孔、嘴中心及嘴宽是否存在且落入对应语义层 | 必需锚点 100% 存在，偏离检测区域 ≤ 3% 画布宽高 |
| UV 与网格 | UV 越界、重复点、零面积三角形、非邻接边相交、网格翻转检查 | 无 NaN/Inf、无零面积、无自交、无未声明 UV 越界 |
| 头部转角 | 对 Angle X/Y/Z 预设网格采样渲染并比较轮廓断裂、层间覆盖和锚点漂移 | 无撕裂；眼口锚点漂移 ≤ 2% 头宽 |
| 纹理与显存预算 | 计算纹理 mip、遮罩 FBO、离屏缓冲和双视口副本的峰值估算 | 桌宠配置建议默认 ≤ 256 MiB；产品可按硬件档位调整 |
| 语义完整度 | 对必需部件清单与 manifest、PSD、网格和绑定关系做交叉检查 | 必需部件完整；缺件必须显式豁免并记录 |

阈值作为 v5 首轮可执行基线，需在代表性角色集上校准并在规格版本中冻结。返修应只针对失败层及其遮挡依赖层，保留其余层、锚点和版本哈希；返修后重跑关联门禁和整模型回归。无法自动修复或连续两轮仍失败时，转人工处理，不自动放行。

### 2.3 `native/studio-rig` 绑定与渲染核

- **眼睛裁剪**：沿用现有 Alpha Coverage Mask 能力，明确 Sclera、Iris、Pupil、Highlights 与眼框的 mask 归属、反相语义、羽化宽度和 draw order。补充左右眼独立测试及刘海遮眼的 Alpha 与 stencil/遮罩组合规则。
- **2.5D 头身协同**：定义头部柱面或球面代理网格，规定 yaw/pitch 的透视、脸部特征视差、耳发位移、颈部补偿和肩躯干联动。对正面、四分之三和极限角度提供固定回归姿态。
- **弹簧阻尼**：统一 PhysicsGroup 参数单位、固定时间步长、速度上限和休眠阈值，覆盖头发、饰品、衣袖与身体跟随。低帧率恢复时使用有上限的补步，避免弹簧发散。
- **情绪和嘴型映射**：在 AgentSoul 配置层维护 `情绪/意图 → Rig 参数` 映射表，加入优先级、淡入淡出和用户覆盖。TTS 输入统一为振幅包络事件，支持 4 引擎的音频能量适配器；若服务提供音素事件，再映射嘴型类别。现有桌宠路径读取流式语音能量与 `soulrig.lip_level()`，可作为振幅链路复用依据。[main.rs:7745](native/agent-soul-desktop/src/main.rs:7745)
- **开放 v5 包**：清楚区分 `.soulrig` 包格式版本与 IR schema 版本。v5 包至少包含 IR、纹理、语义 manifest、QA 报告、可选 PSD 和源资产哈希。支持读取现有 `SOULRIG1`，并提供迁移工具。PSD 为标准编辑交换格式；Inochi2D/Live2D 互通包通过有版本的导出插件生成，并报告不支持特性。

## 3. AgentSoul Live2D 接口与设置

### 3.1 统一运行时能力描述

每种载体使用统一的 `AvatarPackageManifest` 描述格式、入口文件、渲染后端、参数、表情、动作、锚点、视线能力、口型能力、情绪能力、预估显存及降级路径：

- `.soulrig v5`：原生 Rig 参数、遮罩、动作、物理和 QA 报告。
- `.microrig v4`：保留当前舞台兼容能力，声明其参数和动画能力。
- 开源 WebGL2 rig：由隔离的适配器加载，并显式声明浏览器/原生兼容边界。
- 传统 Live2D 兼容载体：通过可选运行时适配插件接入，检查授权和依赖后再启用。

Core API 增加模型列表、导入任务、当前模型、渲染偏好、情绪映射、嘴型设置和拆层后端配置的读写接口。导入走异步任务 ID，可查询进度、取消任务和读取 QA 结果，避免大图像处理阻塞设置请求。

Web 设置页面和 Native 设置页使用同一 API 与同一配置 schema，防止两个客户端产生不同默认值。

### 3.2 设置面板

新增独立“Live2D 与桌宠”设置页，包含：

1. 模型选择、能力摘要、当前活动模型、一键从 Creative Studio 导入及导入/QA 状态。
2. 拆层后端选择：Nano Banana 3、See-Through、本地优先/云端优先；显示可用性、模型版本和隐私提示。
3. 视线跟随、鼠标互动、桌宠点击穿透和自动隐藏开关。
4. TTS 嘴型联动、振幅灵敏度、平滑时间及无音频时的回落行为。
5. 情绪映射表，对接 Always-On Intent 与认知/灵犀情绪池，可预览参数影响。
6. 性能档位：旗舰 60fps、平衡 30fps、节能 15fps，静止状态自动休眠；配置显存上限与纹理质量。
7. 运行时状态：实际帧率、当前渲染后端、估算显存、最近一次 QA 与资源降级原因。

## 4. 桌宠浮窗架构

仓库已有 `ViewportBuilder` 透明置顶视口和统一穿透切换，可作为第一阶段基础。[main.rs:7788](native/agent-soul-desktop/src/main.rs:7788) 下一步聚焦像素命中、系统行为和资源预算。

### 4.1 窗口与输入

- 保持桌宠独立 eframe 视口，主窗口与桌宠共享只读的 Rig 快照和命令队列。
- Windows 使用透明分层无边框置顶窗口；通过命中测试把屏幕坐标映射至 Alpha mask。透明像素向下层窗口穿透，角色本体接收拖拽、摸头/戳一戳，右键打开菜单。
- 命中 mask 在角色纹理或缩放变化时重建，避免逐像素 CPU 读回 GPU。提供键盘、托盘和鼠标可达的“恢复交互”操作，避免用户误锁穿透。
- 在高 DPI、多显示器、窗口移屏和屏幕方向变化时重算窗口坐标与命中 mask。

### 4.2 动画、事件和功耗

- 呼吸、眨眼、鼠标眼神跟随由共享舞台状态驱动；气泡订阅灵犀事件、Waker 审批和任务完成事件，使用有界队列与过期策略。
- 静止档目标 15fps，活动档最高 30fps；60fps 作为可选高质量档。无动画时停止持续重绘，事件或输入到达时唤醒。
- 建立显存预算器，纳入贴图 mip、离屏 FBO、Alpha mask 与双视口纹理。超预算时依次降纹理分辨率、关闭次要效果、释放未使用资源。
- 全屏应用/游戏检测可由用户配置自动隐藏或免打扰。增加全局老板键和托盘切换。
- Core 网络请求、TTS、模型导入与 QA 全部异步执行，不持有 UI 锁，不影响主窗口响应。

## 5. 分阶段落地与验收门禁

| 阶段 | 交付 | 验收门禁 |
|---|---|---|
| A. 资产契约与插件骨架 | 版本化 manifest、统一拆层后端 trait、任务状态与错误模型 | 两后端可用同一输入/输出契约；坐标、色彩空间、哈希可复现 |
| B. 双后端与 PSD | Nano Banana 3 插件、本地 See-Through 兜底、分批配准、净边、PSD 与语义清单导出 | 同一测试集完成批次重组；必需层齐全；对齐误差与 Alpha 指标达标 |
| C. QA Gate Engine | 图层关系、边缘、锚点、网格、转角、显存门禁及单层返修 | 任一硬失败阻止导出；返修只改目标依赖层；全量报告可追溯 |
| D. Rig 核与 v5 包 | 眼部遮罩、2.5D 头身协同、物理和情绪/嘴型映射；v5 包及 PSD/互通导出 | 正面与转角回归通过；旧容器可读取或明确迁移；互通损失有报告 |
| E. Core API 与设置 | 统一载体清单、异步导入 API、Web/Native 设置 | 两端设置读写一致；任务可取消；模型切换失败能回滚 |
| F. 独立桌宠交互 | Alpha 命中、拖拽与互动、气泡、托盘/老板键、全屏策略 | 透明像素点击穿透、角色像素可互动；主窗口无卡顿；静止帧率与显存符合档位 |
| G. 发布候选 | 代表角色集、跨 GPU/高 DPI 回归、性能与兼容报告 | 所有硬门禁通过；无未记录豁免；包格式和迁移说明随发布件交付 |

最终发布门禁应同时要求 QA 全绿、PSD 与 manifest 一致、v5 包校验通过、AgentSoul 导入成功、桌宠交互与功耗指标达标。当前代码已提供可复用的本地拆层、Alpha 遮罩、2.5D 渲染、自动绑定和透明浮窗基础；主要新增工作集中在后端插件集成、可量化 QA 闭环、统一设置/API、v5 契约和像素级窗口命中。