# AgentSoul 桌面陪伴宠 2.0 功能说明与开发者指南

> 适用版本：AgentSoul v2.1.0+  
> 配套架构文档：[desktop-pet-2.0-design.md](./desktop-pet-2.0-design.md)

---

## 1. 启动方式与命令行参数

桌宠 2.0 与主工作台共用同一个原生二进制 `AgentSoulNative.exe`，通过不同启动参数进入对应模式：

| 命令 | 说明 |
| --- | --- |
| `AgentSoulNative.exe --pet` | 启动独立常驻透明 Live2D 桌宠（自动连接或复用 `127.0.0.1:7310` Core） |
| `AgentSoulNative.exe --pet --port <PORT>` | 指定 AgentSoul Core 端口启动桌宠 |
| `AgentSoulNative.exe --pet-wing` | 独立侧翼伴聊/专注子视口模式（按需由桌宠拉起） |
| `AgentSoulNative.exe --emotion-dry-run [选项]` | 基于本机 ECHO 历史消息或 JSONL 样本执行纯 Rust 情绪引擎离线干跑评测 |
| `AgentSoulNative.exe --emotion-calibrate [选项]` | 执行用户自助情绪诊断与校准，输出 Before/After 对比及 `emotion-profile.json` |

---

## 2. 日常交互与桌面功能

### 2.1 多视口与自主虚化穿透
- **透明本体窗**：鼠标未按修饰键划过角色区域时自动进入半透虚化并开启 `WS_EX_TRANSPARENT` 鼠标穿透，绝不遮挡桌面点击、文档编辑与游戏操作。
- **按住 `Alt` 交互**：按住 `Alt` 移入角色可临时解除穿透，支持摸头/热区互动、右键菜单、拖动位置与比例锁定缩放。
- **无焦点轻气泡**：桌宠主动提醒或回复时在角色上方弹出轻量透明气泡，不抢前台窗口焦点，气泡区域鼠标自动穿透。
- **全屏自动避让**：在设置面板开启后，当前显示器出现全屏游戏或视频时自动隐藏桌宠，退出全屏后自动恢复显示。
- **单实例拉起主窗**：点击桌宠交互栏中的「主窗」按钮会优先激活并置顶已打开的主工作台窗口，仅在主窗未运行时才新建实例。

### 2.2 双脑显式切换：伴聊模式 ⇄ 专注模式
- **伴聊模式（Route A）**：
  - 轻量快聊，保持短句口语与即时动作表情反馈；
  - 遇到查代码、改文件、深度检索等重活时，前台轻脑一句话自然过渡并交给固定后台满血会话排队执行；
  - 后台完工后以轻气泡提示并出现「后台已完成」条，支持点击「查看」展开柔接管视图继续追问，或点击「隐藏」收纳至右上角状态胶囊，不挤占输入框空间。
- **专注模式（Route B）**：
  - 显式绑定并直连某个完整工作会话（含主工作台会话、后台委派会话等），支持较长上下文对话与完整工具回执浏览；
  - 支持在设置中为专注聊天窗配置**自定义聊天背景图**与背景透明/遮罩观感。

### 2.3 0-Token 拖放暂存、选区、截屏与语音
- **拖放接物**：将本地文件、图片或文本直接拖至桌宠，本地 0-Token 暂存为待发送附件芯片（可连续追加或一键清空），输入要求后随消息原子提交；非工作区文件由后端会话级只读白名单安全放行。
- **全局热键（全部支持在设置中自定义录制）**：
  - 唤起/收起输入窗（默认 `Alt+Shift+Space`）；
  - 按键说话 PTT 语音输入（16 kHz 采集 + 软件增益 + 试麦 + 本地/云端可插拔 ASR）；
  - 外部选区捕获与区域截屏（自动拦截密码库、网银、无痕窗等隐私窗口）。
- **受控输出写回（默认关闭，按需开启）**：支持一键复制回复、确认落盘，或在开启选项并通过目标窗口二次校验后写回前台编辑框。

---

## 3. 输入窗 `@` 主动调用插件指令

在桌宠输入窗（伴聊模式、专注模式或独立侧翼窗）中输入以 `@` 开头的文本时，会自动弹出已注册的插件命令候选列表：
- 支持按英文触发名、中文显示名或别名模糊过滤；
- 支持 `Up` / `Down` 切换候选项，`Tab` / `Enter` 补全或直接触发执行。

### 内置示范插件：`@今天吃什么`（`companion-what-to-eat`）
系统默认内置「今天吃什么选择器」0-Token 示范插件（可在插件管理页随时停用/启用）：
- `@今天吃什么` / `@eat` / `@吃什么` / `@干饭`：零模型消耗随机抽一道餐品并给出桌宠短气泡与开心动作；
- `@今天吃什么 清淡 不辣` / `@eat 面 暖胃`：按自然语言口味标签过滤后抽取；
- `@今天吃什么 火锅,烤肉,拉面`：从用户自定义候选列表中盲盒抽签；
- 自动以 `<=120` 字 0-LLM 简记写入当前陪伴会话上下文，随后直接聊「有点太辣了换个清淡的」也能自然衔接。

---

## 4. 开发者指南：接入 Live2D 统一开放总线

### 4.1 在 AgentSoul 插件中接入（推荐）
在插件 `activate(ctx)` 中直接消费 `ctx.services.companion`，无需手写鉴权、限流或注销清理：

