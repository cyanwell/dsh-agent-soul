# ECHO v4 架构全景：全忆底座、三级神经反射弧与 Darwin-ECHO 进化降噪

> **设计哲学**：人脑因为生物突触容量有限，被迫走**「遗忘式压缩（Lossy Forgetting）」**；而数字 Agent 拥有近乎无限的持久化存储，ECHO 选择走一条与人脑本质不同的路——**「全忆永不删（Lossless Total Recall）+ 门控与进化降噪（Gated & Evolutionary Denoising）」**。
>
> 一手原文永远留在可按门牌回溯的记忆库里，绝不为了省事删掉历史；真正接受自然选择的，是每条记忆 **「在何时、以多快速度、是否有资格浮上意识桌面」** 的主动唤起权。

---

## 1. 为什么单靠稠密向量（Dense Vector）不够？

在实际百万级对话帧与跨月工程记忆的长期运行中，纯稠密向量检索存在 5 个结构性短板：

| 固有短板 | 真实线上症状 | ECHO v4 的对应解法 |
|---|---|---|
| **精确符号失明** | 版本号 (`v2.6.1` vs `v2.5.0`)、报错码 (`ECHO_VECTOR_STALE`)、函数名/路径在向量空间里挤在一起 | 三路动态权重 RRF（FTS5 词面 + 句窗向量 + 《墨》）+ 精确符号意图路由与加权 |
| **旧事实“诈尸”** | 已被新决策推翻的旧配置，与提问词面和语义高度相似，继续稳居 Top-1 | Schema v15 只追加旁路双时态表 `mo_ledger_supersede`，压制旧结论并自动顶出最新替代定论 |
| **否定与边界约束丢失** | “绝对禁止修改哪 8 个文件”与“允许修改”余弦相似度极近 | 否定/约束词意图检测 + 词面精确对齐 + 按需 Cross-Encoder (`bge-reranker-v2-m3`) 精排 |
| **Top-K 无关强推** | 语料库没有答案时，余弦相似度依然会硬凑出 5 条风马牛不相及的旧会话 | CRAG 三态自纠偏门控（`high / ambiguous / abstain`）+ 图脉冲 4 层止噪（DF 截断 + IDF + 逆度惩罚 + 斩断 2-hop 自激） |
| **跨会话多跳与冷热失衡** | 高频硬规则每次都要走慢检索；吵闹的旧记忆屡次误报却永远赖在上下文里 | **L0 / L1 / L2 三级神经反射弧** + **微观适应度自然沉降** + **Darwin-ECHO 双闸门权重进化** |

---

## 2. ECHO v4 四域存储与五层全景架构

ECHO 将记忆彻底拆分为 **「四域物理分层存储」** 与 **「五层在线决策与离线进化闭环」**：

