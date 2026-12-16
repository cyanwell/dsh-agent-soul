# AgentSoul v4.3 ECHO × 换气架构极限压榨与算法统一蓝图

> 定位：在 `v4.3` 正确性三洞与关系算子基础之上，进一步释放 ECHO × 换气的理论上限。严格遵循通用数学原则（绝不针对任何具体题库或论文做硬编码过拟合）。

## 核心源码诊断（为什么原架构远未触顶）

1. **多通道分数缺乏统一校准契约**：混合召回将 FTS、向量、bridge、Hopfield、ledger 的倒数排名叠加后再乘多层启发式因子，与后续 dSB 的耦合权缺少统一效用/对数似然比尺度。
2. **行封顶在行归一化后被抵消**：若 $K'_{ij} = a_i K^0_{ij}$ 后直接按行和归一化 $P_{ij} = K'_{ij} / \sum_k K'_{ik}$，标量 $a_i$ 会被分子分母约去；应改用次随机转移 $P_{ij} = K_{ij} / \max(\kappa_{\mathrm{out}}, \sum_k K_{ik})$，既保 $\sum_j P_{ij} \le 1$ 又真实保留局部行封顶质量差异。
3. **关系算子默认需封堵双空来源文档边**：文档级关系边必须要求两端具备规范化非空 `sourceId` 且严格相等。
4. **单跳静态 BP 遇多跳链与跨语种公式退化**：一跳覆盖部分查询维度后，缺少零 LLM 的正交残差二跳投影与双通道公式/表格/引文结构字段。
5. **换气热冷切换缺滞回控制**：已有回页提交与抖动统计，但缺少 `HOT/COLD/PENDING` 双阈值 Schmitt Trigger 与最小驻留轮数 $D$。

---

## 第一章：八阶段统一目标与证据契约

将流程拆为两层数学对象：**检索/传播生成有界校准特征向量 $x_i(q) = [\ell_i, s_i, g_i, r_i, t_i, p_i]$ → 单调校准器输出对数似然比 $b_i(q)$（单位 nats）→ 预算下子模覆盖 + 冗余惩罚 + 原子组约束优化**：

$$F_{\mathrm{cov}}(S \mid q) = \sum_a \omega_a \left(1 - \prod_{i \in S}(1 - w_{ia})\right), \qquad R(S) = \sum_{\{i,j\} \subseteq S} \lambda_{ij},$$

$$\max_{S \subseteq V(q)} J(S) = F_{\mathrm{cov}}(S \mid q) + \eta \sum_{i \in S} b_i(q) - R(S) \quad \text{s.t.}\; \sum_{i \in S} c_i \le B_{\mathrm{memory}},\; G_k \subseteq S \lor G_k \cap S = \varnothing.$$

八阶段严格分责：`权限与身份过滤 → 双时态切片 → 直接多通道召回 → 校准融合 → 残差二跳召回 → 查询条件化图传播 → 偏序与原子组构造 → 预算下证据选择与结算`。

---

## 第二章：零 LLM 正交残差二跳 + 查询条件化无折返 BP

### 2.1 正交残差二跳投影

令单位查询向量 $q \in \mathbb{R}^d$，第一跳已覆盖锚点矩阵 $A_1 = [a_1, \dots, a_m]$。通过 rank-revealing QR / Gram-Schmidt 得有效正交基 $Q_A$：

$$\Pi_{A_1} = Q_A Q_A^\top, \qquad q_\perp = \operatorname{unit}(q - \Pi_{A_1} q).$$

当 $\|q - \Pi_{A_1} q\|_2 \le \epsilon$ 时自动退化为未覆盖查询实词与精确符号锚点。第二跳综合分：

$$s_2(j) = \langle q_\perp, \phi_F(x_j) \rangle + \lambda_e E_{\mathrm{rare}}(A_1, j) + \lambda_s S_{\mathrm{exact}}(A_1, j).$$

### 2.2 查询条件化无折返 BP（严格 $L_1$ 收缩保证）

