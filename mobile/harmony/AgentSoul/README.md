# AgentSoul 鸿蒙应用（ArkUI，Stage 模型）

纯血鸿蒙（HarmonyOS NEXT / HarmonyOS 5+，OpenHarmony 5.0，API 12）版。界面照安卓版的 MVP 做，文案照抄安卓版。Rust 内核经 ArkTS 绑定（FFI 16）接入，绑定由主会话的 `cargo xtask ohos` 生成。分工和完成标准见 `android-port/PLATFORMS-PLAN.md`。

鸿蒙 2.x–4.x 带安卓兼容层，直接装安卓 APK 就行，不用这个工程。

## 目录

| 路径 | 内容 |
|---|---|
| `AppScope/app.json5` | 应用信息：bundleName `dev.agentsoul.mobile`、版本、图标 |
| `build-profile.json5`、`hvigorfile.ts`、`hvigor/`、`oh-package.json5` | 工程构建配置。默认按 OpenHarmony SDK 编，见下文「换成 HarmonyOS SDK」 |
| `entry/src/main/module.json5` | 主模块：EntryAbility，网络权限（通知、播放、文件选择器都不用另申请权限） |
| `entry/src/main/ets/entryability/EntryAbility.ets` | 入口。系统明暗写进 `AppStorage('isDark')`；开引擎、冷启动 / 前台心跳、起停平台能力（`common/platform/Platform.ets`） |
| `entry/src/main/ets/engine/EngineApi.ets` | **界面唯一依赖的接口**，类型都是 App 自己的 |
| `entry/src/main/ets/engine/LiveEngine.ets` | 真引擎适配层：`@agentsoul/soulcore`（FFI 16）→ EngineApi，见下文「真引擎怎么接」 |
| `entry/src/main/ets/engine/KeyVault.ets` | 32 字节数据密钥：HUKS 包装后存进 `filesDir/datakey.bin` |
| `entry/src/main/ets/engine/FakeEngine.ets` | 假引擎：内存数据，定时吐字 |
| `entry/src/main/ets/engine/EngineHolder.ets` | 全局引擎。真引擎打开失败时记下原因，界面会说明 |
| `entry/src/main/ets/common/` | 纯逻辑（帧分组、中文标签、供应商标识）、默认主题色、会话本地改名 |
| `entry/src/main/ets/common/platform/` | 平台能力：提示音与语音播放（`Notifier`）、系统通知和通知权限（`SystemNotice`）、App 开着时的定时心跳（`HeartbeatTimer`）、平台事实上报（`PlatformFacts`）；`Platform.ets` 是 EntryAbility 调的总开关 |
| `entry/src/main/ets/pages/Index.ets` | 唯一的页面：首启向导，或者底栏四页 |
| `entry/src/main/ets/view/` | 各个屏幕：首启、对话、账本（含「写一条」）、事件（收件箱）、设置 / 模型与供应商 / 灵魂机制 / 灵魂方舟 / 提示与语音 / 关于、通用小组件（含只读告警横幅） |

## MVP 屏幕

- **首启三步**：认识 → 配置模型（嵌「模型与供应商」面板）→ 启程。
- **对话**：
  - 流式显示，可以停止；回合进行中再发就是插话；
  - 思考过程和工具调用默认折叠；
  - ask_user 弹面板，审批弹系统对话框；
  - 结果不明、被中断时只提示，**不自动重发**。
- **会话列表**：新建、切换、重命名（只改本机显示名）、删除（要输入会话名确认）。
- **只读告警**：顶部常驻横幅，整体只读用错误色、账本只读用警示色，文案用引擎给的；「怎么办」展开说明，可以「重新检查」或「去心跳体检」。
- **记忆 → 账本**：
  - 最近 100 行，新的在上；长文折叠；同步进来的行标「来自 <电脑名>」；
  - 「写一条」：八种类型（同内核 `ledger::TYPES`，每种一句说明）、正文、引用门牌（只填行号按 `墨:<行号>` 写）、感受（可空）、写入者会话（默认最近活动的）。promise / lead 的提示照安卓，闸门由引擎判。账本只读时置灰。