```mermaid
flowchart TD
    Q["用户输入 / 会话回合"] --> L0["L0 脊髓反射弧 (echo-reflex.mjs, P95 0.31ms)"]
    L0 -->|"命中硬约束 / 精确符号 / 废止告警"| FAST["毫秒级短路直达 (附 supersededWarning)"]
    L0 -->|"未短路"| L1["L1 杏仁核直觉反射 (echo-hybrid-search.mjs, ~4-10ms)"]

    subgraph STORAGE["四域分层全忆底座 (原话永不删)"]
        S1["域 1 · 热主库 meta.sqlite (FTS5 + echo_words + mo_ledger + mo_ledger_supersede)"]
        S2["域 2 · 独立向量库 vectors.sqlite (BGE 句窗 int8 粗排 + Float32 精排 + Contextual Header)"]
        S3["域 3 · 唯一异构图库 echo-graph.db (5 类边 + 4 层止噪 HMM 图脉冲)"]
        S4["域 4 · 只读季度归档 archive/ (历史冷分片可随时按门牌回溯)"]
    end

    S1 --> L1
    S2 --> L1
    S3 -->|"4 层止噪图脉冲"| L1

    L1 --> FIT["微观适应度过滤 (echo-fitness.mjs: 屏蔽 L2_dormant)"]
    FIT --> CRAG{"CRAG 三态自纠偏门控"}
    CRAG -->|"high (高置信)"| OUT_HIGH["静默浮现至上下文"]
    CRAG -->|"ambiguous (弱相关)"| OUT_AMB["仅给轻门牌线索 (不灌正文)"]
    CRAG -->|"abstain (无证据)"| OUT_ABS["彻底闭嘴 (0 噪音)"]

    OUT_AMB -.->|"模型按需深潜"| L2["L2 海马体深潜回溯 (Top-30 + 全忆解冻)"]
    S4 -.-> L2
    L2 --> RERANK["P1 按需 Cross-Encoder 精排 (bge-reranker-v2-m3, GPU 自动回落 CPU)"]
    RERANK --> PROVENANCE["返回无截断一手原文 + 完整门牌溯源"]

    OUT_HIGH -->|"采纳 / 忽略反馈"| FIT
    subgraph DARWIN["Darwin-ECHO 离线竞争进化闭环"]
        BENCH["80 题 Golden Benchmark (第一裁判 · 客观硬分)"]
        JUDGE["LLM 判官双序盲评 (第二裁判 · AB/BA 防位置偏置)"]
        GENOME["优胜参数基因组 (echo-genome.json, 20 代一键回滚)"]
        BENCH -->|"客观提分 & 零硬回退"| JUDGE
        JUDGE -->|"净胜率 >= 55%"| GENOME
    end
    GENOME -.->|"热加载权重与阈值"| L1
```

### 四域物理存储分工（零分裂、零静音丢失）

1. **域 1 · 热主库 `meta.sqlite`（Schema v15）**：承载对话原文 `echo_words`（区分 `dialogue` / `injection` / `other`）、FTS5 全文倒排、`mo_ledger` 结构化记忆账本（受 `MO_APPEND_ONLY` 触发器只追加铁律保护），以及 v15 新增的只追加双时态旁路表 `mo_ledger_supersede`（记录 `old_mo_id → new_mo_id` 与 `valid_until`，绝不篡改历史行却能彻底防旧事实诈尸）。
2. **域 2 · 独立向量库 `vectors.sqlite`**：将大体积向量从热库剥离，读写自动路由至同目录 `vectors.sqlite`（半迁移过渡态提供带 `generation + content_hash` 严校的安全回退）；编码句窗时通过零 LLM 成本 `buildContextualWindowHeader()` 拼入脱敏上下文头，同时落库坐标 `char_start / char_end` 严格指向原文零偏移。
3. **域 3 · 异构图库 `echo-graph.db`**：维护 `adjacent` / `block_chain` / `mo_anchor` / `semantic_bridge` / `co_entity` 五类边，构图时强制执行注入模板过滤与单节点最大度数上限（`maxNodeDegree = 12`），消除百级出度的垃圾枢纽。
4. **域 4 · 季度只读归档 `archive/`**：冷数据按季沉淀，常态不拖慢热检索，显式按门牌或 L2 深潜时随时可读。

---

## 3. L0 / L1 / L2 三级神经反射弧：毫秒级分层决策

类比生物神经系统的「脊髓反射 → 杏仁核直觉 → 海马体深潜」，ECHO 按时间预算与确定性把唤起分成三级（[`src/db/echo-reflex.mjs`](../src/db/echo-reflex.mjs)）：

