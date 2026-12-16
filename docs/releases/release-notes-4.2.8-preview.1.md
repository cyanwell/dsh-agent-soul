# AgentSoul v4.2.8-preview.1（预览轨）

> 轨道：`v4main` 预览轨（稳定轨 `ASstable` 严格保持 `v4.1.2`）

## 核心亮点

1. **「团队统一作战群聊室」：反重力 Codex 专家台 v3.0 × Swarm 编队 × 委员会审议三合一**
   - **纯 Node.js 零第三方依赖原生引擎**（`src/team/codex-{engine,cost-radar,git-diff,sessions}.mjs`）：完整集成三池智能路由（`smart / auto / official / ssll / deepseek`）、DeepSeek UTC+8 分时电价雷达（闲时 `0.5x` / 高峰 `1x`）与累计省钱估算、5 大角色一键预设、单向无环容灾 DAG（`deepseek → official → ssll`）、官方 5h/7d 额度前瞻冷却、卡顿看门狗与 DeepSeek 384K 输出预算熔断、红蓝对抗议会、串联接力流水线（`build_audit_fix` / `research_build_verify`）、中文路径安全 Diff 抽屉、近 14 天 `~/.codex/sessions/` 历史会话打捞、凭据最小隔离脱敏及 Markdown 战报导出。
   - **TeamHub & Swarm 深度融合**：`TEAM_KINDS` 扩展至 `['swarm', 'committee', 'codex']`，新增 14 个 `/api/team/codex/*` 路由（受回环 + `X-Soul-Token` + 只读门禁保护），并为 `soul-swarm` 增加原生 `createCodexAdapter`。
   - **Rust 原生 GPU 一体化群聊驾驶舱**（`panels/team_panel.rs` + `panels/codex_deck_panel.rs`）：三栏响应式自适应布局（`>=1040px` 三栏 / `760..1040px` 双栏+抽屉 / `<760px` 单列），左栏频道列表 + 电价雷达 + 4 合 1 开群动作，中栏统一成员发言气泡流 + 流水线进度条 + 看门狗一键「升 GPT 接管」+ `@全体/@成员` 快捷输入舱，右栏可折叠成员名册 / 红绿源码 Diff / 原始终端与工具轨迹；委员会保留右上角一键切入 14 态矢量状态机与 DAG 详图。
2. **对话界面欢迎图构图自适应重构与细节零叠压**
   - 修复潮汐来信（`TideLetterR2`）欢迎图被私享青釉皮肤顶替；保留 `TideLetterR2` 忠实左右分栏护脸裁切与 48px 渐变斜切；
   - 其余 11 套主题升级为「上方 16:9 完整宽屏剧照 + 中间标题 + 下方横向 3 列快捷启程卡」布局，永不再切掉人物半张脸、永不裁断第 3 张启程卡；
   - 空会话欢迎态物理禁显 `↓ 回到底部` 悬浮按钮，并修齐工作区选择框与提示文字间距。
3. **复活全站「七大表面材质工艺」真实物理与几何管线**
   - 全面打通 `theme.rs → soul_gfx → stage_widgets → ui_kit → tide_r2 → theme_center`：磨砂玻璃、液态折射、宣纸乌丝（含右下朱砂微印）、战术斜切（45° 八边形 + L 形校准角标）、手账书签（内部虚线针脚 + 右上双色燕尾书签）、极光双线（双轨极光描边 + 四角微芒）、纯色素面（纯色实底零模糊零投影）全站（含顶部三大 UI 预设展示卡）即时生效，严格守住 `ST-LG-1` 对比度红线；
   - 五维深度工坊修复模糊半径默认换算偏差与滑块标签间距，并新增实时光学样板预览卡。

## 质量验真

- 独立红队 QA 守门审查：发现并 **100% 清零 5 项 P0 阻塞项与 5 项 P1 加固项**
- Rust 桌面端全量单元测试：**467 / 467 PASS**（含欢迎图保护、七大表面材质工艺、一体化群聊三档响应式及真实后端 1:1 契约门禁测试）
- Node 团队与 Codex 引擎测试：**18 / 18 PASS**
- Release `AgentSoulNative.exe`：零用户路径泄露（`pathHits=0`）、`--self-check` 全绿
