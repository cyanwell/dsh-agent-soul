# Wave 9 架构审计与设计规范

**AgentSoul v4.0 Theme Center · `.soultheme` v1.1 · Theme Studio · Automated Visual QA Gate**

| 项目 | 说明 |
|---|---|
| 审计分支 | `v4-dev` |
| 审计基线 | `f2919338` |
| 文档状态 | Architecture RFC / 可进入施工评审 |
| 工作模式 | 严格只读，未修改仓库文件 |
| 核心原则 | **视觉不设限，协议只定槽位与红线** |
| 兼容目标 | `agentsoul.soultheme/v1`、`agentsoul.theme/v1`、现有 20 套注册主题 |
| 最终目标 | 完成一次客户端升级后，后续符合协议的主题均可免重编译安装、切换、创作和分享 |

---

# 一、执行摘要

现有 AgentSoul 已经拥有相当完整的主题基础设施。Wave 9 最合适的演进路线是保留现有主题中心、主题商店、HTTP API、Rust 绘制工具和社区投稿链路，在它们之间增加统一的开放视觉协议、运行期资源解析器和自动审核引擎。

当前最大的架构障碍有五个。

| 优先级 | 架构缺口 | 实际影响 |
|---|---|---|
| P0 | Native 主题身份依赖编译期 `ThemeId` 枚举 | 社区主题虽然可以激活，但无法完整呈现自己的视觉设计 |
| P0 | Manifest 规范化过程丢弃扩展字段 | 自定义字体、图标、插画即使写入 JSON，也无法完整往返 |
| P0 | 打包、导出、导入存在不同的数据完整性规则 | `.soultheme` 文件名无法保证实际内容符合统一包协议 |
| P0 | SVG 仅检查文件头，缺少完整内容净化 | 无法安全开放任意社区 SVG 图标 |
| P1 | Web、Core、Native 存在三套视觉参数及审核逻辑 | 同一主题跨端效果、字体倍率、动效和审核结论可能不同 |

本次审计还得到一个直接影响发布计划的实测结果。

> **当前注册表中的 20 套主题全部通过现有六组 WCAG 对比度检测，但其中 8 套无法通过新增的 `border.default ≥ 1.65:1` 双底色门禁。**

因此 Wave 9 必须包含存量主题迁移，并将协议兼容性、视觉合规性分别处理。

建议采用以下目标架构。

```text
                   Theme Creation Studio
                    Web + Rust Native
                            │
                 ThemeDraft / AuditReport
                            │
                            ▼
                 Theme Protocol v1.1
           Schema · Asset Graph · Canonical Hash
                            │
                            ▼
                     Theme Audit
                R1       R2       R3
              可读性   安全版权   响应式
                            │
                            ▼
                   Core Theme Service
            Import / Package / Export / Store
              Active State / Community PR
                            │
                      ThemeSnapshot
                     revision + digest
                      ╱            ╲
                     ▼              ▼
               Web Runtime     Native Runtime
               CSS Tokens      egui Palette
               FontFace        FontDefinitions
               Icon Cache      Texture Cache
               Scene Slots     Scene Painter
```

---

# 二、现状审计

以下引用均采用仓库相对路径和本次审计时的行号。由于其他 Wave 正在并行开发，施工时应同时使用函数名定位。

为便于阅读，下文部分表格使用以下目录缩写。

- `W/` 表示 `src/web/`
- `N/` 表示 `native/agent-soul-desktop/src/`

## 2.1 Core 协议与主题资产

### 2.1.1 现有能力与缺口

| 文件位置 | 当前实现 | Wave 9 缺口 |
|---|---|---|
| `W/themes.mjs:28–40` | 定义 manifest v1、package v1、2 MiB 社区限制、12 MiB 导入资产限制、20 MiB 请求体限制 | 缺少 v1.1 协商及按资产种类划分的预算 |
| `W/themes.mjs:42–61` | 图片 MIME、七种表面材料、背景和动效枚举 | 缺少字体 MIME 与创意扩展类型 |
| `W/themes.mjs:368–418` | 兼容旧 `meta` / `palette` 数据结构 | 新扩展需参与规范化和往返 |
| `W/themes.mjs:419–428` | CSS 安全值检查、装饰键数量限制 | 不应直接复用为字体、SVG 或任意样式的安全模型 |
| `W/themes.mjs:431–534` | 校验身份、基础颜色和语义令牌 | 缺少控件状态颜色及完整字体许可校验 |
| `W/themes.mjs:536–578` | 验证材料、背景和动效类型 | 几何越界主要依靠后续钳制，缺少明确审核报告 |
| `W/themes.mjs:610–612` | `externalAssets` 只要求为对象 | 未要求每个条目必须包含合法摘要和大小 |
| `W/themes.mjs:623–743` | 构造规范化 manifest | 未保留 `typography`、`iconOverrides`、`sceneSlots` |
| `W/themes.mjs:684–695` | 已具备圆角、模糊、边宽、倒角、双边框、噪声和浮岛参数 | 两端尚未完整消费这些参数 |
| `W/themes.mjs:715–738` | 外链条目限制数量，合法哈希才写入结果 | 非法或缺失哈希可能被静默省略 |
| `W/themes.mjs:885–910` | 扫描主题目录，验证 manifest，构造图片资源索引 | 缺少类型化资源图及字体、图标、插画资源索引 |
| `W/themes.mjs:934–954` | 优先仓库主题，其次旧内置目录，最后用户主题 | 适合继续作为内置主题保护基础 |

**结论**

目前 Core 已经具备良好的主题数据层雏形，但其 manifest 是一个封闭的字段投影。

任何新视觉字段都必须同步进入以下五个阶段。

```text
Schema 校验
    → 规范化
    → 资源解析
    → 持久化
    → 导出与重新导入
```

只在编辑器中增加字段，会导致主题在保存或重新加载后丢失设计。

---

## 2.2 `.soultheme` 完整性审计

### 2.2.1 当前 SHA-256 到底覆盖了什么

| 路径 | 证据 | 现状 |
|---|---|---|
| 打包 | `W/themes.mjs:1418–1453` | 对 `JSON.stringify({ manifest: checked.manifest, assets: assetsOut })` 计算 SHA-256 |
| 导入 | `W/themes.mjs:1259–1271` | 只有提供非空 `sha256` 时才进行比对 |
| 导入资源 | `W/themes.mjs:1308–1329` | 只处理 `backdrop`、`preview` |
| 普通导出 | `W/themes.mjs:1144–1174` | 返回展开后的 manifest，可附带图片资产，没有统一 package 摘要 |
| Web 下载 | `W/shared/theme-engine.js:2185–2200` | 默认使用 `.soultheme` 文件扩展名下载普通 export 接口结果 |
| Web 离线导出 | `W/shared/theme-engine.js:2205–2213` | 创建 `agentsoul.theme-bundle/v1`，资产为空 |
| PR 资格 | `W/themes.mjs:1459–1472` | 依据现有 WCAG 结果和目录体积判断 |

当前实现能够覆盖打包时实际进入 `assetsOut` 的内容，但存在四个差距。

1. 当前打包只收集背景与预览两个资产槽位。
2. v1 包导入对缺失哈希仍有兼容放行行为。
3. `JSON.stringify` 依赖对象键顺序，未形成跨语言一致的规范化字节定义。
4. 普通 export 与 package 分属两种输出格式。

另外，`W/themes.mjs:1432–1440` 从已有目录读取资源时，需要与导入路径共享最终资源验证流程。

### 2.2.2 必须保留的兼容契约

`test/themes.test.mjs:475–496` 明确要求旧导出接口支持：

- `.agentsoul-theme.json` 文件名。
- 默认不内联资产。
- `inlineAssets=1` 时内联背景和预览。

`test/v25-wave4-theme-community-pr.test.mjs:90–128` 已经覆盖标准打包、保存、篡改检测和重新导入。

因此不能直接改变旧 export 接口的默认响应结构。

**建议增加显式格式协商**

```http
GET /api/themes/export/:id?format=soultheme&protocol=1.1
```

旧请求继续保持原状，Theme Studio 和新客户端统一使用上述格式。

---

## 2.3 图片、SVG、外置资产与隐私

### 现有保护

| 文件位置 | 已有能力 |
|---|---|
| `W/themes.mjs:748–767` | PNG、JPEG、WebP 文件头检查，SVG 根标签前缀检查 |
| `W/themes.mjs:770–790` | Base64 格式和最大解码尺寸检查 |
| `W/themes.mjs:1020–1037` | 受控资产路径解析 |
| `W/themes.mjs:1094–1106` | `nosniff`、CSP sandbox、SVG attachment |
| `W/themes.mjs:1291–1296` | 禁止导入覆盖内置主题 ID |
| `W/theme-store-http.mjs:39–43` | 256 KiB manifest、2 MiB 商店主题、300 MiB 外链下载、512 MiB ZIP 解压上限 |
| `W/theme-store-http.mjs:491–652` | 已具备 ZIP 安全解压流程 |
| `W/theme-store-http.mjs:1295–1303` | 缺失合法 SHA-256 时拒绝外链下载 |
| `W/theme-store-http.mjs:1362–1398` | 下载后哈希验证与 ZIP 处理 |
| `test/theme-store-hardening.test.mjs:70–118` | 外链摘要、鉴权和不安全 ZIP 文件名相关测试 |

### 仍然缺少的能力

**SVG**

`W/themes.mjs:763–765` 和 `W/theme-store-http.mjs:380–382` 只识别 SVG 文档开头。

尚未形成完整的 SVG 元素、属性、引用范围和资源消耗限制。

现有 HTTP 响应头有保留价值，但开放图标覆写之后，还需要独立的内容校验与安全绘制流程。

**隐私**

`W/themes.mjs:31` 使用特定本机目录模式识别路径，`W/themes.mjs:1412–1416` 在打包时执行检查。

`W/github-collab-http.mjs:1809–1817` 已接入投稿隐私检查。

Wave 9 应将本机路径检查提升为所有主题资源的统一规则，并覆盖字体提示、SVG 元数据、插画描述、外链描述、生成报告及导出包。

**安装一致性**

`W/themes.mjs:1347–1355` 对资源逐个写入并重命名，最后写 manifest。单个文件具备原子替换特征，整个主题尚未形成版本级事务。

新增多资产主题后，需要保证整套资源同时切换和同时回滚。

---

## 2.4 Web Theme Center 审计

Web 实际的主题同步客户端是：

```text
src/web/shared/theme-engine.js
```

本次仓库检索未发现独立的 `theme-sync.js` 实现。

| 文件位置 | 当前能力 | 缺口 |
|---|---|---|
| `W/themes.html:1462` | 字体缩放滑块 | 范围只有 88%–116% |
| `W/themes.html:1509–1511` | 导入区域 | 可扩展为完整资产检查台 |
| `W/themes.html:2340–2405` | 当前主题 Remix 参数与实时预览 | 尚无可编辑完整 manifest 的工作区 |
| `W/themes.html:2411–2447` | 从当前主题复制生成自定义主题 | 仍以 `meta`、`palette` 和旧 typography 格式为主 |
| `W/themes.html:2466–2482` | 导入 JSON 结构检查、资源数量展示 | 缺少完整审计报告 |
| `W/themes.html:2501–2540` | GitHub 状态查询和主题 PR 调用 | 可复用现有生态闭环 |
| `W/themes.html:2911–2933` | 拖放、导入 | 缺少完整性、许可和多槽位预览 |
| `W/shared/tokens.css:98–101` | Web 字体变量 | 没有独立的运行期字体注册生命周期 |
| `W/shared/tokens.css:171–173` | 兼容字体令牌 | 标题仍映射普通 sans 字体 |
| `W/shared/theme-engine.js:1081–1098` | 合并 typography | 字段与 Core manifest 尚未统一 |
| `W/shared/theme-engine.js:1330–1333` | 生成字体 CSS 变量 | 缺少安全字体资源解析和统一角色映射 |

### 2.4.1 已确认的跨端参数偏差