```mermaid
sequenceDiagram
    participant U as 用户消息
    participant L0 as L0 脊髓反射弧 (<5ms)
    participant L1 as L1 直觉反射 (10-35ms)
    participant L2 as L2 海马体深潜 (按需)

    U->>L0: 查常驻内存倒排 (硬约束 / 精确符号 / 废止告警 / L0 金牌记忆)
    alt 命中高确定性反射
        L0-->>U: 0.31ms 短路返回 (含 supersededWarning)
    else 未短路
        L0->>L1: 触发三路动态 RRF (FTS5 + 句窗向量 + 《墨》) + 适应度过滤
        L1->>L1: CRAG 三态门控 (high / ambiguous / abstain)
        alt high
            L1-->>U: 静默注入高置信证据 (~4-10ms)
        else ambiguous
            L1-->>U: 仅返门牌线索 (hintOnly)
        else abstain
            L1-->>U: 空结果闭嘴 (0 噪音)
        end
    end
    Note over U,L2: 仅当复杂多跳或模型显式回溯时触发 L2
    U->>L2: 放宽 Top-30 + 解冻 L2_dormant 冷全忆 + P1 ONNX 精排
    L2-->>U: 返回无截断一手原文与门牌溯源
```

### 各级实测延迟与职责

| 层级 | 模块 | 耗时预算 | 本机实测 | 核心职责 |
|---|---|---:|---:|---|
| **L0 脊髓反射弧** | `src/db/echo-reflex.mjs` | `< 5 ms` | **`P50 0.066ms / P95 0.312ms`** | 零 DB IO、零向量；专管硬红线、精确符号触发器、刚被废止的旧事实告警、以及适应度晋升的金牌记忆 |
| **L1 杏仁核直觉** | `src/db/echo-hybrid-search.mjs` | `10–35 ms` | **`~4.1–8.6 ms`** | 动态权重三路 RRF + 跨通道《墨》权威归一化 + 过滤已沉降记忆 + CRAG 三态自纠偏门控 |
| **L2 海马体深潜** | `echo-reflex.mjs` + `echo-reranker.mjs` | `50–250 ms`（按需） | 按需触发，不阻塞常规回合 | 解冻 `L2_dormant` 全忆原文，调用按需下载的 ONNX Cross-Encoder 精排与完整溯源 |

---

## 4. P0 混合检索引擎与图脉冲 4 层止噪

### 4.1 三路动态权重 RRF + 跨通道权威归一化
`classifyQueryIntent(query)` 自动解析查询意图并动态切分三路权重（`k = 60`）：
- **精确符号查询**（版本号 / 大写错误码 / 路径 / 函数名）：`FTS5 0.55 / Vector 0.25 / 《墨》 0.20` + 精确符号命中加权与未命中衰减；
- **纯语义查询**：`FTS5 0.25 / Vector 0.55 / 《墨》 0.20`；
- **时态/规则查询**：`FTS5 0.35 / Vector 0.30 / 《墨》 0.35`；
- **跨通道权威归一化**：由于现行《墨》仅存在于单通道而 `echo_words` 可同时叠加 FTS5+Vector 双通道，对高词面/符号命中的现行有效《墨》按双通道可达上限做归一化加权，而被 `mo_ledger_supersede` 废止的旧《墨》则施加 `0.25x` 压制并自动拉升最新替代结论。

### 4.2 图脉冲线索（`echo-graph-hmm.mjs`）4 层止噪
针对生产大库实测暴露的「高频泛词 + 2-hop 回声自激 + 错标注入枢纽」问题，落地 4 层防线：
1. **切词净化**：先按长度降序剥除多字功能短语与大库高频泛词，消灭错位 bigram 碎片；入口预过滤短寒暄与系统注入标记。
2. **动态 DF 截断 + IDF 缩放**：大库（`N >= 200`）下 `df / N > 3%` 或 `df > 4000` 的泛词硬熔断；只查 `content_class = 'dialogue'` 且排除当前会话自身 + 跨会话同文克隆去重。
3. **逆度惩罚 + 斩断 2-hop 回声自激**：按边权降序查询，对源节点施加 $1 / \sqrt{\max(1, \deg / 4)}$ 逆度惩罚并熔断 `deg > 40` 的非《墨》噪音枢纽；严禁 2-hop 回跳再给本轮种子叠加分数。
4. **宁缺毋滥终审 + 自动卸载**：要求 `matchedTerms >= 2`（或命中强专有实体）且候选原文与当前话题存在真实词面/实体重叠；话题切换阈值改为 `subgraphOverlap < 0.08`；连续 3 轮无视触发软阻尼后自动清空 `<runtime_tail>` 驻留链。

