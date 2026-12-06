# AgentSoul 桌面陪伴宠 2.0（Omnipresent Live2D Shell）架构与设计方案

> 版本基线：AgentSoul v2.1.0（桌面陪伴宠 2.0）  
> 核心定位：独立常驻、多视口弹性变形、双脑显式切换、零第三方依赖（纯 Node.js + 纯 Rust 原生 GPU）的 Windows Live2D 全场景陪伴壳，并内置四层纯 Rust 情绪导演引擎、离线评测与自助校准引擎、Live2D 绑骨预留接口以及统一插件开放总线。

---

## 1. 总体架构与演进定位

桌宠 2.0 将早期「单矩形透明窗 + 单轨对话」的 1.0 形态全面演进为**单主体、多视口、双脑解耦、插件可插拔**的统一交互壳：

```text
+------------------------------------------------------------------------------+
|  Rust 原生桌宠进程（AgentSoulNative.exe --pet / --pet-wing）                   |
|  - 独立单实例互斥锁 Local\AgentSoulNative.PetInstance（与主窗共享 Core）        |
|  +---------------------------+  +------------------------------------------+ |
|  | Win32 多视口弹性壳         |  | 情绪与 Live2D 演出底座                    | |
|  | - Avatar HWND（纯透本体）  |  | - StageDirector 四层情绪状态机            | |
|  | - QuickBubble（无焦点气泡）|  | - emotion_dry_run / emotion_calibrator   | |
|  | - InputHalo / Focus 抽屉  |  | - DualAlphaMask + DeformGrid 逆映射命中   | |
|  | - COM DropCatcher（接物）  |  | - AvatarRigHitCatalog + Model3 预留接口   | |
|  +---------------------------+  +------------------------------------------+ |
|  | 全局热键 / 选区 / 截屏 / 写回 / PTT 语音 / TTS / 三层桌面状态脱敏采集       | |
+------------------------------------------------------------------------------+
                                     │ HTTP / SSE (127.0.0.1:7310)
                                     ▼
+------------------------------------------------------------------------------+
|  AgentSoul Core Node 后端（src/companion/* + src/plugins/* + src/security/*） |
|  - 双脑路由：Route A 伴聊（delegate-only 单轮规范落帧）⇄ Route B 专注热附身     |
|  - 固定后台委派会话：有界 FIFO 队列（1 运行 + 1 排队）+ 0-LLM EVENT 投影回灌    |
|  - 多模态受控暂存：raw binary /api/attachments/stage + 检查点单调图像水合       |
|  - 外部文件会话级只读白名单：granted-read-paths（符号链接实路径校验 + 敏感拦截）|
|  - 统一开放总线（src/companion/bus.mjs）：0-Token emit / LLM ask / @ 主动命令  |
|    · PluginHost 服务 ctx.services.companion（含自动 dispose 生命周期回收）     |
|    · HTTP /api/companion/bus/* + 统一 Soul MCP 工具 soul_companion_bus        |
+------------------------------------------------------------------------------+
```

### 工程边界与硬约束
1. **后端零第三方 npm 依赖**：全部采用 Node.js 22+ 内置模块。
2. **桌面端纯 Rust 原生 GPU（`eframe/egui`）**：零 WebView2、零外部运行时 DLL、中文界面零豆腐块（`self_check.rs` 静态断言校验）。
3. **保护 Prompt 前缀缓存**：维持六槽位静动态分离；外部事件与后台委派结案均通过 `FRAME.EVENT` 投影并入下一条真实 `FRAME.USER`，不篡改前序消息、不截断历史、不破坏前缀缓存。
4. **鉴权与只读一致**：全部写接口与敏感接口统一纳入 `src/web/auth.mjs`（含 `/api/attachments`、`/api/companion/grant-read-paths` 仅 Header Token 鉴权）与 `src/security/write-manifest.mjs`，只读模式零副作用。

---

## 2. Win32 多视口弹性壳与交互底座