| 参数 | Core | Web | Native | Wave 9 统一值 |
|---|---|---|---|---|
| `fontScale` | 0.85–1.35 | 引擎 0.85–1.20，滑块 0.88–1.16 | 0.85–1.35 | 0.85–1.35 |
| `glassBlurPx` | 0–48 | 0–32 | 支持覆写 | 0–48 |
| 表面材质 | 七种 | 六种，缺 `solid` | 七种枚举 | 七种 |
| 动效 | full / reduced / off | rich / normal / reduced / zen | Full / Reduced / Off | 标准三档，Zen 独立 |
| 自定义强调色 | 默认 overrides 无此字段 | `accentColor` | 远端 DTO 无此字段 | 同一 manifest token 或标准覆写 |

对应证据：

- `W/themes.mjs:811–855`
- `W/shared/theme-engine.js:19–20`
- `W/shared/theme-engine.js:935–976`
- `W/shared/theme-engine.js:1053–1078`
- `W/shared/theme-engine.js:1161–1170`
- `N/theme.rs:1400–1429`
- `N/theme.rs:1477–1478`
- `N/models.rs:8527–8544`
- `N/theme_center.rs:3721–3733`

Web 的 `solid` 风格目前会经过 `W/shared/theme-engine.js:1053` 的默认材料回退。

此外，`W/shared/theme-surfaces.css:3` 仍然以六种材料作为设计基础，需要补齐第七种，并消费完整的几何参数。

---

## 2.5 Rust Native 审计

### 2.5.1 社区主题无法完整呈现的根因

这是 Wave 9 最重要的架构改造。

| 文件位置 | 现状 |
|---|---|
| `N/theme.rs:149` | `ThemeId` 为静态枚举 |
| `N/theme.rs:270–349` | `ThemePalette`、`ThemeSpec` 描述当前固定主题系统 |
| `N/theme.rs:361` | 活跃主题用 `AtomicU8` 保存 |
| `N/theme.rs:473` | 从字符串映射固定主题 ID |
| `N/theme.rs:1677–1684` | 已存在运行期 overrides 和 render palette 锁 |
| `N/theme.rs:1751–1766` | 可设置运行期调色板及 overrides |
| `N/theme.rs:3371` | 测试明确规定未知 ID 回退默认内置主题 |
| `N/lifecycle.rs:426–441` | 桌面偏好读取、保存使用 `ThemeId` |

目前存在两个社区主题激活入口。

**入口 A，手动激活社区主题**

`N/main.rs:1942–1961`

处理特定主题系列后，普通社区主题主要依据亮暗属性选择内置的浅色或深色主题，同时保存远端 ID。

**入口 B，Web 远程同步**

`N/main.rs:4414–4448`

远端 ID 通过 `ThemeId::from_str_id()` 恢复为固定枚举，再执行主题切换。

这意味着同一个社区 manifest，可以在两条入口上得到不同的本地视觉结果。

### 架构裁定

保留 `ThemeId` 作为内置设计模板和旧代码兼容层。

新增字符串身份与动态视觉快照。

```rust
pub enum ThemeKey {
    Builtin(ThemeId),
    Custom(String),
}
```

所有主题切换入口都必须汇入同一个运行期解析函数。

---

### 2.5.2 字体系统

| 文件位置 | 现状 |
|---|---|
| `N/theme.rs:45–60` | 已有 Bold、Serif 字体族及全局缩放状态 |
| `N/theme.rs:69–124` | `FontRole`、`font_id()`、`scaled_px()` |
| `N/theme.rs:97–98` | 字号计算后限制在 9.5–42.0 |
| `N/theme.rs:105` | Display 当前使用粗体字体族 |
| `N/theme.rs:3173–3249` | 发现系统字体并调用 `FontData::from_owned` |
| `N/theme.rs:3267–3269` | `install_cjk_fonts()` 调用 `ctx.set_fonts()` |
| `N/main.rs:1056` | 启动时安装字体 |
| `N/theme_center.rs:2036` | 存在直接构造标题字体的调用 |
| `N/theme_center.rs:5257` | 存在直接指定字号的绘制路径 |

当前 egui 已具备运行期安装字体所需的基础 API。

缺少的是：

- 主题字体资源描述。
- 本机字体授权和角色绑定。
- 切换时重新构建字体族。
- 加载失败后的恢复。
- 所有标题与字号组件统一接入角色系统。

审计范围内未发现已接入主题 manifest 的 `AGENT_SOUL_DISPLAY_FONT` 运行期加载链路。

---

### 2.5.3 图标与插画

`N/ui_kit.rs:877–905` 定义了当前可复用的 `IconKind` 枚举，包含 27 种图标。

`N/ui_kit.rs:969` 的 `paint_icon()` 是最合适的图标覆写入口。

当前仍由 Rust 原生向量绘制逻辑负责图标表现。

`native/agent-soul-desktop/Cargo.toml:13–19` 使用 egui 0.31.1，并启用 PNG、JPEG、WebP 图片解码。现有依赖声明尚未提供完整的主题 SVG 动态渲染管线。

插画方面已经存在优秀的可复用实现。

| 文件位置 | 能力 |
|---|---|
| `N/ui_assets.rs:449–481` | 纯色负空间填充、竖图构图、场景透明度 |
| `N/main.rs:5182–5188` | 特定主题竖图处理 |
| `N/main.rs:10228–10232` | 舞台背景竖图处理 |
| `N/main.rs:10403–10407` | 竖图背景绘制 |
| `W/shared/theme-engine.js:60–87` | Web 特定主题负空间颜色解析 |
| `W/shared/theme-engine.js:1473–1542` | 边缘取色与竖图适配 |

Wave 9 应将这些经验抽取为通用插画槽位协议，原来的特定主题继续作为适配器和回归样本。

---

## 2.6 双端热同步断点

| 文件位置 | 当前机制 |
|---|---|
| `W/shared/theme-engine.js:1833–1837` | 浏览器 storage 同步事件 |
| `W/shared/theme-engine.js:1902–1936` | 轮询远端状态，根据更新时间和覆写变化决定是否应用 |
| `W/shared/theme-engine.js:1989–2006` | 定时同步 |
| `W/shared/theme-engine.js:2045` | 默认 4 秒 |
| `W/shared/theme-engine.js:2075–2086` | 调用 `/api/themes/active` |
| `N/main.rs:991–992` | 保存最近同步时间 |
| `N/main.rs:4414–4438` | 根据 `updatedAt` 接收远端修改 |
| `N/main.rs:4930–4934` | 非预览状态下每 6 秒轮询 |
| `N/api.rs:5146–5185` | 目录读取与激活接口 |
| `N/api.rs:5342–5400` | 按任意字符串 ID 激活、打包和导入 |

当前同步是基于轮询的最终一致性。

主要断点有：

1. 相同 ID 的主题重新安装后，资源内容改变，ID 和 overrides 可能完全不变。
2. Web 和 Native 可能无法察觉相同 ID 下的新资源。
3. Native 将未知 ID 转换为内置枚举。
4. 本机字体授权不具备独立状态边界。
5. Web 与 Native 使用不同的缩放、动效映射规则。
6. 预览期间跳过远端更新后，缺少明确的版本冲突处理。

---

## 2.7 WCAG 与视觉审核现状

### 现有 Core 校验

`W/themes.mjs:275–330` 已检查六组对比度。

```text
text.primary   × canvas / card
text.secondary × canvas / card
accent.primary × canvas / card
```

采用未舍入数值进行 4.5 门槛判断，这是正确的实现基础。

但 `W/themes.mjs:1277–1299` 中，一般导入只有明确设置：

```json
{
  "requireWcagPass": true
}
```

才强制拒绝不合格主题。

商店和社区投稿已有更严格的调用路径。

- `W/theme-store-http.mjs:1045–1050`
- `W/github-collab-http.mjs:1767–1776`

Native 工坊的 `N/theme_center.rs:398–407` 当前只计算三个预览比值。

Web 的 `W/shared/theme-engine.js:222–239` 在没有服务器结果时，主要使用一组主文字与背景数据，并包含默认比值回退。

因此现有 Web、Native 和 Core 的 WCAG 徽章不能直接作为统一质量证明。

### 当前漏项

- `border.default` 的双背景对比度。
- 主按钮文字与按钮填充。
- 次按钮、危险按钮、禁用状态。
- 输入框文字与 placeholder。
- 下拉列表、浮层及选中项。
- 透明卡片与实际壁纸合成后的对比度。
- 真实字体度量和截断。
- 焦点指示器。
- 降低动效和 Zen 模式。
- 创作中心实时修改后的重新审核。

---

## 2.8 存量主题实际审计结果

`themes/registry.json:2–5` 声明：

- Registry schema 为 `agentsoul.theme-registry/v1`。
- Git 主题上限为 2,097,152 字节。
- 已注册 20 套主题。

本次使用仓库现有 `validateThemeManifest()`、`contrastRatio()` 和 `parseColor()` 进行只读计算。20 套主题的 canvas 和 card 在此次检测中均为不透明颜色。

结果如下。

| 指标 | 结果 |
|---|---:|
| 注册主题 | 20 |
| 现有基础 Schema 通过 | 20 |
| 现有六组 WCAG 通过 | 20 |
| 新边框双背景门禁通过 | 12 |
| 新边框双背景门禁失败 | **8** |

失败主题及其较低对比度如下，判断使用原始精度，表内展示三位小数。

| 主题 ID | 当前最低边框比值 | 目标 |
|---|---:|---:|
| `obsidian-prism` | 1.403 | 1.65 |
| `sunlit-conservatory` | 1.440 | 1.65 |
| `horizon-porcelain` | 1.458 | 1.65 |
| `spatial-astral-study` | 1.461 | 1.65 |
| `abyssal-biolume` | 1.550 | 1.65 |
| `gemini-starcat` | 1.566 | 1.65 |
| `p3r-glm` | 1.610 | 1.65 |
| `golden-dusk-study` | 1.610 | 1.65 |

例如：

- `themes/horizon-porcelain/manifest.json:29–30` 定义背景。
- `themes/horizon-porcelain/manifest.json:59` 定义默认边框。
- `themes/horizon-porcelain/manifest.json:72` 已使用 `liquid-glass`。
- `themes/p3r-reload/manifest.json:73–76` 已定义倒角材料。
- `themes/p3r-reload/manifest.json:106–118` 已存在两组具备哈希和大小的外链资产。

**迁移要求**

上述 8 套主题只需首先调整默认边框及相关状态颜色，保留原有色相和材料特征。所有 20 套主题仍需执行新增控件、响应式和双端渲染审核，当前计算结果不能代表完整 Wave 9 合规。

---

# 三、`.soultheme` v1.1 开放视觉协议

## 3.1 版本策略

建议采用独立的包版本和 manifest 版本。

| 类型 | 旧版 | 新版 |
|---|---|---|
| 主题清单 | `agentsoul.theme/v1` | `agentsoul.theme/v1.1` |
| 单文件主题包 | `agentsoul.soultheme/v1` | `agentsoul.soultheme/v1.1` |
| 注册表 | `agentsoul.theme-registry/v1` | 保持 v1，可选增加摘要字段 |
| 审核报告 | 无统一格式 | `agentsoul.theme-audit/v1` |
| 运行期快照 | 无统一格式 | `agentsoul.theme-snapshot/v1` |

采用明确的版本分支，避免旧客户端读取新字段后静默丢弃。

### 兼容矩阵

| 输入 | 新客户端处理 |
|---|---|
| 旧 `agentsoul.theme/v1` manifest | 校验、兼容转换、填充默认值 |
| 旧 `agentsoul.soultheme/v1` 有哈希包 | 使用旧算法验证，再迁移 |
| 旧无哈希 manifest 或导出文件 | 标记 legacy，完整重新审核，允许本机迁移 |
| 声明为标准包但缺失摘要 | 默认拒绝标准包导入，可通过明确的旧格式迁移流程处理 |
| v1.1 标准包 | 必须通过完整性和安全校验 |
| 未支持的主版本 | 返回 `UNSUPPORTED_THEME_SCHEMA` |
| 缺少所有创意扩展字段 | 使用现有原生默认表现 |

