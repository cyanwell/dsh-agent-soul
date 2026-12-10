# AgentSoul 鸿蒙应用（ArkUI，Stage 模型）

纯血鸿蒙（HarmonyOS NEXT / HarmonyOS 5+，OpenHarmony 5.0，API 12）版。界面照安卓版的 MVP 做，文案照抄安卓版。Rust 内核经 ArkTS 绑定（FFI 16）接入，绑定由主会话的 `cargo xtask ohos` 生成。分工和完成标准见 `android-port/PLATFORMS-PLAN.md`。

鸿蒙 2.x–4.x 带安卓兼容层，直接装安卓 APK 就行，不用这个工程。

## 目录

| 路径 | 内容 |
|---|---|
| `AppScope/app.json5` | 应用信息：bundleName `dev.agentsoul.mobile`、版本、图标 |
| `build-profile.json5`、`hvigorfile.ts`、`hvigor/`、`oh-package.json5` | 工程构建配置。默认按 OpenHarmony SDK 编，见下文「换成 HarmonyOS SDK」 |
| `entry/src/main/module.json5` | 主模块：EntryAbility，网络权限 |
| `entry/src/main/ets/entryability/EntryAbility.ets` | 入口。系统明暗写进 `AppStorage('isDark')` |
| `entry/src/main/ets/engine/EngineApi.ets` | **界面唯一依赖的接口**，类型都是 App 自己的 |
| `entry/src/main/ets/engine/LiveEngine.ets` | 真引擎适配层：`@agentsoul/soulcore`（FFI 16）→ EngineApi，见下文「真引擎怎么接」 |
| `entry/src/main/ets/engine/KeyVault.ets` | 32 字节数据密钥：HUKS 包装后存进 `filesDir/datakey.bin` |
| `entry/src/main/ets/engine/FakeEngine.ets` | 假引擎：内存数据，定时吐字 |
| `entry/src/main/ets/engine/EngineHolder.ets` | 全局引擎。真引擎打开失败时记下原因，界面会说明 |
| `entry/src/main/ets/common/` | 纯逻辑（帧分组、中文标签、供应商标识）、默认主题色、会话本地改名 |
| `entry/src/main/ets/pages/Index.ets` | 唯一的页面：首启向导，或者底栏三页 |
| `entry/src/main/ets/view/` | 各个屏幕：首启、对话、账本、设置 / 模型与供应商 / 关于、通用小组件 |

## MVP 屏幕

- **首启三步**：认识 → 配置模型（嵌「模型与供应商」面板）→ 启程。
- **对话**：
  - 流式显示，可以停止；回合进行中再发就是插话；
  - 思考过程和工具调用默认折叠；
  - ask_user 弹面板，审批弹系统对话框；
  - 结果不明、被中断时只提示，**不自动重发**。
- **会话列表**：新建、切换、重命名（只改本机显示名）、删除（要输入会话名确认）。
- **记忆 → 账本**：最近 100 行，新的在上；长文折叠；同步进来的行标「来自 <电脑名>」。
- **设置**：
  - 模型与供应商：内置和自定义（openai 兼容）供应商、存 / 清 key、测试连接、探测模型、点一个模型选用；
  - 外观：跟随系统明暗，深色「深海鲸歌」，浅色「天青宋韵」；
  - 关于与诊断。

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