> **15.6 GB 真实记忆库（350,769 词节点）只读实测**：4 句泛化开发排查从原先 100% 误推风马牛不相及会话降至 **`0 误推`**（95–200ms），喂入真实专有话题（`TaNbMoWC4 / Rietveld / FullProf`）第 2 轮精准推送历史 Origin XRD 会话（`w = 0.864`）。

---

## 5. P1 硬件感知精排（安装包 0 体积增量）

针对不同用户的本机硬件差异，[`src/db/echo-reranker.mjs`](../src/db/echo-reranker.mjs) 与双端新手向导（桌面端 [`native/agent-soul-desktop/src/setup_wizard.rs`](../native/agent-soul-desktop/src/setup_wizard.rs) / Web 端 [`src/web/setup.html`](../src/web/setup.html)）实现**非阻塞硬件探测 + 智能三档推荐 + 白名单镜像按需安装**：

| 档位 | 推荐条件 | 精排模型 | 体积 | 推理策略 |
|---|---|---|---:|---|
| **`v2-m3`（强力首选）** | 独显 `>= 4 GB VRAM` 或 `>= 16 GB RAM 且 >= 8 核` | `BAAI/bge-reranker-v2-m3` (ONNX INT8) | ~550 MB | DirectML/CUDA GPU 优先，显存忙/OOM 无缝回落 CPU |
| **`base`（轻量省电）** | 无 4 GB+ 独显且 `>= 8 GB RAM` | `BAAI/bge-reranker-base` (ONNX INT8) | ~280 MB | 纯 CPU 稳定运行（Top-30 约 50–90ms） |
| **`off`（极简零下载）** | `< 8 GB RAM` 或离线环境 | 纯 P0 三路 RRF + CRAG | **0 MB** | 透明直通，端到端 `< 10ms` |

---

## 6. Darwin-ECHO：微观自然选择 + 宏观 LLM 判官竞争进化

### 6.1 微观层：记忆适应度与自然沉降（[`src/db/echo-fitness.mjs`](../src/db/echo-fitness.mjs)）
每条参与主动唤起的记忆节点拥有 `fitness ∈ [0.0, 1.0]` 与生态位 `tier ∈ { L0_reflex, L1_active, L2_dormant }`：
- **正向晋升**：被回复引用、用户采纳或 LLM 判官判胜 → 适应度上升；满足 `fitness >= 0.82 && wins >= 3` 自动晋升至 **L0 脊髓反射弧**；
- **负向沉降**：连续 3 次被无视、被点忽略或触发 `superseded` → 自动沉降到 **`L2_dormant`**（立即移出 L0 且不再干扰 L1 主动唤起，**但 SQLite 原话零删除，L2 深潜永远可找回**）；
- **时间衰减**：7 天宽限期 + 30 天半衰期温和回归基线，同时豁免硬红线约束。

### 6.2 宏观层：双裁判权重竞争进化（[`src/db/echo-evolution.mjs`](../src/db/echo-evolution.mjs) & [`tools/darwin-echo-evolve.mjs`](../tools/darwin-echo-evolve.mjs)）

```mermaid
flowchart LR
    P["父代参数基因组 (DEFAULT / active)"] --> M["受约束变异 & 交叉 (盒约束单纯形 + CRAG 不变量)"]
    M --> C["候选子代种群"]
    C --> G1{"第一裁判: 80 题 Golden Benchmark"}
    G1 -->|"客观分未提升 / 任意子项硬回退"| REJECT1["直接淘汰"]
    G1 -->|"客观分净胜 & 0 硬回退"| G2{"第二裁判: LLM 判官双序盲评 (可选)"}
    G2 -->|"AB 与 BA 矛盾 (位置偏置) -> tie"| REJECT2["拦截晋级"]
    G2 -->|"净胜率 >= 55% & 强脱敏校验通过"| WIN["原子落盘 echo-genome.json 热生效 (保留 20 代一键回滚)"]
```

