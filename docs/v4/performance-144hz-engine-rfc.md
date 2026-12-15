# AgentSoul 144Hz 游戏引擎级渲染与核心算法性能优化方案

审计日期为 2026-12-15。本文依据仓库当前源代码快照编写，行号均为修改前锚点。

## 结论摘要

- 144Hz 的单帧总预算是 6.944ms。当前桌面端多个动画路径使用 16ms，约为 62.5Hz。活动弹簧路径请求立即重绘，但这只能请求框架尽快绘制，不能保证显示器以 144Hz 呈现。
- 常规前台静止状态仍会请求 1500ms 后重绘。部分低功耗和隐藏窗口路径可以没有定时重绘，但普通静止桌面不满足严格的 0Hz 目标。
- 主聊天区使用 ScrollArea::show 渲染完整消息段集合。消息逐条克隆，Markdown 正文在渲染入口重新解析。长会话成本随全部消息和文本长度增长。
- ECHO 星图的布局松弛包含 28 轮节点两两排斥，最坏复杂度为 O(28N²)。布局结果有缓存，主要在拓扑或布局模式变化时执行。默认节点上限为 180。N 为 180 时共有 451,080 次节点对候选检查。
- ECHO 元数据向量检索使用 Float32 矩阵缓存，却对全部候选构造分数对象并完整排序。独立向量库的双阶段检索已经采用 int8 粗排与固定容量 Top-K 堆，应复用其思路，避免重复实现。
- 当前代码没有桌面帧时间 P50/P95/P99、GPU 帧时间或实际呈现帧率的统一剖析器。本次没有运行性能基准。源码中的毫秒数字若来自注释所述历史测量，本文会明确注明，不能视作本次复测。

**目标验收口径**

交互态必须运行在真实 144Hz 显示链路上，帧间隔 P95 与 P99 均不超过 6.944ms，超预算帧占比小于 1%。CPU 更新、egui 构建、GPU 执行和呈现间隔分别测量。静止态连续 10 秒没有定时重绘请求，只有输入、窗口系统暴露事件和渲染状态实际变化可以唤醒视口。

## 代码现状与证据

### 桌面端主循环、帧率门控与 VSync

- AgentSoulApp::update 位于 native/agent-soul-desktop/src/main.rs:12311-12318。每次 update 先从 stable_dt 更新 elapsed，递增纹理缓存帧号、轮询异步纹理上传并排空 API 事件。应用循环并非只负责绘制。
- native/agent-soul-desktop/src/main.rs:12664 每次 update 推进全局弹簧池。native/agent-soul-desktop/src/main.rs:12718-12745 随后由 compute_idle_repaint_interval_ms 决定主视口重绘间隔。
- native/agent-soul-desktop/src/main.rs:17567-17688 的门控值包括 0、16ms、33ms、80ms、120ms、240ms、400ms、1500ms 和 2000ms。16ms 的上限约为 62.5Hz。弹簧活跃时 Some(0) 代表立即请求下一次重绘，不代表稳定 144Hz。
- native/agent-soul-desktop/src/main.rs:17672-17688 对普通聚焦静止界面返回 1500ms，对非聚焦普通界面返回 2000ms。native/agent-soul-desktop/src/main.rs:17588-17612 的低功耗静止路径仍可能每 1.5 至 3 秒请求一次重绘。
- 隐藏托盘分支在 native/agent-soul-desktop/src/main.rs:12498-12525 根据预算调度。遮挡动态壁纸时在 native/agent-soul-desktop/src/main.rs:12526-12536 以 500ms 间隔重绘。这些是节能路径，不是前台严格零重绘路径。
- ECHO 星图活动时在 native/agent-soul-desktop/src/panels/echo_panel.rs:3535-3549 使用 16ms。Live2D 主渲染入口在 native/agent-soul-desktop/src/live2d.rs:3336-3368，Full 模式的活动特效也使用 16ms。
- native/agent-soul-desktop/src/main.rs:16555-16560 的 NativeOptions 只显式设置 viewport、4 倍 multisampling 和 8 位 stencil，其余使用 eframe 默认值。native/agent-soul-desktop/Cargo.toml:14-15 启用 eframe glow。仓库桌面端源码未设置 SwapInterval 或 present mode。运行时实际交换间隔取决于 eframe/glutin 默认值、驱动、合成器和显示器，当前源码本身无法证明 144Hz 已启用。
- update 使用 stable_dt 并把范围夹在 1ms 至 50ms，位置在 native/agent-soul-desktop/src/main.rs:12311-12312。主动画在较长暂停后模拟时间会受 50ms 截断影响。

