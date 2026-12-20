# 4.4 复算与构建说明

后续版本的 77 题复盘、三组扩展验证、最后盲检与保真回放见[完整送达审计](echo-44-evidence-audit.md)。以下保留最初开发对照的复算方法。

从干净检出开始。以下命令只使用分离的开发目录。论文、开发包与测试结果均不得直接替换正式更新清单。

## 1　确定性验证

在 Node 22.22.2 环境执行

```sh
node --test --test-concurrency=1 test/v440-*.test.mjs
node tools/echo-review-replay.mjs examples/echo-review/synthetic.json
```

复核脚本只接受指定文件。分别试验重复同一事件、提高修订号、删除观察结果、改为受到提示的需求。观察机会必须保留，不能把未取得回执的机会记成失败。详见[示例说明](../../examples/echo-review/README.md)。

## 2　同题比较

本地下载 [SQuAD 2.0 官方开发集](https://rajpurkar.github.io/SQuAD-explorer/dataset/dev-v2.0.json)，来源和许可见[数据集主页](https://rajpurkar.github.io/SQuAD-explorer/)。不要将数据集写入产品包。以下示例使用 PowerShell，在工作目录旁准备单独的 4.3.3 检出。输出文件须为全新路径。

```powershell
git worktree add --detach ../baseline-433 v4.3.3
$runner = "benchmarks/v4/echo-44-paired.mjs"
node $runner ../dev-v2.0.json . ../manifest.json --freeze
$env:AGENT_SOUL_EXCERPT_REPAIR = "off"
node $runner ../dev-v2.0.json ../baseline-433 ../baseline.json
node $runner ../dev-v2.0.json . ../current.json
$env:AGENT_SOUL_EXCERPT_REPAIR = "experimental"
node $runner ../dev-v2.0.json . ../experimental.json
Remove-Item Env:AGENT_SOUL_EXCERPT_REPAIR
node benchmarks/v4/echo-44-compare.mjs ../baseline.json ../current.json
node benchmarks/v4/echo-44-compare.mjs ../baseline.json ../experimental.json
```

样本签名 `90f0dd55a5f912cacbdf01ecb9d1dba13da10c27340fe3efdc26ac248d704eab`。以文章为单位，对可答和缺答分别重采样。固定源、限额和单段任务，禁止把选择后的重跑称为另一次盲测。问题答案片段只用于事后判分。请求接收器不生成回答。时间结果受机器负载、缓存和预热影响，不能由这组数据宣称整机加速。

### 受控中文反例

```powershell
node benchmarks/v4/echo-44-cases.mjs ../baseline-433 ../cases-433.json
node benchmarks/v4/echo-44-cases.mjs . ../cases-44.json
node --test benchmarks/v4/echo-44-recheck.test.mjs
```

构造 12 项对照，覆盖同段多价、阶段错绑、否定、猜测、互相冲突、谁交给谁、撤回及签到和开场的区别。只核验首次请求是否按各例标准保留或停止正文。4.3.3 为 6/12，4.4 开发版为 11/12。两者都没有首次自动送出收据方向的原句。单独的工具回合用例在独立测试记录上让本地接收器按门牌调用一次复核，确认能取得交接原句、被质疑的旧片段不会继续注入。用例验证复核能力，不预测真实模型是否会选择调用。构造例不作为泛化指标。

## 3　桌面和手机

桌面版使用 `native/agent-soul-desktop/Cargo.toml` 的编译版本。构建 Rust 客户端后，连接同版本的本地核心。在记忆面板的图脉冲里复核，Web 路径为 `/echo#review`。Android 从 `mobile` 构建双 ABI Rust 库并生成同次绑定，随后在 `mobile/android` 构建独立测试应用。

```sh
cargo test --locked --manifest-path native/agent-soul-desktop/Cargo.toml
cargo build --release --locked --manifest-path native/agent-soul-desktop/Cargo.toml
cd mobile
cargo xtask android --profile release
cd android
./gradlew -PpulseLab -PskipRust :app:testDebugUnitTest :app:assembleDebug :app:assembleDebugAndroidTest
```

仅在上一步成功生成两个 ABI 的动态库与配套绑定后使用 `-PskipRust`。不使用 `-PpulseLab` 时，调试应用可能与正式包同名。真机测试明确限制为 `dev.agentsoul.mobile.dev44`，需要独立、未配对的测试档案。只运行 `UiPulse44Test#localAndPairedReview` 即可检验本机输入、模拟配对、共享回执与断线保留。真实跨端用例 `isolatedDesktopRoundTrip` 另需临时隔离的 4.4 电脑端，使用合法测试配对流程。切勿用正式档案或将配对资料放入报告。

## 4　论文与官网

论文源稿位于 [echo-huanqi-4.4.md](echo-huanqi-4.4.md)。`tools/research` 中的 Node 依赖只供排版。网页和 PDF 由相同的原稿生成。以下命令里的第二个目录为官网本地检出，不含发布动作。

```sh
npm install --prefix tools/research --ignore-scripts
node tools/research/render.cjs ../agentsoul-website
python tools/research/print.py ../agentsoul-website
```

打印程序需要 Python 的 Playwright、pypdf 和 Chromium。可用 `--browser` 指定本机 Edge 或 Chromium 路径。确认 32 页、公式与文献锚点、离线样式和 PDF 链接。官网的 `docs.html` 与 `index.html` 使用同一研究入口。回到官网目录运行 `node --test test/*.test.mjs`。正式版本和论文应按同一发布计划上线。
