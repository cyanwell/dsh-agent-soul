# AgentSoul 官方与社区主题库 (`themes/`)

本目录是 `AgentSoul`（`v4main`）的**官方原生 8 主题与社区投稿主题唯一权威存放地**。
在 AgentSoul 桌面端 **「皮肤中心（Theme Center）」** 完成主题设计后，可一键打包为 `.soultheme` 分享给他人直接导入，也可以一键生成标准投稿目录并向本仓库 `v4main` 分支提交 PR！

---

## 目录结构规范

```text
themes/
├── README.md                  # 本指南
├── registry.json              # 主题索引（由 tools/sync-themes-repo.mjs 自动校验生成）
├── _template/                 # 社区作者开箱复制模板
│   └── manifest.json
├── abyssal-biolume/           # 原生主题 04 · 深海鲸歌
├── obsidian-prism/            # 原生主题 01 · 玄曜棱镜
├── spatial-astral-study/      # 原生主题 02 · 星穹液璃书房
├── neo-celadon-editorial/     # 原生主题 03 · 天青宋韵宣纸
├── sunlit-conservatory/       # 原生主题 08 · 白昼温室手账
├── astrolabe-lattice/         # 原生主题 09 · 星盘仪轨
├── golden-dusk-study/         # 原生主题 10 · 暖暮书房
├── gemini-starcat/            # 原生主题 11 · 星猫双子
├── p3r-reload/                # 社区精选 C1 · 午夜电青（MIT · AgentSoul P3R Reload Contributors）
├── horizon-porcelain/         # 社区精选 C2 · 视界瓷白（MIT · HORIZON Contributors）
└── horizon-void/              # 社区精选 C3 · 事件视界（MIT · HORIZON Contributors）
```

---

## 社区主题 PR 投稿红线（提交前自动体检）

1. **目录与 ID 规范**：
   - 文件夹名必须与 `manifest.json` 内的 `id` 完全一致，仅限小写字母、数字、`-`、`_`（`^[a-z0-9][a-z0-9_-]{0,63}$`），禁止覆盖原生 8 主题 ID。
   - `schema` 必须为 `"agentsoul.theme/v1"`。
2. **WCAG 2.1 AA 可读性门禁**：
   - 主文字 (`text.primary`)、次级文字 (`text.secondary`)、弱化文字 (`text.muted`) 与主强调色 (`accent.primary`) 在对应卡片底色上均须通过对比度检测（`>= 4.5:1`）。
3. **体积红线（防止把 `v4main` Git 仓库撑胖）**：
   - **纯轻量视觉主题（`manifest.json` + 缩略预览图 `preview.png/webp` + 可选轻量背景图）总大小必须 `<= 2 MB`**，直接提交进 `themes/<slug>/` 目录。
   - **带大型活体舞台资产（如 20–30 MB 的 `.microrig` v4 一镜到底动作包或 4K 壁纸）**：**禁止**把 `.microrig` 二进制直接提交进 git 历史！请在 `manifest.json` 的 `externalAssets` 字段中填写 GitHub Release 附件链接与 `sha256` 校验和：
     ```json
     "externalAssets": {
       "microrig": {
         "filename": "my-theme.microrig",
         "url": "https://github.com/<user>/<repo>/releases/download/v1.0.0/my-theme.microrig",
         "sha256": "<64-hex>",
         "sizeBytes": 21900000
       }
     }
     ```
4. **隐私与安全零容忍**：
   - `manifest.json` 及所有文本资产中严禁包含本机绝对路径（如 `C:\Users\...`、`/Users/...`）、个人真实姓名或任何 API Key / Token。

---

## 三步提交社区主题 PR

1. 在 AgentSoul 皮肤中心点击 **「一键打包 / 投稿社区 PR」**（自动完成 Schema + WCAG + 2 MB 体积 + 隐私体检并导出 `themes/<slug>/` 与 `PR_TEMPLATE.md`）；
2. 将导出的 `themes/<slug>/` 复制到你 Fork 的 `dsh-agent-soul` 仓库 `themes/` 目录下，运行校验：
   ```bash
   node tools/sync-themes-repo.mjs --check
   ```
3. 推送分支并向 `cyanwell/dsh-agent-soul` 的 **`v4main`** 分支发起 Pull Request！
