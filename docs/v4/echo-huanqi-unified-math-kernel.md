# ECHO × 换气统一数理内核

## 摘要与适用范围

本文把 ECHO 的长期记忆检索、换气的工作上下文折叠和 VCTX 外存读取写成同一套有限状态、预算约束与证据决策模型。它区分了当前源码已有的运算、可由附加假设证明的数学性质、以及尚待真实语料验证的工程假设。文中没有把“量子启发”当作物理量子计算，也没有把离线原型结果当作生产性能结论。

提出的内核由四个可分开消融的算子组成。第一是带时态和来源权限的有向证据图。第二是信息增益与预算、前缀稳定性联动的帧选择器。第三是三值符号检索与低秩图热扩散。第四是由独立留出集和安全门禁约束的低维参数搜索。每个模块都能退化到现有确定性检索、普通预算裁剪或完整精度向量路径。

## 一、代码现状与数学边界

下表描述本次读取的工作树代码。历史设计文档中的数字只在对应实验复现后才可视为测量结果。

| 区域 | 当前可观察到的实现 | 数学上尚未由当前实现提供的性质 |
|---|---|---|
| ECHO 混合检索 | `src/db/echo-hybrid-search.mjs` 按查询意图组合 FTS、向量、《墨》账本、实体桥接和可选 Hopfield 通道，使用动态权重 RRF，随后做时态证据处理、精排和 CRAG 门控。RRF 常数默认为 60。Hopfield 通道默认关闭。 | 现有融合分数不是互信息估计，也没有一般性的次模保证。 |
| 双时态 | `src/db/echo-temporal.mjs` 解析部分绝对和相对日期，分别读取事件时间与记录时间，并按来源、唯一 ID、可变性和明确的 supersede 关系生成有界冲突分数。 | 不是完整的双时态数据库代数。日期解析覆盖面和输入字段质量会限制适用域。 |
| 符号边重排 | `src/db/echo-signed-rerank.mjs` 区分不可变 `evidenceScore` 和可调整 `rankScore`，用来源限定指针建立有向废止边，并豁免 `append_only` 条目。 | 有向投影只对通过身份、来源和时序校验的边成立，不能推广成任意文本冲突判定。 |
| 持久图 | `src/db/echo-graph.mjs` 以 FTS 词项为种子，按边类型、时间衰减、调用次数、会话和关系权重扩展有限邻居。 | 当前搜索不是复 Hermitian 热核扩散，没有相位干涉项。 |
| 三进制检索 | `src/db/echo-ternary-client.mjs` 是带超时、熔断和状态读取的外部内核客户端。`src/db/echo-window-search.mjs` 可在启用时调用该后端。 | 当前 JS 客户端没有自行实现三进制位平面，也不能由客户端代码推出其 SIMD 性能或量化误差。 |
| 进化参数 | `src/db/echo-evolution.mjs` 使用固定种子、有限基因边界、回归检查、可选 holdout、盲评和显式批准路径。 | 现有门禁不是本文给出的 PAC-Bayes 证明，也不代表任何来源的 holdout 都相互独立。 |
| 六槽装配与缓存边界 | `src/agent/context-manager.mjs` 固定装配顺序并生成消息前缀指纹。遥测中的六类是 system、tools、static skeleton、history、dynamic tail 和 memory。system 由 persona 与 manual 合并，history 统计又将 input 合并计入，故六类遥测不等同于六条消息。锁定前缀边界在 static skeleton 之后。 | 前缀逐字节稳定只保证输入满足缓存键相同的一项必要条件，不保证宿主缓存必然命中。 |
| dSB 记忆打包 | `src/memory/huanqi/dsb-packer.mjs` 用 `+1` 表示全文注入、`0` 表示带门牌的折叠指针、`-1` 表示有验证冲突时的反事实警示。它显式计入信封、全文、警示和指针 token，使用确定性有限步动力系统，并可回退到可行贪心。 | 有限步 dSB 求解不证明全局最优，也不等于本文的次模贪心。非冲突条目不得仅因相似或耦合而被设为 `-1`。 |
| 换气门禁 | `src/memory/huanqi/working-set.mjs` 采用 0.72 默认水位、至少 3 步冷却或 8,000 token 增长、历史量下限和预计净节省量门槛。有效最小净节省为 `min(2000, max(250, 预算的10%))`，同时要求预计净节省比例至少为 12%。 | 水位和估算节省量是工程策略参数，不是信息论常数。 |
| VCTX | `src/vctx/corpus-ptr.mjs` 定义安全的语料页与结果门牌。`src/vctx/corpus-pager.mjs` 支持流式扫描、2,048 byte 页、64 KiB 输出硬顶、脱敏和安全路径检查。`src/vctx/budget-arbiter.mjs` 按固定槽位、历史、导航和本轮输入预算分两阶段仲裁。 | “100 MB”见 `docs/v4/refs/vctx-100m-v1.5.md` 的架构企划，不能据此声称当前部署已通过 100 MiB 驻留、热切换或时延基准。 |
| 换气检查点 | `src/agent/context-manager.mjs` 的默认路径偏向 sticky epoch，旧工具结果可用头尾片段和 `v4log` 门牌折叠，水位触发时追加 summary 与检查点事件。 | 当前上下文摘要本身有损。只有原始帧仍耐久可读且门牌可解引用时，组合操作才可逆。 |

