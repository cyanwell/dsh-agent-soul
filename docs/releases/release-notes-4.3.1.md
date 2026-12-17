# AgentSoul v4.3.1 — 正式稳定版 / Stable

发布日期：2026-12-17  
分支轨：`ASstable`（正式稳定轨） & `v4main`  
附带移动端：`AgentSoul-Mobile-4.3.1-universal.apk`（`dev.agentsoul.mobile`，`arm64-v8a` + `x86_64`，16KB 页对齐，APK v2/v3 签名）

---

## 一、核心升级亮点

### 1. ECHO v4.3.1 五大纯数理通用检索升级与 17 系统同尺突破
- **分布锐度自适应跨通道融合（`src/db/echo-adaptive-fusion.mjs`）**：通过无量纲 Softmax 信息增益与稳健 $Z$-score 锐度自动识别跨语种/跨域嵌入坍缩，动态调制通道权重与高熵噪声半径，彻底根治平坦向量毒化；
- **双字段 Exact + Discounted Stem BM25F + 无截断全词 IDF 过滤**：补齐 120+ 通用英文停用词，精确表层高权支配轻词干折价（兼得形态召回红利同时避免超长语料碰撞），并落地严格单调永不饱和 `BM25 × IDF-Coord` 协调覆盖重排；
- **广义序数时间锚点因果截断（`src/db/echo-temporal.mjs`）**：解析中英文通用逻辑序数锚点（含中文数字至 999），在点时刻/截止查询下强制执行因果可见性截断 `seq <= N` 与紧凑打包，杜绝未来状态污染历史查询；
- **同尺 17 系统全量实测（共享 `BAAI/bge-small-zh-v1.5` 512d + SSLL `deepseek-v4.1-flash` `thinking=off`, `T=0`）**：
  - **T1 LongMemEval `R@5`**：`68.29% → 82.87%`（**+14.58 pp，登顶全 17 系统第一**，`Hit@5 = 95.00%`）；
  - **T5 BEAM 100K `R@8`**：`46.83% → 53.61%`（**+6.78 pp**）；
  - **T6 论文零文件重拼**：`54Q = 87.04%` / `WholePaper 5D = 98.06%` / **T6 E2E `75.0%`（+15 pp 断层第一）**；
  - **120Q 统一底模 E2E**：总准确率 `57.50%`（95% CI `[49.2%, 65.8%]`）、**拒答 F1 `55.56%`（全场第一）**、**误拒率 `30.61%`（全场最低）**、平均 Prompt Token 降 `5.6%`；
  - **六维综合能力指数**：`67.91% → 68.93%`（领先第二名扩大至 **+21.47 pp**，稳居实测 6 点帕累托前沿）；完整数据与诚实短板披露见 `docs/v4/echo-v43-academic-benchmark-paper.md`。

### 2. 第 13 旗舰主题「终末纪元 · Endfield」超级美化、2K P3R 专属壁纸与华丽切屏
- **2K 纯血 P3R 硬边赛璐珞终末纪元专属壁纸**：打造 `2048×1153` 终末纪元专属壁纸并直接绑定第 13 主题（黄金面部避让构图 + 四周战术暗角护栏 + 主题中心「终末纪元 P3R」一键芯片）；
- **420ms 三阶段「终末地 × P3R 战术光幕切屏」**：45° 工业亮黄×电光青双刃快门 + 警戒斜纹 → 24pt 点阵波纹 + 四象限准星 + 扇区代号角标 → `INSTRUMENT_SNAP` 阻尼锁止，结束后 **100% 回归 0Hz 静止守恒**（桌面单测 475/475 PASS，0 warnings）。

### 3. AgentSoul Core 响应加速与长程繁忙稳定性强化
- **`/api/health` 内外双层毫秒快车道**：`GET /api/health` 服务端处理 `P95 = 1.23ms`、`HEAD /api/health` `P95 = 0.01ms`；原生 `monitorEventLoopDelay` 实时守卫零唤醒开销；
- **高并发繁忙性能跃升**：全异步 `SessionStore.listAsync()` + 单飞行合并 + 静态资源热缓存 + `tailSeqCache` + 写穿 `listCache`，241 会话 + 6MB 大容器并发压测 RTT `P95` 降 **79.0%**、`P99` 降 **84.9%**（0 超时、0 误判离线）；
- **长程稳定与防泄漏**：6MB 容器发消息免整读（`store.load = 0`），SSE 取消 5 分钟默认强杀并增加 15s `: keepalive` 保活，全内存缓存表有界封顶（CUA 多跳隔离零退化），SQLite WAL 64MiB 上限 + 每 200 写自动非阻塞 `PASSIVE` checkpoint（41/41 压测与回归 PASS）。

---

## 二、测试基准与官网同步
- 官网全面重构 `benchmarks.html`（Unified Benchmark v4.0 唯一主展台 + 一键复现套件 `downloads/benchmark-kit-v4/`）与 `evolution.html`（`v1.0 → v4.3.1` 统一现代时间轴），同步全站手机端竖屏深度适配与 Android 手机版 APK 下载。

---

## 三、正式稳定版发行制品与 SHA-256 校验

| 制品文件名 | 大小 | SHA-256 |
|---|---:|---|
| `AgentSoul-Setup-4.3.1.exe` | 177,445,427 B (169.23 MiB) | `ce94d7ebbfbcc8a64941b5dd376379693f6c9517bd02b82966576c94648be647` |
| `AgentSoul-4.3.1-portable.zip` | 177,261,597 B (169.05 MiB) | `d26413f6b0a91f7d1fe94e31ff43f166e3deae98ac3753d4669063c9135e1015` |
| `AgentSoul-4.3.1-htmlpatch.zip` | 994,908 B (971.6 KiB) | `8f9ad4a6cd87d9e0a79a78e57fc16d534085048efdedbe11aa47b17e39552710` |
| `AgentSoul-Mobile-4.3.1-universal.apk` | 35,418,319 B (33.78 MiB) | `7257c500a1a4e41a266b1805c6decefece712ceb10408ce202857c393937d226` |
| `SHA256SUMS.txt` / `SHA256SUMS-4.3.1.txt` | 556 B | `2dc4e3b0564cc5eb6c0fafe187a16a80a1ee6ff136c3afbc4c8046fdfba51c78` |

- 桌面原生核心 `AgentSoulNative.exe` (`4.3.1`，`21,024,768 B`，SHA-256 `b0d52b80dbf2f980c4bb68add820b1e7d23b344f95b4fdfe4241ce4ab3274abc`)：`--self-check` 11/11 PASS，0 本机路径泄露。
- 手机安卓包 `dev.agentsoul.mobile` (`versionCode=431`, `versionName=4.3.1`)：26/26 `.so` 16KB 页对齐（`0x4000`），APK v2/v3 签名验签通过。