**调度结论**

现状里存在立即请求、固定 16ms、33ms 和低频定时器等不同策略。要达成 144Hz，应将各视口活动原因汇总到单一调度器，以单调时钟和目标刷新周期决定下一帧。活动路径目标周期为 1/144 秒，即 6.944ms。调度器仍受 eframe 事件循环、显示器刷新率和 GPU 完成时间约束。只把 16ms 常量换成 6.944ms 不能证明真实帧率。

严格 0Hz 需要将健康检查、Core 轮询、更新状态检查和 UI 呈现分开。后台任务可以继续异步执行，但只有渲染相关状态变化时才唤醒 UI。每个视口单独维护活动原因与下一截止时间，静止时不注册定时重绘。

### 弹簧与过渡动画

- native/agent-soul-desktop/src/ui_motion.rs:14-27 定义收敛阈值、50ms 最大 dt、8ms 子步长及 Reduced 模式 90ms 淡入，没有硬编码 60Hz 的积分步长。
- ui_motion.rs:89-96 从 egui predicted_dt 取 dt。ui_motion.rs:247-325 使用 semi-implicit Euler，子步数为 ceil(dt / 8ms)，最多 16 步。
- ui_motion.rs:474-475 的 SpringPool 以 HashMap<String, SpringState> 存储弹簧。ui_motion.rs:648-665 每次遍历全部弹簧，并在至少一个仍活跃时请求重绘。
- main.rs:12664 在统一位置 tick 一次全局弹簧，避免重复积分。但其它面板仍各自持有局部弹簧池，例如 workspace/mod.rs:4331。

建议对单个弹簧使用精确阻尼谐振子的闭式解，避免结果受帧频和子步分割方式影响。设偏移 y=x-target，刚度 k=ω²，阻尼系数 2ζω。欠阻尼时令 ωd=ω√(1-ζ²)，解为

$$
y(t)=e^{-\zeta\omega t}\left(y_0\cos(\omega_d t)+\frac{v_0+\zeta\omega y_0}{\omega_d}\sin(\omega_d t)\right)
$$

临界阻尼使用 y(t)=e^(-ωt)(y0+(v0+ωy0)t)。过阻尼使用特征根 r1、r2 的指数解，并由初值位移和速度求系数。每次帧推进可 O(1) 更新单个弹簧，比较位置与速度阈值后直接 snap。需保留 NaN 防护、暂停恢复大 dt 限制以及 MotionMode 行为。全局弹簧池遍历仍为 O(S)，若弹簧数量增长明显，可另维护活跃弹簧索引。

### UI 资产、组件、主题和图形效果

- native/agent-soul-desktop/src/theme.rs:1809-1835 使用多组静态 RwLock。theme.rs:2832-2847 的 active_palette 会依次读取 render 覆写、低功耗态、自定义主题色板或重算有效色板。多个组件各自调用 active_palette 会重复读锁与复制色板。源码证明存在这些操作，但没有锁等待剖析，不能直接断言它们已构成主要瓶颈。
- native/agent-soul-desktop/src/ui_kit.rs:57-65 和 ui_kit.rs:753-772 的键帽与交互芯片将标签转成 owned String 并调用 layout_no_wrap。每次调用都会产生 String 输入。egui 字体系统可能命中字形布局缓存，因此不能据此断言字形一定重新排版。
- ui_kit.rs:3155-3161 为页签托盘创建新的 Shape Vec，后续按主题构造图元。稳定几何可按矩形、主题和样式版本缓存，动态状态只更新颜色或少量参数。
- native/agent-soul-desktop/src/ui_assets.rs:860-949 的字节预算 LRU 在超预算时循环扫描所有条目寻找最旧帧。若一次插入需要淘汰 R 项、当前缓存有 C 项，淘汰过程最坏为 O(RC)。默认纹理预算为 384 MiB，见 ui_assets.rs:30。
- ui_assets.rs:1250-1365 的图像解码在后台运行，主线程每帧最多上传 ASYNC_TEX_MAX_UPLOADS_PER_FRAME 张并请求下一帧，属于已有的单帧上传节流。
- native/agent-soul-desktop/src/soul_gfx/blur_cache.rs:1-6 描述的 L1 背景模糊按 key 缓存，正常稳定帧复用模糊结果。应通过 profiler 验证命中与失效次数并保留此机制，避免每帧重建模糊 FBO。
- native/agent-soul-desktop/src/tide_r2.rs:451-475 每次绘制生成 65 点弧线 Vec。tide_r2.rs:865-885 每次绘制构造 31 个各含 64 点的波形 Vec，合计 1,984 个采样点及 31 次 Vec 分配。建议预计算静态采样参数并复用批次缓冲。