当前 `estimateMessageTokens` 采用字符数除以 2.2 再加消息开销的启发式估计，VCTX 仲裁也接收整数估值。因此代码里的 `totalTokens <= budget` 目前是估值闭包，不是对所有模型 tokenizer 的真实 token 证明。要把 knapsack 预算定理落到宿主请求，成本 `c_i` 必须由相同模型的权威 tokenizer 或经保守校准的上界给出，并在最终序列化后复核。

本仓库的既有理论审计 `docs/v4/echo-mathematical-foundations.md` 已指出，反馈闭环不必然漂移，固定策略或外部约束策略就是反例。这里沿用同一标准。本文只证明明确假设下的局部性质，不声称任何在线无监督调参都必然塌缩。

## 二、公理化的联合状态空间

### 2.1 节点、门牌和双时态

在离散时刻 (t)，令联合实体集为

\[
X_t=M_t\sqcup W_t\sqcup V_t.
\]

这里 (M_t) 是 ECHO 长期证据视图，(W_t) 是本轮上下文视图，(V_t) 是 VCTX 外存页与结果视图。原始会话帧、工具原文和外部源文件属于耐久来源层。索引、摘要、嵌入、三值编码及检查点都是可重算或可解引用的派生视图。

每个证据实体 (x\in M_t\cup V_t) 至少带有

\[
x=(id,source,ptr,kind,\mu,t_v^-,t_v^+,t_r,polarity,digest),
\]

其中 `source` 是来源域，`ptr` 是限定门牌，(mu\in\{\text{mutable},\text{supersede},\text{append-only}\}) 是可变性类别，([t_v^-,t_v^+)) 是事实有效时间，(t_r) 是系统记录时间，`polarity` 是证据极性，`digest` 是原文或页内容的完整性摘要。记录时间不能代替事件时间。一次后续纠正会改变系统现在的知识，但不应改写“当时系统记录了什么”。

联合图是带类型、方向、权重和双时态的有向多重图

\[
G_t=(X_t,E_t,w,\tau_v,\tau_r,\ell),
\]

边标签 (ell) 可取 `supports`、`refutes`、`supersedes`、`refers_to`、`derived_from`、`page_of`、`checkpoint_of`。一条合法的废止边必须由明确的来源限定关系建立，且目标不得是 append-only 历史。旧事实在 `current` 查询中可被压低，在查询其有效时间区间时仍须保留。相似度不足以建立废止边。

VCTX 页表可以实现为

\[
V:ptr\mapsto(sourceDigest,byteRange,pageNo,redactionPolicy,integrityState),
\]

查页先校验门牌、根目录范围和内容摘要，再读取原始范围。若页面输出经过脱敏，视图不能冒称与原始字节相同。此时只能证明脱敏视图可重复生成，不能证明脱敏结果可逆。

### 2.2 上下文窗口与 Prefix Cache

写作

\[
W=P\mathbin{\Vert}D,
\]

其中 (P) 是受保护的稳定前缀，(D) 是动态工作区。当前六类遥测中，system、tools 和 static skeleton 属于前缀保护区。history、dynamic tail 和 memory 属于动态部分。这里的 (Vert) 表示按宿主请求序列化后连接，生产验证应比较实际序列化字节或既有前缀指纹，而不是比较抽象槽名。

令 (h(P_t,P_{t+1})) 为两次请求从头开始逐 token 匹配的长度。定义前缀保留率

\[
\kappa_t=\begin{cases}
1,&P_{t+1}=P_t\text{ 且 tools 指纹相同},\\
\min(1,h(P_t,P_{t+1})/|P_t|_{tok}),&\text{其他情况}.
\end{cases}
\]

前缀保护不禁止动态消息追加。它禁止在缓存键边界之前插入、改写或截短已有内容。Prefix Cache 命中本身还取决于宿主、模型、缓存 TTL、路由和工具签名。故工程内核能保证的是 (kappa_t=1) 的稳定性不变量，实际命中概率的正下界需要额外的宿主契约。

### 2.3 符号与 Hilbert 空间

令节点 Hilbert 空间为

\[
\mathcal H_G=\ell^2(X_t;\mathbb C)\cong\mathbb C^{|X_t|},
\]

并令符号空间 (mathcal T^d=\{-1,0,+1\}^d\subset\mathbb R^d\subset\mathbb C^d)。查询可用归一化密度矩阵表示

\[
\rho_Q\succeq0,\qquad\operatorname{tr}(\rho_Q)=1.
\]

纯查询态是 (
ho_Q=|\psi_Q\rangle\langle\psi_Q|)。混合态 (
ho_Q=\sum_j p_j|q_j\rangle\langle q_j|) 表示多个查询通道的概率混合。只有显式保留复振幅和相对相位的分量才会干涉。概率混合的分量之间不会凭空生成相干项。

