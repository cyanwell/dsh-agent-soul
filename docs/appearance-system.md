# 界面预设、主题与壁纸

适用于 `v4main` 的下一个预览批次。现有用户的选择优先。新增设置应先明确谁拥有状态，再接入 Web、Rust 和 Android 的同名操作。

## 哪一层可以改什么

| 层级 | 负责的内容 | 可以调整 | 必须保留 |
| --- | --- | --- | --- |
| 01 界面预设 | 程序整体框架 | 导航位置、内容层级、宽度档位、动效骨架和基础组件尺寸 | 主题 ID、业务状态、会话、输入和每套预设已有的选择 |
| 02 主题 | 预设内的组件表达 | 语义颜色、表面材质、控件细节、动效时长、局部间距与阅读宽度 | 全局导航、预设 ID、独立壁纸、能力和权限 |
| 03 壁纸 | 单独的程序背景 | 选择本地背景、取消图片、恢复随主题 | 色板、文字、组件、角色、布局和动效的全部设置 |

### 预设的稳定标识

| ID | 工作方式 | 桌面与 Web | Android |
| --- | --- | --- | --- |
| `classic` | 经典工作台 | 紧凑顶部标签 | 顶部导航 |
| `tide-arc` | 潮汐来信 · Tide R2 | 侧栏、阅读分栏与留白 | 宽度至少 720 dp 时使用侧栏，窄屏使用底栏 |
| `ion-star-tide` | ION · 星潮 | 原生五层导航，Web 自适应深度导航 | 底栏、主题材质与带层级的卡片 |

`astral-island` 作为旧 ION 预设别名，`tide-r2` 作为潮汐别名。旧主题文件导出时保留原标识。原生 `DesktopShellMode` 仅表示兼容宿主，不能从颜色、主题、双值宿主或壁纸推断已保存的三态选择。新装可接受一次初始建议。导入组合包时，布局、主题和壁纸应分别确认适用范围。

桌面 F8 在经典与最近一个非经典预设间往返。Web 浏览器本地保存预设与每套预设的壁纸，桌面端保存到本机偏好并保留未知字段，手机使用应用私有偏好。已确认的主题选择沿用桌面与 Web 的共享通道。未确认的试穿留在当前窗口。切到其他层级时撤销试穿。低功耗、系统减少动画、用户关闭动效与减少闪烁的约束优先于装饰。灵境已有互动人物时，优先使用干净场景。

## 设计和代码入口

| 资源 | 位置 | 变更方式 |
| --- | --- | --- |
| 全局层级 | [预设契约](../contracts/ui-presets.v1.json) | 调整基础令牌、唯一 ID、旧名、导航和可访问状态 |
| 主题适配 | [适配表](../contracts/theme-bindings.v1.json) | 一个主题属于一个适配族，每个族必须覆盖所有预设 |
| 配色与材质 | [语义令牌](../contracts/theme-tokens-ssot.json) | 复用既有语义槽，遵守对比度和单层玻璃规则 |
| Web | [语义组件](../src/web/shared/ui-components.js)、[样式](../src/web/shared/preset-ui.css)、[壁纸](../src/web/shared/wallpaper.js) | 主题中心 → 界面预设 → 组件预览 |
| Rust | [组件](../native/agent-soul-desktop/src/ui_kit.rs)、[背景](../native/agent-soul-desktop/src/app_background.rs)、[分层导航](../native/agent-soul-desktop/src/theme_center/layers.rs) | 使用活动预设的 `style_for`，保留真实字体与未就绪时的回退 |
| Android | [组件](../mobile/android/app/src/main/kotlin/dev/agentsoul/mobile/ui/components/SoulComponents.kt)、[偏好](../mobile/android/app/src/main/kotlin/dev/agentsoul/mobile/ui/theme/ThemePrefs.kt) | 用 `Soul.preset` 和 `Soul.components`，读取本机可用图片 |

### 提交新主题

1. 在 `themes/<id>/manifest.json` 声明资源和语义值，确认图片来源、尺寸、对比度及许可。更新主题注册表。每个发行主题 ID 只登记一次。
2. 在适配表选取已有族或建新族。每套预设只接受 `gap`、`radius`、`motionMs`、`readingWidth`。导航、窗口、字体焦点下限、权限和脚本不属于这个接口。建立新主题族时核对三个预设的实际效果。
3. 执行 `npm run sync:presets` 生成 Web、Rust 和 Kotlin 数据。生成文件由契约派生，不手工编辑。未登记的社区主题按当前预设的基础尺寸回退。
4. 执行 `npm run preview:check`。从实际界面应用并撤销，核对冷启动、角色可见、方向键、Tab、窄屏和高对比度。Web 的全部包、Rust 的主题枚举与手机的内置主题计数分开记录。
5. 壁纸集合为可选的 `wallpaperGallery`。每项仅含 `id`、`label`、`asset`，最多 32 项。只接受包内 PNG、JPEG 和 WebP，按资源图校验格式、路径和重复项。单独切换壁纸不通过主题应用接口写入色板。图库用小图，载入失败时保留可用画面或标记不可用。

### 组件检查表

| 语义 | Web | Rust / Compose 的等价能力 | 主要验收 |
| --- | --- | --- | --- |
| 主操作 | `button` | `primary_button` / Button | 明确目标，执行中不能重复提交 |
| 图标按钮 | `icon-button` | 图标与文字提示 / IconButton | 有可访问名称、焦点和关闭方式 |
| 输入 | `field` | TextEdit / OutlinedTextField | 中文输入、取消、换会话和晚到回复 |
| 状态 | `status` | `semantic_badge` / SemanticBadge | 未知、零和异常分别呈现 |
| 面板 | `panel` | `block_card` / SoulCard | 单层清晰遮罩，窄屏可读 |
| 导航 | `navigation` | `interactive_chip` / SoulChip | 同一行为路径，支持键盘或触控 |
| 用量 | `meter` | 肺活量条 / LungBar | 不伪造进度、分母或额度 |
| 回执 | `notice` | 反馈层 / NoticeCard | 写清成功依据、失败和可恢复动作 |

Web 组件预览覆盖默认、悬停、焦点、选中、禁用、加载、错误、空状态。示意状态用于设计检查，仍需真实键盘焦点与点击测试。交互层不自行启动模型、提交变更、自动开放外部链接或提升权限。

更多背景见 [UI 基础规范](ui-constitution-v1.md) 和 [ION 设计目标](ion-star-tide-design-constitution.md)。
## 原生端的图像和尺寸

- 预设页只设置导航与动效。光学重置要保留壁纸序号、所属图库和明暗选择。独立的壁纸页负责素材，快捷切换仍遵循同一选择规则。
- 图片解码以本帧的纹理边长上限为准。超限等比缩小，较小图片保持原尺寸。更换设备或渲染器后，在异步结果入池前复查尺寸。原文件不能被覆盖。
- 壁纸选择器先请求小图。每帧按主循环接收已完成解码的纹理。性能检查区分尚未解码、不可用和低功耗停用。至少覆盖边长上限 2,048 的运行环境。
- 原生 OneChat 的话题图用来选去向。标题列表始终保留，空间不足和低功耗时省略图形。每个话题分别保存输入、引文和持续任务预算。不能用动画或热度改变收件人。