- **防位置偏置盲评**：送给 LLM 判官的每道抽样题都进行 **A-vs-B 与 B-vs-A 正反双序置换**；若模型只因位置偏爱而给出矛盾胜负，系统直接标 `positionBiasDetected: true` 并强判 `tie`，从机制上封死假提升。
- **预算与隐私铁律**：默认绝不私自联网烧钱（需显式开启 `--with-llm-judge` 或注入判官），送评文本强制走 `PUBLIC_VIEWER` 隐私脱敏并硬限单轮评测题数上限。

---

## 7. 80 题 Golden Benchmark 实测演进成绩单

所有核心数字均由可复现离线基准 [`tools/echo-golden-benchmark.mjs`](../tools/echo-golden-benchmark.mjs)（80 题 = 精确符号 / 旧事实覆写 / 否定约束 / 2-hop 多跳 / 负样本弃权，每类 16 题）实测产出：

| 核心指标 | Legacy 纯向量基线 | Hybrid P0（默认基因） | **Darwin-ECHO 8 代进化冠军** | 累计总提升 |
|---|---:|---:|---:|---:|
| **`Recall@5`** | 51.6% | 82.8% | **90.6%** | **+39.0pp** |
| **`MRR@10`** | 35.0% | 70.4% | **71.5%** | **+36.5pp** |
| **`StaleFactSuppressionRate`** | 18.8% | 62.5% | **62.5%** | **+43.7pp** |
| **`NegationTop1Acc`** | 37.5% | 100.0% | **100.0%** | **+62.5pp** |
| **`AbstainPrecision`（负样本弃权）** | 0.0% | 81.3% | **81.3%** | **+81.3pp** |
| **`FalseAbstainRate`（误弃权，越低越好）** | 0.0% | 7.8% | **6.25%** | 进化再降 **-1.56pp** |
| **`P95LatencyMs`** | 3.6 ms | 8.6 ms | **10.1 ms** | 远低于 30ms 红线 |
| **Objective Fitness [0–100]** | — | 73.26 | **76.66** | **+3.40** |

---

## 8. 源码与工具索引（快速复现）

| 能力 | 文件路径 | 一键命令 |
|---|---|---|
| 三路动态 RRF + CRAG | `src/db/echo-hybrid-search.mjs` | `node --test test/v262-echo-p0-hybrid-memory.test.mjs` |
| 双时态废止旁路链 | `src/db/schema.mjs` (v15) / `src/db/ledger-service.mjs` | `node tools/mo-ledger-import-selftest.mjs` |
| 三级反射弧 & 微观适应度 | `src/db/echo-reflex.mjs` / `src/db/echo-fitness.mjs` | `node --test test/v262-echo-reflex-fitness.test.mjs` |
| P1 硬件感知精排按需管理 | `src/db/echo-reranker.mjs` / `src/web/reranker-http.mjs` | `node --test test/v262-echo-reranker-hardware.test.mjs` |
| 图脉冲 4 层止噪 | `src/db/echo-graph-hmm.mjs` / `src/db/echo-graph-builder.mjs` | `node --test test/v262-plugin-ui-and-graph-pulse.test.mjs` |
| 80 题 Golden Benchmark | `tools/echo-golden-benchmark.mjs` | `node tools/echo-golden-benchmark.mjs --mode=compare` |
| Darwin-ECHO 竞争进化 CLI | `src/db/echo-evolution.mjs` / `tools/darwin-echo-evolve.mjs` | `node tools/darwin-echo-evolve.mjs --generations=8 --dry-run` |

> 给社区开发者的核心启发：**不要把记忆系统当成“越来越大的向量垃圾桶”，也不要靠删数据来假装清爽。把「全忆持久化」和「唤起权限的自然选择」解耦，用毫秒级反射弧兜底确定性，用 CRAG 守住宁缺毋滥的静默红线，再用客观基准 + 盲评 LLM 判官驱动权重持续进化——这才是数字生命体记忆架构的长期答案。**