- **事件 → 收件箱**：底栏带未读角标。每条有状态、层级、事实、理由、宪章判定、审核截止和超时标记；可以标已读、回复；顶部可以直接给灵魂留言（不针对哪一条）；「立即心跳」读上报。
- **设置**：
  - 模型与供应商：内置和自定义供应商（OpenAI 兼容、Anthropic、Gemini 三种协议都支持）、存 / 清 key、测试连接、探测模型、点一个模型选用，模型支持思考时可以选思考挡位；
  - 灵魂机制：心跳策略、「立即心跳」和每一步的结果（跳过不等于通过）、自主状态、这台设备上的通知 / 周期任务 / 后台回合情况；
  - 灵魂方舟：导出。扫到密钥就整个拦下并列出位置；否则用系统文件选择器选位置存出去，显示文件数和大小，存完（或取消）删掉缓存那份；
  - 提示与语音：总开关、音量、冷却、「需要你操作」「任务完成」两类各自的开关 / 最短回合时长 / 提示音或念一句 / 文案、自主回合也响、语音引擎（本机 / BreezeBlue / 在线 API）和参数、语音密钥（不回显，「需要重新输入」单独提示）、测试、试听、系统通知权限；
  - 外观：跟随系统明暗，深色「深海鲸歌」，浅色「天青宋韵」；
  - 关于与诊断。

## 后台、通知、提示音

- **心跳**：冷启动（`ColdStart`）、回到前台（`Foreground`，10 分钟去抖由引擎判）由 `EntryAbility` 发；设置 → 灵魂机制可以手动做一次（`Manual`）。
- **提示音与语音**（`common/platform/Notifier.ets`）：订阅 EngineBus 的 `onTurnEnded` / `onAttention`，该不该响问引擎（`notifyTurnEnded` / `notifyAttention`），拿到 cue 就放。提示音是引擎现算的 WAV，在线朗读是 `notifySynthesize` 的音频；都先写进缓存文件再用 AVPlayer 放，走系统「通知」音量，放完删掉。同一时刻只放一条。
- **系统通知**（`common/platform/SystemNotice.ets`）：App 在后台时，灵魂在等你回答 / 要你批准 / 收件箱审核超时，或者回合在后台做完（引擎说该响），发一条通知，点它回到 App。通知走「内容资讯」渠道，本身不响不振，声音只由 Notifier 放，免得响两声。第一次有回合开始时申请一次通知权限（用户拒了不反复弹，设置页能手动再申请），结果经 `reportPlatform` 报给引擎。
- **平台事实**（`common/platform/PlatformFacts.ets`）：通知权限、后台回合（短时任务）、周期任务三项合在一起报给引擎。

### 做不到的和原因

- **系统周期任务（定时心跳在后台跑）**：没有用 `WorkSchedulerExtensionAbility`。
  - 它跑在单独的扩展进程里（据 OpenHarmony 的 Stage 模型进程模型文档：除 ServiceExtension / DataShareExtension 外，同一应用的同类扩展各占一个进程），拿不到 App 进程里那一个引擎；
  - 在扩展进程里再开一个引擎：引擎的单写锁是操作系统级文件锁。App 活着时，扩展那边只能开成「整体只读」，心跳什么也写不了；App 没活着时虽然能开，但 FFI 16 没有 `SoulEngine.shutdown()`，扩展进程在系统回收前一直攥着锁，这时用户点开 App，App 就会变成整体只读；
  - 另外 `openLiveEngine` 只收 `UIAbilityContext`（引擎层已定稿，没改）；据延迟任务文档，扩展每次回调最多跑约 2 分钟，周期最短 20 分钟，实际频率还要看应用活跃分组（最活跃的也是 2 小时起）。这几个数字 SDK 的 `.d.ts` 里没写，要上真机核对。
  - 退一步的做法（`common/platform/HeartbeatTimer.ets`）：App 进程活着时，按 `heartbeatPolicy()` 在本进程里定时做 `Periodic`（自主打开了再按自主周期做 `AutonomyPeriodic`）；切到后台被系统冻结后就停，回到前台补一次前台心跳。`reportPlatform` 如实报 `periodicScheduled = false`。
  - 要做成真正的后台定时心跳，需要引擎先有 `shutdown()`（同步放掉单写锁），`openLiveEngine` 改收通用的 `Context`，并且想清楚 App 和扩展进程同时要开引擎时谁让谁。