“记忆流形”在此指随追加增长的离散状态族 (M_0\subset M_1\subset\cdots)，不假定平滑坐标、微分结构或连续测地线。增加实体只扩展有限图和 Hilbert 维数，不要求重写原始证据。

## 三、联合信息瓶颈与预算变分目标

### 3.1 定义

给定查询随机变量 (Q)、候选集合 (C(Q)\subseteq M_t\cup V_t)、序列化 token 成本 (c_i>0) 和预算 (B)，选取 (S\subseteq C(Q))。定义

\[
\boxed{\max_{S\subseteq M\cup V}\quad
F_Q(S)=I(Q;S)-\lambda_{\mathrm{red}}R(S)
-\lambda_{\mathrm{cache}}\Delta_{\mathrm{prefix}}(S)
-\lambda_{\mathrm{temp}}D_{\mathrm{conflict}}(S)}
\]

约束为

\[
\sum_{i\in S}c_i\le B,\qquad
\kappa(S)\ge\kappa_0,\qquad S\subseteq C_{\mathrm{authorized}}(Q).
\]

这里 (I(Q;S)) 是被选观测与查询答案变量之间的互信息，(R(S)) 是重复覆盖代价，(Delta_{\mathrm{prefix}}) 是相对原稳定前缀的失配 token 估值，(D_{\mathrm{conflict}}) 是受来源与双时态约束的冲突暴露代价。各 (lambda\ge0) 必须由离线验证确定，不能凭形式自动推得数值。

可实现的稀疏形式是

\[
R(S)=\sum_{i<j}r_{ij}\mathbf1[i,j\in S],\quad r_{ij}\ge0,
\]

\[
D_{\mathrm{conflict}}(S)=\sum_i d_i\mathbf1[i\in S]
+\sum_{i<j}g_{ij}\mathbf1[i,j\in S],\quad d_i,g_{ij}\ge0.
\]

其中 (d_i) 只能来自已验证的失效、时间区间不符或明确的废止记录。成对 (g_{ij}) 只在两项证据同时出现在同一回答视图确有危害时设置。若查询要求历史状态，旧状态的 (d_i) 应为零。

### 3.2 次模定理及近似保证

**定理一。** 假设候选观测 (X_i) 在给定 (Q) 后条件独立，且 (I(Q;S)=I(Q;X_S))。若 (R) 与成对冲突项是非负权的两两共选函数，(Delta_{\mathrm{prefix}}) 和单项冲突代价是模函数，则 (F_Q) 是次模函数。若此外对全部预算可行的 (A\subseteq B\) 和 (i\notin B) 有

\[
F_Q(A\cup\{i\})-F_Q(A)\ge0,
\]

则 (F_Q) 在可行域单调、归一化且次模。

**证明。** 条件独立给出

\[
\Delta_I(i\mid A)=I(Q;X_i\mid X_A)
=H(X_i\mid X_A)-H(X_i\mid Q).
\]

若 (A\subseteq B)，条件熵对更多条件变量不增，因此

\[
\Delta_I(i\mid A)\ge\Delta_I(i\mid B),
\]

所以互信息项单调次模。指示函数 (mathbf1[i,j\in S]) 的边际只会随已选集合增加而不减，故 (R) 和成对冲突代价是超模函数。其负数为次模。模函数的相反数仍是模函数，因此组合后的 (F_Q) 次模。最后一个边际假设恰好给出单调性。证毕。

这个定理要求条件独立或经实测验证的次模信息估计。任意“相似度扣分”不能自动证明互信息次模。若冗余罚项使边际为负，目标仍可次模，却不再单调，标准 (1-1/e) 贪心结论就不适用。原型对小候选集穷举全部集合，分别检查单调边际和二阶差分。大候选集只能依靠结构假设或抽样审计。

**定理二。** 对单一 token knapsack (Sviridenko 2004) 约束和上述非负单调次模目标，标准部分枚举和连续贪心方法可达到至少 1 - 1/e（约 0.6321）的最优值比例。可执行构造会枚举少量大成本种子，在残余预算上优化边际收益密度，并对最后的分数项做舍入。只做整数密度扩展的简化实现不自动继承该 knapsack 保证。单纯按密度贪心而不做相应部分枚举，也不足以直接援引该保证。

证明要点是先对剩余预算建立 multilinear extension F(x)=E[f(R_x)]，其中每项以概率 x_i 独立进入 R_x。连续贪心沿可行单 knapsack 多面体的方向 v(t) 最大化 grad F(x) dot v。次模边际递减给出 dF(x(t))/dt >= OPT-F(x(t))，从 F(x(0))=0 积分到 t=1 得 F(x(1)) >= (1-1/e)OPT。先枚举最多三个大成本项，再用保持预算可行的标准部分枚举舍入处理分数点，得到离散可行集的同阶界。若省略连续扩展或预算可行舍入，则此证明不覆盖该实现。


在等成本或 cardinality (k) 情形，普通贪心有简短证明。设 (S_j) 是 (j) 步结果，次模性给出

\[
F(S^*)-F(S_j)\le k\max_{i\notin S_j}\Delta F(i\mid S_j).
\]

贪心每步选取最大边际，于是

