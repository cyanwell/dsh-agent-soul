# AgentSoul 2.4.3

发布日期：2026-12-08

> **版本定位**：原生桌面端活体舞台迎来 **MicroRig v4「一镜到底」流式过渡播片引擎**，随包内置全新升级的 **`gemini-starcat.microrig`（星语猫娘 9 态全套 + 12 段双向真·一镜到底过渡短片，266 块，20.91 MB）**，并同步交付开源单文件打包自校验 CLI `tools/pack-microrig.py` 与 SoulRig v6 镜像增强。

---

## 核心变更

### 1. MicroRig v4 一镜到底流式过渡播片引擎（`native/agent-soul-desktop/src/stage/micro_motion.rs`）
- **单纹理按需流式播片（零显存爆炸）**：
  - `MicroRigManifest` 扩展至 `schema_version: 4`（100% 向后兼容 `v1 / v2 / v3` 容器），`PoseVariantSpec` 新增 `enter_clip` / `exit_clip`（`TransitionClipSpec { fps, frames }`），容器上限 `MAX_BLOB_COUNT` 提升至 `1024`。
  - 加载期仅保留压缩 WebP 过渡帧字节流，**零预解码 RGBA8**；播放过渡时按帧号变化单帧按需解码，并复用**唯一一张 OpenGL 过渡纹理槽（`clip_tex`，峰值仅多占 ~2.5 MB 显存）** 通过 `tex_sub_image_2d` 刷新，销毁期完整释放零泄漏。
- **丝滑状态机与零跳变交接**：
  - 过渡帧与静态原画共享同一张 `12×16` 脚底锚定呼吸视差网格，首尾各做 **2 帧 Smoothstep 接缝羽化**；播片与全身姿态期间严格压制 `master_weight = 0.0` 杜绝脸部 ROI 鬼影，回切 `Idle` 时无缝恢复眨眼与口型。
  - 支持 **`Idle -> Action`**、**`Action -> Idle`**（优先播真实回程 `exit_clip`，缺省自动倒放 `enter_clip`）以及 **`Action A -> Action B` 链式连播**（`1.45×` 轻快回中衔接 `1.25×` 起势），无过渡切片时优雅回退 **280ms Smoothstep 交叉淡入淡出 + Anticipation & Overshoot 二阶微弹跳**。

### 2. 随包内置「星语猫娘」v4 一镜到底全套活体（`gemini-starcat.microrig`）
- **从碎片化自动分层升级为 4K 原画零碎裂一镜到底**：
  - 以 `assets/v22/themes/gemini-starcat/gemini-starcat.microrig`（`20.91 MB`，`896×1280`，266 块 CRC32 自校验）替代旧版 `.soulrig`：包含 1 张 4K 衍生主图 + 7 张 ECC 亚像素锁位脸部 ROI（眨眼/半闭眼/笑眼/开口/半开口/微笑/脸红）+ 6 套同源定格姿态（`happy` 挥手翘尾 / `think` 歪头托腮 / `focus` 星盘专注 / `alert` 竖耳星火 / `shy` 害羞捧脸 / `sleepy` 抱尾打盹）+ **12 段双向共 252 帧 WebP 过渡短片**。
  - 同步补全 `src/web/avatars/gemini-starcat/` 完整 9 姿立绘包与 `manifest.json`，并更新 `tools/make-dist.mjs` 便携包硬断言为 `gemini-starcat.microrig`。

### 3. 独立开源 `.microrig` 打包自校验工具 & SoulRig v6 镜像
- **新增 `tools/pack-microrig.py`**：零硬编码路径 CLI，支持打包多姿态及 `enter_clip` / `exit_clip` 过渡帧目录为单文件 `.microrig` 容器（含路径穿越/符号链接拦截、CRC32 往返自校验、`--strict-pose-size` 与 `--inspect` 检视）。
- **SoulRig v6 & Plan A 镜像同步（`native/studio-rig/`、`src/soulrig_stage.rs`）**：同步合入零碎裂粘合绑定（`GlueBinding`）、2.5D/3D SDF 脸部阴影与零发白 4 层人脸锐度修复。

---

## 实测验收清单

- `native/agent-soul-desktop` `cargo test --offline`：**264 / 264 PASS**（0 warnings，含真机 266 块 `test_gemini_starcat_bundled_microrig_v4_loads_and_plays_clips` 与 4 项 MicroRig v4 流式/倒放/链式单测）
- `AgentSoulNative.exe`（`v2.4.3`）`--self-check --no-autostart`：**11 / 11 PASS**（8 套旗舰主题 + WCAG 2.1 门禁通过）
- `tools/pack-microrig.py --inspect gemini-starcat.microrig`：**266 块 CRC32 全通过，0 warnings**
- `tools/make-dist.mjs` 便携包 / 安装包 / 补丁包生成与整包校验：**PASS**（`findUserPathsInBinary` **0 hits**，POSIX `/` 路径 **0 反斜杠**）
- `.githooks/privacy-guard.mjs --staged`：**0 violations**