### 2.1 物理拆窗与精确句柄管理（`pet_window.rs`、`pet_app.rs`）
- **Avatar HWND（透明本体窗）**：仅渲染 Live2D 角色与粒子，始终保持 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`，永不抢夺前台键盘焦点与中文 IME；以精确进程 HWND 句柄映射替代模糊窗口标题枚举。
- **QuickBubble（无焦点轻气泡视口）**：独立透明浮窗，通过 Win32 `ShowWindow(SW_SHOWNOACTIVATE)` 显隐，不抢焦点；启动后先完成 3 帧可见 WGL 预热（`LAYERED_SHOW_WARMUP_FRAMES`）再启用 `WS_EX_LAYERED | WS_EX_TRANSPARENT` 鼠标穿透，规避隐藏态设置分层样式导致 OpenGL 合成帧不可见的 Win32 陷阱，并在 `ShowWindow` 侧做 `IsWindowVisible` 自愈校验。
- **InputHalo / Companion & Focus 面板**：非透明实心窗配合 Win11 Acrylic 材质与圆角策略，稳妥承接中文输入法候选窗；采用视口组联合焦点判定（`GroupFocusDecision`）处理收起与避让。
- **多屏异构 DPI 与全屏避让**：`build.rs` 嵌入 `PerMonitorV2` DPI 清单，完整支持负坐标左副屏；全屏避让按同显示器检测 D3D / 无边框全屏（排除桌面壳窗口），退出全屏后自动恢复桌宠显示。
- **比例锁定缩放**：支持按角色画布长宽比锁定缩放，避免透明窗任意拉伸导致 Live2D 构图变形。
- **四档动态降频（`PetRepaintCadence`）**：活跃吐字/交互 60 FPS → 待机呼吸 12–15 FPS → 虚化小憩 5–8 FPS → 全屏避让静默 0 FPS。

### 2.2 独立无激活 COM 拖放接物（`pet_dropcatcher.rs`）
- 不使用 `WH_MOUSE_LL / WH_KEYBOARD_LL` 全局钩子，不二次劫持 `winit` 主窗 `RegisterDragDrop`。
- 独立无激活 `NativeDropCatcherWindow` 实现原生 Win32 COM `IDropTarget`（支持 `CF_HDROP` 文件、图片流与 `CF_UNICODETEXT`）；由 `DropCatcherArbiter` 结合 `SysDragImage` 探测、拖拽驻留阈值与安全自锁退避，避免误拦桌面框选、拖窗或画布操作。

### 2.3 0-Token 暂存闸门、选区/截屏与受控写回（`pet_capture.rs`、`attachment-store.mjs`、`granted-read-paths.mjs`）
- **0-Token 暂存闸门**：文件/图片/选区/截屏拖入或捕获后全部本地暂存，不消耗模型 Token；用户可继续追加或按 `Esc` 取消，输入指令后一次性原子发送。
- **多模态受控暂存与单调水合**：`/api/attachments/stage` 采用 raw binary 流上传（单附件上限 8 MB + 魔数校验，内容哈希去重落 `<dataDir>/attachments/`）；`FRAME.USER` 仅存轻量引用，在当前压缩检查点活跃段内单调水合图像（不滑窗篡改前序帧），随检查点折叠回收。
- **外部文件会话级只读白名单**：`src/security/granted-read-paths.mjs` 以 `fs.realpathSync` 穿透 `.lnk` / 符号链接 / Junction，硬拒 `~/.ssh`、`%APPDATA%`、凭据与 AgentSoul 数据目录等敏感路径，且仅授只读权限。
- **隐私窗硬拦截**：选区与截屏前强制经过 `desktop_context::classify_window` 校验，拦截密码管理器、网银、无痕浏览等隐私窗口；选区支持 UIA 只读读取 + 剪贴板防历史污染恢复；输出写回（`WriteBackWindowGuard`）默认 opt-in 并强制目标窗口二次校验。

---

## 3. 显式双脑架构（Route A ⇄ Route B）与两步柔接管

双脑模式完全由用户显式切换，绝不做启发式盲猜：

### 3.1 伴聊模式（Route A：`companion` + `delegation-worker.mjs`）
1. **轻量独立人格与短回复适配**：支持 `custom` 独立轻量人格（`<dataDir>/companion-persona.md`）或按需 `inherit-main`；针对推理型 / 通用底模做思考开关与 `max_tokens` 联动防截空，配合 `reply-parser.mjs` 流式剥离 `[act:xxx]`、`|||` 拆多条短气泡。
2. **唯一委派工具与单轮规范落帧**：`toolPolicy = 'delegate-only'` 仅暴露 `delegate_to_backend(reply_to_user, emotion)`；Core 拦截后立即终止前台循环，前台会话只落盘单条标准 `FRAME.ASSISTANT`（携带 `companionAction` 与 `delegatedTaskId`）及审计 `FRAME.EVENT`，不产生悬尾 `tool_result`。
3. **固定后台满血会话有界队列**：`delegation-worker.mjs` 维护上限 2（1 运行 + 1 排队）的 FIFO 委派队列，自动打包「最近 2–3 轮前台原文 + 本轮原始输入 + 暂存附件引用」包裹 `<delegated_task>` 边界投递；满队返回显式「替换排队 / 中止当前运行」控制，杜绝静默覆盖或 `409 busy` 丢任务。
4. **两步柔接管与 0-LLM 关窗投影**：任务完工先发无焦点轻气泡与顶栏摘要徽标（支持一键折叠/隐藏至右上角胶囊），用户展开接管视图直连后台会话连续追问；关闭时以 0-LLM 写入 `FRAME.EVENT(delegated_task_closed)`，在下次前台真实用户发言前前置并入上下文。

### 3.2 专注模式（Route B）与防自扰仲裁
- 显式切换至专注模式并绑定目标工作会话（支持 Soul 主会话、后台委派会话及外部连接会话），支持专注窗自定义聊天背景图与透明度。
- `SessionWatcher`（`session-watcher.mjs`）以 Core 活跃仲裁态为唯一事实源，按 `(sessionId, taskId, phase)` 去重，抑制对当前已展开接管会话或 Route B 附身会话自身的重复提醒与动作覆盖，且后台运行期间自动压制 P3 休闲桌面感知。

### 3.3 语音与桌面状态感知（`voice_ptt.rs`、`asr.mjs`、`pet_tts.rs`、`desktop_context.rs`、`desktop-context-watcher.mjs`、`bili-builtin.mjs`）
- 耳机优先 PTT 按键说话（16 kHz 单声道采集、软件增益、静音/试麦检测、可插拔本地/云端 ASR）与可插拔 TTS 播报 + 流式口型驱动。
- 宿主多会话监听（P0–P2）优先；全部工作会话静默满缓冲期后，P3 桌面状态感知（主视焦层 + 可见副屏层 + GSMTC 媒体总线，源头脱敏）接管，并内置纯文本只读 B 站辅助解析模块（`bili-builtin.mjs`）。

---

## 4. 纯 Rust 四层情绪导演引擎（`stage_director.rs`）

完全与具体 Live2D 模型格式解耦，纯数学状态机单帧耗时亚微秒级：

```text
对话文本流（用户口语 + 助手流式口语）
  │
  ▼ [预处理] sanitize_for_emotion（剥离代码块 / 工具帧 / 报错堆栈 / 路径 / URL / 系统注入）
  │
  ▼ [Layer 1] 双段零延迟情绪识别
  │           · 倾听预热（<1ms 轻幅 ≤30% 预反应）
  │           · 句内流式微标记解析 StreamingEmotionParser（[e:emotion,intensity]）
  │           · 句尾标点韵律兜底补帧
  ▼ [Layer 2] 二维连续情绪空间（Valence ∈ [-1,1], Arousal ∈ [0,1] 二阶弹簧阻尼 + 非对称余韵）
  │
  ▼ [Layer 3] 三重受控随机动作编排（DeterministicRng 可复现）
  │           · 去重加权动作池（Anti-Repeat Shuffle Bag）
  │           · 灵敏度联动受控抖动区间 EmotionMotionEnvelopeBand（硬钳位 [0.45, 1.62]）
  │           · 低频平滑微动作底噪 smooth_noise_1d（呼吸、眼神微扫视、不规则眨眼）
  ▼ [Layer 4] 四层参数混合调音台 -> 输出 RigParameterFrame
  │
  ▼ [Adapter] ModelParameterAdapter trait（对接 2.5D 立绘 / 外部 Live2D 骨骼模型）