```js
export default {
  id: 'my-pomodoro-pet',
  name: '番茄钟提醒插件',
  version: '1.0.0',
  activate(ctx) {
    const companion = ctx.services?.companion;
    if (!companion) return;

    // 1. 注册可通过输入窗 @番茄钟 / @pomo 主动触发的指令（停用时自动注销）
    companion.registerCommand({
      id: 'start-pomo',
      name: 'pomo',
      displayName: '番茄钟',
      aliases: ['番茄'],
      description: '0-Token 启动一次 25 分钟专注番茄钟',
      placeholder: '可选：分钟数，默认 25',
      badge: '番茄钟',
      mode: 'direct',
      async handler({ args }) {
        const mins = Math.max(1, Math.min(90, Number.parseInt(args, 10) || 25));
        return {
          text: `好呀，开始 ${mins} 分钟专注番茄钟！到点我再叫你`,
          action: 'happy',
          contextNote: 'brief',
          noteText: `用户通过 @番茄钟 开启了 ${mins} 分钟专注计时`,
        };
      },
    });

    // 2. 0-Token 主动推送（不消耗模型额度）
    // companion.emit({ text: '25 分钟到啦，起来活动一下肩颈吧！', action: 'wave', priority: 'P1' });

    // 3. 受控模型调用请求（允许模型自主决定静默 [SILENT]）
    // companion.ask({ prompt: '用户刚完成连续 3 个番茄钟，夸夸他并提醒喝水', allowSilent: true });
  },
};
```

### 4.2 通过本地 HTTP API 调用
所有写接口需携带 `x-soul-token` 请求头（只读模式自动拒绝写调用）：

| 接口 | 方法 | 说明 |
| --- | --- | --- |
| `/api/companion/bus/status` | `GET` | 查询总线状态、限流统计、当前活跃陪伴会话与近期脱敏审计记录 |
| `/api/companion/bus/commands` | `GET` | 获取已注册的 `@` 主动调用命令列表 |
| `/api/companion/bus/emit` | `POST` | 0-Token 推送：`{ source, badge?, text, action?, shy?, priority?, speak?, contextNote?, noteText?, dedupeKey? }` |
| `/api/companion/bus/ask` | `POST` | 发起受控陪伴模型回合：`{ source, badge?, prompt, context?, priority?, allowSilent?, deliverToPet?, allowDelegate?, dedupeKey? }` |
| `/api/companion/bus/invoke` | `POST` | 触发指定 `@` 插件命令：`{ command, args?, rawText?, sessionId? }` |

### 4.3 通过统一 Soul MCP 工具调用
外部 Agent / Harness 可通过 AgentSoul 统一 MCP 服务中的 `soul_companion_bus` 工具交互：
- `action: "status"`：查看开放总线状态与已注册指令；
- `action: "commands"`：列出可用 `@` 命令；
- `action: "emit"`：0-Token 推送气泡与动作（并简记进陪伴会话）；
- `action: "ask"`：向陪伴会话发送受控模型请求；
- `action: "invoke"`：执行已注册的 `@` 插件命令。

---

## 5. 情绪引擎离线评测与自助校准 CLI

### 5.1 离线干跑评测（`--emotion-dry-run`）
```powershell
# 读取本机 ECHO 最近 100 条消息执行干跑评测
AgentSoulNative.exe --emotion-dry-run --limit 100 --seed 20261205

# 使用自定义档案或指定性格倾向与分情绪灵敏度
AgentSoulNative.exe --emotion-dry-run --bias lively --sens "开心=1.45,调侃=1.25,惊讶=0.75"
AgentSoulNative.exe --emotion-dry-run --profile emotion-profile.json --input samples.jsonl --json
```

### 5.2 用户自助诊断与校准（`--emotion-calibrate`）
```powershell
# 基于本机 ECHO 历史对话自动体检并生成推荐配置
AgentSoulNative.exe --emotion-calibrate --limit 120 --bias balanced --save-profile emotion-profile.json
```
可选 `--bias` 预设：`balanced`（均衡自然）、`lively`（活泼外向）、`gentle`（温柔治愈）、`tsundere`（灵动傲娇）、`calm`（沉静克制）。

---

## 6. 外部 Live2D 模型与绑骨接入指引

1. **热区定义（`HitArea`）**：在模型目录提供标准 `.model3.json`（含 `HitAreas`）或在形象元数据 `/api/avatars` 中附加自定义多边形/矩形/椭圆 `hitAreas`，`AvatarRigHitCatalog::parse_cubism_model3_json` 会自动解析并由 `CompositeAvatarHitTester` 优先执行热区命中。
2. **骨骼驱动（`ModelParameterAdapter`）**：实现 `stage_director::ModelParameterAdapter` trait，直接消费 `StageDirector::tick` 每帧产出的 `RigParameterFrame`（头部三轴、眉眼、微笑、口型、摇摆、脸红）与 `ModeTransitionCeremonyFrame`（伴聊/专注切态仪式感）。
3. **免返工兜底**：未绑定自定义热区或骨骼时，系统自动退化为 `128×128` 1-bit `DualAlphaMask` + `DeformGrid` 逆映射轮廓命中与内置 2.5D 立绘演出，保证开箱即用。