新客户端应提供“导出兼容 v1”功能，明确提示将省略哪些扩展，并重新生成旧格式摘要。

---

## 3.2 标准包结构

```ts
interface SoulThemePackageV11 {
  schema: "agentsoul.soultheme/v1.1"
  manifest: ThemeManifestV11
  assets: Record<string, string>
  sha256: string
  packagedAt?: string
}
```

`assets` 的键为包内相对资源路径，值为严格 Base64 Data URI。

建议结构：

```text
manifest
assets/
  backdrop.webp
  preview.webp
  icons/
    galaxy.svg
    sparkles.svg
  scenes/
    home.webp
    profile.webp
  fonts/
    display.woff2
  licenses/
    display.txt
```

`.soultheme` v1.1 继续采用 JSON 单文件容器，避免现有 import、package 接口立即切换为全新二进制格式。

大体积资源继续使用 `externalAssets`。

### 资产键规则

- 最长 160 个 ASCII 字符。
- 最多四级目录。
- 使用 `/` 作为协议分隔符。
- 每段只允许安全字母、数字、点、下划线和短横线。
- 禁止空段、父目录、绝对路径、卷标、网络共享路径。
- 禁止设备保留名、尾点、尾空格。
- 拒绝大小写折叠后冲突的键。
- 禁止重复 JSON 键。
- 禁止未引用资产和缺失引用。
- 所有落盘操作使用受控目录与资源索引。
- 所有资源均为声明式数据，无法指定运行命令。

---

## 3.3 Manifest 精确结构

```ts
interface ThemeManifestV11 {
  schema: "agentsoul.theme/v1.1"

  id: string
  name: string
  shortLabel?: string
  subtitle?: string
  description?: string
  author?: string
  license: string
  version: string
  colorScheme: "dark" | "light"
  tags?: string[]
  aliases?: string[]

  tokens: ThemeTokens
  surface?: ThemeSurface
  backdrop?: ThemeBackdrop
  motion?: ThemeMotion

  preview?: AssetRef
  companion?: ThemeCompanion
  externalAssets?: Record<string, ExternalAsset>

  typography?: ThemeTypography
  iconOverrides?: Record<IconKind, SvgRef>
  sceneSlots?: ThemeSceneSlots
}
```

`stageIllustrations` 作为 `sceneSlots` 的兼容输入别名。

规范化输出统一使用 `sceneSlots`。若同时提供两个字段且内容不一致，返回明确错误。

### 身份字段

| 字段 | 规则 |
|---|---|
| `id` | `^[a-z0-9][a-z0-9_-]{0,63}$`，禁止保留键和内置冲突 |
| `name` | 1–80 个 Unicode 字符 |
| `shortLabel` | 最多 16 个字符，推荐 2–8 个 |
| `subtitle` | 最多 120 个字符 |
| `description` | 最多 400 个字符 |
| `author` | 可选公开署名，最多 64 个字符，不从本机账户自动填充 |
| `license` | SPDX 标识或明确的本机私有许可标识 |
| `version` | 规范化语义版本 |
| `colorScheme` | `light` 或 `dark` |
| `tags` | 最多 16 个，每个不超过 24 个字符 |
| `aliases` | 最多 20 个，不得覆盖已有官方 ID 或受保护别名 |

内置 ID 与别名保留表应从当前仓库目录、旧内置目录和客户端内置枚举共同生成。

---

## 3.4 Semantic Tokens

保留现有六组语义令牌。

```ts
interface ThemeTokens {
  surface: {
    canvas: Color
    card: Color
    void?: Color
    elevated?: Color
    input?: Color
    code?: Color
    glass?: Color
    glassStrong?: Color
  }

  text: {
    primary: Color
    secondary: Color
    muted?: Color
    code?: Color
  }

  accent: {
    primary: Color
    secondary?: Color
    highlight?: Color
    warm?: Color
    gradient?: SafeGradient
    glow?: Color
  }

  semantic?: {
    ok?: Color
    warn?: Color
    err?: Color
    info?: Color
  }

  border?: {
    default?: Color
    subtle?: Color
    glow?: Color
    specular?: Color
  }

  decor?: Record<string, SafeDecorValue>

  controls?: ThemeControlTokens
}
```

新增可选 `controls` 解决主题控件可读性问题。

```ts
interface ThemeControlTokens {
  buttonPrimary?: ControlColors
  buttonSecondary?: ControlColors
  buttonDanger?: ControlColors
  input?: ControlColors
  dropdown?: ControlColors
  dropdownSelected?: ControlColors
  focusRing?: Color
}

interface ControlColors {
  foreground: Color
  background: Color
  border?: Color
  placeholder?: Color
  hoverBackground?: Color
  pressedBackground?: Color
  disabledForeground?: Color
  disabledBackground?: Color
}
```

未显式指定时由统一解析器生成。

例如主按钮前景从深色与浅色候选中选择实际对比度较高者，再执行门禁。

### 表达能力边界

颜色、渐变、尺寸和材料均通过类型化参数表达。

- 颜色支持规范化 HEX、RGB、RGBA。
- 渐变解析为有限数量的颜色节点。
- 禁止任意 CSS 规则、选择器、远程资源表达式和动态代码。
- `decor` 保留现有键数量上限，并为已支持属性建立类型表。
- 不将未验证的 manifest 字符串直接拼接进样式表。

---

## 3.5 Geometry & Material

完整保留已有七种材料。

```ts
type SurfaceStyle =
  | "glass"
  | "liquid-glass"
  | "paper"
  | "chamfer"
  | "bookmark"
  | "double-rim"
  | "solid"
```

| 字段 | 范围 | 默认值 |
|---|---:|---:|
| `radiusPx` | 0–36 | 14 |
| `glassBlurPx` | 0–48 | 深色 18，浅色 6 |
| `borderWidthPx` | 0.5–4 | 1 |
| `chamferPx` | 0–24 | 0 |
| `chamferCorners` | 四个 0–24 数值 | `[0,0,0,0]` |
| `doubleRimInsetPx` | 0–12 | 0 |
| `noiseAmount` | 0–0.2 | 0.03 |
| `floatingIsland` | boolean | false |

四角顺序固定为：

```text
左上 → 右上 → 右下 → 左下
```

### 几何动态约束

给定组件宽高 `W`、`H`，实际绘制时：

```text
radius ≤ min(W, H) / 2

topLeft + topRight ≤ W
bottomLeft + bottomRight ≤ W

topLeft + bottomLeft ≤ H
topRight + bottomRight ≤ H

2 × (rimInset + borderWidth) < min(W, H)
```

同时要求：

- 装饰层不得改变按钮命中区域。
- 圆角和倒角不得裁切文字及焦点环。
- 浮岛不得侵占系统窗口操作区。
- 模糊和噪声必须允许低功耗模式关闭。
- `solid` 必须提供完全不透明的基础绘制方案。
- 玻璃材料在缺少 GPU 模糊能力时使用预定义的高不透明度回退。

新版 manifest 超出合法区间直接报告错误。旧版迁移可保留钳制行为，同时输出迁移警告。

---

## 3.6 Backdrop、Motion 与外置资源

```ts
interface ThemeBackdrop {
  mode: "image" | "ambient" | "minimal" | "none"
  image?: AssetRef
  fallbackAsset?: BuiltinAssetRef
  opacity?: number
  scrim?: SafeGradient
  ambient?: SafeGradient
}

interface ThemeMotion {
  defaultMode: "full" | "reduced" | "off"
  sheen?: boolean
  aurora?: boolean
}
```

旧模式映射：

| Web 遗留值 | 标准值 |
|---|---|
| `rich` | `full` |
| `normal` | `full` |
| `reduced` | `reduced` |
| `zen` | `off`，并启用独立 Zen 偏好 |

动效最终优先级：

```text
系统减少动态效果
    → 用户无障碍偏好
    → Zen / 低功耗模式
    → 用户主题覆写
    → manifest 默认值
```

高优先级限制不能被主题重新开启。

### 外置资源

```ts
interface ExternalAsset {
  filename: string
  url: string
  sha256: string
  sizeBytes: number
  description?: string
  license?: string
  kind?: "wallpaper" | "illustration" | "archive" | "microrig"
}
```

规则：

- 最多 12 个外置资源条目。
- 单资源下载上限 `300 × 1024 × 1024` 字节。
- `sizeBytes` 必须为正整数，且符合下载上限。
- `sha256` 必须为 64 位十六进制。
- 采用现有 HTTPS 来源许可策略。
- 所有外链资源由 Core 下载和验证。
- 禁止主题直接启动远端资源下载。
- 安装前提供资源大小、来源和许可说明。
- 校验成功后才可进入正式资源目录。
- ZIP 保留现有 512 MiB 解压上限，额外限制文件数量和资源类型。
- 外链 ZIP 中的非视觉工程内容不得被主题运行期执行或自动加载。
- 不允许通过外链绕过字体再分发许可审核。

现有外置包需要依据用途区分“可渲染资产”和“仅供用户下载的扩展资料”。

---

# 四、Creative Extension Slots

## 4.1 Typography 字体协议

这是解除社区主题二进制依赖的首要扩展。

### 4.1.1 字段定义

```ts
type FontRole = "display" | "body" | "mono"

interface ThemeTypography {
  displayFont?: string
  bodyFont?: string
  monoFont?: string

  scale?: number

  localFontHints?: LocalFontHint[]
  embeddedFonts?: EmbeddedFont[]
}

interface LocalFontHint {
  role: FontRole
  envVar?: string
  fallbackStack: string[]
  licenseNotice: string
  commercialAllowed?: boolean
}

interface EmbeddedFont {
  id: string
  role: FontRole
  source: AssetRef
  format: "ttf" | "otf" | "woff2"
  weight?: number
  style?: "normal" | "italic"
  sha256: string
  license: string
  licenseFile: AssetRef
  licenseNotice: string
  commercialAllowed: boolean
  redistributionAllowed: boolean
}
```

`displayFont`、`bodyFont`、`monoFont` 表示逻辑字体 ID 或安全字体族名称，禁止直接填写文件路径。

`scale` 延续现有编辑器数据的兼容能力。运行期用户显式设置的 `fontScale` 优先于 manifest 默认值，避免重复相乘。

### 4.1.2 本机用户字体示例

以下为可直接进入主题配置的字段片段。

```json
{
  "typography": {
    "displayFont": "local-display",
    "bodyFont": "system-ui",
    "monoFont": "monospace",
    "localFontHints": [
      {
        "role": "display",
        "envVar": "AGENT_SOUL_DISPLAY_FONT",
        "fallbackStack": [
          "Serif",
          "system-ui"
        ],
        "licenseNotice": "由使用者自行取得字体并确认使用授权，主题包不包含字体文件。",
        "commercialAllowed": false
      }
    ]
  }
}
```

该片段可以随主题公开分发，因为它只描述用户自行配置字体的方式。

任何实际受限字体文件均不得进入仓库或公开主题包。

### 4.1.3 本机字体授权模型

建议由宿主定义固定环境变量白名单。

| 字体角色 | 允许的环境变量 |
|---|---|
| display | `AGENT_SOUL_DISPLAY_FONT` |
| body | `AGENT_SOUL_BODY_FONT` |
| mono | `AGENT_SOUL_MONO_FONT` |

限制：

1. Manifest 只能声明预定义变量名称。
2. 不允许读取任意环境变量。
3. 不把变量值返回给主题、Web 页面或审核报告。
4. 本机文件选择通过宿主可信文件选择器完成。
5. 在设备私有配置中保存授权引用。
6. 主题只能请求使用已授权的字体角色。
7. 禁止主题直接提交本机路径。
8. 主题导出、日志、遥测和 PR 均不得包含本机授权引用。
9. 用户可以随时撤销字体授权。

推荐设备私有状态：

```ts
interface LocalFontBinding {
  role: FontRole
  bindingId: string
  source: "picker" | "approved-env"
  enabled: boolean
}
```