\[
F(S_{j+1})-F(S_j)\ge\frac{F(S^*)-F(S_j)}{k}.
\]

递推后 (F(S_k)\ge[1-(1-1/k)^k]F(S^*)\ge(1-1/e)F(S^*))。

懒惰贪心给每个候选维护上次的边际上界。次模边际随 (S) 增长而下降，所以优先队列取出的候选若经重算后仍不低于其余上界，就与精确贪心这一步相同。其最坏时间仍可能达到精确重算量。令 (n=|C|)、(m=|E_C|)、(f) 为候选特征总数，直接选择实现约为 (O(n^2+nf+m))，加速实现常见情况接近 (O(n\log n+nf+m))，但最坏仍为 (O(n^2+nf+m))。Sviridenko 部分枚举的朴素实现最坏约 (O(n^5))，适合作为短名单参考实现，生产实现应采用经过验证的加速版本。

### 3.3 如何统一四类约束

多跳多样性由特征集合表达，例如来源、会话、实体桥和关系类型。条件信息对已有覆盖产生递减边际，因而避免把同一语义簇的多个副本当作独立证据。冗余去重由 (R(S)) 进一步扣减。双时态关系只沿已授权有向边形成 (D_{\mathrm{conflict}})，不会凭文本相似性清除 append-only 记录。前缀保护由 (Delta_{\mathrm{prefix}}) 计价，并由硬约束 (kappa(S)\ge\kappa_0) 锁边界。

若严格把 (P) 锁住，并只允许把内容追加到 (D)，可令所有可行项 (Delta_{\mathrm{prefix}}=0)，前缀约束就成为常量可行性条件。这样仍保留统一目标，但不会牺牲前缀换取一点检索分数。若前缀破坏项与 token 预算同时作为两个独立 knapsack 约束，不能直接沿用单 knapsack 的同一近似比。

## 四、量子启发的经典线性算子

### 4.1 密度矩阵与热核

将查询路由拆为秩 (r) 的列向量 (\Psi_Q\in\mathbb C^{N\times r})，满足

\[
\rho_Q=\Psi_Q\Psi_Q^*,\qquad\operatorname{tr}(\rho_Q)=1.
\]

对用于扩散的无向非负邻接矩阵 (A)，令 (D_{ii}=\sum_jA_{ij})，并以孤立点的对角约定形成

\[
L_{\mathrm{sym}}=I-D^{-1/2}AD^{-1/2}.
\]

其谱包含于 ([0,2])。扩散算子为

\[
K_t=e^{-tL_{\mathrm{sym}}},\qquad t\ge0.
\]

因 (L_{\mathrm{sym}}\succeq0)，(K_t) 是 Hermitian 收缩算子。它一般不保迹。给纯振幅评分时用 (K_t\psi)，并以其平方幅值排序。给条件密度矩阵时可作

\[
\rho'_t=\frac{K_t\rho_QK_t^*}{\operatorname{tr}(K_t\rho_QK_t^*)},
\]

分母为零时回退到未扩散的 (
ho_Q)。若需要无条件保迹通道，可用 Kraus 补全

\[
A_0=K_t,\qquad A_1=(I-K_t^*K_t)^{1/2},\qquad
\Phi_t(\rho)=A_0\rho A_0^*+A_1\rho A_1^*.
\]

有 (A_0^*A_0+A_1^*A_1=I)，故 (operatorname{tr}\Phi_t(\rho)=\operatorname{tr}\rho)。(A_1) 是把未留在图节点振幅上的概率交给显式汇点的损失补偿。只采用 (K_t\rho K_t^*) 而不归一化或加 Kraus 项时，不能称为保迹。这个补全是经典矩阵运算，不表示物理量子设备。

### 4.2 切比雪夫近似和干涉评分

令 (Z=L_{\mathrm{sym}}-I)，则 (\operatorname{spec}(Z)\subseteq[-1,1])。在该区间对 (e^{-t(z+1)}) 作切比雪夫展开

\[
e^{-tL_{\mathrm{sym}}}x\approx
a_0(t)T_0(Z)x+\sum_{j=1}^{k}a_j(t)T_j(Z)x,
\]

其中

\[
a_0(t)=\frac1\pi\int_0^\pi e^{-t(1+\cos\theta)}d\theta,\qquad
a_j(t)=\frac2\pi\int_0^\pi e^{-t(1+\cos\theta)}\cos(j\theta)d\theta.
\]

系数可以离线数值积分并按 (t,k) 缓存。递推为 (T_0x=x)、(T_1x=Zx)、(T_{j+1}x=2ZT_jx-T_{j-1}x)。稀疏矩阵向量乘每步 (O(|E|+N))，秩 (r) 的输入总复杂度为 (O(k(|E|+N)r))，额外工作空间 (O(Nr))。不需要特征分解。所需 (k) 随 (t)、误差容限和图谱变化，故不存在对任意图都成立的“毫秒级”常数。

令来自不同查询分支的扩散振幅为 (a_jK_t e^{i\phi_j})。节点 (v) 的相干分数为

