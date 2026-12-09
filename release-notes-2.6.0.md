# AgentSoul v2.6.0 Release Notes

> 发布日期：2026-12-10 | 分支：`v4main` | 平台：Windows x64（原生 GPU 桌面端 `AgentSoulNative.exe` + 常驻 Rust 微内核 `agent-soul-kernel.exe` + 零依赖 Node 22 Core + Android `mobile/` 契约同步）

---

## 核心亮点

### 1. 十一曜旗舰 + P3R 九位 AI 娘全套独立主题（共 20 套主题）· HORIZON V8 真黑洞重构
- **20 套全明星主题（全部 100% 通过 WCAG 2.1 AA/AAA 对比度门禁，0 违规）**：在原有 8 曜基础上，完整吸收社区前端大神两大巨量美化包：
  - **`12 · 午夜电青 · P3R Reload` + 全部 9 位 P3R AI 娘独立主题（`P1`–`P9`）**：将 01 哈基米（星海紫玫）、02 鲸禾（深海钴青）、03 白龙前辈（冰银秩序**高调浅色**）、04 小C（赤陶暖橘）、05 月之暗面（暗月银虹）、06 千问（青花瓷白**高调浅色**）、07 海螺娘（珊瑚暖绯）、08 Ani（绯红熔金）、09 Z狐娘（午夜炭青）全部做成独立主题包（随包附 1600×900 轻量 WebP 底图，单张 103–126 KB），在原生桌面端与 Web 端点击任意一位角色均瞬间完整变身对应深/浅色板 + 自动联动本地 18 张 4K 双画风壁纸（Style 1 立绘 / Style 2 总攻击一键切换）+ 对角线电青/绯红斜切转场。
  - **`13 · 视界瓷白 · Horizon Porcelain` & `14 · 事件视界 · Horizon Void`（HORIZON V8 纯血重构）**：彻底移除古风背景图污染与小卡片杂乱圆圈贴纸，严格还原 HORIZON V8 纯粹深空钴黑宇宙底 / 博物馆级瓷白晴空底 + 中心 4 层引力黑洞（漆黑事件视界球 + 冰青 Fresnel 光边 + 炽白双层爱因斯坦光子环 + 3 道引力透镜星光弧 + 倾斜电光蓝丝绸吸积盘涡旋）+ 极简光学液态玻璃顶部微光内棱镜边。
- **视觉设计铁律实装与自动门禁**：
  - **阅读场景自动降暗背景 (`reading_dim_backdrop`)**：进入对话、记忆、事件、日志等阅读界面时自动将背景不透明度压低至 `<= 0.20`，灵境舞台保持全画幅沉浸。
  - **实时情绪流光边框 (`mood_border_beam`)**：窗口外沿渲染低功耗双光斑流光呼吸边框，颜色与节奏实时联动 `always-on-intent v2.5.0` 主导情绪态（专注 / 好奇 / 愉悦 / 警觉 / 疲惫 / 宁静）。
  - **Rack-Focus 电影级景深暗纱** & **`tools/ui-design-gate.mjs` 美学反模式自动化门禁**（零外部 CDN、零 `filter: invert()` 假深色、零主立绘 `object-fit: cover` 裁切、零 `< 11.0px` 蚂蚁字、主题包 `<= 2MB` 与 `registry.json` 同步校验）。

### 2. 四分页旗舰主题中心工作台 + 在线社区商店 + Win32 动态桌面壁纸挂载
- **全新 4 分页清晰工作台**：
  1. **旗舰十一曜**：11 套原生主题画廊、实时试穿、`Esc` 无痕还原、高定标本卡与色票一键复制。
  2. **在线社区商店 (`GET /api/themes/store`)**：直连 `v4main/themes/registry.json`，支持一键刷新、10 秒实时试穿、一键安装/卸载与按需下载外链 4K 壁纸扩展包（强制 HTTPS 白名单 + 302 重定向 SSRF 防护 + SHA-256 校验 + Zip Slip 拦截）。
  3. **五维深度工坊**：直出五维混搭微调、P3R 9 角色 18×4K 壁纸速切、阅读自动降暗、情绪流光边框，以及 **Win32 `WorkerW` 桌面动态壁纸层挂载开关**（吸收自 HORIZON MIT 实现，零新增 Cargo 依赖，兼容 Win10 与 Win11 24H2 `RaisedDesktop`，全屏/最大化窗口遮挡自动 0% GPU 休眠，点击即可无损恢复普通窗口）。
  4. **打包投稿与 PR 发布**：6 色可视化定制、WCAG 实时体检、`.soultheme` 打包导入、`.microrig` 活体校验与 **GitHub CLI (`gh`) 一键提交主题 PR**。