真正的文件定位信息由本机宿主管理，永远不进入 `ThemeManifest`。

---

## 4.2 字体版权隔离

### 强制许可矩阵

| 字体来源 | 本机使用 | 私有导入 | 普通导出 | 社区 PR |
|---|---:|---:|---:|---:|
| 系统已有字体 | 允许 | 允许 | 仅字体名称 | 允许名称 |
| 用户自有非商用字体 | 按其授权 | 允许本机绑定 | 只保留提示 | 禁止包含字体文件 |
| 未知许可字体 | 用户自行确认本机权利 | 限本机 | 禁止包含文件 | 阻断 |
| 已确认允许再分发的开放字体 | 允许 | 允许 | 允许 | 审核通过后允许 |
| 只允许商用但禁止再分发 | 按其授权 | 限本机 | 禁止包含文件 | 阻断 |
| 仅声明本机字体提示 | 允许 | 允许 | 允许 | 允许 |

社区允许内嵌字体至少需要：

- 明确许可标识。
- 完整许可文件。
- 字体来源说明。
- 文件 SHA-256。
- 许可允许再分发。
- 许可符合项目的商业使用要求。
- 审核确认许可声明与实际字体一致。

`commercialAllowed: true` 仅是声明，无法独立构成授权证明。

建议首期使用经过项目确认的字体许可允许列表，例如符合相应条款的 OFL-1.1、Apache-2.0 字体，并保留人工许可审核。

**社区 PR 检查必须扫描提交资源集中的实际文件类型。** 即使文件没有使用字体扩展名，也必须依据内容类型进入相应的许可审核。

不得自动将用户字体转换、裁剪或重新打包后上传。

---

## 4.3 字体内容校验

| 格式 | 文件头 | 后续校验 |
|---|---|---|
| TTF | `00 01 00 00` | 完整字体目录与字形解析 |
| OTF | `OTTO` | OpenType 表及字形解析 |
| WOFF2 | `wOF2` | 有界解压、转换及字体解析 |

建议首期限制：

| 项目 | 上限 |
|---|---:|
| 内嵌字体数量 | 6 |
| 本机字体文件 | 32 MiB / 文件 |
| 解压后字体 | 48 MiB / 文件 |
| 内嵌资产合计 | 12 MiB |
| 字体角色 | 3 |
| 回退栈 | 每角色最多 8 项 |
| 字体名称 | 64 字符 |
| 许可声明 | 500 字符 |

文件头检查之后必须执行资源结构解析，限制解析时间与内存。

默认拒绝本期未支持的字体集合和复杂嵌套格式。对于 WOFF2，建议使用受维护的解码器转换为经过验证的 SFNT 字节，再交给 egui。

### 回退顺序

```text
用户明确授权的本机字体
    ↓
通过校验的内嵌字体
    ↓
可用的 manifest 字体族
    ↓
系统字体
    ↓
现有 CJK 与 egui 默认字体
```

必须保证中文、英文、数字、标点和常见特殊符号具备回退能力。

---

## 4.4 图标协议 `iconOverrides`

### 标准结构

```json
{
  "iconOverrides": {
    "Galaxy": "assets/icons/galaxy.svg",
    "Sparkles": "assets/icons/sparkles.svg",
    "RefreshSync": "assets/icons/refresh.svg",
    "MoonGlass": "assets/icons/moon-glass.svg"
  }
}
```

允许：

```ts
type SvgRef =
  | RelativeSvgAsset
  | Base64SvgDataUri
```

Data URI 在导入与打包过程中统一解析、审核并归入同一个资产图。

### Figure API

以 `N/ui_kit.rs:877–905` 的 27 个 `IconKind` 为 v1.1 初始标准集合。

```text
BrandOrb        Galaxy         Butterfly
VitalPulse      SearchEcho     InkLedger
PluginCube      DualCoreShield FederationMesh
RefreshSync     Sparkles       Check
Warn            Error          Play
Close           ChevronRight   Lock
Layers          Whale          ArkShield
EyeDejaVu       CommitteeGroup MoonGlass
CeladonLeaf     VoiceWave      FloatingPet
```

通过共享协议表生成或检查 Web 与 Rust 的映射，防止手工维护产生偏差。

### SVG 安全子集

建议定义明确的静态向量图形子集。

允许元素：

```text
svg
g
path
rect
circle
ellipse
line
polyline
polygon
```

第一阶段允许基本填充、描边、透明度、变换以及受限制的 `currentColor`。

以下内容一律拒绝：

- `script`
- 任意事件处理属性
- `foreignObject`
- `image`
- 外部资源引用
- `href`、`xlink:href`
- 内嵌样式表与任意 CSS
- 动画元素
- 文档类型定义与外部实体
- 远程字体和嵌套媒体
- 未列入协议的元素与属性

建议资源预算：

| 项目 | 上限 |
|---|---:|
| 单 SVG | 64 KiB |
| 图标总量 | 1 MiB |
| 图形节点 | 256 |
| 节点深度 | 16 |
| 路径命令 | 4096 |
| viewBox 宽高 | 1–4096 |
| 标准输出边长 | 16–256 物理像素 |

SVG 必须经 XML 解析器解析为允许的图形树，再生成受控绘制数据。

不得使用正则替换作为完整净化方案。

### 图标表现约束

- 可自定义图形。
- 图标占位和交互区域由宿主控制。
- 警告、错误和锁定等关键状态保留宿主语义颜色及辅助文字。
- 禁止图标覆盖按钮之外的区域。
- 加载失败立即回退原生 `paint_icon()`。

---

## 4.5 多槽位插画协议 `sceneSlots`

建议统一提供以下槽位。

| 槽位 | 用途 |
|---|---|
| `home` | 首页主舞台、欢迎插画 |
| `profile` | 个人资料、档案页面 |
| `themePreview` | 主题中心预览和展示卡片 |
| `avatarBackdrop` | 角色后方装饰层 |
| `avatarFrame` | 角色外围框饰 |
| `zen` | Zen 模式专属背景 |

```ts
interface SceneIllustration {
  asset: AssetRef

  fit?: "contain" | "cover" | "safe-cover"

  focalPoint?: {
    x: number
    y: number
  }

  protectedRect?: {
    x: number
    y: number
    width: number
    height: number
  }

  anchor?: {
    x: number
    y: number
  }

  fill?: {
    mode: "solid" | "edge-median"
    color?: Color
  }

  opacity?: number
  maxHeightRatio?: number
  layer?: "background" | "behind-avatar" | "frame"
  decorative?: boolean
  alt?: string
}
```

所有归一化坐标均使用 `[0,1]`。

`protectedRect` 必须完整位于原始图像范围内。

### 竖图安全示例

```json
{
  "sceneSlots": {
    "home": {
      "asset": "assets/scenes/home.webp",
      "fit": "safe-cover",
      "focalPoint": {
        "x": 0.5,
        "y": 0.24
      },
      "protectedRect": {
        "x": 0.28,
        "y": 0.03,
        "width": 0.44,
        "height": 0.44
      },
      "anchor": {
        "x": 0.72,
        "y": 0.5
      },
      "fill": {
        "mode": "solid",
        "color": "#123B65"
      },
      "opacity": 0.9,
      "layer": "background",
      "decorative": true
    }
  }
}
```

### 构图算法

设原始图片尺寸为 `Iw × Ih`，目标区域为 `Vw × Vh`。

```text
containScale = min(Vw / Iw, Vh / Ih)

coverScale = max(Vw / Iw, Vh / Ih)
```

对于 `safe-cover`：

1. 按 `coverScale` 计算候选绘制矩形。
2. 根据 `anchor` 和 `focalPoint` 计算平移。
3. 检查受保护矩形是否完整可见。
4. 在允许的平移范围内尝试修正。
5. 若无法同时保证保护框和覆盖范围，回退 `contain`。
6. 使用纯色填满剩余负空间。
7. 将插画绘制限制在宿主提供的裁剪区域内。

```text
┌─────────────────────────────────────────────┐
│                                             │
│     纯色负空间            ┌──────────┐        │
│                          │  焦点框  │        │
│     标题与内容区域         │          │        │
│                          │  竖版插画 │        │
│                          │          │        │
│                          └──────────┘        │
└─────────────────────────────────────────────┘
```

默认策略：

- 竖图进入宽屏时优先保证完整构图。
- 尽量保留头部和关键主体。
- 禁止非等比拉伸。
- 不用放大模糊复制图作为默认负空间。
- 无可用填充色时采用稳定的边缘中位色，最终回退 `surface.canvas`。
- 非装饰性插图必须提供替代文本。
- 装饰层不参与命中测试。

---

# 五、统一资源完整性管线

## 5.1 v1.1 规范化摘要

建议采用 RFC 8785 JSON Canonicalization Scheme。

```text
payload = {
  manifest: normalizedManifest,
  assets: canonicalAssets
}

canonicalBytes = UTF8(JCS(payload))

sha256 = lowerHex(SHA256(canonicalBytes))
```

规范化规则：

- 哈希覆盖完整 manifest。
- 涵盖所有内联资产及其资源键。
- 外链资源的 URL、大小、许可和预期摘要作为 manifest 内容受到覆盖。
- 实际外链文件下载后单独验证其摘要。
- `packagedAt` 和顶层 `sha256` 不参与自身摘要。
- 禁止重复 JSON 键。
- 禁止非有限数值。
- Base64 采用固定编码形式。
- v1.1 导入先验证包内原始规范化内容，再执行兼容转换和资源处理。
- 规范化引擎不得在验证前静默删除未知字段。

对于旧 v1 包继续使用现有序列化算法验证。

### 完整性与可信来源

SHA-256 可以确认文件是否与声明内容一致。发布者可信度由注册表、审核流程、受信来源及未来可选的数字签名提供。

两者在 UI 中分别展示。

---

## 5.2 资产图

新增统一的 `ThemeAssetGraph`。

```ts
interface ThemeAssetNode {
  key: string

  kind:
    | "image"
    | "svg"
    | "font"
    | "license"
    | "external"

  mime: string
  sha256: string
  sizeBytes: number

  referencedBy: string[]
  distribution: "public" | "local-only"
}
```

所有阶段使用同一套图：

```text
Manifest
   ├── backdrop.image
   ├── preview
   ├── typography.embeddedFonts[]
   ├── iconOverrides.*
   ├── sceneSlots.*
   └── externalAssets.*
```

这样可以彻底避免当前只处理 `backdrop` 和 `preview` 的硬编码循环。

---

## 5.3 资源预算

以下为建议的 v1.1 初始预算，既保留已有上限，也增加解码后的资源限制。

| 项目 | 上限 |
|---|---:|
| Manifest | 256 KiB |
| JSON 请求体 | 20 MiB |
| 内联资产总量 | 12 MiB |
| 社区 Git 主题目录 | 2 MiB |
| 单外置资源下载 | 300 MiB |
| ZIP 解压总量 | 512 MiB |
| 单张图片解码像素 | 32 MP |
| 单图最大边长 | 8192 px |
| 单 SVG | 64 KiB |
| 内嵌字体 | 6 个 |
| 插画槽位 | 首期 6 个 |

社区 Git 大小按实际提交的 manifest、图片、字体和许可文件合计计算。

限制需要分别对请求体、压缩数据、解压数据、解码内存和 GPU 资源生效。

---

## 5.4 事务化安装

```text
RECEIVED
   ↓
ENVELOPE_VERIFIED
   ↓
SCHEMA_VALIDATED
   ↓
ASSETS_VALIDATED
   ↓
AUDITED
   ↓
STAGED
   ↓
COMMITTED
   ↓
ACTIVATED
```

建议使用内容版本目录。

```text
themes/
  <theme-id>/
    versions/
      <digest>/
        manifest.json
        assets/
        audit.json
    current.json
```

安装要求：

- 所有验证在暂存区域完成。
- 校验失败不修改现有活跃版本。
- 新资源写入完成后原子更新版本指针。
- 保留上一个可用版本供回滚。
- 同一 ID 更新必须校验当前 revision。
- 本机字体授权回退到独立私有配置。
- 错误报告仅返回逻辑资源键及错误码。