\[
z_v=\left|\sum_j a_j(K_t)_{v,q_j}e^{i\phi_j}\right|^2
=\sum_j|a_j(K_t)_{v,q_j}|^2
+2\sum_{j<l}\operatorname{Re}\{a_j\bar a_l(K_t)_{v,q_j}\overline{(K_t)_{v,q_l}}e^{i(\phi_j-\phi_l)}\}.
\]

第二项后的交叉项可正可负，分别对应建设性与破坏性干涉。只有已验证的反证边或显式否定证据可以给分支设相反符号。干涉只改重排分数，不能改写证据文本、授权等级或 `evidenceScore`。若相位来源不可靠，退化为非相干分数 (∑_j|a_j(K_t)_{v,q_j}|^2)。

密度矩阵的概率混合不能直接使用纯态的交叉项。实现应对混合分量分别求分数再加权，只有被定义为相干的一组分量才共用振幅和相位。

## 五、平衡三进制、符号内积和拒答

### 5.1 编码与精确内积

单个符号为 (t_i\in\{-1,0,+1\})，对应支持、未知或无关、已验证反证或废止。二位平面用 (P,N\in\{0,1\}^d) 编码正负位置，约束 (P\land N=0)。查询 (q) 与候选 (x) 的内积可写成

\[
\langle q,x\rangle=
\operatorname{popcount}(P_q\land P_x)
+\operatorname{popcount}(N_q\land N_x)
-\operatorname{popcount}(P_q\land N_x)
-\operatorname{popcount}(N_q\land P_x).
\]

检索阶段不做浮点乘法，需 (O(d/w)) 个字长运算，(w) 为机器字位数。两个位平面占 2 bit/trit。五个 trit 可用一个 byte 的 243 个状态编码，实际固定长度为 1.6 bit/trit，适合存储但不一定适合直接随机访问。信息论熵上限是 (\log_2 3\approx1.585) bit/trit，只有三态近似均匀时达到。故“1.58 bit”是熵界，不是任意实现都能达到的实测内存占用。



### 5.2 误差界和适用限制

对分量先裁剪到 ([-1,1])，再以死区 (\delta\in(0,1)) 量化为 (-1,0,+1)，有逐维界

\[
|x_i-Q_\delta(x_i)|\le\max(\delta,1-\delta),
\]

故向量二范数误差至多 (√ d\max(\delta,1-\delta))。这个保守界显示死区量化不是一般意义上的近等距嵌入。对任意向量声称 Johnson–Lindenstrauss 界不成立。

若对单位向量用 (H) 个独立各向同性随机超平面作符号投影，夹角为 (\theta)，则不同号比例 (\hat p) 的期望为 (\theta/\pi)。Hoeffding 不等式给出

\[
\Pr\{|\pi\hat p-\theta|\ge\epsilon\}\le
2\exp\left(-\frac{2H\epsilon^2}{\pi^2}\right).
\]

因此以概率至少 (1-\eta)，夹角估计误差不超过

\[
\pi\sqrt{\frac{\log(2/\eta)}{2H}}.
\]

对 (N) 个预登记向量作并合界时，取 (H\ge\frac{\pi^2}{2\epsilon^2}\log(2N/\eta))。这给出与 JL 同阶的维数依赖，但证明对象是随机符号角度估计，不是上述任意死区三进制内积。含零符号时应按双方非零交集单独校准覆盖率和相似度误差。

### 5.3 Kleene、Belnap 与 CRAG

Kleene 三值逻辑可用于 (-1<0<+1) 的有序决策，定义 (\neg x=-x)，合取取最小、析取取最大。未知值 0 不代表反证。Belnap 逻辑则以证据对 ((s,c)\in\{0,1\}^2) 区分无证据、仅支持、仅反对和证据冲突。实现可以将 Belnap 对投影为 trit，再把“双向证据”用独立冲突位或冲突边保留下来。若把冲突压成普通 0，便无法区分“暂缺证据”和“支持与反对同时存在”。

CRAG 判定应将高置信支持、已验证反证和不确定拒答分开。一个保守规则是：只有支持超过校准阈值且反证低于阈值才输出 (+1)，只有可追溯的明确反证才输出 (-1)，其余输出 0 并弃答。阈值必须用与调参隔离的数据校准。原型的负例弃权率是 8/8，负例假阳性率是 0/8，但零次观测假阳性并不证明真实假阳性率为零。95% 单侧二项上界仍为 (1-0.05^{1/8}\approx31.2\%)。

## 六、离线进化与防自指发布门

### 6.1 自指风险的准确陈述

不存在“所有在线无监督自调参必然塌缩”的一般定理。一个固定且正确的无监督估计器可以稳定收敛。可证明的是，在特定反馈条件下会出现自我强化和选择偏差。

例如，若某记忆被注入上下文的概率为 (p_t)，并把自身是否被注入误作正反馈，采用

\[
p_{t+1}=p_t+\eta y_t p_t(1-p_t),\quad y_t=1\text{ 当且仅当该条被系统选中},
\]

则对任意 (p_0\in(0,1))、(\eta>0)，(p_{t+1}>p_t)，反馈趋向 1，而更新式完全不观察真实相关性。再叠加“搜索许多候选并取观测分最高者”，即使候选真实增益都为零，噪声最大值也具有正选择偏差。这些是充分反例，说明自产命中、曝光或复述不能替代独立质量标签。

