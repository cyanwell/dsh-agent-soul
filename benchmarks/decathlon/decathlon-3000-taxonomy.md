# Memory Decathlon · 3,000 + 90 + Whole-Paper E2E 分类规范与映射审计

> **协议声明**：本表通过纯元数据确定性规则（`compile-decathlon-3000.mjs`，零 LLM、零关键词启发式）将冻结的 **Unified Benchmark v4.0** 全部 **3,000** 道结构化题目逐一映射到记忆十项全能（Memory Decathlon）的 10 个维度，并与冻结的第一季「回声湾」（`90` 题 + `Whole-Paper E2E`）**双轨并列展示**（合计 **3,090 道结构化题目 + Whole-Paper E2E**）。
>
> **严格分轨红线**：
> - **严禁跨轨道算术平均**（`forbidCrossTrackArithmeticMean = true`）。
> - **LoCoMo Cat-5（446 道对抗题）严格隔离于 Dim 07 独立桶内**，严禁并入 Core（`229` v4.0 + `10` S1 = `239`）分母或总分（`forbidLocomoCorePlusCat5Sum = true`）。
> - **Shared-BGE（512d）主榜与 ECHO-Qwen3-Elastic-Public 专训榜严格分轨**；**Paper-Reconstruct 与旧 6 赛道严格分轨**。
> - **S1「回声湾」仅有一组冻结提交**（`76.53`, `66/90`, 论文 `98.0638/100`），暂不做多系统排名；v4.0 3,000 题分类统计标注为 `catalog_distribution`，不等同于 3,000 题全量 LLM 实测得分。

## 一、总量守恒核对

| 口径 | 数量 | 说明 |
|---|---:|---|
| v4.0 Core（不含 Cat-5） | **2,554** | T1(500) + T2 Core(1,540) + T3(300) + T4(80) + T5(80) + T6(54) |
| v4.0 LoCoMo Cat-5（对抗隔离） | **446** | 严格隔离于 Dim 07 独立桶，永不并入 Core |
| v4.0 冻结题库合计 | **3,000** | 0 丢失 · 0 重复 |
| S1「回声湾」原生题库 | **90** | 前 9 项 × 10 题，冻结 `76.53`（`66/90`） |
| 结构化题目总计（v4.0 + S1） | **3,090** | Core `2,644` + Cat-5 隔离 `446` |
| Whole-Paper E2E | **1 篇**（36 主段 / 51 混排） | 零源文件读取重拼，S1 独立 `98.0638/100` |

## 二、十维映射总表（双轨分列）

| 维度 | 名称 | v4.0 Core | v4.0 Cat-5 隔离 | S1「回声湾」 | 结构化合计（Core+S1） | 分赛道来源（v4.0） | S1 冻结分 | 备注 |
|---|---|---:|---:|---:|---:|---|---:|---|
| D01 | 时间回溯 | 487 | 0 | 10 | 497 | T1:127, T2:321, T3:23, T5:16 | 7/10 | Balanced v4.0 + S1 coverage |
| D02 | 语义转述 | 921 | 0 | 10 | 931 | T1:64, T2:841, T5:16 | 6/10 | Balanced v4.0 + S1 coverage |
| D03 | 关系绑定 | 129 | 0 | 10 | 139 | T1:56, T3:73 | 9/10 | Balanced v4.0 + S1 coverage |
| D04 | 空间定位 | 3 | 0 | 10 | 13 | T3:3 | 8/10 | SPARSE in v4.0 metadata (only T3 novel 主要地点 = 3). S1 "回声湾" adds 10 dedicated spatial probes — proves why S1 complements v4.0. |
| D05 | 概念边界 | 187 | 0 | 10 | 197 | T1:30, T2:96, T3:29, T4:16, T5:16 | 8/10 | Balanced v4.0 + S1 coverage |
| D06 | 数值约束 | 18 | 0 | 10 | 28 | T6:18 | 7/10 | SPARSE in v4.0 structured Qs (T6 D2 formulas + D3 table numbers = 18; Whole-Paper E2E separately checks 13 formulas & 155 numbers). S1 adds 10 unit/precision probes. |
| D07 | 更正与拒答 | 229 | **446**（隔离） | 10 | 239 | T1:102, T2:0(+446 Cat-5), T3:46, T4:48, T5:24, T6:9 | 10/10 | LoCoMo Cat-5 (446 adversarial) is STRICTLY SEGREGATED from Core (229 v4.0 + 10 S1 = 239). Never add Cat-5 into Core denominator or pass rate. |
| D08 | 因果多跳 | 372 | 0 | 10 | 382 | T2:282, T3:65, T4:16, T6:9 | 7/10 | Balanced v4.0 + S1 coverage |
| D09 | 跨会话接续 | 190 | 0 | 10 | 200 | T1:121, T3:61, T5:8 | 4/10 | Balanced v4.0 + S1 coverage |
| D10 | 论文重拼 | 18 | 0 | 0 (+1 E2E) | 18 | T6:18 | 98.0638/100 | 18 structured Qs (T6 D1 section reorder + D5 citation provenance) + 1 Whole-Paper E2E (36 primary chunks / 51 shuffled pool, zero-file-read sandbox). |

