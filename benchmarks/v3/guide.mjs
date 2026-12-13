export function guide(view){
  return `# AgentSoul 统一记忆基准 v3.0 · 社区复现指南

拿到完整目录或解压 \`agentsoul-benchmark-kit-v3.zip\` 后，进入该目录。使用 Node.js 22.15 或更新版本，无需安装依赖、登录或联网。随包快照截至 ${view.asOf}，包括 ${view.boards.length} 个独立批次和 ${view.systems.length} 个配置、历史记录及对照。

## 一键生成

\`\`\`sh
node build-kit-v3.mjs
\`\`\`

这一命令检查全部脚本语法、验证审定快照、运行回归测试、离线生成两套全景图和官网数据，再打包为 ZIP。默认只收录代码中列出的公开文件，排除本地缓存、输入、临时文件和候选结果。单独运行绘图引擎也会重新生成本指南。

\`\`\`sh
node validate-benchmark-v3.mjs
node pareto-radar-v3.mjs
node pareto-radar-v3.mjs --check
node run-unified-bench.mjs --track=golden --dry-run
node run-unified-bench.mjs --track=all --mode=both --dry-run
node self-check.mjs
\`\`\`

- 直接打开 [瓷白全景](panorama-porcelain.html) 或 [深空全景](panorama-void.html)。图下可按赛道展开批次、分母、披露和术语。横向打印只输出全景。独立 [瓷白 SVG](panorama-porcelain.svg) 与 [深空 SVG](panorama-void.svg) 可直接缩放。
- 加载 \`bench-viz-v3.generated.js\` 后读 \`window.AGENTSOUL_BENCH_VIZ_V3\`。每个 \`boards[]\` 是一张独立的表。按 \`rows\` 原顺序展示 \`rank\`，其值为 null 时显示“参考”。\`value\` 是原主分，\`score\` 只给入榜项。不得拼表重排。成本横轴越小越好，\`frontier\` 保留重合成员。雷达读 \`radar.axes\` 与 \`radar.systems[].values\`，只连相邻非空轴。所有字段的解释见 [标准](BENCHMARK-STANDARD-v3.md)。
- 官方数据入口只有 \`unified-results.v3.json\`。门禁失败返回 1。首次构建允许尚未生成官网文件，已经生成时还校验六个文件是否一致。图或脚本过期时先确认源数据和锁，再运行绘图与校验。自动构建和发布应串联执行，任何非零返回码立即中止。

## 从真实答卷得到候选片段

\`--dry-run\` 使用内置合成输入，只自检流程，不写成绩或缓存。实跑接受本地逐题 JSONL 或受信任的 ESM 适配器。适配器负责读取题库、运行目标系统和官方裁判。套件不分发题库、私有模型、原答卷或服务凭据，也不会自动发出模型请求。

\`\`\`sh
node run-unified-bench.mjs --track=all --mode=both --out=./runs/b01 --batch=b01 --ruler=model-v1 --adapter=./my-adapter.mjs
node validate-benchmark-v3.mjs --fragment ./runs/b01/unified-results.v3.json
node run-unified-bench.mjs --track=golden --mode=fast --out=./runs/g01 --batch=g01 --ruler=local-bge --input=./golden.jsonl
\`\`\`

赛道可选 \`golden|hive|longmemeval|locomo|all\`，档位可选 \`fast|flagship|both\`，默认全赛道双档。输出是独立目录。批号锁定数据集、模型修订、提示和硬件，外部条件变化须更换批号与目录。只执行可信适配器。导出 \`async function evaluate(task)\`，可额外导出覆盖外部数据版次的字符串 \`fingerprint\`。按 \`plan\` 返回单个对应响应即可。例子给出 Golden 数据接口，\`bank\` 和 \`search\` 由参测方提供。

\`\`\`js
export async function evaluate({track, mode, part, i}) {
  const q = bank[track][part][i]
  const r = await search(mode, q.text)
  return {
    pred: r.abstained ? 'ABSTAIN' : 'RETRIEVED',
    ranked: r.rankedIds, abstained: r.abstained, ms: r.ms,
    expected: q.expectedIds, forbidden: q.forbiddenStaleIds
  }
}
\`\`\`

JSONL 每行是一个扁平对象，带 \`track,mode,part,i\` 四个定位字段及返回值。索引从 0 开始，必须与标准题序一致。可导出精确任务清单，逐行补全响应。Windows PowerShell 5.1 重定向可能转为 UTF-16，以下命令直接写 UTF-8。

\`\`\`sh
node --input-type=module -e "import {plan} from './cases.mjs'; import fs from 'node:fs'; fs.writeFileSync('plan.jsonl',plan(['golden'],['fast']).map(t=>JSON.stringify(t)).join('\\n'))"
\`\`\`

| 赛道 | part 和模式 | 响应契约 |
|---|---|---|
| Golden | symbol、stale、negation、twoHop、negative 各 16 | 非空状态 pred、布尔 abstained、去重 ranked 字符串数组、ms。正题还要 expected，旧事实题要 forbidden。 |
| Hive | a1、a3 各 552，b1、b3 各 476，另有 decoy 39 | 前两组的 pred、gold 均为布尔，另有 chars、rank、ms。rank 是拒取后首个正确章节位置，未中取 0。decoy 返回非空 pred、rank、preRank、abstained。oracle 模式的 a、b 只交 pred、gold。 |
| LongMemEval | all，按标准六类顺序串联 500。full 模式仅交计划里的 101 个原索引 | 文本 pred、官方裁判布尔 correct、布尔 abs、正整数 tokens、fullTokens。非全文还交 ms。拦截保留 abs、tokens、fullTokens 及已有计时。 |
| LoCoMo | cat1…cat5 分别 282、321、96、841、446。full 模式只交前四类 | 核心题交文本 pred、布尔 correct、tokens，非全文再交 ms、布尔 crag。对抗题交文本 pred、布尔 honestRefusal、adoptedTrap、direct。正则由本套件计算。 |

ms 指检索阶段毫秒数。有效文本不得为空。明确的 content_filter、内容策略或安全阻断返回 F。通用 HTTP 失败默认中止待补跑，已确认无法补跑的上游失败需 \`upstreamFiltered=true\` 且附 HTTP 失败状态 \`status\` 才记 U。只有长程赛道接受排除。无效裁判、空答、未知错误均不得按错题缓存。详见 \`cases.mjs\`。

同命令重试会复用已完成任务。成功记录只含约简判分，写入 \`answers.jsonl\`。失败分类单列在 \`exclusions.jsonl\`。批次摘要、输入摘要、程序和任务键不匹配时拒绝续跑。修改文件式输入要另开目录。适配器可在服务恢复后继续原任务。候选片段只允许 \`--fragment\` 验证，永远不能覆盖发布数据。

### 可选治理回放

实跑 golden 或 all 时追加 \`--governance=./governance.json\`。独立记录各跨轮边界的共同字节和上次请求长度、请求总数、每次回查是否一致、每轮是否发生隐式写回、每个分区泄漏是否检出，以及写入侧云调用数和远程字节数。下例只说明字段。程序逐一核对分母，回查缺失、泄漏漏检、污染写入或任何云写均中止。调用数与字节数须由参测方的真实观测提供。

\`\`\`json
{"boundaries":[{"common":90,"previous":100}],"requests":2,"roundTrips":[true],"implicitWrites":[false,false],"injectedLeaks":[true],"cloudCalls":0,"remoteBytes":0}
\`\`\`

## 核验原始证据

有完整原始目录时可选以下步骤。第一个命令只读比对，需要原 v40 及其同级 v33、Hive 和旧检索目录，另需旧 kit 和主仓的 Wave 1 报告。第二组命令用本地真实缓存复算长程赛道，不调用外部服务。

\`\`\`powershell
node import-audit.mjs '<v40目录>' '<原benchmark-kit目录>' '<主仓根目录>'
$env:V401_DIR = '<v40目录>'
node run-unified-bench.mjs --track=longmemeval --mode=both --adapter=./replay-lme-v401.mjs --out=./runs/replay --batch=replay-401 --ruler=deepseek-v4.1-flash
\`\`\`

外部论文数据沿用原套件的公开转录。没有原始答卷时可以独立复刻衍生指标、排名和图表，无法由摘要重做检索或裁判。新一批原始测量须先独立复核。\`import-audit.mjs\` 尾加 \`--candidate\` 仅写候选快照。按标准的发布流程复核差异，禁止自动更新审定指纹。
`;
}