旧的平铺目录继续由兼容读取器支持，后续重新安装时再迁移。

---

# 六、三红线自动审核引擎

## 6.1 文件布局

建议新增：

```text
src/web/theme-audit.mjs
src/web/theme-protocol.mjs
src/web/theme-assets.mjs

src/web/shared/theme-audit-core.js
src/web/shared/theme-contract.js
```

职责：

| 文件 | 职责 |
|---|---|
| `theme-protocol.mjs` | Schema、迁移、规范化、JCS 摘要 |
| `theme-assets.mjs` | 资源图、图片字体检查、SVG、安全资源读取 |
| `theme-audit.mjs` | Core 与 CI 的统一审核入口 |
| `shared/theme-audit-core.js` | 可在浏览器和 Node 共享的纯计算规则 |
| `shared/theme-contract.js` | 字段定义、枚举、默认值及规则版本 |

核心原则是所有权威准入结论都由同一套规则产生。

Web Studio 本地即时计算用于反馈，Core 在安装、打包和投稿前重新审核。

Native 可通过 Core 获取审核结果，在离线状态下使用相同协议测试向量执行必要的本机检查。

---

## 6.2 审核 API

```ts
interface ThemeAuditInput {
  manifest: unknown
  assets?: ThemeAssetGraph

  profile:
    | "draft"
    | "local"
    | "package"
    | "community"
    | "flagship"

  renderEvidence?: RenderEvidence[]
}

async function auditTheme(
  input: ThemeAuditInput
): Promise<ThemeAuditReport>
```

建议采用五个审核配置。

| Profile | 用途 |
|---|---|
| `draft` | 可编辑草稿，允许未完成字段，无权正式安装 |
| `local` | 本机安装和激活 |
| `package` | 可分发主题包导出 |
| `community` | 社区 PR、商店准入 |
| `flagship` | 官方旗舰主题的额外质量建议 |

所有 profile 的资源安全检查均为强制要求。仅字体授权策略、公开分发要求及可接受的审核证据存在差异。

---

## 6.3 机器可读报告

```json
{
  "schema": "agentsoul.theme-audit/v1",
  "rulesetVersion": "1.1.0",
  "themeId": "sample-theme",
  "profile": "community",
  "status": "fail",
  "summary": {
    "blockers": 1,
    "warnings": 1,
    "pending": 0
  },
  "redlines": {
    "readability": "fail",
    "security": "pass",
    "responsive": "pass"
  },
  "findings": [
    {
      "code": "R1_BORDER_CONTRAST",
      "severity": "blocker",
      "path": "/tokens/border/default",
      "actual": 1.46,
      "expected": 1.65,
      "context": {
        "background": "surface.canvas"
      },
      "message": "默认边框与画布的对比度不足。"
    },
    {
      "code": "R1_FLAGSHIP_RECOMMENDATION",
      "severity": "warning",
      "path": "/tokens/text/secondary",
      "actual": 6.04,
      "expected": 7,
      "message": "建议提高次级文字对比度。"
    }
  ]
}
```

正式报告还应包含：

- `manifestDigest`
- `assetGraphDigest`
- `rulesetVersion`
- `rendererVersions`
- `testedScenarios`
- `evidenceDigest`
- `generatedAt`

报告不得记录本机字体路径、用户名、环境变量值或私有字体字节。

状态至少包含：

```text
pass
fail
pending
```

没有执行的渲染检查必须显示 `pending`。

---

## 6.4 红线一：可读性

### 强制规则

| 规则 ID | 检查对象 | 门槛 | 级别 |
|---|---|---:|---|
| R1-001 | primary × canvas/card | ≥4.5 | 阻断 |
| R1-002 | secondary × canvas/card | ≥4.5 | 阻断 |
| R1-003 | accent × canvas/card | ≥4.5 | 阻断 |
| R1-004 | border.default × canvas/card | ≥1.65 | 阻断 |
| R1-005 | 主按钮文字 × 主按钮底色 | ≥4.5 | 阻断 |
| R1-006 | 输入框正文 × 输入底色 | ≥4.5 | 阻断 |
| R1-007 | placeholder × 输入底色 | ≥4.5 | 阻断 |
| R1-008 | 下拉项文字 × 浮层底色 | ≥4.5 | 阻断 |
| R1-009 | 选中项文字 × 选中底色 | ≥4.5 | 阻断 |
| R1-010 | 关键焦点和必要控件边界 | ≥3.0 | 阻断 |
| R1-011 | 旗舰主题正文与强调色 | ≥7.0 | 建议 |
| R1-012 | 禁用状态的可辨识性 | ≥3.0 | 项目建议 |

其中 1.65 为项目普通装饰边框的视觉门槛。承担必要识别功能的控件边界仍执行更严格的 3.0 门槛。

### 透明背景校验

现有 `W/themes.mjs:258–268` 和 `304–305` 已具备基础透明度合成逻辑。

Wave 9 应进一步按照真实图层计算。

```text
canvas
  → wallpaper
  → backdrop scrim
  → glass/card fill
  → control background
  → foreground
```

对玻璃、渐变和插画主题：

- 检查设计中的实际文字区域。
- 采集背景亮暗极值与代表性位置。
- 覆盖 hover、pressed、focused、selected 状态。
- 对存在动画的背景检查代表性关键帧。
- 无法证明可读性的动态区域使用稳定的阅读遮罩回退。
- 不得以平均对比度掩盖局部低对比区域。

建议实现自动修复建议功能，但由作者显式接受后再修改设计。

---

## 6.5 红线二：安全、版权与隐私

| 规则 ID | 规则 | 级别 |
|---|---|---|
| R2-001 | 标准包必须具有合法 SHA-256 | 阻断 |
| R2-002 | 规范化摘要必须匹配 | 阻断 |
| R2-003 | 资源引用必须闭合 | 阻断 |
| R2-004 | MIME、扩展名、内容类型一致 | 阻断 |
| R2-005 | SVG 必须通过安全子集解析 | 阻断 |
| R2-006 | 禁止宿主绝对路径和私有标识 | 阻断 |
| R2-007 | 禁止覆盖内置主题及保留别名 | 阻断 |
| R2-008 | 外链资源必须有合法 SHA-256 | 阻断 |
| R2-009 | 外链与解压资源必须符合预算 | 阻断 |
| R2-010 | 禁止未经授权分发的字体 | 公开分发阻断 |
| R2-011 | 禁止缺少许可证明的内嵌字体 | 公开分发阻断 |
| R2-012 | 社区提交目录不得超过 2 MiB | 社区阻断 |
| R2-013 | 禁止危险对象键和重复 JSON 键 | 阻断 |
| R2-014 | 禁止未经支持的执行性资源 | 阻断 |
| R2-015 | 本机字体缺失，可使用系统回退 | 建议 |

### 统一执行点

审核必须覆盖：

```text
POST /api/themes/import
POST /api/themes/package
GET  /api/themes/export/:id
POST /api/themes/store/install
POST /api/themes/store/external-asset
POST /api/themes/prepare-pr
POST /api/github/theme-pr
CI 主题审核命令
```

在正式安装或启用新资源前必须完成相应的重新验证。

---

## 6.6 红线三：响应式与视觉稳定性

现有 Rust 测试可作为基础。

- `N/main.rs:11825–11850` 已有顶栏槽位几何计算。
- `N/main.rs:11873–11897` 已有根据实测宽度选择密度的算法。
- `N/main.rs:14105–14123` 已测试四种窗口宽度、两种字体倍率和九种主题。
- `N/main.rs:14209–14275` 已覆盖顶栏重叠和导航裁切。

Wave 9 应将其扩展为正式的跨端矩阵。

### 四档顶栏

| 密度 | 行为 |
|---|---|
| Wide | 完整标题、完整导航标签、完整状态信息 |
| Medium | 减少装饰和辅助文案，保留主要标签 |
| Compact | 缩短标签，压缩间距，优先核心操作 |
| UltraCompact | 图标导航、辅助提示、次要功能进入溢出菜单 |

密度选择保留当前基于实际宽度测量的思想。

```text
测量字体与组件
    → 尝试 Wide
    → 尝试 Medium
    → 尝试 Compact
    → 尝试 UltraCompact
    → 必要时进入溢出布局
```

主题不允许自行隐藏关键功能来通过测试。

### CI 主矩阵

| 维度 | 测试值 |
|---|---|
| 窗口宽度 | 1024、1280、1366、1440、1920、2560 |
| 高度 | 600、720、768、900、1080、1440 的代表组合 |
| 字体倍率 | 0.85、1.00、1.15、1.25、1.35 |
| 密度 | Wide、Medium、Compact、UltraCompact |
| 模式 | 默认、Reduced Motion、Zen |
| 显示缩放 | 100%、125%、150%、200% |
| 客户端 | Web、Native |
| 字体 | 自定义字体、资源缺失回退、系统默认字体 |
| 文案 | 常规中文、长中文、英文长标签、数字与混排 |

建议分层执行，控制 CI 成本。

1. 每次编辑执行纯计算和当前预览尺寸检查。
2. 每次 PR 执行四档密度、端点倍率及主要组件矩阵。
3. 发行前执行完整组合、截图及双端回归。

还应对 `0.85–1.35` 每 0.01 倍率执行轻量几何计算，并检测密度切换临界点。

### 几何阻断规则

| 编号 | 要求 |
|---|---|
| R3-001 | 顶栏左、中、右三个区域不存在交叠 |
| R3-002 | 核心导航没有超出允许边界 |
| R3-003 | 关键按钮文字没有非预期裁切 |
| R3-004 | 标题与正文基线稳定 |
| R3-005 | 输入框实际内容和光标可见 |
| R3-006 | 下拉菜单、弹窗与浮层未越出视口 |
| R3-007 | 受保护插画区域完整可见 |
| R3-008 | Zen 模式不出现被关闭的动画和装饰 |
| R3-009 | Reduced Motion 下不产生持续非必要动画 |
| R3-010 | 缺失创意扩展时，原生回退仍可操作 |
| R3-011 | Web 与 Native 解析后的语义令牌一致 |
| R3-012 | 字体倍率只应用一次，控件测量使用实际字体 |

辅助建议：

- 常规主要操作区建议达到 32 个逻辑像素以上。
- 交互目标不低于项目统一的必要命中区域。
- 允许明确设计的省略号，必须提供完整内容提示。
- 关键功能不能因缩放而失去入口。

### 渲染证据

静态 JSON 无法完全证明实际界面不会重叠。

必须组合三类证据：

```text
Schema / Token 静态审核
        +
Web DOM 几何与实际样式
        +
Native egui 实际布局与字体度量
```

Web 推荐使用 Playwright 确定性截图和 DOM 测量。

Native 使用现有 egui 测试上下文记录 `Rect`、文本 galley、组件命中区和裁剪区域，再增加固定渲染环境的截图基线。

不要求不同渲染器之间逐像素完全一致。可验收的跨端一致性包括：

- 相同主题身份和版本。
- 相同语义令牌。
- 相同材料选择。
- 相同插画构图。
- 相同字体角色及缩放规则。
- 无重大布局偏差。
- 各自渲染器的视觉基线稳定。

---

# 七、Rust Native 无重编译渲染架构

## 7.1 新增 RuntimeTheme

建议新增：

```text
native/agent-soul-desktop/src/theme_runtime.rs
```

核心结构：

```rust
pub struct RuntimeTheme {
    pub key: ThemeKey,
    pub digest: String,
    pub revision: u64,

    pub base_theme: ThemeId,
    pub palette: ThemePalette,
    pub surface: RuntimeSurface,
    pub typography: RuntimeTypography,
    pub icons: RuntimeIconMap,
    pub scenes: RuntimeSceneMap,
    pub motion: MotionMode,
}
```

```rust
pub struct ThemeRuntime {
    pub committed: Arc<RuntimeTheme>,
    pub preview: Option<Arc<RuntimeTheme>>,
    pub pending_revision: Option<u64>,
    pub resources: ThemeResourceCache,
}
```