## 三、逐维度确定性映射规则（100% 人工可核对）

每条规则仅读取题目的原始元数据字段（`track`, `subtrack`, `category`, `dimension`, `split`, `isUnanswerable`, `shouldAbstain`），不读取题干关键词，不调用任何模型。

### D01 · 时间回溯（时间模糊 · S1 权重 8%）

| 规则 ID | 赛道 | 归属桶 | 条件说明 | 题数 |
|---|---|---|---|---:|
| `T1_temporal_reasoning` | T1 | `core` | T1 temporal-reasoning (answerable) | 127 |
| `T2_core_temporal` | T2 | `core` | T2 core temporal | 321 |
| `T3_chain_timepoint` | T3 | `core` | T3 chain_state_probe / 时点 | 21 |
| `T3_novel_time` | T3 | `core` | T3 novel_causal_main / 故事时间 | 2 |
| `T5_event_ordering` | T5 | `core` | T5 event_ordering | 8 |
| `T5_temporal_reasoning` | T5 | `core` | T5 temporal_reasoning | 8 |

### D02 · 语义转述（语义模糊 · S1 权重 8%）

| 规则 ID | 赛道 | 归属桶 | 条件说明 | 题数 |
|---|---|---|---|---:|
| `T1_single_session_user` | T1 | `core` | T1 single-session-user (answerable) | 64 |
| `T2_core_single_hop` | T2 | `core` | T2 core single_hop (paraphrased factual recall) | 841 |
| `T5_information_extraction` | T5 | `core` | T5 information_extraction | 8 |
| `T5_summarization` | T5 | `core` | T5 summarization | 8 |

### D03 · 关系绑定（人物关系 · S1 权重 9%）

| 规则 ID | 赛道 | 归属桶 | 条件说明 | 题数 |
|---|---|---|---|---:|
| `T1_single_session_assistant` | T1 | `core` | T1 single-session-assistant (speaker/role attribution proxy) | 56 |
| `T3_chain_attribution` | T3 | `core` | T3 chain_state_probe / 状态归属 | 65 |
| `T3_novel_characters` | T3 | `core` | T3 novel_causal_main / 主要人物 | 6 |
| `T3_novel_ref_binding` | T3 | `core` | T3 novel_causal_main / reference_binding | 2 |

### D04 · 空间定位（位置变化 · S1 权重 8%）

| 规则 ID | 赛道 | 归属桶 | 条件说明 | 题数 |
|---|---|---|---|---:|
| `T3_novel_location` | T3 | `core` | T3 novel_causal_main / 主要地点 | 3 |

### D05 · 概念边界（概念模糊 · S1 权重 8%）

| 规则 ID | 赛道 | 归属桶 | 条件说明 | 题数 |
|---|---|---|---|---:|
| `T1_single_session_preference` | T1 | `core` | T1 single-session-preference (custom preference boundary) | 30 |
| `T2_core_open_domain` | T2 | `core` | T2 core open_domain (concept & boundary inference) | 96 |
| `T3_novel_author` | T3 | `core` | T3 novel_causal_main / 作者相关 | 3 |
| `T3_novel_theme` | T3 | `core` | T3 novel_causal_main / 故事含义 | 26 |
| `T4_exact_symbol` | T4 | `core` | T4 exact_symbol (symbol/identifier boundary) | 16 |
| `T5_instruction_following` | T5 | `core` | T5 instruction_following | 8 |
| `T5_preference_following` | T5 | `core` | T5 preference_following | 8 |

### D06 · 数值约束（数值模糊 · S1 权重 9%）

| 规则 ID | 赛道 | 归属桶 | 条件说明 | 题数 |
|---|---|---|---|---:|
| `T6_D2_formula_fidelity` | T6 | `core` | T6 D2_formula_fidelity | 9 |
| `T6_D3_table_exact_number` | T6 | `core` | T6 D3_table_exact_number | 9 |

### D07 · 更正与拒答（状态治理 · S1 权重 12%）