```

- **10 类核心基础情绪（`EmotionKind`）**：`neutral` / `happy` / `tease` / `warm` / `think` / `curious` / `shock` / `shy` / `pout` / `sleepy`。
- **5 档性格倾向预设（`TuningBiasPreset`）**：`balanced` / `lively` / `gentle` / `tsundere` / `calm`，支持通过 `EmotionSensitivityMap` 对单个情绪设置 `0.30..=2.00` 灵敏度倍率，并与随机动作幅度区间 `motion_band_for` 双向联动。

---

## 5. 情绪调试、离线干跑与自助校准引擎

### 5.1 ECHO 离线干跑评测器（`emotion_dry_run.rs`，CLI `--emotion-dry-run`）
- 严格只读：拉取本机 ECHO 历史会话样本或读取 `--input <jsonl>` 本地样本，不修改任何记忆与配置。
- 输出可量化报告 `EmotionDryRunReport`：
  - 净化拦截统计（代码块、行内代码、噪声行、系统注入帧拦截数）；
  - 情绪分布与有效触发率；
  - 60 fps 步进曲线平滑度（最大帧间头部/眉眼跳变梯度 `SmoothnessMetrics`）；
  - 60 连发受控随机健康度（动作池重复率、方向均衡度、实测振幅区间 `RandomnessHealthMetrics`）；
  - 单条解析与单帧调音台耗时（平均 / P99 微秒）。

### 5.2 用户自助校准引擎（`emotion_calibrator.rs`，CLI `--emotion-calibrate`）
- 面向不同用户说话风格与不同底模标签能力，避免写死全局阈值过拟合：
  - 自动分析历史语料画像（`CorpusDiagnostics`：工程占比、有效聊天占比、底模 `[e:...]` 标签覆盖率）；
  - 结合用户选定的 `--bias` 与 `--sens` 自动推参并施加单情绪偏科阻尼；
  - 同语料、同随机种子输出 Before/After 量化对比与中文分步调参指引；
  - 支持 `--save-profile <path>` 落盘专属 `emotion-profile.json`。

---

## 6. Live2D 预留渲染与绑骨接入接口

为外部 Live2D 绑骨与模型渲染工作流预留了完整且零返工的抽象层（`live2d.rs`、`stage_director.rs`、`src/web/avatars.mjs`）：

| 层次 | 关键类型 / 接口 | 职责与扩展方式 |
| --- | --- | --- |
| **像素级双阈值轮廓命中** | `DualAlphaMask`、`DeformGrid::inverse_map_to_uv`、`AvatarHitTester` | 解码 `rgba8` 时预生成 `128×128` 1-bit 严格（2px）/ 宽松（8px）双掩码，零 GPU 回读，逆向补偿切片形变并支持过渡双图并集。 |
| **绑骨热区与 Model3 解析** | `HitAreaZoneKind`、`HitAreaShape`、`HitAreaDef`、`AvatarRigHitCatalog`、`parse_cubism_model3_json`、`CompositeAvatarHitTester` | 支持解析标准 Cubism `.model3.json` / 自定义 JSON 中的多边形/矩形/椭圆 `HitArea` 映射（头顶/脸颊/发饰/手部/肩部等）；优先命中绑骨热区，未定义时回退至默认占位热区与 Alpha 轮廓。 |
| **骨骼参数抽象输出** | `RigParameterFrame`、`ModelParameterAdapter` trait | `StageDirector::tick` 每帧输出统一抽象骨骼参数（`head_yaw/pitch/roll`、`eye_smile`、`brow_y`、`eye_x/y`、`blink`、`mouth_open`、`body_sway`、`blush`），外部骨骼引擎仅需实现 `ModelParameterAdapter` 即可无痛挂载。 |
| **模式切换仪式感动画** | `BrainModeKind::rig_ceremony_cue`、`ModeTransition`、`ModeTransitionCeremonyFrame`、`trigger_mode_ceremony_particles` | 在伴聊 ⇄ 专注切换时输出标准缓动进度与仪式感参数帧，直接驱动立绘粒子与未来绑骨转场动画。 |
| **后端形象资产协议** | `/api/avatars`、`src/web/avatars.mjs`、`AvatarItem` | 统一承载多形象元数据、贴图资源及可选 `hitAreas` / `rigManifest` 定义，并与 v2.1.0 `SoulRig v3` 31 层体系和平共存。 |

---

## 7. Live2D 统一开放总线与 `@` 插件主动调用体系

为了保持桌宠本体精简、让非核心小功能全部外置为插件或复用 AgentSoul 能力，`src/companion/bus.mjs` 提供统一开放总线，并通过三种一致入口暴露：

1. **PluginHost 内部服务（`ctx.services.companion`）**：
   - 自动按 `plugin:<pluginId>` 盖章防伪造来源；
   - 提供 `emit(params)`、`ask(params)`、`registerCommand(spec)`、`listCommands()`、`status()`；
   - `registerCommand` 返回注销器并自动绑定 `PluginContext.onDispose`，插件停用或热重载时零残留。
2. **HTTP REST 路由（`/api/companion/bus/*`）**：
   - `GET /api/companion/bus/status`：只读运行态、配置偏好、仲裁状态、已注册命令与脱敏审计环；
   - `GET /api/companion/bus/commands`：列出所有已注册的 `@` 主动调用命令；
   - `POST /api/companion/bus/emit`：0-Token 直接推送（文本 + 动作/表情 + 可选 `contextNote: 'brief'` 写入 `<=120` 字 `FRAME.EVENT(companion_bus_note)` 到活跃陪伴会话）；
   - `POST /api/companion/bus/ask`：向活跃陪伴会话发起串行受控 LLM 回合（支持 `allowSilent` 静默裁决，默认禁止越权触发后台委派或工程写工具）；
   - `POST /api/companion/bus/invoke`：主动执行指定 `@` 插件命令（用户显式点名触发，15s 超时保护与异常隔离，默认自动 0-Token 推气泡并落简记）。
3. **统一 Soul MCP 入口（`soul_companion_bus`）**：
   - 不额外拆出零散 MCP Server，统一打包进 AgentSoul 对外 MCP 工具集（`src/adapters/mcp-tools.mjs`），以单一工具 `soul_companion_bus` 支持 `action: status | commands | emit | ask | invoke`，并登记至 `src/security/write-manifest.mjs`。

### 四重安全与体验护栏
1. **单源限流 + 全局冷却 + 窗口去重（`dedupeKey`）**：防外部脚本/插件刷屏或轰炸 LLM。
2. **严格陪伴会话隔离**：仅允许作用于活跃陪伴会话，拒绝写入 Route B 主工作会话与后台委派满血会话；0-Token 简记上限 120 字且脱敏。
3. **免打扰仲裁**：尊重 Route B 专注模式与后台任务接管弹窗展开态，普通推送自动抑制，仅 `P0` 紧急事件或用户主动 `@` 点名调用穿透。
4. **用户完全可控**：支持在 `companion-prefs.json` 的 `bus` 字段控制总开关 `enabled`、`allowLlm`、`allowDelegate` 与 `mutedSources`。