`base_theme` 继续提供旧代码需要的默认组件、装饰和系统回退。

`key` 和 `digest` 决定当前实际主题身份。

### 统一激活入口

```rust
fn apply_runtime_theme(
    ctx: &egui::Context,
    runtime: &mut ThemeRuntime,
    snapshot: PreparedThemeSnapshot,
) -> Result<(), ThemeApplyError>
```

调用者：

- 启动读取。
- 内置主题选择。
- 社区主题选择。
- Web 远端激活。
- 本机导入。
- 临时预览。
- 预览取消。
- 低功耗模式恢复。

当前 `N/main.rs:1942–1961` 的明暗映射逻辑改为运行期解析失败时的最终回退方案。

### 持久化兼容

在桌面偏好增加：

```json
{
  "activeThemeId": "sample-theme",
  "themeRevision": 12,
  "themeDigest": "sha256-digest",
  "fallbackThemeId": "abyssal-biolume"
}
```

示例中的 digest 为说明性占位值，正式数据必须为 64 位十六进制。

保留旧枚举字段的读取能力，以便升级恢复。

---

## 7.2 动态字体加载

### 初始化流程

```text
读取 ThemeSnapshot
    ↓
解析 typography
    ↓
解析用户本机授权
    ↓
后台加载与校验字体
    ↓
生成 FontDefinitions
    ↓
egui UI 线程 set_fonts()
    ↓
下一帧重新测量与绘制
```

伪代码：

```rust
fn install_runtime_fonts(
    ctx: &egui::Context,
    prepared: PreparedFonts,
) {
    let mut defs = prepared.base_fonts;

    for face in prepared.faces {
        defs.font_data.insert(
            face.key.clone(),
            Arc::new(egui::FontData::from_owned(face.bytes)),
        );

        defs.families
            .entry(face.family)
            .or_default()
            .insert(0, face.key);
    }

    ctx.set_fonts(defs);
    ctx.request_repaint();
}
```

实施重点：

- 每次从可靠的基础字体定义构建。
- 保留已安装的 CJK 和系统字体回退。
- 增加独立的 `Display` 命名字体族。
- 统一 Body、Display、Mono 的角色映射。
- 字体文件读取、校验、转换放在工作线程。
- UI 线程仅执行已准备好的字体提交。
- 标题、按钮、输入组件使用同一套字体角色和实际度量。
- 主题切换失败时恢复上一套字体。
- 缩放变化只更新字号和布局，避免重复读取字体文件。

### 字号计算

统一为：

```text
effectiveScale =
  user fontScale
  ?? theme typography.scale
  ?? 1.0

effectiveScale = clamp(effectiveScale, 0.85, 1.35)

renderedSize = baseRoleSize × effectiveScale
```

现有 `N/theme.rs:98` 的 42.0 上限需要重新评估。

对于较大的 Display 字号，固定上限可能导致 1.35 倍率无法完全体现。建议改为按角色定义上下限，并让布局按照最终字号重新测量。

---

## 7.3 动态 SVG 图标缓存

推荐新增独立的资源层，使用受维护的静态 SVG 解析与栅格化组件，例如经过项目许可与依赖审核的 `usvg`、`resvg` 和 `tiny-skia` 组合。

处理过程：

```text
已审核 SVG
   → 静态图形树
   → 应用宿主颜色
   → 按实际 DPI 栅格化
   → egui ColorImage
   → TextureHandle
```

缓存键：

```rust
pub struct IconCacheKey {
    pub theme_digest: String,
    pub asset_digest: String,
    pub kind: IconKind,
    pub physical_size: u16,
    pub tint_rgba: [u8; 4],
}
```

`paint_icon()` 中加入统一入口：

```rust
if let Some(texture) = runtime_icon_texture(
    painter.ctx(),
    kind,
    size,
    color,
) {
    paint_cached_icon(painter, texture, rect);
    return;
}

paint_builtin_vector_icon(painter, kind, rect, color);
```

建议初始预算：

- 图标纹理缓存 16 MiB。
- 最近最少使用淘汰。
- 使用物理像素大小作为缓存条件。
- 相同内容共享纹理。
- DPI 改变后按需重新生成。
- 禁止每帧读取 SVG 或重新解析 XML。
- 资源尚未准备好时立即显示原生图标。

---

## 7.4 多槽位插画绘制

将 `N/ui_assets.rs:449` 的现有负空间能力扩展为：

```rust
pub fn paint_theme_scene(
    painter: &egui::Painter,
    viewport: egui::Rect,
    slot: SceneSlot,
    runtime: &RuntimeTheme,
    assets: &ThemeResourceCache,
)
```

每个页面只声明宿主槽位和可用区域。

```rust
paint_theme_scene(
    ui.painter(),
    stage_rect,
    SceneSlot::Home,
    runtime,
    assets,
);
```

插画位置、焦点、安全框和填充色均来自 manifest。

组件负责：

- 图层顺序。
- 可用空间。
- 交互保护。
- 最大允许透明度。
- Zen 模式可见性。

主题负责：

- 图像资源。
- 构图意图。
- 风格化填充。
- 可选的透明度和锚点。

---

## 7.5 几何材料绘制

当前 `N/ui_kit.rs:817`、`1737`、`1785`、`2663`、`3143` 等位置仍有 `use_chamfer` 和固定形状分支。

建议逐步接入统一材料解析器。

```rust
pub struct ResolvedSurface {
    pub style: SurfaceStyleOverride,
    pub radius_px: f32,
    pub border_width_px: f32,
    pub chamfer_corners: [f32; 4],
    pub double_rim_inset_px: f32,
    pub noise_amount: f32,
    pub glass_blur_px: f32,
    pub floating_island: bool,
}
```

```rust
pub fn paint_surface(
    painter: &egui::Painter,
    rect: egui::Rect,
    surface: &ResolvedSurface,
    state: ComponentState,
)
```

首批迁移：

1. 顶栏。
2. 主按钮和次按钮。
3. 输入框。
4. 下拉菜单。
5. 卡片。
6. 弹窗。
7. 主题预览卡片。
8. 角色舞台。

保留现有旗舰主题专属绘制能力，逐步将可配置参数从按主题 ID 判断的分支中抽取出来。

---

# 八、Web 运行期

## 8.1 主题编译链路

```text
ThemeSnapshot
    ↓
resolveThemeTokens()
    ↓
resolveSurfaceGeometry()
    ↓
resolveTypography()
    ↓
prepareIconsAndScenes()
    ↓
commitThemeToDom()
```

Web 引擎继续输出 `tokens.css` 兼容变量。

建议补齐：

```css
:root {
  --font-display: var(--font-sans);
  --font-scale: 1;

  --theme-radius: 14px;
  --theme-border-width: 1px;
  --theme-glass-blur: 18px;
  --theme-double-rim: 0px;
  --theme-noise-opacity: 0.03;

  --theme-chamfer-tl: 0px;
  --theme-chamfer-tr: 0px;
  --theme-chamfer-br: 0px;
  --theme-chamfer-bl: 0px;
}
```

调整标题兼容变量：

```css
--as-font-title: var(--font-display);
```

所有字体、颜色和几何值必须来自已解析的类型化数据。

---

## 8.2 Web 字体加载

采用受控 `FontFace` 注册。

```js
const face = new FontFace(
  generatedFamilyName,
  verifiedFontBuffer,
)

await face.load()

document.fonts.add(face)
```

`generatedFamilyName` 由运行期生成，避免直接使用未经处理的主题字符串作为样式内容。

字体来源：

- 可公开分发的已验证字体资源。
- 浏览器用户主动选择的文件。
- 已安装的系统字体族。

Web 页面不能直接读取 Native 的环境变量或本机字体路径。

若需要 Web 与 Native 使用同一私有字体，用户分别授权，或未来通过独立可信的本机字体服务实现。首期建议采用分别授权，降低版权和隐私复杂度。

Web 允许字体不可用，但必须在界面上准确提示当前使用了系统回退。

---

## 8.3 Web 图标与插画

新增共享客户端组件：

```ts
resolveThemeIcon(kind, options)
resolveThemeScene(slot, bounds)
```

要求：

- SVG 使用已验证的静态资源或栅格化结果。
- 禁止将主题 SVG 原文写入页面 HTML。
- 加载失败保留现有图标。
- 插画使用受控 Canvas 或经过计算的定位矩形。
- 插画与框饰设置为不可交互。
- 主题退出后释放 Object URL、旧字体和资源缓存。
- 几何与焦点计算使用与 Native 相同的测试向量。

---

# 九、双端实时同步协议

## 9.1 Core 权威状态

延续现有 `/api/themes` 和 `/api/themes/active`。

新增 `revision`、`manifestDigest` 和 `assetDigest`。

```ts
interface ActiveThemeState {
  activeThemeId: string
  revision: number
  updatedAt: string

  manifestDigest: string
  assetDigest: string

  overrides: ThemeOverrides
}
```

新增轻量快照接口：

```http
GET /api/themes/runtime/:id
```

响应包括：

- 规范化 manifest。
- 主题版本。
- 资源内容摘要。
- 可用资源 URL。
- 当前合规报告摘要。
- 已解析的兼容字段。

不包含本机路径、私有字体绑定和环境变量值。

### 更新来源

以下操作均增加 revision：

1. 改变活跃主题。
2. 更新活跃主题的 manifest。
3. 替换同 ID 下的资源。
4. 修改可同步的 overrides。
5. 完成影响当前主题的外链资产安装。
6. 删除或回滚活跃主题。

---

## 9.2 事件通知与轮询兼容

建议增加：

```http
GET /api/themes/events
```

使用 SSE 或项目已有可信事件通道发送轻量通知。

```json
{
  "type": "theme.changed",
  "revision": 43,
  "activeThemeId": "sample-theme",
  "reason": "asset-update"
}
```

如现有身份验证需要自定义请求头，Web 使用支持该认证方式的流式请求。

客户端收到事件后按 revision 拉取最新快照。

```text
Core commit
   ├── Web event subscriber
   └── Native event subscriber
           ↓
   Fetch verified snapshot
           ↓
   Prepare resources
           ↓
   Atomic visual commit
```

保留现有轮询作为：

- 老客户端兼容。
- SSE 不可用时的降级。
- 连接恢复后的最终一致性保证。

### 同步目标

| 场景 | 目标 |
|---|---|
| 本机服务在线，已有缓存 | P95 500 ms 内感知并切换 |
| 无缓存普通主题 | P95 2 秒内完成主要视觉切换 |
| SSE 不可用 | 一个现有轮询周期加资源准备时间内恢复 |
| 离线启动 | 使用最后一个已验证版本 |
| 同 ID 更新 | 必须重新检查 digest |
| 更新失败 | 保留上一套完整主题 |

以上为建议验收目标，需通过实现后的性能基准确认。

---

## 9.3 并发与预览隔离

`POST /api/themes/active` 增加可选参数：

```json
{
  "activeThemeId": "sample-theme",
  "expectedRevision": 42,
  "overrides": {
    "fontScale": 1.15
  }
}
```

版本冲突返回 HTTP 409，并提供最新状态。

预览期间：

```text
committedTheme
previewDraft
pendingRemoteRevision
```

分别保存。

- 编辑草稿不修改全局主题。
- 收到远端变化时记录最新 revision。
- 取消预览时应用最新已提交状态。
- 保存预览时进行版本检查。
- 远端应用不得再次 POST 相同状态。
- 过期的异步资源任务不得覆盖更新后的主题。

### 同步边界

| 可跨端同步 | 保持设备私有 |
|---|---|
| Theme ID | 本机文件位置 |
| Manifest digest | 字体授权引用 |
| 视觉参数 | 私有字体字节 |
| fontScale | 本地资源缓存 |
| motionMode | GPU 能力 |
| 背景设置 | 低功耗硬件策略 |
| 角色联动偏好 | 本机字体加载失败原因详情 |

---

# 十、Theme Creation Studio

## 10.1 产品结构

