# AgentSoul v4.2.7-preview.1 发布说明

> 发布轨：`v4main` 预览版（`ASstable` 稳定轨维持 `v4.1.2`）

## 核心亮点

### 1. 桌面端 P0 卡死/卡顿与滚动溢出彻底根治
- **斩断 0ms 主题同步 404 死循环**：过滤桌面独占主题/色板 ID（`tide-letter-r2` / `tide-r2`），对 HTTP 400/404/422 立即清除 `pendingCoreThemeIntent` 并净化落盘，对 409/5xx 实施 `2s → 5s → 15s` 指数退避（上限 3 次）；Core 侧兼容桌面独占别名，`ThemesCatalog` 恢复指纹去重。
- **全页面滚动与响应布局修复**：修复 `echo_panel.rs` 宽屏 `vec2(body_width, 0.0)` 滚动压扁，`TideArc` 记忆页切入子页整页切换满高滚动（不再叠压 620px 拓扑）；补齐插件、联邦、委员会、团队、角色档案与蓝图侧栏的窄屏单列折行与垂直滚动。
- **清理卡顿热源**：移除插件页 UI 线程同步加载 Live2D 与悬停 144Hz 空转，ECHO 图谱忙等限频至 120ms。

### 2. 全面继承 JOUSKA AAA 前端美学并创新适配全十二旗舰主题
- **无框自定义顶栏与窗口控件**：`.with_decorations(false)` + 四边四角 6px 缩放热区 + 拖曳/双击最大化 + 严格 G-056 防键盘误触的 `- □ ×` 控件（经典与重构双壳通用）。
- **JOUSKA 蓝图体系全量落地**：7 域绘本级图文下拉抽屉、248px 海岸蓝图侧栏（领域大徽记、菱形时间轴、独立滚动、25° 底角）、独立前景 Toast 浮层（G-059 零布局跳动）、角色档案标尺与人脸瞄准环、联邦居中 `SOUL HUB` 6 节点电路星图、主题中心三大 UI 预设展示卡，并参数化高对比（≥7:1）适配全部十二套明暗主题。

### 3. 全栈性能、内存/显存与包体集中瘦身
- **桌面端**：波形顶点减载 >90% 且静态 0 重算、大图 WebP 后台异步解码、`TideLetterR2` 字体共享 `Arc<FontData>`（**-52.8 MB RAM**）、`/api/themes` 6s→60s 与 Events 页动静分离、TextureLruCache 160 MiB + 四档帧率分级（0/30/60/144Hz）+ `lto="thin"`（`AgentSoulNative.exe` 从 25.03 MB 降至 **19.77 MB**）。
- **Rust 微内核**：`IndexRow.lower` 改为空串零拷贝哨兵（纯中文/小写 0 堆分配，省 **75–90 MB RAM**）；SQLite 补齐性能 PRAGMA。
- **Node Core & 打包器**：全局补齐 SQLite PRAGMA、默认关闭 50ms 阻塞探针与 `fs.*Sync` 劫持（**-1,200 次/分唤醒**）、ONNX 模型与 Float32 向量矩阵 10–12 分钟空闲自动卸载；去重双份 P3R 壁纸并裁剪 1,785 个 `@img/sharp` 等死肉文件（净减 **44.48 MB** 载荷，保留 GPU DirectML 加速）。

### 4. AuraBot（灵犀）参考图占位符 & 群聊工具全链路修复 + PR #66 合入
- **打通 TUN/Fake-IP 下 QQ 参考图拉取**：Rust 内核接入 `ssrf_mode` 并在 `198.18.0.0/15` 下对 QQ 官方媒体 CDN 白名单安全放行（内网/回环/元数据仍严格封禁）；新增跨回合 15 分钟近期参考图队列、引用消息 `onebot.get_msg` 拉图、CQ 码解析、拉图失败显式提示与防静默降级。
- **修复 `qq_draw_image` / `qq_web_search` 未注册与空回执**：`loop.mjs` 兼容 `execute` 动态工具与执行前防漏注册，补齐清晰 `content` 回执，持久化 `FRAME.USER.images` 激活跨回合视觉记忆。
- **PR 合并**：合入 PR #66（安装器 `/RESTART` 自动重启）并收口 PR #63/#64。

## 验证摘要
- Rust 桌面端全量单元测试：**458/458 PASS**；`--self-check` PASS；`pathHits=0`。
- Rust AuraBot 库单测 **26/26 PASS**；Kernel `aurabot` **27/27 PASS**；Kernel `store`/`ternary` **21/21 PASS**；`pathHits=0`。
- Node Core AuraBot/Harness/Footprint 回归测试全绿；全仓隐私守门 2,225 文件 0 blocker。