### 长对话、Markdown 与布局

- native/agent-soul-desktop/src/workspace/mod.rs:5056-5061 使用 ScrollArea::show。workspace/mod.rs:5111-5118 每次构造消息流分段并遍历所有分段，没有可见行窗口裁剪。
- workspace/mod.rs:6294-6314 的 render_single_message 为当前消息完整 clone ChatEntry。workspace/mod.rs:6313 的 String、图片列表和其它拥有数据会随条目一起复制。
- native/agent-soul-desktop/src/workspace/markdown.rs:80-82 每次解析都会收集整段文本的行和 AST 容器。markdown.rs:731-735 的 render_markdown_body 每次调用都会执行 parse_markdown_blocks。markdown.rs:690-693 的 inline renderer 每次重新建立 LayoutJob。长消息在每次重绘时重复解析和组装排版任务。
- workspace/mod.rs:2178 与 1384 等位置更新消息列表。主渲染全量循环意味着长会话成本至少为 O(M+L)，其中 M 是消息数，L 是进入正文渲染的文本总长度。代码块高亮和表格额外产生临时行、字符串及图元。

变长消息无法直接用固定高度的 show_rows 精确虚拟化。应增加按消息版本、列宽、字体和主题保存测量高度的布局索引，用前缀和或 Fenwick Tree 将滚动偏移映射到可见消息区间。消息数据应按引用访问。Markdown AST 按消息内容版本缓存，Galley 按内容片段、字体、最大宽度和主题版本缓存。可见窗口外只绘制高度占位，并异步更新历史页。

### ECHO 星图与复杂度

- native/agent-soul-desktop/src/panels/mod.rs:1371-1409 的默认星图节点上限为 180。
- native/agent-soul-desktop/src/panels/echo_panel.rs:1460-1467 的 topology_fingerprint 混入节点 id 和节点、边数量，但不包含边端点、边类型或权重。相同节点集合与相同边数量下，边内容变化可能沿用旧布局。修复时应使用后端 generation，或将节点和边的稳定摘要完整纳入缓存键。
- echo_panel.rs:1484-1502 初始化各节点布局数组。echo_panel.rs:1652-1675 构造关系边对。echo_panel.rs:1677-1759 执行 28 轮力导松弛，其中 echo_panel.rs:1686-1711 遍历节点对。
- 当 N=180 时，单轮需要遍历 180×179/2=16,110 对，28 轮共 451,080 次候选对检查。距离阈值只跳过力计算，没有跳过节点对迭代，因此复杂度仍为 O(28N²+28E)。N 大于 200 后 stride=2 只降低常数，不改变 O(N²)。
- echo_panel.rs:1824-1845 只有拓扑指纹、长度或视图模式变化时重算布局。因此 28 轮布局不是稳定的每帧成本。echo_panel.rs:2684-2722 和 2831-2885 每次画星图仍会重绘面板、构建搜索串和投影、星等、节点分类临时数组。echo_panel.rs:2783 clone 整份 GraphTopologyResponse，带来 O(V+E) 深拷贝。
- echo_panel.rs:2899-2917 每帧扫描边更新端点可见性。echo_panel.rs:2993 起再次扫描边并生成线条、曲线和彗星装饰。图边绘制约为 O(E)，曲线关系会为单条边生成 16 点贝塞尔采样。
- echo_panel.rs:3535-3549 的持续重绘判定包括拖拽、惯性、淡入、相机聚焦和悬停弹簧，没有包含默认开启的 auto_rotate。该标志在 native/agent-soul-desktop/src/panels/mod.rs:1404-1406 初始化为 true。因此自动旋转期间未必申请 16ms 重绘，视觉动画可能被主视口低频门控压低。

节点规模超过基准确认的阈值后，将三维斥力改成八叉树 Barnes-Hut 汇总，平均复杂度目标为 O(N log N)，避免构造全量 N² 对。保留每种关系分类的重心，以免跨分区近似力拉塌星区。近似误差、布局稳定性和建树成本必须与当前 180 节点默认规模分别对比。空间哈希适合有限半径近邻力，能把近邻枚举转为 O(N+K)，但需要处理拥挤单元并验证它保留全局排斥视觉。

### Live2D、Studio Rig 与 GPU 上传