保留现有主题中心入口 `/themes` 和 Native Theme Center。

建议升级为四个一级标签。

```text
主题中心
  ├── 我的主题
  ├── 社区商店
  ├── 创作工坊
  └── 导入、导出与投稿
```

Native 已有 `N/theme_center.rs:140–148` 的选项卡基础，以及以下可复用区域。

- `N/theme_center.rs:3091` 五轴工坊。
- `N/theme_center.rs:3353` 打包和投稿。
- `N/theme_center.rs:5980` 实时预览。
- `N/theme_center.rs:6092` 现有主题工坊。
- `N/theme_center.rs:7012` 社区主题画廊。

Web 已有 Remix、商店、预览和拖放入口，建议就地升级。

---

## 10.2 创作工作台布局

```text
┌────────────────────────────────────────────────────────────┐
│ Theme Studio   草稿已保存    撤销  重做   导出   社区投稿   │
├───────────────┬───────────────────────────┬────────────────┤
│               │ Wide Medium Compact Ultra │ 三红线审核     │
│ 身份与许可     ├───────────────────────────┤                │
│ 语义色彩       │                           │ 可读性   通过   │
│ 材料与几何     │       实时页面预览         │ 安全版权 通过   │
│ 背景与动效     │                           │ 响应式   待验证 │
│ 字体与字号     │  首页 / 控件 / 个人资料    │                │
│ 图标覆写       │                           │ 最低对比度     │
│ 多槽位插画     │                           │ 资源体积       │
│ 外置资源       ├───────────────────────────┤ 许可情况       │
│               │ 85% ───── 100% ───── 135% │ 问题定位       │
├───────────────┴───────────────────────────┴────────────────┤
│ Web / Native     默认 / Reduced / Zen     取消预览  应用   │
└────────────────────────────────────────────────────────────┘
```

### 左侧设计面板

| 分类 | 编辑功能 |
|---|---|
| 身份 | ID、主题名、短标签、简介、许可、标签 |
| 色彩 | 六组 Semantic Tokens、控件状态颜色 |
| 材料 | 七种材料、圆角、单独四角倒角、双边框 |
| 背景 | 图片、渐变、遮罩、透明度、填充策略 |
| 字体 | Display、Body、Mono、字号倍率、本机授权 |
| 图标 | 27 个图标的单项覆写与恢复 |
| 插画 | 多槽位上传、焦点、安全框、构图预览 |
| 动效 | 动效模式、低功耗及减少动态效果预览 |
| 外链 | 大小、摘要、来源、许可、下载状态 |

### 中央实时预览

最少覆盖：

1. 首页。
2. 七项导航顶栏。
3. 主按钮与次按钮。
4. 输入框与下拉框。
5. 对话阅读区域。
6. 主题预览卡片。
7. 角色舞台。
8. 个人资料页。
9. Zen 模式。

预览必须使用真实组件和真实渲染函数。

Native 缩略模型可以保留用于快速展示，但不能代替最终布局审核。

### 右侧审核面板

- 三条红线分开显示。
- 当前最低对比度及具体组件。
- 资源体积和 Git 投稿预算。
- 字体许可状态。
- 缺失资产。
- 各密度预览结果。
- 双端审核证据是否完整。
- 点击错误定位到对应编辑字段。
- 支持应用一次明确的修复建议。
- 允许撤销修复。

---

## 10.3 编辑器状态模型

现有 `N/theme_center.rs:261–274` 的 `ThemeWorkshopDraft` 主要保存身份、基础色彩、材料和圆角。

建议升级为共享语义的完整草稿结构。

```ts
interface ThemeDraft {
  draftId: string
  baseThemeId?: string
  baseRevision?: number
  manifest: ThemeManifestV11
  assets: ThemeAssetGraph
  dirty: boolean
  auditGeneration: number
  audit?: ThemeAuditReport
}
```

建议：

- 参数改变立即更新局部预览。
- 轻量对比度检查在当前编辑反馈周期执行。
- 完整审核使用约 200 ms 防抖。
- 资源加载采用异步任务。
- 对审核结果使用 generation 防止旧结果覆盖。
- 本地保存草稿和最近操作。
- 本机私有字体永远不进入可公开的草稿导出层。

---

## 10.4 导入体验

```text
拖入 .soultheme
       ↓
识别版本与包大小
       ↓
完整性和资源校验
       ↓
三红线报告
       ↓
展示缺失字体与可选外链资源
       ↓
安全预览
       ↓
安装 / 安装并启用
```

导入结果分类：

| 状态 | 处理 |
|---|---|
| 通过全部必要审核 | 可安装 |
| 本机字体缺失 | 显示系统回退，可继续 |
| 外链资源尚未下载 | 显示基础资源，可继续 |
| 旧版无摘要文件 | 明示旧格式迁移 |
| 许可仅供本机使用 | 标记私有，禁止公开分发 |
| 正式审核存在阻断项 | 不激活，允许安全草稿修复 |
| 资源安全审核失败 | 拒绝解析和渲染不合格资源 |

Web 继续复用 `W/themes.html:2911–2933`。

Native 增加 egui 拖放文件处理，读取候选文件后交给统一导入服务。仅把受限大小内的包内容发送给 Core，避免公开本机文件位置。

---

# 十一、API 与社区生态闭环

## 11.1 API 变更表

| API | 状态 | Wave 9 行为 |
|---|---|---|
| `GET /api/themes` | 保留 | 增加 revision、摘要和协议能力 |
| `POST /api/themes/active` | 扩展 | 版本冲突检查、动态身份激活 |
| `POST /api/themes/package` | 扩展 | v1.1 全资产打包、完整审核 |
| `POST /api/themes/import` | 扩展 | 完整性、资源图、事务安装 |
| `GET /api/themes/export/:id` | 扩展 | `format=soultheme&protocol=1.1` |
| `POST /api/themes/store/install` | 扩展 | 统一审核与新资源模型 |
| `POST /api/themes/store/external-asset` | 保留增强 | 校验资源绑定、下载、摘要和安装 |
| `POST /api/themes/prepare-pr` | 保留增强 | 生成实际发布资源集 |
| `POST /api/github/theme-pr` | 保留增强 | 重新执行 community profile |
| `POST /api/themes/audit` | 新增 | 返回审核报告 |
| `GET /api/themes/runtime/:id` | 新增 | 获取已验证运行期快照 |
| `GET /api/themes/events` | 新增 | 实时通知 |

继续沿用现有认证、只读模式和 API 写入权限控制。

当前 `W/themes.mjs:1464` 返回 `filePath`，旧版测试也明确读取该字段。

新版响应建议返回：

```json
{
  "ok": true,
  "id": "sample-theme",
  "fileName": "sample-theme.soultheme",
  "downloadUrl": "/api/themes/export/sample-theme?format=soultheme&protocol=1.1",
  "prEligible": true
}
```

正式响应需额外包含真实摘要、精确大小和审核报告。

旧 `filePath` 契约仅保留在明确的兼容接口中，避免路径进入新 Web UI 和社区内容。

---

## 11.2 一键社区 PR

已有成熟基础设施：

| 文件位置 | 已实现 |
|---|---|
| `W/github-collab-http.mjs:61` | 当前允许的主题文件扩展 |
| `W/github-collab-http.mjs:1685–1708` | 主题注册表生成 |
| `W/github-collab-http.mjs:1767–1806` | WCAG、目录体积和文件类型门禁 |
| `W/github-collab-http.mjs:1809–1817` | 隐私内容扫描 |
| `W/github-collab-http.mjs:3031–3052` | 主题 PR API |
| `W/github-collab-http.mjs:3121–3132` | 投稿去重和锁 |
| `W/github-collab-http.mjs:3157–3200` | 隔离仓库、更新注册表、提交准备 |
| `N/main.rs:2012–2013` | Native 触发 GitHub 主题 PR |
| `W/themes.html:2501–2540` | Web 查询 GitHub 状态及发起主题投稿 |

建议复用现有 GitHub 协作服务。

### 投稿流程

```text
点击社区投稿
      ↓
创建公开发布副本
      ↓
移除本机字体绑定及私有资源
      ↓
生成最终 manifest 与资产图
      ↓
执行 community 审核
      ↓
检查 gh CLI 状态
      ↓
Dry Run 展示提交文件和审核报告
      ↓
用户确认投稿
      ↓
现有 gh 协作服务创建 PR
      ↓
CI 三红线审核
      ↓
评审合并并更新 registry
```

### 发布副本

必须明确区分：

```text
Private Draft
Public Distribution
```

公开副本禁止包含：

- 本机字体文件和授权引用。
- 非商用限制字体。
- 缺少许可的嵌入资源。
- 私有资源缓存。
- 未引用文件。
- 本机路径。
- 编辑器历史记录。
- 开发机生成的个人元数据。

如果移除私有字体会改变视觉效果，投稿前必须重新使用公开回退字体预览，并重新执行响应式审核。

### GitHub 分支策略

当前 `W/github-collab-http.mjs:122` 描述的投稿目标为 `v4main`。

Wave 9 的开发分支是 `v4-dev`。建议将投稿目标分支配置化，并沿用实际社区发布分支策略。

开发阶段使用隔离的测试仓库或模拟服务验证流程，不将测试主题自动提交至正式社区。

---

## 11.3 注册表扩展

保留当前 registry schema，增量增加可选元数据。

```ts
interface RegistryThemeEntry {
  id: string
  path: string
  version?: string

  manifestSha256?: string
  assetGraphSha256?: string

  protocolVersion?: "1.0" | "1.1"

  capabilities?: {
    typography: boolean
    localFontHints: boolean
    embeddedFonts: boolean
    iconOverrides: boolean
    sceneSlots: boolean
  }

  audit?: {
    rulesetVersion: string
    status: "pass"
    minTextRatio: number
    minBorderRatio: number
  }
}
```

注册表由统一工具确定性生成。

禁止多个工程师同时手工编辑 `themes/registry.json`。

---

# 十二、零冲突施工拆包

建议拆为三路。三路使用独立文件所有权，通过冻结的数据契约并行开发。

## 12.1 前置契约冻结

启动前确定以下六个契约：

1. `ThemeManifestV11`
2. `SoulThemePackageV11`
3. `ThemeAssetGraph`
4. `ThemeAuditReport`
5. `ThemeSnapshot`
6. `ThemeChangedEvent`

同时确定跨语言 JSON fixtures、摘要计算规则和各坐标单位。

此阶段不需要等待 Wave 3–8 完成。

---

## 12.2 Lane A：Core、协议与审核

**独占文件**

| 文件 | 操作 |
|---|---|
| `src/web/theme-protocol.mjs` | 新增 |
| `src/web/theme-assets.mjs` | 新增 |
| `src/web/theme-audit.mjs` | 新增 |
| `src/web/shared/theme-audit-core.js` | 新增 |
| `src/web/shared/theme-contract.js` | 新增 |
| `src/web/themes.mjs` | 修改 |
| `src/web/theme-store-http.mjs` | 修改 |
| `src/web/github-collab-http.mjs` | 修改 |
| `tools/audit-themes.mjs` | 新增 |
| `test/theme-protocol-v11.test.mjs` | 新增 |
| `test/theme-audit-v11.test.mjs` | 新增 |
| `test/theme-assets-v11.test.mjs` | 新增 |

交付：

- v1/v1.1 兼容。
- 完整资源图。
- 规范化哈希。
- 安全和许可准入。
- Core API。
- revision 与通知。
- CLI 审核。
- 社区投稿门禁。

**限制**：不修改 Web 编辑器和 Rust 渲染代码。

---

## 12.3 Lane B：Web Runtime 与 Studio

**独占文件**

| 文件 | 操作 |
|---|---|
| `src/web/themes.html` | 修改 |
| `src/web/shared/theme-engine.js` | 修改 |
| `src/web/shared/tokens.css` | 修改 |
| `src/web/shared/theme-surfaces.css` | 修改 |
| `src/web/shared/theme-resources.js` | 新增 |
| `src/web/shared/theme-scenes.js` | 新增 |
| `src/web/shared/theme-studio.js` | 新增 |
| `test/theme-studio-v11.test.mjs` | 新增 |
| `test/theme-web-parity-v11.test.mjs` | 新增 |