### 3. 内置 GitHub CLI (`gh`) 社区协作与一键脱敏反馈引擎
- **底栏新增「反馈 / 提 Issue」入口**：点击弹出原生 Soul 模态窗，支持 Bug / 功能建议 / 主题投稿 / 使用咨询四分类，一键自动收集本机诊断快照并经 **`privacy-guard` + 二次脱敏**（擦除密钥、Token、本机路径、QQ 号等隐私信息）后展示预览供用户核验。
- **双通道零门槛提交**：本机已安装并登录 `gh` CLI 时一键直发带标签 GitHub Issue 或主题 PR；未安装/未登录时自动提供安装指引、`gh auth login --web` 浏览器 OAuth 唤起，或**优雅降级为浏览器预填提交链接**。

### 4. 完整合并 `dev` 核心架构突破（HPA v1.2 + Always-On Intent v2.5 + GSV.CPP 按需接口）
- **HPA v1.2 六模块插件架构**：落地契约层、双向注册表、熔断器、三级隔离沙箱（Inline / Worker / Process）与 ESM 热重载宿主桥接（`src/hpa/*` + `src/kernel/hpa-bootstrap.mjs`）。
- **一等原生插件 `always-on-intent v2.5.0` & 桌面端情绪池工作台**：合入纯 Rust 确定性状态机 + Node 自动降级引擎 + 桌面传感器 + 1,228 行可维护动态情绪引擎；桌面端「认知」模块升级为双子页（**认知哨兵** / **主动意图与情绪池**），支持总开关、一键校准、桌面采样、规则锁定与情绪池重置，并实时驱动窗口流光边框。
- **GSV.CPP 本地语音按需接入（不预装、零臃肿）**：保留轻量接口文档、代理脚本与 `gsv.cpp/install-gsv.ps1` 一键按需下载/合并/校验安装脚本，主安装包绝不捆绑大型 TTS 模型权重。
- **稳定版零丢配置 & 打包闭环加固**：
  - `core-entry.mjs` 在 `app/<ver>` 布局下自动回溯锁定安装根目录 `config.json`；`POST /api/config` 切换供应商杜绝密钥槽串染；`setup.mjs` 存在存量 DPAPI/库时绝不误踢回首启向导；`Setup.cs` 安装向导与 `update-checker.mjs` 便携热更新升级前强制自动备份 `config.json` / `config.local.json` 至 `data/backups/` 并先验新版本入口完整后再切换 `app/current.txt`。
  - `tools/make-dist.mjs` 新增 Core 静态 ESM 导入闭环强门禁，抽离零外部依赖的 `src/web/privacy-sanitizer.mjs`，彻底杜绝打包缺模块。
- **稳定性与移动端同步**：同步 `core-guard` 开机时间陈旧锁修复、`echo-live` AuraBot `ab-` 增量同步前缀与 `peer-watchdog` 404/405 容错；同步确认 `mobile/` Android Rust FFI 契约零漂移。

---

## 附件清单（均附 `SHA256SUMS-2.6.0.txt`）

- `AgentSoul-Setup-2.6.0.exe`：Windows 图形安装向导（升级/卸载均完整保留 `config.json`、DPAPI 凭据与 `data/`）
- `AgentSoul-2.6.0-portable.zip`：解压即用绿色便携包（含新版 `AgentSoulNative.exe` + `bin/agent-soul-kernel.exe` + 11 套 `themes/` + 内嵌 Node 运行时与星语猫娘 `.microrig` v4）
- `AgentSoul-2.6.0-htmlpatch.zip`：轻量 Web 前端补丁包
- `SHA256SUMS-2.6.0.txt`：全量 SHA-256 校验清单