- native/agent-soul-desktop/src/live2d.rs:2333-2391 暴露 Live2D 舞台入口。角色图像通过 live2d.rs:2015-2062 与 2206-2233 加载为 egui TextureHandle，更新发生在资源加载或头像变更时，没有看到常态每帧重新上传整张头像纹理的路径。
- live2d.rs:2705-2768 每帧生成或复用一个逻辑 36 切片网格，并在主题交叉淡化、动作过渡、眨眼和口型时最多绘制五层纹理。
- live2d.rs:3372-3379 定义 36 切片网格。live2d.rs:3511-3550 每个层创建一个新 Mesh，生成 111 个顶点和 216 个三角形索引。交叉淡化时 CPU 网格及 egui shape 提交会按层数重复。
- native/studio-rig/src/gl_renderer.rs:442-493 每次同步快键扫描文档纹理与网格元数据。gl_renderer.rs:1650-1663 先用快键跳过未变资源的同步，gl_renderer.rs:1666-1785 仅变更纹理才解码并执行 tex_image_2d、generate_mipmap。
- gl_renderer.rs:2103-2169 是带 2.5D 材质的 GL 主入口。每次调用都会构建 art_by_id 和 iso_groups HashMap，随后创建新的 vertex_scratch 和 index_scratch，位置在 gl_renderer.rs:2125-2139 与 2184-2185。
- gl_renderer.rs:3161-3260 已有持久 VBO/EBO 池和索引 CRC 跳过上传。每帧仍会打包每个网格顶点，并计算索引 CRC。建议把网格不变量的索引摘要放在文档更新时计算，顶点与索引 scratch 保留容量，材质查表随文档 generation 缓存。
- gl_renderer.rs:2190-2247 的深度 pass、2263 起的投影阴影 pass、2167-2168 的隔离组 pass 都按 2.5D 配置启用。应分别计时，避免只测最终主色 pass。
- native/agent-soul-desktop/src/soul_gfx/batch.rs:7-47 已提供共享 Quad VAO/VBO。batch.rs:55-92 有 SdfSurfaceBatch 以 Shape::Vec 合并多表面。该基础应复用于稳定卡片批次。

### Core Node、SQLite、FTS5 与 ECHO 排序

- src/db/engine.mjs:16-23 选择 node:sqlite。engine.mjs:76-93 通过 DatabaseSync 建立连接。其查询是同步 API，调用线程会等待 SQLite 执行完成。
- src/db/search.mjs:242-260 的索引对齐检查在查询前执行多项 COUNT 与缺失、孤儿行检查。search.mjs:279-311 同步完成索引验证后选择搜索路径。search.mjs:314-374 以 200 行批次做 FTS 候选验证或 raw_text 扫描。批次限制单次结果数组，不会使整个函数异步让出主线程。
- src/db/search-worker.mjs:1-5、7-42 已提供大库帧搜索 Worker 路径。应核对所有对外调用是否把高成本 searchFrames 放在该 Worker 内。
- ECHO 混合查询标准 HTTP 路径在 src/web/echo-query-http.mjs:913-933 调用 echoHybridSearch，并在无自定义回调时启用 offload。src/db/echo-hybrid-search.mjs:3560-3577 在主线程遇到文件数据库和只读/offload 情况时会分发给 Worker。src/db/echo-query-worker.mjs:91-133 复用一个 Worker 并用 pending Map 管理请求，query-worker.mjs:275-355 为请求打开只读 SQLite 连接、执行检索并关闭连接。Worker 中同步 SQLite 仍会阻塞该 Worker 的其它同步工作，但不会阻塞主 Node 事件循环。
- src/db/echo-vectors.mjs:553-584 把查询向量解析为 Float32Array，逐条计算向量点积后将全部 scored 条目排序，再截取 limit。设候选数为 N、维度为 D，评分为 O(ND)，完整排序另需 O(N log N) 时间与 O(N) 评分对象。固定容量最小堆可把排序阶段改成 O(N log K)，内存改为 O(K)，其中 K 是返回数。余弦评分本身仍为 O(ND)。
- src/db/echo-vector-cache.mjs:770-815 对路径数据库使用共享缓存，矩阵按路径保留，并有 TTL 与 LRU。vector-cache.mjs:818-877 构建 Float32Array 连续矩阵、向量范数及指针，并在构建时验证向量 hash。echo-vectors.mjs:585-589 对选中候选检查新鲜度，不应为优化排序而跳过数据新鲜度校验。
- src/db/vectors-store.mjs:922-961 已实现固定容量 Top-K 最小堆。vectors-store.mjs:973-977 记录 512B int8 粗排与 2048B Float32 精排的两阶段路径，近似阶段只保留 coarseK 候选。
- src/db/echo-hybrid-search.mjs:3027-3035 会对融合候选做全排序。排序输入来自多路召回的融合候选集，应测量典型和高候选数再决定是否以 Top-K 选择替代全量排序。涉及会话多样性、废止链和稳定 tie-break 时须保持同一排序规则。
- src/db/echo-reranker.mjs:1152-1253 缓存 ONNX session、tokenizer 并用单飞 Promise 避免同档重复初始化。reranker.mjs:1264-1318 批量组装 TypedArray 输入，reranker.mjs:1388-1395 对全部传入候选创建文本并执行推理。现有架构已有模型缓存，优化方向是把候选数约束和 batch 峰值纳入配置与剖析。