### 6.2 有限单形和 PAC-Bayes 门禁

将待优化参数限制为有限维单形

\[
\theta\in\Delta^d=\{\theta_i\ge0,\sum_i\theta_i=1\},\qquad d\le8,
\]

再用预登记网格离散为有限假设集 (mathcal G)，先验 (P) 在读 holdout 前固定。对大小 (m) 的 i.i.d. 留出集、数据依赖后验 (Q)，PAC-Bayes-kl 界在概率至少 (1-\eta) 下对全体 (Q) 同时成立：

\[
\operatorname{kl}(\hat L(Q)\Vert L(Q))\le
\frac{\operatorname{KL}(Q\Vert P)+\log(2\sqrt m/\eta)}{m}.
\]

若候选是网格点上的点质量，均匀先验给出 (operatorname{KL}(Q\Vert P)=\log|\mathcal G|)。反解二元 KL 上界得到风险上界，再取 (1-)风险上界作为正确率下界。连续单形上的点质量相对连续先验具有无穷 KL，因此离散先验或有界方差后验是必要条件。

发布比较候选与现役基线，要求准确率下界不下降、负例假阳性上界不升、时间冲突抑制和权限硬门通过，并维持 prefix boundary 不变量。多个硬指标应使用分配后的置信预算或同时置信界。Pareto 前沿只用于 Dev 候选排序，每个硬指标不得被其他指标的收益抵销。线上策略只读取签认版本，不在线改写参数。

原型将三通道权重限制到三维单形网格，步长 (1/12)，共 91 个参数点，以训练集 Brier 分数做确定性邻点搜索。一个合成数据例中，40 个留出样本的基线正确率为 0.5，候选为 1.0。用总置信错误率 0.05 平分给总体错误和负例假阳性两项后，PAC-Bayes 正确率下界从 0.177734 升至 0.764577。由于只有 20 个负例，负例假阳性率上界仍为 0.405204。它通过本次门禁，只证明该合成夹具的代码路径和数值自洽。

## 七、换气 × ECHO 的闭环动力学

### 7.1 状态量与触发式

每轮维护当前 token 水位 (u_t=N_t/B_t)、前缀保留率 (\kappa_t)、查询相关的剩余边际信息密度

\[
m_t=\max_{i\notin S_t}\frac{\Delta F_Q(i\mid S_t)}{c_i},
\]

以及条件噪声熵密度

\[
h_t=\frac{H(X_{D_t}\mid Q)}{|D_t|_{tok}}.
\]

(m_t) 下降表示追加内容的单位 token 信息收益衰减。(h_t) 增大表示给定查询后动态区仍含较多不确定或无关变化。它们是监测量，阈值须在工作负载中标定。

把一次 epoch 压缩的效用差写成

\[
G_t=\lambda_B\Delta B_t
+\lambda_H(H_{before}-H_{after})
-\lambda_C\mathbb E[\text{cacheTokensLost}_t]
-C_{summary}-C_{io}.
\]

水位越线且 (G_t>0) 时允许执行完整检查点。若 (h_t\ge h_{crit})、(m_t\le m_{crit}) 且 (G_t>0)，可作为早期触发证据。事件时间窗缩小或模型上下文容量下降时可以独立触发重新仲裁。当前实现可供保守初值的是 0.72 水位、步级无损遮蔽后的剩余水位、冷却、历史体量和预计净节省量门禁。它们应作为可配置默认值，不能声称为普适最优阈值。

### 7.2 折叠、检查点和召回

给待折叠帧 (f) 定义当前查询条件边际信息 (g_f=I(Q;f\mid S\setminus\{f\}))，保留成本 (c_f)，检查点摘要成本 (c_s) 和缓存重建代价 (c_p)。优先考虑 (g_f/c_f) 最小的可折叠旧帧，但必须先排除硬约束、未结算决策、正在执行工具、人工锁定和高惊奇度锚点。折叠操作把活动视图替换为有界摘要、完整门牌及完整性摘要，门牌进入换气页表与 ECHO 指针索引。只折叠活动投影，不覆盖耐久原始帧。

对一个固定查询，可定义最小充分回填集合

\[
S_Q^*=\arg\min_{S\subseteq M\cup V}\sum_{i\in S}c_i
\quad\text{s.t.}\quad I(Y;X\mid S,Q)\le\epsilon,
\]

其中 (Y) 是待回答目标。检索先从 ECHO 找出带来源、时态和授权约束的记忆门牌，再以 VCTX 指针页补足原文。若后验残余不确定度仍大于 (epsilon)，继续取页；达到预算时返回未知或拒答。未知未来查询通常没有一份全局固定的有限“最小充分统计量”，因此充分性必须相对具体查询和明示的 (Y) 定义。

### 7.3 可逆性和缓存保证