- **本机朗读**：OpenHarmony 12 的 SDK 里没有系统朗读接口（CoreSpeechKit 是 HarmonyOS 商业版才有的），选了「本机语音」也只会放默认提示音；设置页写明了「这台设备不支持本机朗读，请用在线朗读或提示音」。在线朗读（BreezeBlue、在线 API）照常能用。
- **勿扰模式**：查勿扰状态的接口在 API 12 是系统接口，第三方拿不到；提示音走系统「通知」音量，静音模式下不出声，勿扰模式下由系统决定。
- **后台回合**：靠系统短时任务（`requestSuspendDelay`），配额用完或系统收回时回合仍可能被中断（内核能续跑，不会自动重发）。

## 真引擎怎么接（UI-CONTRACT §1.16）

ArkTS 只有一个 JS 线程，Rust 不能在别的线程上同步调 JS，所以回调接口都用 Rust 的实现，App 主动拉取：

1. `EntryAbility` 在加载页面之前调 `openLiveEngine`，依次做下面几件事：
   - `uniffiLoad()` 加载原生库（`libsoul_ffi_napi.so`、`libsoul_ffi.so`）；
   - KeyVault 取出数据密钥；
   - `memoryKeyCipher(数据密钥)` 得到加密器；
   - `SoulEngine.open(config, cipher, new EngineEventQueue().events())`，数据根 `filesDir/agentsoul`，缓存 `cacheDir/agentsoul`；
   - 装进 EngineHolder。
2. 每个回合一个 `TurnEventQueue`：`observer()` 交给 `startTurn`，然后循环 `nextBatch(64, 1000)`，转成界面更新，直到拿到 `Finished`。
3. 打开失败时，页面显示「AgentSoul 没能启动」和原因，不会悄悄换成假数据。

依赖的 HAR `@agentsoul/soulcore` 由主会话的 `cargo xtask ohos` 生成到 `../SoulCore`，也就是 `mobile/harmony/SoulCore`，不提交。接法有两处：
- 工程级 `build-profile.json5` 的 modules 里有一项 `soul_ffi_napi`，srcPath 是 `../SoulCore`；
- `entry/oh-package.json5` 用 `file:../../SoulCore` 引用。

HAR 没生成之前，`ohpm install` 和编译都会失败。

## 编译

```sh
# 先在仓库里 cargo xtask ohos，生成 ../SoulCore
# 再在本目录
ohpm install
hvigorw assembleHap --mode module -p product=default -p buildMode=debug
```

### 换成 HarmonyOS SDK（DevEco Studio）

`build-profile.json5` 的 `products[0]` 改成：

```json5
"compatibleSdkVersion": "5.0.0(12)",
"runtimeOS": "HarmonyOS"
```

删掉 `compileSdkVersion`，`module.json5` 的 `deviceTypes` 可以改成 `["phone", "tablet"]`。

## 安装要使用者做的事

- 真机和模拟器安装都要签名：用华为开发者账号在 DevEco Studio 里自动签名，签名配置不提交。
- 模拟器在 DevEco Studio 里，需要登录华为账号。

## 红线（同安卓）

- key 明文只在输入框里待到提交，提交后立刻清空，不进日志。
- 能力等级、审批、账本闸门都由 Rust 决定，界面不替它做判断。
- 结果不明永不自动重发；一个会话同时只有一个回合。
- 界面文件不 import 绑定，只认 `EngineApi`。