代码注释记录了向量检索历史热点，echo-vectors.mjs:529-564 记录旧完整性谓词扫描约 4.77 亿字符耗时 3.238 至 3.295 秒，也记录旧向量读取路径重读 107MB BLOB、总耗时 10.4 秒。echo-vector-cache.mjs:907-927 记录相同历史扫描约 3.2 秒，冷页约 7.8 秒。本次没有复测这些数字。当前代码已将预期计数并入矩阵缓存，并复用 Float32 矩阵，这些历史数字不能作为当前查询时延。

### 桌面端与 Core 的 SSE 链路

- native/agent-soul-desktop/src/api.rs:6691-6698 每个扩展事件调用 send_ext 后都会触发 notify_repaint。api.rs:6682-6688 为每个事件锁定 Mutex 并调用 request_repaint。
- api.rs:6700-6739 的 SSE parser 以 Vec 保存未完成帧。每个完整帧对缓冲执行 drain 并建立 block Vec，多个小包会带来重复移动尾部字节及临时分配。
- api.rs:6973-6982 对每个网络块逐个解析并发送事件。
- native/agent-soul-desktop/src/main.rs:6415-6460 每次 update 排空扩展事件队列，并将每个事件依序交给聊天、事件、设置和面板状态处理。
- native/agent-soul-desktop/src/workspace/mod.rs:3237-3274 的 Delta 事件追加文本后对增量字符串分别计数字符并检查标点，单次为 O(delta 长度)。增量本身较小，主要压力来自高频唤醒与后续全消息、全文 Markdown 重绘。

建议在不改变 SSE 语义的前提下，把本帧相邻的同类 Delta 合并，在一个 6.944ms 呈现周期内最多发起一次 UI 唤醒。错误、工具、完成、HMM 和模式切换事件是顺序屏障，不应跨越合并。通过原子标志合并多个 repaint 通知，事件仍完整排队。解析器改为游标扫描，消费完一批后一次 compact，减少每个小帧对前缀和尾部重复分配与移动。

## 目标架构

### 144Hz 视口调度器

在 AgentSoulApp 维护 FrameScheduler，每个视口具有活动原因位集、最近帧单调时间、活动帧计数和最早下次截止时间。

- 指针拖拽、键盘输入、弹簧、星图惯性、Live2D 口型、SSE 文本和主题转换属于连续活动。所有连续动画按 6.944ms 呈现周期请求。
- 有限 toast、音频状态、超时等待等用各自截止时间调用 request_repaint_after。
- 无活动且无截止时间时不请求重绘。后台状态检查在 tokio 或 Node 工作线程执行，仅在状态摘要发生变化时通知 UI。
- 以显示刷新率和呈现统计设置目标节奏。主循环必须由有效 144Hz 面板和合适交换间隔支撑。动态掉到 60Hz、系统合成器节流或 GPU 时间超过 6.944ms 都要进入 profiler 报告。
- 面板渲染函数报告活动原因，不自行硬编码毫秒数。这个接口要逐步替换散布的 request_repaint_after 调用。

### 文本与消息布局缓存

为每条消息增加单调 message_revision。AST key 为消息 id 与 revision。Galley key 再包含字体族、字号、换行宽度与主题 generation。宽度、字体和主题变化会使布局失效，内容未变时只复用 AST。视口窗口用可变高度前缀索引定位起止消息，渲染区间外保留高度占位。

对于正在输出的最后一条消息，采用增量 Markdown parse checkpoint。仅重解析末尾未闭合代码块、段落或列表。SSE 合并间隔限制为一个目标帧周期，减少每秒数百次重排，同时让文字在 6.944ms 内呈现。

### 星图布局与绘图批处理

拓扑 generation 变化时在后台计算 relation 类型、八叉树与布局坐标。交互帧只投影可见节点、更新相机并构造绘制批次。缓存 endpoint index 和 relation kind，避免每帧把 edge string 查两次 Map。使用 Arc 拥有不可变拓扑，渲染函数只复制 Arc 引用。将同类型直线、曲线与星点分组为少量 Mesh，限制实际 painter shape 和 GL draw call。