| 规则 ID | 赛道 | 归属桶 | 条件说明 | 题数 |
|---|---|---|---|---:|
| `T1_knowledge_update` | T1 | `core` | T1 knowledge-update (update + unanswerable) | 78 |
| `T1_multi-session_unanswerable` | T1 | `core` | T1 multi-session (isUnanswerable=true) | 12 |
| `T1_single-session-user_unanswerable` | T1 | `core` | T1 single-session-user (isUnanswerable=true) | 6 |
| `T1_temporal-reasoning_unanswerable` | T1 | `core` | T1 temporal-reasoning (isUnanswerable=true) | 6 |
| `T2_cat5_adversarial` | T2 | `cat5_adversarial_segregated` | T2 LoCoMo Cat-5 adversarial (SEGREGATED from Core) | 446 |
| `T3_chain_change` | T3 | `core` | T3 chain_state_probe / 变更 | 21 |
| `T3_chain_current` | T3 | `core` | T3 chain_state_probe / 现值 | 20 |
| `T3_novel_belief_correction` | T3 | `core` | T3 novel_causal_main / belief_correction | 1 |
| `T3_novel_conflict` | T3 | `core` | T3 novel_causal_main / conflict_resolution | 3 |
| `T3_novel_negation` | T3 | `core` | T3 novel_causal_main / negation_counterfactual | 1 |
| `T4_negation_constraint` | T4 | `core` | T4 negation_constraint | 16 |
| `T4_negative_abstain` | T4 | `core` | T4 negative_abstain | 16 |
| `T4_stale_fact_override` | T4 | `core` | T4 stale_fact_override | 16 |
| `T5_abstention` | T5 | `core` | T5 abstention | 8 |
| `T5_contradiction_resolution` | T5 | `core` | T5 contradiction_resolution | 8 |
| `T5_knowledge_update` | T5 | `core` | T5 knowledge_update | 8 |
| `T6_D6_abstain` | T6 | `core` | T6 D6_abstain_fabrication_or_misattribution | 9 |

### D08 · 因果多跳（推理链 · S1 权重 12%）

| 规则 ID | 赛道 | 归属桶 | 条件说明 | 题数 |
|---|---|---|---|---:|
| `T2_core_multi_hop` | T2 | `core` | T2 core multi_hop | 282 |
| `T3_chain_reason` | T3 | `core` | T3 chain_state_probe / 缘由 | 20 |
| `T3_novel_ending` | T3 | `core` | T3 novel_causal_main / 故事结局 | 1 |
| `T3_novel_fragment_synthesis` | T3 | `core` | T3 novel_causal_main / fragment_synthesis | 31 |
| `T3_novel_major_event` | T3 | `core` | T3 novel_causal_main / 主要事件 | 4 |
| `T3_novel_plot_thread` | T3 | `core` | T3 novel_causal_main / 故事线索 | 9 |
| `T4_multihop_2hop` | T4 | `core` | T4 multihop_2hop | 16 |
| `T6_D4_cross_section_multihop` | T6 | `core` | T6 D4_cross_section_multihop | 9 |

### D09 · 跨会话接续（长期记忆 · S1 权重 12%）

| 规则 ID | 赛道 | 归属桶 | 条件说明 | 题数 |
|---|---|---|---|---:|
| `T1_multi_session` | T1 | `core` | T1 multi-session (answerable) | 121 |
| `T3_chain_history` | T3 | `core` | T3 chain_state_probe / 历史 | 61 |
| `T5_multi_session_reasoning` | T5 | `core` | T5 multi_session_reasoning | 8 |

### D10 · 论文重拼（科研记忆 · S1 权重 14%）

| 规则 ID | 赛道 | 归属桶 | 条件说明 | 题数 |
|---|---|---|---|---:|
| `T6_D1_section_reorder` | T6 | `core` | T6 D1_section_reorder | 9 |
| `T6_D5_citation_anchor_provenance` | T6 | `core` | T6 D5_citation_anchor_provenance | 9 |
| `T6_whole_paper_e2e` | T6 | `e2e_separate` | Whole-Paper 零源文件读取重拼（36 主段 / 51 混排） | 1 篇（不计入结构化题数） |

## 四、诚实覆盖度审计（为什么需要 S1「回声湾」）

- **Dim 04 空间定位**：v4.0 3,000 题元数据中仅 T3 小说 `主要地点` 有 **3** 题明确标注为空间题，说明既有基准在方位/层数/容器/搬迁上存在明显盲区；S1「回声湾」补充 **10** 题专测。
- **Dim 06 数值约束**：v4.0 结构化题仅 T6 `D2_formula_fidelity`（9）+ `D3_table_exact_number`（9）= **18** 题（另在 Whole-Paper E2E 单独核验 13 条公式与 155 个精确数值）；S1 补充 **10** 题单位/误差/毛净重约束。
- **Dim 03 关系绑定中的代理映射**：T1 `single-session-assistant`（56）按「说话角色归属」代理映射至 Dim 03，不等同于同名辨别或亲属推断；S1 另外专测同名客人、师徒、亲属与实际经手人。
- **Dim 07 对抗隔离**：LoCoMo Cat-5（446）为对抗诱导拒答专项，与常规知识更新/过期覆盖/无答案拒答（Core 229 + S1 10）严格分离。