交付：

- 统一字体倍率。
- Web 动态字体。
- 图标与多槽位插画。
- 参数编辑和导入导出。
- 三红线实时反馈。
- 四档密度预览。
- 实时同步。
- 浏览器渲染证据。

**限制**：通过 Lane A 提供的冻结接口或 fixtures 开发，不修改 Core 文件。

---

## 12.4 Lane C：Native Runtime

**独占文件**

| 文件 | 操作 |
|---|---|
| `native/agent-soul-desktop/src/theme_runtime.rs` | 新增 |
| `native/agent-soul-desktop/src/theme_resources.rs` | 新增 |
| `native/agent-soul-desktop/src/theme_scene.rs` | 新增 |
| `native/agent-soul-desktop/src/theme.rs` | 修改 |
| `native/agent-soul-desktop/src/theme_center.rs` | 修改 |
| `native/agent-soul-desktop/src/ui_kit.rs` | 修改 |
| `native/agent-soul-desktop/src/ui_assets.rs` | 修改 |
| `native/agent-soul-desktop/src/models.rs` | 最小 DTO 修改 |
| `native/agent-soul-desktop/src/api.rs` | 最小接口修改 |
| `native/agent-soul-desktop/src/lifecycle.rs` | 最小偏好兼容修改 |
| `native/agent-soul-desktop/src/main.rs` | 最小集成修改 |
| `native/agent-soul-desktop/Cargo.toml` | 经审核的渲染依赖 |
| 对应 `Cargo.lock` | 依赖锁定，指定单一维护者 |

交付：

- 动态 `ThemeKey`。
- 统一主题激活入口。
- 运行期字体注册。
- SVG 缓存。
- 多槽位插画。
- 七种材料。
- 自动同步及回滚。
- Rust 渲染和几何测试。

### 与 Wave 3–8 的冲突控制

`main.rs`、`api.rs`、`models.rs`、`theme.rs`、`ui_kit.rs` 很可能是其他 Wave 的共享热点。

建议 Lane C 先完成独立模块和测试，最后由指定集成人统一接入原有调用点。

为共享热点设定以下规则：

- 禁止整体格式化大型旧文件。
- 禁止大范围重排现有函数。
- 新实现集中在新增模块内。
- `main.rs` 仅负责事件转交和运行期状态持有。
- `ui_kit.rs` 优先增加统一绘制入口。
- `models.rs` 仅增加必要 DTO。
- 共享依赖锁文件由一个工程师维护。
- 所有跨 Wave 集成变更单独提交。
- 存量主题及 registry 修复由最终集成人集中处理。

该拆分可以实现三条 Wave 9 施工线之间的文件所有权互斥。与其他 Wave 是否完全没有文本冲突，仍取决于最终共享文件的实际修改范围。

---

# 十三、强制验收门禁

## Gate 0：向下兼容

- [ ] 现有 20 套注册主题均可加载。
- [ ] 现有旧版内置目录仍可读取。
- [ ] 旧 `meta/palette` 主题可迁移。
- [ ] 旧 `.agentsoul-theme.json` 导出契约不变。
- [ ] 合法 v1 包能验证和重新导入。
- [ ] 现有别名和内置 ID 正常工作。
- [ ] 已有本机主题偏好可以恢复。
- [ ] 原有测试全部通过。

---

## Gate 1：协议与资源完整性

- [ ] v1.1 包规范化 SHA-256 可在 Node 与 Rust 间复现。
- [ ] 不同 JSON 键顺序得到相同摘要。
- [ ] 修改任意内联资产均导致原摘要验证失败。
- [ ] 修改字体、图标或插画引用均受到检测。
- [ ] 缺失资源、重复资源和非法引用被拒绝。
- [ ] 所有外链资源均具备合法摘要与大小。
- [ ] 旧文件迁移后生成完整 v1.1 包。
- [ ] `package → import → export → import` 后视觉语义一致。
- [ ] 安装失败不影响上一个可用版本。

---

## Gate 2：安全、许可与隐私

- [ ] 七种规定资产类型均执行内容验证。
- [ ] SVG 全部经过静态安全子集审核。
- [ ] 本机字体提示只能引用批准的角色变量。
- [ ] 公开包不存在宿主绝对路径。
- [ ] 非商用字体文件无法进入社区 PR。
- [ ] 未知再分发许可的字体无法进入社区 PR。
- [ ] 用户可在本机授权并使用自己的字体。
- [ ] 导出时不携带私有字体绑定。
- [ ] 内置主题和受保护别名无法被覆盖。
- [ ] 商店、普通导入和社区投稿采用统一资源审核。
- [ ] `.githooks/privacy-guard.mjs` 检查通过。

---

## Gate 3：视觉红线

- [ ] 基础六组对比度全部 ≥4.5。
- [ ] 默认边框对两种背景均 ≥1.65。
- [ ] 必须识别的控件边界与焦点指示器 ≥3.0。
- [ ] 主按钮、输入框、下拉项及选中项可读。
- [ ] 透明材料下实际文字区域可读。
- [ ] 存量 8 套边框不合格主题完成迁移。
- [ ] 其余 12 套主题通过新增的控件级检查。
- [ ] 旗舰主题报告展示 7.0 建议目标。
- [ ] Web 和 Native 不存在相互矛盾的审核徽章。

---

## Gate 4：响应式

- [ ] 四档密度均有可复现的渲染结果。
- [ ] `0.85–1.35` 全倍率轻量几何检查通过。
- [ ] 主要倍率完成实际截图回归。
- [ ] 七项核心导航在允许的布局策略下均可访问。
- [ ] 角色插画的受保护矩形没有被裁切。
- [ ] 竖图宽屏适配没有拉伸和非预期裁头。
- [ ] 字体缺失时仍保持布局可用。
- [ ] Reduced Motion 和 Zen 没有非必要持续动效。
- [ ] DPI 切换后图标纹理及字号正确更新。

---

## Gate 5：真正的无重编译主题切换

这是 Wave 9 最终产品验收。

使用同一份已经升级到 Wave 9 的 `AgentSoulNative.exe`，记录其二进制摘要。

依次执行：

1. 安装仅修改颜色的 v1 主题。
2. 安装带独立材料、倒角和圆角的 v1.1 主题。
3. 安装带本机显示字体提示的主题。
4. 配置用户自行授权的字体。
5. 安装包含开放许可字体的验证主题。
6. 安装覆写 27 个图标的主题。
7. 安装具有六个插画槽位的主题。
8. 在 Web 切换主题，确认 Native 同步。
9. 在 Native 修改字体倍率，确认 Web 同步。
10. 更新同一 ID 的主题资源。
11. 撤销本机字体授权。
12. 切换到旧版内置主题。
13. 重启客户端恢复最后状态。

最终要求：

- [ ] 整个过程无需重新编译。
- [ ] 无需替换可执行文件。
- [ ] 无需安装额外主题 DLL。
- [ ] 最初与最终的可执行文件摘要完全一致。
- [ ] 所有可选扩展都有可用的原生回退。
- [ ] 同一 ID 的资源更新能正确刷新。
- [ ] 重启后仍能恢复动态主题身份。
- [ ] 所有公开资产符合版权和隐私要求。

---

# 十四、测试与 CI 落地

## 14.1 现有测试必须保留

```text
test/themes.test.mjs
test/theme-css-injection.test.mjs
test/theme-store-hardening.test.mjs
test/v25-wave4-theme-community-pr.test.mjs
test/v26-github-theme-store-gate.test.mjs
test/privacy-guard.test.mjs
```

## 14.2 建议新增测试

```text
test/
  theme-protocol-v11.test.mjs
  theme-audit-v11.test.mjs
  theme-assets-v11.test.mjs
  theme-font-license-v11.test.mjs
  theme-studio-v11.test.mjs
  theme-web-parity-v11.test.mjs
  theme-sync-v11.test.mjs

  fixtures/
    themes-v11/
      minimal/
      local-font-hint/
      licensed-font/
      icon-overrides/
      scene-portrait/
      geometry/
      legacy/
      audit-vectors/
```

字体测试样本只能使用许可允许的开放字体或自行生成的测试字体。

视觉回归测试不得依赖工程师个人安装的商业字体。

## 14.3 建议 CI 命令

以下为施工后新增或扩展的目标命令。

```bash
node --test test/themes.test.mjs
node --test test/theme-store-hardening.test.mjs
node --test test/theme-css-injection.test.mjs

node --test test/theme-protocol-v11.test.mjs
node --test test/theme-assets-v11.test.mjs
node --test test/theme-audit-v11.test.mjs
node --test test/theme-font-license-v11.test.mjs
node --test test/theme-sync-v11.test.mjs

node tools/audit-themes.mjs --profile community --all
```

Rust：

```bash
cargo test --locked \
  --manifest-path native/agent-soul-desktop/Cargo.toml
```

CI 推荐分成：

```text
theme-protocol
theme-security-license
theme-readability
theme-web-render
theme-native-render
theme-cross-end-parity
theme-registry-consistency
privacy-guard
```

以下情况均禁止绿灯：

- 必须执行的审核未完成。
- 使用过期的审核报告。
- 报告中的 manifest 摘要与提交内容不一致。
- 仅运行静态检查却声明渲染通过。
- 社区提交包含本机私有字体。
- 新主题依赖修改 Rust 源码或可执行文件才能启用。

---

# 十五、建议实施顺序

| 阶段 | 内容 | 完成标志 |
|---|---|---|
| W9.0 | 契约冻结、测试向量、现状基线 | Web、Core、Native 使用同一套字段定义 |
| W9.1 | 协议解析、资源图、摘要和许可 | v1.1 包可安全完整往返 |
| W9.2 | 动态主题身份与快照 | 任意合法社区 ID 能在 Native 完整呈现基础视觉 |
| W9.3 | 字体、图标、多槽位插画 | 三类创意扩展均免重编译 |
| W9.4 | Theme Studio 和实时同步 | 双端创作、预览、切换和恢复闭环 |
| W9.5 | 三红线、存量迁移、社区 PR | 20 套存量主题及新投稿通过统一门禁 |
| W9.6 | 最终视觉回归与发布验收 | 完成固定二进制的全流程测试 |

---

# 十六、最终架构裁决

Wave 9 应确立以下长期边界。

**主题作者拥有视觉设计权。**

可以自由设计颜色、字体、图标、圆角、倒角、玻璃材料、插画、负空间、背景和动效组合。

**宿主拥有运行期能力与安全边界。**

负责字体授权、资源加载、实际布局、交互命中区域、系统无障碍偏好、性能预算和安全回退。

**协议拥有可移植性。**

同一个主题通过声明式 manifest 和受控资源图在 Web、Native 与未来客户端之间迁移。

**自动审核拥有质量准入权。**

通过可复现的可读性、版权、安全、隐私、几何与双端渲染证据决定主题能否安装、发布和进入社区。

最终，一个社区设计者交付的完整作品应当只有：

```text
一个 .soultheme 文件
可选的已验证外置视觉资产
可选的用户本机字体授权提示
```

安装主题无需替换 `AgentSoulNative.exe`，创作主题无需修改 Rust 源码，公开分享主题无需携带受限字体。

---

**审计范围声明**

本次已完成所要求的仓库只读代码审计及 20 套注册主题的基础对比度与新增边框规则计算，未修改文件、创建提交、生成构建产物或发起社区投稿。

本次检索未定位到独立的 Visual Design Playbook v4 原文，因此新增审核规则根据本任务明确提供的设计要求及仓库现有几何实现制定。涉及新增资源预算、SSE、缓存上限、性能目标及版本命名的内容属于本 RFC 的设计建议。

未运行可能写入临时目录或生成构建产物的完整 HTTP、Rust、截图和隐私门禁测试。跨端实际渲染表现及新增协议的安全、性能结论仍需在施工完成后按上述 Gate 验收。