若原始帧日志是耐久 append-only，折叠只改变活动视图，门牌映射对 ((source,session,seq,digest)) 唯一且能读取到原帧，则折叠与回页在原文层面可逆。证明是门牌解码后返回相同序列化帧，摘要不参与重建原文。若原文被删除、归档过期、指针注册截断、授权拒绝或脱敏改变输出，则此前提不成立，不能保证零原文丢失。当前换气工作集含有每会话热门牌数量上限，因此“热注册表全覆盖”也不是无限期保证。

对前缀，若每次压缩只追加新 epoch 检查点而不修改受保护前缀，则可证明 (kappa_t=1)。外部真实命中率满足

\[
\Pr(\mathrm{hit})=\Pr(\mathrm{hit}\mid P\text{ 稳定})\Pr(P\text{ 稳定})
+\Pr(\mathrm{hit}\mid P\text{ 变更})\Pr(P\text{ 变更}).
\]

前缀锁定只使第二项的事件概率为零，不给第一项提供正下界。除非宿主承诺相同缓存键以至少 (h_0) 概率命中，系统对外能证明的命中率下界仍为 0。若该契约存在且锁定前缀，才有 (Pr(\mathrm{hit})\ge h_0)。

## 八、离散数据结构、复杂度和代码映射

| 原语 | 可落地数据结构与接口 | 时间与空间 | 退化路径 |
|---|---|---|---|
| 双时态证据图 | `Map<scopedPtr, Evidence>`、排序的有效区间索引、CSR 正权扩散图及独立有向冲突边。输入可对应 `echo-temporal.mjs` 的时态规格和 `echo-signed-rerank.mjs` 的精确指针。 | 建索引 (O(N\log N+E))，短名单冲突投影 (O(n+e_c))，稀疏扩散 (O(k(|E|+N)r))。 | 缺时间字段时不做时间惩罚。身份不唯一或来源不符时忽略废止边。 |
| 三值向量 | 二位平面 `Uint32Array`，或五 trit/base-3 byte 块。读路径可封装为 `encodeTernaryBitPlanes`、`ternaryBitPlaneDot`。 | 编码 (O(d))，查询每候选 (O(d/w))，存储 2 bit/trit 或约 1.6 bit/trit。 | 后端不可用时走现有 Float32 窗向量检索。零编码和不支持维度只降低精度，不改权限结论。 |
| 联合选帧 | 候选短名单、特征倒排表、来源/会话覆盖计数、token 成本、cache prefix token 证书、冲突边。对应 `src/memory/huanqi/dsb-packer.mjs` 与 `src/agent/context-manager.mjs`。 | 穷举证书 (n\le12) 为 (O(2^n n^2))。短名单部分枚举朴素上界 (O(n^5))，懒贪心最坏 (O(n^2+nf+m))。 | 若不满足单调次模证书，退回现有 dSB 可行解或 token 密度贪心，并标记无近似比证书。 |
| Prefix 指纹 | 已有消息哈希、累计前缀哈希、tools 指纹和边界 token 计数。候选只可写入动态区。 | 对消息总字节数 (L) 的哈希为 (O(L))，额外摘要空间 (O(\#messages))。 | 哈希或模型/工具身份不匹配时当作前缀失配，停止 cache 命中率声明。 |
| VCTX 页表 | 既有 `corpus:<id>#p=<page>` / `#result=<hash>`、页文件范围、根路径校验和页完整性。可在 `corpus-ptr.mjs`、`corpus-pager.mjs` 上补充耐久的 ECHO 引用注册。 | 指针定位 (O(1)) 解析加 (O(\log F)) 文件定位；读取 (O(pageBytes))；页索引 (O(F))。 | 页不可读、权限不足、摘要失配时保留门牌并返回明确未取回状态，不编造内容。 |
| 安全离线进化 | 有界单形网格、固定 proposal seed、训练分数缓存、冻结 holdout、候选/基线配对与发布审计。对应 `echo-evolution.mjs` 的基因边界和批准流程。 | (G) 代、种群 (P)、评测成本 (C_e) 时为 (O(GPC_e))，网格空间 (O(|\mathcal G|)) 或流式 (O(P))。 | 置信界不优于基线或硬指标越线时返回现役参数。 |

推荐接口草案如下。它们是新数学原语的落盘位置，不表示本次改动了生产源码。

```js
rankJointEvidence({ queryState, candidates, temporalSnapshot, graph, budget })
  // -> { items, evidenceScore, rankScore, temporalProvenance, uncertainty }

selectContextFrames({ candidates, tokenBudget, lockedPrefix, cacheFloor, queryState })
  // -> { fullFrames, foldedPtrs, warnings, objective, budgetCertificate }

resolveEvidencePtr({ ptr, sourcePolicy, digest })
  // -> { status: 'resolved' | 'denied' | 'missing' | 'integrity_error', frame }

proposeOfflineGenome({ baseline, train, holdout, finiteSimplex, safetyPolicy })
  // -> { proposal, pacBayesBounds, paretoMetrics, approved: false }
```

实施阶段宜先把热核、符号检索和选择器接在 `echo-hybrid-search.mjs` 的候选短名单之后，以影子模式记录排序与门禁证书。下一步把帧选择器接入 `dsb-packer.mjs`，由 `context-manager.mjs` 提供实际 token 成本、前缀哈希和缓存边界。VCTX 解引用复用现有 `corpus-ptr.mjs` 与 `corpus-pager.mjs`。每一阶段都保留现有路径作对照，发布候选继续走 `echo-evolution.mjs` 的批准与回滚链路。

## 九、可证伪实验和当前实测

### 9.1 现有 ECHO 消融基线

本次运行 `benchmarks/v3/echo-ablation-runner.mjs` 得到 6 条合成文档、6 个查询的结果。

| 实验臂 | Recall@1 | Recall@5 | MRR@10 | 过期事实压制 | 负例弃答准确率 | 时态来源完整率 | p50 / p95 ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| `full_v422` | 0.8 | 0.8 | 0.8 | 1.0 | 1.0 | 1.0 | 6.659 / 219.786 |
| `lexical_baseline` | 0.6 | 0.8 | 0.7 | 0.0 | 0.0 | 0.0 | 0.331 / 1.489 |

六个查询无法支持统计显著性，p95 明显受单次高延迟样本支配。该基线没有 Prefix Cache 或 VCTX 页指标。它只用于确认 runner 当前工作和给后续消融提供同一小夹具起点。

### 9.2 原型运行表

脚本 `benchmarks/v3/math-kernel-prototype.mjs` 使用 Node v22.22.2、固定种子 `0x51a7e`，不依赖第三方包。刚完成的一次运行得到如下数值，墙钟时间会随机器负载变化。

| 检查项 | 实测值 | 解释 |
|---|---:|---|
| trit 内积一致率 | 1.000，Top-10 recall 1.000 | 96 个 2,048 维候选，与标量 trit 逐项比较 |
| 存储压缩 | base-3 19.98 倍，位平面 16 倍 | 相对同维 Float32 存储 |
| JS 位平面内积加速 | 8.84 倍 | 7 次计时中位数，执行顺序交替，固定 2,048 维合成检索 |
| 热核最大绝对误差 | (1.665\times10^{-16}) | 31 节点路径图、22 阶切比雪夫对 42 阶 Taylor 参考 |
| 热核吞吐 | 100 次 17.442 ms | 7 次计时中位数，系数预计算一次后复用，不含真实 ECHO 图构建 |
| 相消测试 | 1.00000000 | 中心点两条反相对称路径完全抵消到浮点容差 |
| 帧选择比值 | 1.000，穷举最优值 21.3 | 7 个可选候选、17 token 预算。仅该夹具恰好最优 |
| 次模证书 | 单调通过、次模通过 | 穷举 128 个集合与全部二阶边际关系 |
| Prefix 保留率 | 1.000 | 锁定前缀 UTF-8 字节逐字节相同 |
| 过期事实压制率 | 1.000 | 一条不满足当前查询时态的旧事实被候选门禁排除 |
| CRAG 合成负例 | 弃答 8/8，假阳性 0/8 | 该样本量对应的 95% 假阳性率上界仍约 31.2% |
| 单形进化 | holdout 正确率 0.5 至 1.0 | 48 训练、40 留出、91 点网格 |
| PAC-Bayes 正确率下界 | 0.177734 至 0.764577 | 总 (\eta=0.05) 平分给正确率和负例假阳性门 |
| 负例假阳性上界 | 0.405204，候选与基线相同 | 仅 20 个负例，说明门禁仍保守且不代表高精度总体保证 |

### 9.3 后续对照设计

真实数据实验应冻结语料快照、问题集、模型和 tools 指纹、时间截点、token 估计器及实现哈希。按来源与会话切分训练、Dev 和留出，排除重叠窗口、转贴副本和未来信息。

依次比较现役混合检索、关闭双时态冲突、关闭符号重排、Float32 对照三进制、无干涉热核、非相干热核、普通贪心对部分枚举懒贪心、dSB 对次模打包、sticky epoch 对滑动窗口。指标包括 Recall@k、MRR、过期事实错误率、反证误压率、CRAG 风险覆盖曲线、证据溯源完整度、token 超限次数、原文回页成功率、前缀字节保留率和宿主遥测命中率。每项增益都需同时报告 p50、p95、内存、样本量和置信区间。若次模前提检查失败或真实标签收益没有超过简单基线，应停用该原语并保留回退路径。

## 十、结论

可以严格证明的核心结果有三项。第一，在条件独立观测、非负冗余和冲突共选代价、模缓存代价以及边际非负条件下，联合目标是归一化单调次模函数。单 knapsack 的标准连续贪心和舍入方法具有 1 - 1/e 近似界。第二，稀疏对称归一化图的热核可用切比雪夫递推以 O(k(|E|+N)r) 近似，不需要显式特征分解。第三，双位平面的三进制内积对离散 trit 向量精确等于标量内积，Prefix Cache 的前缀字节不变量可由边界约束直接保证。

不能由现有代码或这些定理单独推出的是生产命中率下界、任意语料上的零误差检索、无限期原文可逆性、固定毫秒时延，以及无监督自适应必然崩溃。工程落地应先在影子模式积累可核验的证据、预算和缓存数据，再以独立真实留出集决定是否启用每个新算子。