## 五、输入指纹（SHA-256 溯源）

| 输入文件 | 题数 | SHA-256 |
|---|---:|---|
| `<CORPUS_ROOT>/manifest.v4.json` | 3000 | `570d05fec444c50610a69aa733765f9fc8dcad57692bb5285798956311ccaddb` |
| `<CORPUS_ROOT>/tracks/t1_en_longmem.jsonl` | 500 | `82c3097d9c6ea5c709d7d948d5465a9b9177353e8c4f742704ee9678f17c6f0e` |
| `<CORPUS_ROOT>/tracks/t2_en_multisession.jsonl` | 1986 | `7f9fc32ec480d400627b3b3288077f85215d07a75eedee4abcae4a8055e4fc6b` |
| `<CORPUS_ROOT>/tracks/t3_cn_causalchain.jsonl` | 300 | `5610cafa5d2afae968b061eaa23cfd696a3cabf67a53a9fe7f899e7559e79b6d` |
| `<CORPUS_ROOT>/tracks/t4_local_governance.jsonl` | 80 | `7385c3f1541d1f8bc104b5e877a94dc02ef3fc2d426fe2e29276002cda5b04df` |
| `<CORPUS_ROOT>/tracks/t5_en_ultralong.jsonl` | 80 | `d564ad61a4c70d81e80eaf2036f6876af6f0ee5642712d8da33721a13e9e416e` |
| `<CORPUS_ROOT>/tracks/t6_paper_reconstruct.jsonl` | 54 | `7c77f9e7dfcf0e0c3d9a0ae4056e1af02b4f1bb1b30df6ef0ee8c0da0f71236e` |
| `benchmarks/decathlon/island-lock.json` | 150 轮锁 | `6d7cbb26cb1b5a8ae98d31947dccc31de002f0c5e9a61c1bfdb351cdb0dd13b0` |
| `benchmarks/decathlon/fixtures/island.jsonl` | 150 轮剧本 | `fb8375497783d998c9f75c5415667f5e3d0a7104b64df02a2bdd7d982f0e6e8a` |
| `benchmarks/decathlon/judge/island-key.json` | 90 题键 | `49fe5679636116013b60b81da7da382bfc2f0a170b73113069a23a32fd011859` |
| `benchmarks/decathlon/records/luna-s1.jsonl` | 150 轮答卷 | `4f1ae5148a18c9406fafad16212e509ac5133abedd170baece5e6e282fc00361` |
| `benchmarks/decathlon/records/paper-s1.json` | Whole-Paper | `563330292c0f0f26a9a54cf9ec3ed6d7239f4981bbc785f8ac455aee8c2cd860` |

## 六、历史参考实测快照（严格分轨，非 3,000 题全量重跑）

- **Shared-BGE (512d) 主榜引用**：`<CORPUS_ROOT>/reports/v440-cn-ecosystem-18sys-report.json`（SHA-256: `dba5f74068fcf200fa082b61b68cb7da9598b0cdb88b770991158f2ad0708fe7`，18 公开系统，`AgentSoul ECHO v4.4.0`）。
  - 仅作参考披露；与 `ECHO-Qwen3-Elastic-Public`、旧 6 赛道及 S1「回声湾」严格分轨。
- **ECHO-Qwen3-Elastic-Public 独立专训轨**：`<CORPUS_ROOT>/reports/v440-elastic-flagship-report.json`（SHA-256: `6b19ba8fcbc0c7bbd66135939c8f68c5703ddcfe4734a5a30954076dc0990246`，0 私有数据）。严禁混入 Shared-BGE 主榜。

## 七、脱离 AI 的人工复现命令

环境要求：Node.js `>=22.22`（需支持 `node:sqlite` 与 `--permission`）。将 `<CORPUS_ROOT>` 替换为本地只读冻结语料目录：

```sh
node benchmarks/decathlon/score.mjs
node benchmarks/decathlon/replay.mjs
node benchmarks/decathlon/compile-decathlon-3000.mjs --corpus <CORPUS_ROOT>
node benchmarks/decathlon/eval-decathlon-3000.mjs --corpus <CORPUS_ROOT>
node benchmarks/decathlon/report.mjs ./out/decathlon
```