Barnes-Hut 八叉树仅用于节点数超过基准测得的 break-even 阈值。当前默认 N=180，应继续使用小图精确法并测量不同密度和边数。空间哈希只用于有限半径近邻力，不能假定所有远程关系的力为零而改变视觉。

### Rust GPU 和资产流水线

保持图片解码后台化和每帧上传上限。增加上传字节数预算，按像素字节数限制单帧纹理上传，而不是仅限制张数。资源未变时避免每帧重算网格拓扑 CRC。将 Studio Rig 的 HashMap、顶点及索引 scratch 改为 Renderer 内部持久缓存，并按 document generation 失效。2.5D 的深度、阴影和隔离组 pass 按实际效果设置独立预算。

静态玻璃模糊继续使用 L1 key 缓存。交互动画期间优先复用低清目标，再在收敛时更新一次完整分辨率。图形 profiler 应使用异步 GPU timer query，不在 UI 线程等待查询结果。

### Node Core 和 ECHO 检索

- 保持大库查询经 Worker 隔离的路径。对高并发采用有界 Worker 池，而不是无界新建线程。优先复用连接和矩阵缓存，所有取消、读事务和 model callback 都保留现有语义。
- 元数据 Float32 路径实现 Top-K 堆。比较并列分数时继续采用 source id 和 ptr 次序。分配复用 query TypedArray，给候选分块评分以限制临时对象数。
- 独立向量库继续使用既有 int8 粗排与 Float32 精排。热点 profile 应报告 scanned、coarseK、topK、矩阵缓存命中和构建毫秒数。
- 对帧搜索索引对齐检查增加可验证 generation 快速路径。内容写入后 generation 必须由同一事务更新。后台完整检查保留原来的缺失与孤儿判据。
- Worker 内部同步 SQLite 读只影响 Worker。要提高并发，在池中按数据库路径进行读负载限制，避免磁盘随机读与内存向量矩阵重复复制压垮缓存。

## 补丁优先级清单

下列行号均为当前源代码锚点。修补会让后续行号变化。所列复杂度为源码结构推导，不是本次跑出的速度倍数。3 至 10 倍目标必须由相同数据集和目标硬件上的前后测量确认。

### P0 先消除工作量随历史线性增长的路径

1. **虚拟化消息流并缓存 Markdown**

   目标位置为 native/agent-soul-desktop/src/workspace/mod.rs 的聊天 ScrollArea 和 render_single_message，当前锚点分别为 5056-5118 与 6294-6320。workspace/markdown.rs:80-82、731-735 是 AST 解析入口。

   为消息维护 revision、AST 和宽度相关 Galley 缓存。消息项改用引用。变高列表使用 Fenwick Tree 保存高度前缀，二分查找可见起止位置，绘制成本从全消息 O(M+L) 降为 O(log M+V)，V 是可见消息和 overscan 数量。流式最后一条使用增量 checkpoint。优先覆盖 300、1200 和 2000 条消息验收。

2. **向量搜索将全量 sort 替换成固定容量堆**

   目标函数为 src/db/echo-vectors.mjs 的 searchEchoSourceVectorsInMeta，当前锚点为 553-584。建立稳定 tie-break 的 K 容量最小堆，内存从 O(N) scored 对象变为 O(K)，排序部分从 O(N log N) 变为 O(N log K)。N×D 点积不变。src/db/vectors-store.mjs:929-961 已提供可复用的堆实现范例。前后对照应保证 topK ptr 与顺序完全一致。

3. **合帧 SSE 增量并合并重绘通知**

   修改点为 native/agent-soul-desktop/src/api.rs:6682-6698、6718-6739、6973-6982，消费点为 native/agent-soul-desktop/src/main.rs:6415-6460。增加每个上下文一个 pending atomic 标志，一批事件最多一次 repaint 通知。将同类 Delta 在一个显示帧窗口内合并，遇到完成、工具、错误或跨类型事件立即 flush。事件队列顺序和内容必须与原始流逐项一致。

4. **去掉星图每帧深拷贝与可复用临时数据**

   目标点为 native/agent-soul-desktop/src/panels/echo_panel.rs:2783-2885 和每帧边扫描 2899-2917、2993-3109。PanelsState 保存 Arc<GraphTopologyResponse>。缓存 node id 到 index、按需计算搜索命中和 relation 分类。交互时只更新投影坐标。把 topology clone 从每帧 O(V+E) 降为一次 Arc clone O(1)，将边字符串 HashMap 查找改为紧凑整数索引访问。