每轮查询开始时固定非负查询条件化边权：

$$\widetilde w_{ij}(q) = w_{ij} \cdot \sigma(a s_{ij} + b s_{\perp j} + c e_{ij} + d r_{ij}), \qquad P_{ij}(q) = \frac{\widetilde w_{ij}(q)}{\max(\kappa_{\mathrm{out}}, \sum_k \widetilde w_{ik}(q))}.$$

消息迭代 $m_{ij}^{(r+1)} = P_{ij}(q)\big(o_i(q) + \gamma [\sum_k m_{ki}^{(r)} - m_{ji}^{(r)}]_+\big)$，在 $P_{ij}(q) \ge 0,\; \sum_j P_{ij}(q) \le 1,\; 0 \le \gamma < 1$ 下恒满足：

$$\|T_q(m) - T_q(n)\|_1 \le \gamma \|m - n\|_1, \qquad \|m^r - m^\star\|_1 \le \frac{\gamma}{1 - \gamma}\Delta_r.$$

---

## 第三章：通用结构化精确锚点与无隐藏顺序局部路径重排

1. **公式双通道表示**：$f(x) = (\text{rawCanonical}(x), \text{ASTSkeleton}(x))$，保留变量名/上下标精确通道，同时支持 alpha-renaming 骨架辅助召回（骨架匹配绝不覆盖精确匹配）。
2. **BM25F 分域加权 + 表格结构键**：拆分标题、正文、公式、表格单元、引文等字段；表格抽取 `(header, rowLabel, cellValue, unit, sourceId)` 稳定结构键。
3. **无隐藏 `chunkOrd` 的软次序路径求解**：综合章节硬优先边、显式节引用、术语首现-复现与段落衔接相似度，构造软代价 $c_{ij} = \alpha c^{\mathrm{heading}}_{ij} + \beta c^{\mathrm{citation}}_{ij} + \chi c^{\mathrm{term}}_{ij} + \delta c^{\mathrm{continuity}}_{ij}$，硬边 Kahn 排序后用 Beam Search ($O(B_w n^2)$) + 2-opt 局部交换求低代价序列。
4. **引文共指屏障**：规范化引文键 `(sourceId, documentId, citationKey)`，零跨文档语义串味。

---

## 第四章：工作集条件化检索与 Schmitt 双阈值滞回

定义工作集主题子空间 $Q_H$ 下的查询新颖度 $\nu(q \mid H) = \|q - \Pi_{Q_H} q\|_2$ 与冷页条件化效用：

$$U(p \mid q, H) = \frac{\Delta F_{\mathrm{cov}}(p \mid S) + \lambda \nu(q \mid H) I(p; q) + \mu\,\mathrm{surprise}(p)}{c_p}.$$

对门牌与原子组维护 `HOT / COLD / PENDING` 三态 + 最小驻留轮数 $D$ + 双阈值滞回（$\theta_{\mathrm{on}} > \theta_{\mathrm{off}}$，连续 $h$ 轮低于 $\theta_{\mathrm{off}}$ 才换出），抑制边界噪声抖动并保证硬组/冲突组整体换页。

---

## 第五章：防过拟合离线自进化（Safe Offline RSI）

1. **簇级三分防泄漏**：按会话/文档簇切分 `dev / val / locked-holdout`；安全/权限/时态硬约束永不参与调参。
2. **混合寻优 + Pareto Archive**：固定种子 Sobol 覆盖离散组合 + 连续坐标/演化搜索，保留（准确率 / 溯源 / token / 延迟）非支配前沿。
3. **簇级配对统计晋级门**：配对经验 Bernstein 下界 + PAC-Bayes 界共同守门；任一关键域超退化阈或权限/来源违规即一票否决。
4. **版本化原子落盘与回滚**：`echo-v43-calibrated-profile.json` 记录 schema、特征顺序、参数、校准器哈希、语料哈希、分区标识、统计报告与父版本，启动校验失败自动回退上一稳定版本。
