# 雾港接力 · 记忆十项全能 S2

[官网题库与横评](https://agentsoul.ink/benchmarks)　·　[题目](https://agentsoul.ink/downloads/decathlon-s2/queries.jsonl)　·　[场景记录](https://agentsoul.ink/downloads/decathlon-s2/documents.jsonl)　·　[独立判分键](https://agentsoul.ink/downloads/decathlon-s2/judge.jsonl)

本目录保留生成器、适配器、判分程序和配置登记表。所有数据为中英文模板生成的虚构对话。没有采集个人聊天。S2 与首季题型、权重、模型和分母均不同，不能直接比较两季分数。

## 分母

1. 主赛来自 100 个互相隔离的场景。每个场景含三段各 50 条的历史、十个并行任务和 100 个问题。所有问题都在历史结束后发出，问题和答案不写回检索库。每项恰好 1,000 题，其中中文 800、英文 200。场景共享模板。报告按整个场景重采样，不将 10,000 题视作独立真实用户。
2. 练习库保留旧题库中的 2,554 个核心题号，按题型分层补充 7,446 道合成题。主赛也包含这 7,446 题。446 道 LoCoMo Cat-5 另列。三组去重后有 13,000 个题号。原题库的第三方原文、答案与私有会话不进入外部答题流程。
3. D10 检查微型科研记录的片段排序、样本数与数值。隔离原稿的整篇论文重拼另跑首季兼容性验证。两类分数不能混算。
4. 这是历史结束时的离线问答。每段最后几条集中在手稿片段，最近六条的窗口无法覆盖跨期请求。窗口参考线的结果具有强烈的位置效应。它不能代表连续对话时的窗口能力。

## 防止泄漏与同题比较

- 题库指纹在 `protocol.json` 中，所有运行器在使用前校验。检索输入只有不透明编号、时间顺序、会话、场景、题干、可见原话及独立生成的向量。判分键不进入检索或答题输入。插件不是受信裁判，在独立临时库里运行时不要给它们模型密钥。
- 系统按自身机制选最多 6 条原话。候选必须在当前场景中、指向实际记录且不重复。不使用检索出的生成摘要替代原话。预计算向量的语义坐标由同一 ONNX 模型和同一字节序的矩阵提供。纯词法系统两轮都正常执行。关闭需要在线模型才能完成的写入抽取。测量的是登记路径，不代表各项目所有产品形态。
- 共享配置使用 BGE-small-zh-v1.5（512 维）。本机配置使用 Qwen3 Embedding 0.6B INT8（1,024 维）。条件名代表向量输入，插件不支持向量时保留其原生实现。运行器逐场独立建库，保留原 ID 与跨会话顺序。检索延迟不计离线编码、外部答题或网络。各进程可并行运行，负载有波动，耗时仅作诊断。
- 统一答题模型为 DeepSeek Flash。题目与证据按原时序呈现，证据序号指历史位置。不会提供方案名、分类、标准答案或检索名次。同样题号、完全相同原文与时序、同一答题配置的输入只生成一次，消除相同输入的重复采样差异。每个批次最多 15 个互相独立的场景，不把同一段历史的多个问题放在一个请求里。批次顺序仍可能影响生成。
- 答案按规范化字段顺序完整匹配，多字段用竖线分隔。未知字段写问号。按统一规则容忍有限的单位后缀、大小写和空白。额外断言、格式损坏或漏答均不补分。至少一组必要原话全部入选，且答案匹配，才算通过。每个维度 10 分。缺少运行记录不出完整分数。程序只自动核对字段和原件，不声称证明了外部模型的内在推理过程。
- 主要配置、其他模式、经典参考线和上次版本分组展示。每个项目的主配置在答题前确定。主分并列同名次，不按实测结果择优挑选模式。另按 100 个场景做 2,000 次整体区组重采样，给出描述性 95% 区间。实际本机模型复验使用单独标识，不能混入统一答题排名。

## 离线重建

从本目录运行，使用 Node 22.22 或兼容环境。将环境路径改为自己的目录。建议在独立工作副本执行。生成器和核分器只用 Node 内置模块，Python 适配器还需要相应项目的依赖。

```sh
node generate.mjs ./work/corpus
node build-bank.mjs /path/to/decathlon-v1/questions.json ./work/corpus ./work/bank
node --test ../../../test/preview2-decathlon.test.mjs ../../../test/preview2-reflex-lab.test.mjs
```

旧索引来自 [冻结题号文件](https://agentsoul.ink/downloads/decathlon-v1/questions.json)。可从 [校验清单](https://agentsoul.ink/downloads/decathlon-s2/SHA256SUMS.txt) 比对生成字节。

## 参测环境

`registry.json` 列出 37 个配置的仓库、具体提交或已安装包版本。`activeArms` 包含 25 个主参测配置、一个版本对照和四条基线。另有七种模式不参与主榜次序。按对应项目许可证取得源代码，不把第三方程序复制进客户端。仓库路径均指解压后项目根。

- `BENCH_ROOT/cn-plugins` 使用旧 `benchmarks/v4/cn-ecosystem` 目录约定，放置 dsh-local-memory、dsh-memory、dsh-meow-memory、dsh-mnemon、memory-eternal、memory-lancedb-pro、memsearch、mneme、ReMe、SimpleMem 和 StrataGate。
- `BENCH_EXTERNAL_REPOS` 放置 then-later、SynapseVault、dsh-memu-memory。`MNEMON_BIN` 指向 mnemon 0.2.9。第三方项目托管的可选统计和联网功能应关闭。
- `work/thirdparty` 放置 whale-memory、surfcore、dsh-fish-memory、dsh-soul-memory、dsh-auto-memory、memory-brain、scope-recall-hermes、dsh-prime-memory。dsh-soul v3.0.0 放置在 `work/pin/dsh-soul`。Prime 混合检索需要 sqlite-vec 0.1.9 及合适的系统二进制文件。
- Python 桥接复用 `benchmarks/v4` 的 NumPy、rank-bm25、Qdrant、Mem0、LanceDB、Milvus 等环境。向量缓存缺失时须报错，不能用伪随机向量代替。SynapseVault 按真实维度和模型指纹装载，Scope Recall 通过项目 VectorPort 接收预先计算的候选。
- 运行器只应指向受信的本机项目。向量接口仅监听回环地址，适配器执行环境不应继承私人密钥或个人资料。`work`、已安装的程序根目录和前一版本的源码根目录使用绝对路径。

```sh
node encode.mjs ./work/corpus ./work/vec /path/to/models shared dml
node encode.mjs ./work/corpus ./work/vec /path/to/models local dml
node --experimental-transform-types js-arms.mjs /abs/work shared echo_preview1,echo_preview2 100 results /path/to/installation /path/to/preview1
python py-arms.py /abs/work shared bm25,dense,hybrid_rrf,sliding_window 100 results
node compare.mjs /abs/work shared
```

ECHO 运行器从脚本位置解析当前源码根目录。两套配置分别执行、独立记录。不得将试跑的部分结果发布为排名。

### 检索复核

- 两个主赛配置使用同一套原话级向量回调。该接口返回来源、指针及相似度。每个结果要再开原件检查作用域、作者、可见性和正文。再用当前客户端的本地句窗路径单独建库，按自适应路由复验，核对每条原话恰好构成一个完整窗口。单独的句窗结果不参与主榜排序。
- `retrieval.mjs` 只核对必要原件。每个原话顺序都要合法且不重复。`score.mjs` 另核对模型答卷、输入签名和批次绑定，主分必须同时满足证据和答案。运行日志不含模型调用凭据。
- 下列 `windows` 目录代表句窗检索，与操作系统名称无关。`actual` 使用该目录下的本机配置。若未另行完成模型复验，只能展示其原件找齐率。

```sh
node retrieval.mjs /abs/work shared
node retrieval.mjs /abs/work local
node --experimental-transform-types js-arms.mjs /abs/work local echo_preview1,echo_preview2 100 windows /path/to/installation /path/to/preview1
node retrieval.mjs /abs/work actual
```

### 接续诊断与独立复核

工坊和社区活动两组对话用于发现问题，涉及重复字段、竞争的工单号、明确别称和没有共同条件的省略。两组在发现问题后用于修改算法，不能用于声称独立泛化。在缺少共同指代时，同时捞到几条原话不能证明它们属于一个事件。

`field-check.mjs` 的 24 个手写问题单独封存，使用相同的场景顺序和反向排列各运行一次。报告关注三条相关原话是否全部出现。它不主张每条都是唯一必要证据。控制问题另列。三个命令各用独立的输出路径，默认 CPU，可显式设置 `AGENT_SOUL_TRANSFER_DEVICE=dml`。历史口径、诊断问题和独立复核都不计入十项主分。

```sh
node holdout.mjs /abs/work/workshop /path/to/models /path/to/preview1
node transfer-verification.mjs /abs/work/center /path/to/models /path/to/preview1
node field-check.mjs /abs/work/field /path/to/models /path/to/preview1
```

## 外部模型与费用

`sweep.py` 是需要单独授权的联网程序，在本地运行环境中分别通过 `BENCH_DEEPSEEK_ENDPOINT` 和 `BENCH_DEEPSEEK_KEY` 选择已获授权的 HTTPS 服务和专用 DeepSeek 凭据，仅将冻结的虚构题和对应原话交给指定服务。实际运行会产生 API 费用。它从受控的原话索引重建请求，拒绝任意插件返回文本。不要把密钥写进文件或把真实会话加入本套数据。

```sh
python sweep.py /abs/work shared bm25,dense 4
node score.mjs /abs/work shared --progress
```

`--progress` 只生成完整配置的中间诊断。最终发布用不带此参数的 `score.mjs`，要求相应轨道全员到齐。重复运行会核对原始输入、检索结果和回答绑定，保留格式错误与失败的答卷。本季统一请求 `deepseek-v4.1-flash`。采集器在开跑前就只允许该响应名与 `deepseek-flash`，早期报表却错误要求每个配置只能有一个返回名。报表现在将两者的次数分开列出。响应名混合时 `returned` 为空，`requested` 和 `responseLabels` 分别记录请求名和实际分布。其他响应名不能进入统一横评。两种名称是否指向完全相同的后端权重，无法由客户端证实。保留全部原始判分，不按返回名选择性重答或排除样本。

## 二进制检索研究

`erb1.mjs` 和 `erb1_probe.rs` 是互相核对的 CPU 实验。T0/T1 用 64 字节槽，T2 每条为 32 字节二进制向量及独立的 6 字节元数据。复用生产各向同性处理后做有符号正交变换。只有原生分轴模式允许轴掩码。版本、载荷、代次或者旋转指纹不合时拒绝读入。

```sh
rustc --edition 2021 -C opt-level=3 erb1_probe.rs -o /path/to/erb1-probe
node erb1-bench.mjs /abs/work shared /path/to/erb1-probe
```

本实验混合 15,000 条合成文本，仅用于检验全局几何近邻保持率。它不提供真实私人库、并发撤回、硬件缓存占用、待机功耗或全部架构门槛的验收证明，不得用它替代主赛。未将近似筛选设为运行时默认项。