5. **优化贴图 LRU 的淘汰**

   目标函数为 native/agent-soul-desktop/src/ui_assets.rs:932-949。将每次淘汰全表 min_by_key 改为双向 LRU 链表或带 generation 的最小堆。目标为插入和单条淘汰 O(1) 或 O(log C)，避免多项淘汰时 O(RC) 重扫。保持字节预算、protected key 和单项超预算行为。

### P1 达到稳定 144Hz

1. **统一 144Hz 与静止睡眠调度**

   目标点为 native/agent-soul-desktop/src/main.rs:12311-12312、12718-12745、17567-17688，以及星图和 Live2D 的 16ms 调度。由单一 FrameScheduler 收集动作，目标周期 6.944ms。替换普通静止态 1500ms 定时重绘为无定时等待，并把后台轮询移出 UI update。桌宠子视口单独配置活动预算。显式配置并读取目标 present interval，记录系统实际刷新链路。

2. **弹簧改解析解并统一活跃集合**

   目标函数为 native/agent-soul-desktop/src/ui_motion.rs:247-325、648-665。实现欠阻尼、临界阻尼和过阻尼闭式解。将活跃弹簧维护成稳定 ID 集合。活跃更新 O(S_active)，落稳后从集合移除，不再扫描全部休眠弹簧。暂停恢复依然钳制输入或解析大 dt，保持状态有限。

3. **星图大图启用 Barnes-Hut**

   目标为 native/agent-soul-desktop/src/panels/echo_panel.rs:1487-1759，缓存入口为 1824-1845。节点规模超过基准 break-even 后建立 3D 八叉树并按重心计算近似排斥，平均 O(N log N)。同步修复 topology_fingerprint，把边 generation 纳入布局失效条件。保留低 N 精确解，固定输入要保证 deterministic 输出。

4. **Studio Rig 保留 CPU 和 GPU 暂存容量**

   目标为 native/studio-rig/src/gl_renderer.rs:2125-2139、2184-2185、3161-3260。Renderer 增加 document generation 查表和持久 scratch。网格拓扑变化时更新索引摘要，稳定帧不重复计算 CRC32。顶点仍需按动画更新，但复用 scratch 容量，减少每帧分配。按 mesh count 分解上传与 draw 的 CPU 时间。

5. **Live2D 网格上传与绘制合批**

   目标为 native/agent-soul-desktop/src/live2d.rs:2705-2768、3511-3550。把 36 切片的静态索引拓扑缓存，将动态坐标更新写入复用的 GL 缓冲。按纹理层合并状态切换。眨眼和口型需要独立纹理采样时保留图层语义，不能以合批改变 alpha 顺序。

### P2 引擎级榨取

1. **候选向量块级 SIMD/WASM kernel**

   目标位置为 src/db/echo-vectors.mjs:565-584 和 src/db/echo-vector-cache.mjs:818-877。先复用连续 Float32 矩阵与查询向量，按块积累多个点积。验证 Node 当前 V8 是否已自动向量化，再决定是否使用 WebAssembly SIMD。按 N×D 规模、cache miss、矩阵构建和 scoring 单独测量。独立 vectors-store 的 int8 粗排已有 4 倍载荷压缩，不为它重复做相同编码。

2. **星图静态数据与 GPU 线批次**

   目标位置为 echo_panel.rs:2684-2722、2993-3109。将曲线控制点模板、标签和节点静态颜色缓存，投影只更新动态坐标。将边样式映射成稳定 draw batch，profile 确认减少 CPU shape 构造和 GL 命令数。超过 GPU 顶点预算时按可见区域裁剪。

3. **Tide R2 和 UI 图元缓存池**

   目标位置为 native/agent-soul-desktop/src/tide_r2.rs:459-475、865-885 与 native/agent-soul-desktop/src/ui_kit.rs:3155-3245。复用 65 点弧线和 31×64 波形缓冲，稳定形状只更新顶点坐标。以主题 generation 和矩形尺寸使缓存失效。静态 shape 数据应在布局变化时重建，不在每帧创建 Vec。

4. **有限并发 ECHO Worker 池与矩阵预热**

   目标为 src/db/echo-query-worker.mjs:91-133、275-355 与 src/db/echo-vector-cache.mjs:60-109。现有路径已有单 Worker 复用、按数据库路径共享矩阵缓存及 LRU。P2 增加有界池时需按磁盘与内存预算限制副本数，并让每个源只在一个 Worker 构建矩阵，避免冷启动并发重复扫描。通过 source generation 让所有 Worker 的缓存一致失效。

