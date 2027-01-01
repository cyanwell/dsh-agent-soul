# ECHO 证据与依赖复核

这是宿主与历史数据的离线核对工具。证据库在 `native/echo-decision`。模型代码无须且不应读取基准答案。下列路径按 AGS 仓库根目录给出，使用本地合成数据和临时目录。输出目录必须尚不存在或为空。

## 重算同成偏差

```powershell
node benchmarks/echo-decision/audit-s2.mjs <decathlon-s2目录> <空的统计输出目录>
py -3.13 -B benchmarks/echo-decision/crosscheck.py <decathlon-s2目录> <统计输出目录>
```

本轮检查固定的 4.6.5-preview.2 S2 底表，SHA-256 为 `acb0d019649c45e1d0087e94f56438d6f2fb3dd8f9b41e5b3d6b494334ed6693`，不处理其他版本。只取 `group=main` 的 25 个配置。统一配置与本机可用配置各 300 对，按题等权。使用 `queries.jsonl`、`index.json`、`judge.jsonl`、`documents.jsonl`、`SHA256SUMS.txt`、`standings/board.json` 和 50 份主配置返回列表。

Node 按场景内的原话次序和任一可行证明组重判，Python 用原件 ID 集合独立重判，并以有理数核验配对汇总和积分。既有题目的标签只参加离线统计，运行时不引用。指标针对“至少有一路整表独立完整”，没有测两表合并后拼证、模型答题、真人满意度或上线效果。多路共享问题和事件，不能把列表数当成独立样本数。

## 共用样例与宿主回归

```powershell
cargo test --locked --manifest-path native/echo-decision/Cargo.toml
cargo build --locked --release --manifest-path native/echo-decision/Cargo.toml
cargo build --locked --manifest-path native/agent-soul-kernel/Cargo.toml
cargo test --locked --manifest-path native/agent-soul-kernel/Cargo.toml
cargo test --locked --manifest-path mobile/Cargo.toml -p soul-core --features echo-decision --lib -- --test-threads=1
```

若没有设置自定义目标目录，在 Windows 可以这样指定两个已构建的文件。只用自己构建并信任的本地程序。

```powershell
$env:ECHO_TEST_KERNEL = (Resolve-Path native/agent-soul-kernel/target/debug/agent-soul-kernel.exe).Path
$standalone = (Resolve-Path native/echo-decision/target/release/echo-decision.exe).Path
node benchmarks/echo-decision/check-hosts.mjs "$env:ECHO_TEST_KERNEL" "$standalone" '<空的回执目录>'
node --test --test-concurrency=1 test/echo-decision-shadow.test.mjs
```

没有 `ECHO_TEST_KERNEL` 会跳过需要真实 CLI 的用例。使用 Node 22.22.2 或已验证支持 `node:sqlite` 的运行时。不要将实际用户数据库路径注入临时测试。完整宿主回归需要 AGS 基线仓库及两端原有构建依赖，不能只靠独立库包替代。

仅当两个程序对七个输入给出等价的完整 JSON 对象、不在工作目录留下未经请求的隐含文件，并且计划翻转的 201 个采样点均与闭式计算一致时，`check-hosts.mjs` 才写出回执。移动端共用同一套关键字段断言，尚未注册对外 FFI 或应用界面。
