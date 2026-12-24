# AgentSoul v4.6.1 Release Notes

发布日期：2026-12-24

AgentSoul v4.6.1 是面向稳定性与视觉洁净度的专项打磨版本：针对双显卡笔记本误落到老旧集显 OpenGL 驱动导致的 `0xC0000005` 闪退实现根治并补齐崩溃日志钩子，同时完成桌面端 15 面板 + Web 端 25 页面的去噪点、去嵌套双框、智能让位与响应式收尾，并保持 `144Hz` 流畅与静止 `0Hz` 零唤醒。

---

## 一、双显卡独显优先导出与闪退根治

- **PE 导出表强制独显路由（`main.rs`、`build.rs`）**：
  - 定义 `#[used] #[no_mangle] pub static NvOptimusEnablement: u32 = 0x00000001` 与 `AmdPowerXpressRequestHighPerformance: i32 = 1`，并在 MSVC 链接参数中显式添加 `/EXPORT:...,DATA`。
  - 实测 Release 可执行文件 PE Export Table 已同时导出两个符号，确保双显卡设备自动启用 NVIDIA / AMD 独显 OpenGL 驱动，彻底避开 2019 年老版 Intel UHD 630 集显 `ig9icd64.dll` 导致的 `0xC0000005` 崩溃。
- **全局崩溃日志钩子（`main.rs`）**：
  - 启动首行安装 `std::panic::set_hook`，将时间戳、版本号、线程名、panic 位置、payload 与 `Backtrace` 追加写入 `data/logs/desktop-crash.log`（兜底 `%LOCALAPPDATA%\AgentSoul\desktop-crash.log`，单文件超过 2 MB 自动轮转为 `.log.old`）；`eframe::run_native` 启动失败同样落盘，严禁记录任何环境变量或令牌。
- **OpenGL MSAA 安全与零尺寸早退（`soul_gfx/{gl_state,blur_cache,stencil,aesthetics}.rs`）**：
  - `gl_state.rs` 新增一次性 `DEFAULT_FBO_SAMPLES` 探测缓存（日常每帧 0 次 `glGetIntegerv`）。
  - `blur_cache.rs` 增加 `<2px` 尺寸早退，并废弃「先对 MSAA 默认帧缓冲做跨尺寸 `LINEAR` blit 赌驱动报错再回退」的危险路径；当默认帧缓冲为多采样或采样数未知时，一律走 1:1 `NEAREST` resolve。
  - `stencil.rs` 与 `aesthetics.rs` 为回调增加 `vp`/`clip` 零/负尺寸早退。
- **消除常见 Rust Panic 向量与令牌边界恢复**：
  - `settings_panel/model_profiles.rs` 移除生产无条件 `.unwrap()`。
  - `ui_kit.rs`、`theme_center.rs`、`theme_runtime_v11.rs` 在 hex 颜色切片前强制校验 `!hex.is_ascii()`。
  - `theme.rs` 与 `theme_runtime_v11.rs` 确保 `Bold`/`Serif`/`Display` 自定义字体族在任何安装/重载路径下均回退 `Proportional` 非空链。
  - `api.rs` 恢复只读 GET/HEAD 优先使用 `cfg.current_token()`、写方法使用 `cfg.ensure_token()` 的安全边界。

---

## 二、桌面端干净 UI 全面打磨

- **零粗糙噪点与首页智能让位（`ui_assets.rs`、`soul_gfx/mod.rs`、`main.rs`、`workspace/welcome.rs`）**：
  - `ZenWallpaper` 智能右移至 `(0.94, 0.685)`，避免人物面部/猫耳被左侧问候文字遮挡，配合局部柔化护字软底保持右侧立绘锐利通透。
  - 恢复内层卡片默认不启用二次 L1 模糊（守住 `144Hz` GPU 带宽），并去除 `Paper`/`DoubleRim` 多余内缩双细线与高噪点。
- **P3R 单层斜切与 15 面板减负（`theme.rs`、`theme_center.rs`、`panels/**`、`workspace/right_inspector.rs`）**：
  - 移除 `theme_center.rs` 外层全屏双层斜切重复绘制，斜切转场仅在舞台画布内单层绘制且 `p3r_wipe_duration` 遵循 `MotionMode`；补充 Endfield 壁纸缺失时的主题背景回退。
  - 保留 P3R 九角色自身的切角与圆角人格差异。
  - 收尾 15 面板窄屏 4→2 列响应式降级、清理 `<11.5px` 硬编码字号。

---

## 三、Web 端 25 页洁净 UI 与 5 条新设计门禁

- **视觉净化与字体统一（`src/web/**`）**：
  - 移除 `theme-surfaces.css` 中 `feTurbulence` 噪点滤镜；将浅色 `--as-scrim-*` alpha 压低至 `<= 0.50`。
  - 收敛 `onyx.css`、`public/update-center.js`、`shared/theme-studio.js` 至 `tokens.css` 共享字体变量。
  - 14 个旧 HTML 页面清除 `'Lanxi-'` 幻觉字体引用与 body 级 `monospace` 硬编码，补齐 `960px` / `680px` 响应式 `@media` 断点（并修正 `waker.html` 无效 `--amber` 引用）。
- **新增 5 条设计门禁（`tools/ui-design-gate.mjs`）**：
  - `WEB-NO-FE-TURBULENCE`、`WEB-NO-LANXI-FONT`、`WEB-NO-BODY-MONOSPACE`、`WEB-LIGHT-SCRIM-ALPHA`、`WEB-LEGACY-RESPONSIVE`。

---

## 四、验证摘要

- Desktop Rust 单测：全量 **582 / 582 PASS**（5 ignored）。
- Desktop Release PE Export Table：`NvOptimusEnablement`、`AmdPowerXpressRequestHighPerformance` **双双 `FOUND`**。
- Desktop `--self-check`：`ok: true`，**14 / 14 项全绿**（含 `144Hz`/`0Hz`、`theme_archetypes_and_motion_modes`、`dual_theme_assets`）。
- Web & 契约门禁：`ui-design-gate.mjs` **PASS (`0 fail, 0 warn`)**、`sync-theme-tokens.mjs --check`、`sync-themes-repo.mjs --check`、`npm.cmd run check` 全绿，`test/ui-design-system.test.mjs` **13 / 13 PASS**。