## Frame-Time Profiler 与验收指标

Profiler 以 Cargo feature 或编译时开关控制，禁用时不产生计时调用、锁、字符串和分配。启用时用固定容量环形缓冲或原子直方图记录纳秒时间。百分位统计在低频后台读取，不能在 update 热路径排序样本。

**每帧采集**

- Rust update 总 CPU 时间与分阶段耗时，包括 event drain、状态更新、egui 构建、纹理上传及工作区面板。
- GPU timer query 的场景执行时间，异步读取上一批结果，禁止同步等待。
- 呈现时间戳、帧间隔和 missed deadline 数。CPU 工作时间与等待 VSync 分开，实际 present 可用 ETW 或 PresentMon 对照。
- P50、P95、P99、最大值，以及大于 6.944ms 的帧占比。
- 每秒 repaint 请求次数、每个视口请求来源、实际 update 次数和无状态变化的重绘次数。
- RSS、已提交纹理 RGBA 字节数、Studio Rig estimated_vram_bytes、FBO 尺寸、上传字节数、每帧 draw call 与 shape 数。TextureLruCache::total_bytes 和 estimated_vram_bytes 是程序估算值，不能称为驱动实际 VRAM。

**目标场景与阈值**

| 场景 | 最短采样 | 验收 |
| --- | --- | --- |
| 前台静止桌面 | 10 秒 | 每视口无定时 repaint 请求，0 帧 |
| 控件拖拽、弹簧和窗口缩放 | 120 秒 | 真实 present 144Hz，P95/P99 间隔不超过 6.944ms，超预算帧小于 1% |
| SSE 输出 | 120 秒，分别模拟 30、100、300 个 Delta/秒 | 每帧至多一次批量 UI 更新，完整事件顺序，输入到首次呈现 P95 不超过 13.9ms |
| ECHO 星图 | N=32、180、300、600，稀疏和高密边集 | 报告布局毫秒、节点对或 octree cell 数、shape 数、每帧分配字节 |
| 长对话 | 300、1200、2000 条，包含普通文本、代码、表格和图片 | 滚动稳定在 144Hz，布局成本随可见数增长，AST 缓存命中率大于 95% |
| Live2D 与 Studio Rig | 静态、口型、交叉淡化、2.5D 深度阴影分别采样 | CPU P99 与 GPU P99 分别落在 6.944ms 帧预算内，上传字节和显存不随静止时间增长 |
| 纹理缓存与长期运行 | 10 分钟切换主题和素材 | RSS、纹理池与显存估算预热后不持续增长，纹理池不得超过当前 384MiB 配置预算 |

每个场景至少预热 10 秒并采集 120 秒，至少运行三轮。固定提交、素材、显示器刷新率、电源计划、窗口尺寸、Node 版本和 GPU 驱动。报告每轮分位数及中位数，不能只报告平均 FPS。以 profiler 关闭的 release 构建复核开销，确保遥测开关本身不改变帧调度。

## 落地顺序与风险

1. 先把 profiler 和 10 秒静止检查做成可重复运行的基线。记录 60Hz 与 144Hz 显示器的实际 present。
2. 再完成消息虚拟化、Markdown 缓存、向量 Top-K 与 SSE 合帧。这些变更减少全量工作或无效唤醒，便于直接比较性能。
3. 引入统一视口调度器与 144Hz 测量。检查 eframe/glow 默认交换设置后显式设置正确值。
4. 以 profiler 数据决定 octree 节点阈值、持久缓冲规模和 Worker 池大小。
5. 最后做 SIMD/WASM、图形 batch 和缓存池等复杂改动。所有近似算法都保留精确参照实现以作结果对照。

星图 Barnes-Hut 会改变近似力，应以确定性数据集校验星点最小间距、关系分区偏移和布局稳定性。消息虚拟化要验证变高文本锚点、向上滚动时的历史追加、图片加载后高度变化和流式末行跟随。SSE 合帧需保证工具状态、停止、错误和 HMM 事件没有被吞并或重排。纹理缓存和 Worker 扩容需保持预算和 generation 一致性。

## 审计限制

本文是静态代码审计，不代表目标设备已完成 144Hz 实测。源码注释里的历史耗时按其记录日期引用，没有在本次复测。NativeOptions 使用 eframe 默认交换设置，仓库源码未包含运行时 swap interval 检查。main.rs 在并行工作期间有未提交改动，行号依据本次最后读取的源文件快照，后续改动可能使行号漂移。Profiler 指标、预期复杂度收益和三倍至十倍目标均须进入工程补丁后按本文验收矩阵验证。
