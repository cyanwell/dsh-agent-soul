// 单一写面 manifest —— HTTP 与 MCP 两条腿共用这一份（2026-11-10 · G2a）
//
// ★ 为什么要有这份东西：
//   写面的判据原先散在三处 ——
//     · mcp-proxy.mjs 的 WRITE_TOOLS（只给 stdio 的离线腿用）
//     · mcp-http.mjs 的 tools/call → **直接 callTool**（一条判据都没有）
//     · web/server.mjs 的每条 POST 路由（各自为政，谁也没说自己是写面）
//   三处各判各的，就一定会漂 —— 已经漂过一次：soul_autonomy 被列进 WRITE_TOOLS，
//   而它只调 Autonomy.check()，一个字节都不写。
//   漂的代价不是性能，是**验收时分不清「拒了」是设计还是 bug**。
//
// ★ 这份文件的角色只有一句：**它是唯一的判据。**
//   两条腿、两条路（/api 与 /mcp）都问它；谁都不许自己再抄一遍清单。
//
// ★ 默认行为不变：没有显式打开只读模式（AGENT_SOUL_READONLY=1）时，
//   下面这些判定**不拦任何东西**。只读模式才是「manifest 之外一律拒绝」的那个模式。
//
// ★ 拒绝的语义（这一条最容易被写错）：
//   只读模式命中的拒绝是 **服务在线时的拒绝** —— status=rejected / reason=UNAVAILABLE /
//   code=SOUL_READONLY。**绝不许用 SOUL_OFFLINE**：
//   「服务不在线」和「服务在线但不许写」是两件事，混用会让上游去查错方向
//   （SOUL_OFFLINE 的处置是「去起主服务」，而这里主服务明明在）。

export const MANIFEST_ID = 'g2a-write-manifest/2026-11-10';

/** 显式只读模式。只有显式写 1/true/on/yes 才算 —— 缺省、空串、乱写一律**不**开启。 */
export function readonlyEnabled() {
  const v = String(process.env.AGENT_SOUL_READONLY == null ? '' : process.env.AGENT_SOUL_READONLY).trim().toLowerCase();
  return v === '1' || v === 'true' || v === 'on' || v === 'yes';
}

/** 后台同步开关：AGENT_SOUL_SYNC=off 关掉首轮与定时。★ 显式 CLI 同步（tools/soul-sync.mjs）不看它。 */
export function syncDisabled() {
  const v = String(process.env.AGENT_SOUL_SYNC == null ? '' : process.env.AGENT_SOUL_SYNC).trim().toLowerCase();
  return v === 'off' || v === '0' || v === 'false' || v === 'no';
}

// ═══════════════════════════════════════════════════════════════════════
// 〇 · 事件账的写域（2026-11-10 · Aurabot 事件接入 core 化）
//
// ★ 为什么写进这份文件：这里已经是「写面判据的唯一一处」。事件账是**新的写面**，
//   如果只在 src/events/ 里用注释声明「我是唯一写者」，那和「谁都说自己没写」没区别。
//   写在这里，验收脚本可以 import 它做断言，读的人也不必翻三个仓库。
//
// ★ 唯一写者是谁：**core 自己**（src/events/store.mjs）。不是 DSH 进程、不是插件、
//   不是 Aurabot 模块、也不是原型 plugins/aurabot-ingress。
// ★ 目录不接受任意配置：<AGENT_SOUL_DATA>/events —— 判据在 src/events/index.mjs:eventsDirOf()。
//   这一条是硬要求：不让任何人把「权威账」指到 DSH_HOME 或别的工作区去。
// ★ 只读的外来账（永远不写，也不复制成第三份）：
//     · <状态目录>/事件队列.jsonl        —— lead-relay 的队列，写者是分身上报工具
//     · <状态目录>/lead-waker-台账.json  —— 唤醒台账，写者是 lead-waker
//   我们只读它们、把索引（Envelope）记进自己的账；权威仍是原文件。
// ═══════════════════════════════════════════════════════════════════════
export const EVENT_WRITE_DOMAIN = Object.freeze({
  id: 'event-ledger/2026-11-10',
  dirRel: 'events',
  dirFrom: 'AGENT_SOUL_DATA',
  soleWriter: 'agent-soul-core',
  writerFile: 'src/events/store.mjs',
  // ★ events.jsonl 是 2026-11-11 加的第二本账（帧 → 事件推导的结果）。同一目录、同一写者，
  //   但它**不是事实**：删掉它、从 envelopes 重跑即可重建。写进清单是为了让「这个目录里
  //   有哪些文件、谁在写」仍然只有一处判据 —— 否则下一个读清单的人会以为目录里只有四份。
  files: ['envelopes.jsonl', 'events.jsonl', 'cursor.json', 'status.json', 'errors.jsonl'],
  readOnlyForeign: [
    '事件队列.jsonl（lead-relay 队列 · 写者是分身上报工具）',
    'lead-waker-台账.json（唤醒台账 · 写者是 lead-waker）',
  ],
  note: '事件账只有这一份；manifest 之外的任何模块都不许 append 这些文件。只读的外来账不复制成第二份权威。',
});

// ═══════════════════════════════════════════════════════════════════════
// 〇·二 · 受控多模态附件暂存写域（2026-12-06 · Phase 0）
//
// ★ 唯一写者：**core 自己**（src/session/attachment-store.mjs）。
// ★ 目录固定落在 <AGENT_SOUL_DATA>/attachments，单附件落盘 <id>.bin + <id>.meta.json，
//   严格经过文件头魔数校验与 8MB 上限约束；对外仅暴露轻量 AttachmentRef（严禁 stagedPath）。
// ★ 只读模式（AGENT_SOUL_READONLY=1）下 POST /api/attachments/stage 一律返回 SOUL_READONLY 拒绝。
// ═══════════════════════════════════════════════════════════════════════
export const ATTACHMENT_WRITE_DOMAIN = Object.freeze({
  id: 'attachment-stage/2026-12-06',
  dirRel: 'attachments',
  dirFrom: 'AGENT_SOUL_DATA',
  soleWriter: 'agent-soul-core',
  writerFile: 'src/session/attachment-store.mjs',
  files: ['<id>.bin', '<id>.meta.json'],
  note: '受控多模态附件内容寻址暂存域；仅允许经魔数校验的图像原子落盘，TTL 仅清已折叠检查点旧附件或孤儿附件。',
});
// ═══════════════════════════════════════════════════════════════════════
// 一 · MCP：工具 × action
//
// ★ 只看工具名不够 —— 三种情形长在同一份清单里（预查 §3 实测）：
//   ① 写不写取决于 action（soul_ledger / soul_waker）
//   ② 危险不在自己写，而在把动作推给别人（soul_ask_host）
//   ③ 看起来像写其实不写（soul_autonomy —— 这就是被误列的那一格）
//
// kind: 'write'  → 该工具的某些 action 会落盘
//       'read'   → 全程不落盘（可能读盘、可能外呼，但**不写**）
// on:   '*' = 所有 action 都写；数组 = 只有这些 action 写
// default: 不给 action 时工具自己用的那个（必须与 callTool 里的默认值同字面）
// ═══════════════════════════════════════════════════════════════════════
export const MCP_WRITE_MANIFEST = {
  // —— 写类 ——
  // soul_ledger 只读；action=write 由 runLedger/callSoulLedger 永久 fail-closed。
  soul_ledger: {
    kind: 'read', default: 'list',
    why: '只读 list/stats；action=write 在 runLedger 与 MCP 边界均回 LEDGER_AUTH_REQUIRED，原始 JSONL 是历史档案。',
  },
  soul_waker: {
    kind: 'write', on: ['ingest', 'decide'], default: 'state',
    why: 'organs/waker.mjs:199/211 → #save() 写 <dataDir>/ledger.json',
  },
  soul_index: {
    kind: 'write', on: '*',
    why: 'adapters/mcp-tools.mjs:469/477/486 → store.create() + store.append() 写 frames.jsonl / index.jsonl',
  },
  soul_compact: {
    kind: 'write', on: '*',
    why: 'organs/compaction.mjs compactRange() 写压缩帧',
  },
  soul_ask_host: {
    kind: 'write', on: '*',
    why: 'control/hub exec() 把动作推给宿主 —— 宿主的写面我们不知道，一律不当读',
  },
  soul_cleanup: {
    kind: 'write', on: '*',
    why: 'organs/cleanup.mjs → control.exec(pruner/targeted-cleanup)：裁剪发生在宿主那边，v4 看不见它的写面'
      + '；目标留空时先做一次 GET 心跳取当前 lead（只读，与 soul_autonomy 同一份解析）',
  },

  // —— 读类（12 个：不落盘）——
  soul_autonomy: {
    kind: 'read',
    why: '只调 Autonomy.check()（organs/autonomy.mjs 的纯判定）+ 一次 GET 心跳取当前 lead（organs/lead-target.mjs，只读）；会写 autonomy.json 的 recordRun() 没有任何 MCP 入口',
  },
  soul_guard: {
    kind: 'read', external: true,
    why: '规则层纯判定，不写盘；配了 key 时可能发一次 LLM 请求（是外呼，不是写）',
  },
  soul_context: { kind: 'read', why: '只读投影 / 时间' },
  soul_file: { kind: 'read', why: '书房只读检索（索引在内存里）' },
  soul_recall: { kind: 'read', why: 'store.search / searchAll' },
  soul_frame: { kind: 'read', why: 'store.load' },
  soul_persona: { kind: 'read', why: '人格层渲染（文件读）' },
  soul_sessions: { kind: 'read', why: 'store.list' },
  soul_query: { kind: 'read', why: '墨 / 索引 / 书房只读检索' },
  // ★ 2026-11-12：索引面（meta.sqlite FTS）。只读 —— 它不改库，只 search()。
  soul_grep: { kind: 'read', why: 'meta.sqlite FTS 只读检索（取回式同步的入口）' },
  // ★ 2026-11-14：ECHO 派生索引（v9）的只读面。三条都**只有 SELECT**：
  //   Store 侧（src/db/store.mjs 的 echoSearch/echoOpen/echoStats）只碰 echo_* 七张表
  //   + sqlite_master；连 frame_index 都不读（idx: 永远打不开帧）。
  //   工具入口以 mode:'readonly' 打开 meta.sqlite（不迁移、不建库、不 mkdir）。
  //   ★ 它们还**先于 store()** 分派 —— 不构造 SessionStore（那个构造函数里有 mkdirSync）。
  soul_echo_graph: {
    // ★ 2026-12-02：图记忆检索。**主库只读，图库（独立小文件）可能写 calls 计数。**
    //   诚实声明为 write，因为它确实会 UPDATE echo-graph.db 的 gn.calls。
    //   ★ 但默认 track=false —— 默认路径不发那一条 UPDATE，
    //     只有调用方显式 track:true 时才累加（反馈信号要人为开启，不偷偷写）。
    kind: 'write',
    on: '*',
    why: 'runEchoTool → 主库 openMetaStore({mode:"readonly"}) 只做 SELECT（echo_words_fts / echo_words）；'
      + '图库 echo-graph.db 单独打开，仅当 args.track !== false 时执行 '
      + 'UPDATE gn SET calls = calls + 1（只影响图库，永不碰主库）',
  },
  soul_echo_search: {
    kind: 'read',
    why: 'adapters/mcp-tools.mjs runEchoTool → openMetaStore({mode:"readonly"}) → store.echoSearch()：'
      + '只有 SELECT（echo_words/_fts、echo_summaries/_fts、echo_index_sources）；无 INSERT/UPDATE/DELETE，不迁移',
  },
  soul_echo_open: {
    kind: 'read',
    why: '同一出口 → store.echoOpen()：SELECT echo_words / echo_summaries / echo_summary_src_seqs / echo_index_sources；'
      + 'idx: 只开摘要与有序 srcSeqs —— 不打开帧，也不读 frame_index',
  },
  soul_echo_stats: {
    kind: 'read',
    why: '同一出口 → store.echoStats()：SELECT + count(*)（含 sqlite_master 判表存在）；缺表时回 available:false，绝不建表',
  },
  soul_echo_semantic_search: {
    kind: 'read',
    why: 'adapters/mcp-tools.mjs runEchoTool → openMetaStore({mode:"readonly"}) + pinned local embedder; reads echo_vector_models/echo_word_vectors joined to echo_words and SELECTs source hashes only; no writes, no migration, no lexical fallback',
  },
  // ★ 2026-11-18 04:04 补登记：soul_echo_window_search 随第二套向量层（句子窗口）进来的，
  //   但只加进了 ECHO_TOOL_NAMES、没加进 manifest。
  //   后果和 11-11 那次 soul_skill 一模一样：G1「tools/list ↔ manifest 逐名相同」由 34 变 35 而挂，
  //   而这条自检正是防止「工具能调但权限判定不认识它」的 —— 红得对，是登记漏了。
  //   why 要能自己证明只读：只 SELECT echo_word_windows / echo_words / echo_vector_models，
  //   查询向量来自进程内 embedder，无写入、无迁移、无词面回退。
  soul_echo_window_search: {
    kind: 'read',
    why: 'adapters/mcp-tools.mjs → db/echo-window-search.mjs searchWindowVectors：SELECT echo_word_windows（word_ord/window_ord/char_start/char_end/vector_blob）+ echo_words（session/seq/content_hash）+ echo_vector_models；点积在 JS 侧算；无 INSERT/UPDATE/DELETE，不迁移',
  },
  soul_self: { kind: 'read', why: 'SELF 装配体检（只读文件）' },
  soul_mnemon: { kind: 'read', why: '热记忆投影探针（只读）' },
  soul_health: { kind: 'read', why: '计数 / 只读探针' },
  soul_diagnose: { kind: 'read', why: '会话帧回看，算候选，不写' },
  // ★ 2026-11-11 补登记：这个工具 11-11 才加进 MCP（技能加载器），但没同时登记进 manifest。
  //   后果就是 G1 那条「tools/list 与 manifest 逐名相同」由 19 变 20 而挂。
  //   why 要能自己证明只读：SkillLibrary 只做 readdir/stat/readFile，缓存是内存，不落盘。
  soul_skill: {
    kind: 'read',
    why: 'skills/index.mjs 的 SkillLibrary：readdir/stat/readFile + 内存缓存；get 只返回正文，不写',
  },

  // —— QQ 只读面（2026-11-11 · 第一批 8 个）——
  // ★ 全部 kind:'read'。下面每一条的 why 都要能**自证**：不说「它只是读」，
  //   而说「它读的是哪个出口 / 哪个文件，以及为什么这条路上没有写」。
  // ★ 为什么要逐条登记而不是给个 qq_* 通配：manifest 的判据是
  //   「不在表里 = 默认拒绝」。通配会让**将来**新加的 qq 工具自动获得放行，
  //   而那时它是不是写面根本没人看过 —— 那正是 fail-closed 要防的形状。
  qq_status: {
    kind: 'read',
    why: 'adapters/qq/client.mjs 的 call()：一次 OneBot POST get_login_info（+ 一次 get_status）；只读 data，不落盘',
  },
  qq_list_groups: {
    kind: 'read',
    why: '同上，OneBot get_group_list；只把群号/群名映射出来，不做过滤、不写盘',
  },
  qq_get_group_members: {
    kind: 'read',
    why: '同上，OneBot get_group_member_list；只读成员表，不写盘',
  },
  qq_get_recent_messages: {
    kind: 'read',
    why: 'adapters/qq/client.mjs 的 createQqConsoleClient().get() → GET /api/socialV2/recent；'
      + '会话令牌只进 x-agent-token 请求头，不落盘、不回显（这一条读的是 SnowLuma 桥接的内存态，不是本地文件）',
  },
  qq_get_unread_messages: {
    kind: 'read',
    why: '同一出口 GET /api/socialV2/unread；**不**调 mark-read，读完不会把未读清掉 —— 这一批里没有任何写动作',
  },
  qq_slang_query: {
    kind: 'read',
    why: '★ 本地没有黑话文件可读：黑话库在 SnowLuma 进程内存里，只经桥接控制台 GET /api/socialV2/slang/query 暴露'
      + '（已核：<OneBotGatewayRoot> 下无 slang/memory 命名的状态文件）。所以它是「控制台读」而不是「文件读」；'
      + '只 GET，不写，也不缓存到磁盘',
  },
  qq_memory_query: {
    kind: 'read',
    why: '同上，GET /api/socialV2/memory；只读轻记忆，不 append / 不 clear —— 写那三条（memory-append/remove/clear）一条都没搬',
  },
  qq_social_state: {
    kind: 'read',
    why: 'GET /api/socialV2/state；没有控制台时只读**进程内** Map 快照（adapters/qq/tools.mjs 的 stateCache），'
      + '不落盘；两者都没有就回 QQ_STATE_UNCACHED —— 不会为了「有东西可读」去写一份缓存文件',
  },

  // —— Aurabot 全局联动工具面（仅当内置 Aurabot 挂载且面板 bridge.dshTools=true 时动态暴露）——
  aurabot_status: {
    kind: 'read',
    why: 'src/aurabot/src/core/bridge.js ops.info()：只读返回内置 Aurabot 在线态/开关/心情/已加载模块清单，不写盘、不发消息',
  },
  aurabot_qq_send: {
    kind: 'write',
    on: '*',
    why: 'src/aurabot/src/core/bridge.js ops.send() → hub.deliver()：经白名单/总开关/试运行/outbox 向目标 QQ 好友或群发送真实外部消息',
  },
  aurabot_call: {
    kind: 'write',
    on: '*',
    why: 'src/aurabot/src/core/bridge.js ops.call()：可调用 Aurabot 模块导出方法（含记忆写入/模块状态修改等副作用），统一按 write 管控',
  },

  // —— 跨平台联邦通信协作（4 个一等工具）——
  soul_federation_peers: {
    kind: 'read',
    why: 'src/federation/mcp-tools.mjs → mesh.listPeers() / mesh.topology()：仅读取内存与只读拓扑快照，绝不写盘',
  },
  soul_federation_inbox: {
    kind: 'read',
    why: 'src/federation/mcp-tools.mjs → mesh.readInbox()：默认 markRead=false 仅读信箱不落盘；若显式传 markRead=true 或 ackMessageId 则在 classifyMcpCall 中按 write 拦截',
  },
  soul_federation_send: {
    kind: 'write',
    on: '*',
    why: 'src/federation/mcp-tools.mjs → mesh.sendMessage()：写 <dataDir>/federation/messages.jsonl 并向在线 WS 宿主直推',
  },
  soul_federation_reply: {
    kind: 'write',
    on: '*',
    why: 'src/federation/mcp-tools.mjs → mesh.replyMessage()：写回复信封并签收原消息',
  },

  // —— v1.5.0：《墨》SQLite 主动记忆与 ECHO 图脉冲（3 个一等工具）——
  soul_ledger_append: {
    kind: 'write',
    on: '*',
    why: 'organs/ledger-service.mjs → SQLite mo_ledger 受控写入（放行 fact/gain/loss/shelved/persona/container，promise 死守人签双闸，ref 门牌校验，0 字节写 JSONL）',
  },
  soul_ledger_trace: {
    kind: 'read',
    why: 'organs/ledger-service.mjs → traceRef()：只读 SQLite mo_ledger 与 ECHO openEchoPtr 双向回取原文，绝不写盘',
  },
  soul_echo_pulse: {
    kind: 'write',
    on: ['ack'],
    default: 'state',
    why: 'db/echo-graph-hmm.mjs：state/observe/reset 仅操作会话级内存临时权重（零写盘）；仅显式 action=ack 才向 echo-graph.db 写入 gn.calls + 1',
  },
  soul_companion_bus: {
    kind: 'write',
    on: ['emit', 'ask', 'invoke'],
    default: 'status',
    why: 'companion/bus.mjs：action=status/commands 为纯只读状态与指令清单（0 写盘）；action=emit 推桌宠气泡并可向陪伴会话写入 <=120 字 0-LLM 简记帧；action=ask 向陪伴会话发起受控伴聊模型请求；action=invoke 主动触发已注册的 @ 插件指令',
  },
  // —— v4.5.0：ECHO 事件世界只读诊断旁路与主题现状卡只读 MCP 工具 ——
  soul_echo_event_diagnose: {
    kind: 'read',
    why: 'memory/echo-event-sidecar.mjs diagnoseEventSidecar()：纯内存只读事件世界/因果边界诊断投影，绝不写盘、绝不改写召回结果',
  },
  soul_echo_topic_card: {
    kind: 'read',
    why: 'memory/echo-topic-card.mjs projectTopicCard()：直读授权 mo_ledger / mo_ledger_visibility / mo_ledger_supersede 输出 active/proposed/withdrawn/unresolved 主题现状卡，绝不写盘',
  },
};

export const MCP_TOOL_NAMES = Object.keys(MCP_WRITE_MANIFEST);
// These are exposed only by the optional AuraBot coordinator. The global
// write policy still governs every name, including an unmounted adapter.
export const OPTIONAL_AURABOT_TOOL_NAMES = Object.freeze(['aurabot_status','aurabot_qq_send','aurabot_call']);
export const CORE_MCP_TOOL_NAMES = Object.freeze(MCP_TOOL_NAMES.filter(name => !OPTIONAL_AURABOT_TOOL_NAMES.includes(name)));


/** 工具这次调用用的是哪个 action。没给就用工具自己的默认（必须与 callTool 同字面）。 */
export function mcpAction(tool, args) {
  const spec = MCP_WRITE_MANIFEST[tool];
  const a = (args && typeof args === 'object') ? args : {};
  if (a.action != null && String(a.action) !== '') return String(a.action);
  return spec && spec.default ? spec.default : null;
}

/**
 * 判一次 tools/call。
 * ★ manifest 里没有的工具 → verdict='unknown' 且 write=true（默认拒绝，方向 fail-closed）。
 */
export function classifyMcpCall(name, args) {
  const tool = String(name == null ? '' : name);
  const spec = MCP_WRITE_MANIFEST[tool];
  if (!spec) {
    return { tool, action: null, write: true, verdict: 'unknown', why: 'manifest 里没有这个工具 —— 默认拒绝' };
  }
  const action = mcpAction(tool, args);
  if (tool === 'soul_echo_graph') {
    const tracks = Boolean(args && typeof args === 'object' && args.track === true);
    return {
      tool,
      action: tracks ? 'track' : 'read',
      write: tracks,
      verdict: tracks ? 'write' : 'read',
      why: tracks
        ? 'soul_echo_graph 显式传入 track=true 会更新独立图库 echo-graph.db 的 gn.calls 计数'
        : 'soul_echo_graph 默认只读（track!=true），仅对主库与图库执行 SELECT',
    };
  }
  if (tool === 'soul_federation_inbox' && args && typeof args === 'object' && (args.markRead === true || Boolean(args.ackMessageId))) {
    return {
      tool, action: args.ackMessageId ? 'ack' : 'markRead',
      write: true,
      verdict: 'write',
      why: 'soul_federation_inbox 显式传入 markRead=true 或 ackMessageId 会改写信箱状态落盘',
    };
  }
  const write = spec.kind === 'read'
    ? false
    : (spec.on === '*' ? true : (Array.isArray(spec.on) ? spec.on.includes(String(action)) : false));
  return {
    tool, action,
    write,
    verdict: write ? 'write' : 'read',
    why: spec.why || '',
    ...(spec.external ? { external: true } : {}),
  };
}

// ═══════════════════════════════════════════════════════════════════════
// 二 · HTTP：路由 × 方法
//
// ★ HTTP 的判据和 MCP 不一样：MCP 的粒度是「工具 × action」，
//   HTTP 的粒度只能是「方法 + 路径」—— 因为路由是 if 链，没有 action 这一层。
//   所以这张表就是**所有 HTTP 写面的全集**，写不下来的一定不是写面。
//
// ★ 只读模式下的规矩：
//   · 命中 HTTP_WRITE_ROUTES → 拒（在线拒绝，见 rejection()）
//   · POST /mcp → 交给 MCP 那一份 manifest，**逐调用判**
//   · POST /api/shutdown → 控制面例外（只认回环、只认 POST，实现在 index.mjs；不属写面）
//   · GET / HEAD → 读，照常（判据见 §三）
//   · 其余一律拒（默认拒绝）
// ═══════════════════════════════════════════════════════════════════════

/** 冻结写面 —— 只读模式一律拒绝。 */
export const HTTP_WRITE_ROUTES = {
  'POST /api/config': '写 config.json（含 llm.apiKey 明文）；写后读回比对',
  'POST /api/sessions': '建会话目录 + frames.jsonl + index.jsonl',
  'POST /api/onechat': '本机授权会话的话题编排、持续任务控制与显式引用',
  'POST /api/turn': '先 append 一帧，再跑整轮工具链（含 write_file）—— 写面在这条路上会再扩散一层',
  'POST /api/guard': '宪章审核的 POST 入口；配了 key 时会发一次 LLM 请求（外呼 + 无鉴权）',
  // ★ 2026-12-02：新增写口（主服务外层与手机通道共用同一份写面判据）
  'POST /api/index/sync': '立即同步索引：拉起 tools/db-sync.mjs 子进程写 meta.sqlite',
  'POST /api/setup/save': '首启向导保存配置：原子写 config.json（模型 / 本地免 key / authStyle / 灵魂目录 / 同步来源）',
  'POST /api/setup/complete': '首启向导完成：写 <dataDir>/setup-state.json 完成标记',
  'POST /api/chat/pair-code': '生成手机配对码（只在内存里，但它授权一台新设备）',
  'POST /api/chat/revoke': '撤销已配对的手机：改写 <dataDir>/chat-devices.json',
  'POST /api/pair': '手机通道兑换配对码：写 <dataDir>/chat-devices.json',
  // ★ 2.6 记忆同步（agent-soul-memsync/v1）：手机通道的导入口与 7310 的本机开关
  'POST /api/memory/import': '手机通道记忆同步导入一页：写 SQLite mo_ledger 导入批次 + mo_ledger_visibility，并改写 <dataDir>/memsync-state.json',
  'POST /api/chat/memsync': '设置记忆同步 accept（off/pull/push/both）：写 <dataDir>/memsync-state.json',
  'POST /api/chat/memsync/reset-epoch': '清掉某个手机来源的同步纪元（firstRowHash）：写 <dataDir>/memsync-state.json',
  // ★ v4.2.1：桌面端一键热切换远程 ACP（/api/acp/ws）端点开关并原子落盘
  'POST /api/pairing/acp': '热切换远程灵魂 ACP (/api/acp/ws) 端点开关并原子持久化至 <dataDir>/remote-acp-state.json（仅回环 + X-Soul-Token）',
  'POST /api/avatars/active': '切换当前 Live2D 角色或默认舞台模式：写 <dataDir>/avatars/state.json',
  'POST /api/avatars/import': '导入 Live2D / 2.5D 角色立绘资源：写 <dataDir>/avatars/<id>/',
  'DELETE /api/avatars': '删除用户导入的角色立绘目录',
  'POST /api/themes/active': '切换激活主题与视觉覆盖参数：原子写 <dataDir>/themes/state.json（并按需联动 <dataDir>/avatars/state.json）',
  'POST /api/themes/import': '校验并导入自定义主题包与图片资产：写 <dataDir>/themes/<id>/',
  // ★ v1.4.0：插件微内核 / 原生 Harness / 跨平台联邦 / 双核自愈与 Rust 代理写面
  'POST /api/plugins/discover': '重新扫描并登记用户插件目录',
  'POST /api/plugins/scaffold': '在 <dataDir>/plugins/<id>/ 下创建热加载插件脚手架',
  'POST /api/plugins/snapshots': '拍摄灵魂时光机插件快照并写 snapshots.json',
  'POST /api/plugins/rollback': '按时光机快照回滚插件启用状态并写 state.json',
  'POST /api/federation/register': '注册跨平台联邦节点并持久化 peers.json',
  'POST /api/federation/send': '跨平台发送协作消息并追加 federation/messages.jsonl',
  'POST /api/federation/reply': '回复跨平台消息并签收原消息',
  'POST /api/federation/ack': '签收联邦消息并落盘状态变更',
  'POST /api/federation/deliver': '按目标宿主+工作区+会话 ID 真实投递消息（找不到会话时可在指定工作区自愈拉起新会话）',
  'POST /api/federation/workspaces': '配置跨平台宿主专属通信工作区与默认承接会话映射',
  'POST /api/harness/steer': '向活跃原生会话注入实时 Steer 纠偏指令',
  'POST /api/harness/abort': '优雅中止活跃原生会话并追加中止帧',
  'POST /api/harness/mcp-servers': '动态添加并连接外部 MCP Server',
  'POST /api/p/watchdog/probe': '触发双核看护立即探测（可能记录诊断快照）',
  'POST /api/p/watchdog/heal': '触发双核看护白名单拉起/提案生成',
  'POST /api/dsh-turbo/start': '启动 Rust 原生 DSH 极速反向代理监听',
  'POST /api/dsh-turbo/stop': '停止 Rust 原生 DSH 极速反向代理',
  'POST /api/dsh-turbo/purge': '清空 Rust DSH 极速代理静态 LRU 缓存',
  'POST /api/dsh-turbo/peer-probe': '通过 Rust 内核发起本地回环对端探活',
  // ★ v1.5.0：《墨》SQLite 主动记忆写入与 ECHO HMM 图脉冲交互面
  'POST /api/ledger/append': '向 SQLite mo_ledger 受控追加一条主动记忆（0 字节写 JSONL）',
  'POST /api/echo/hmm/observe': '向会话级 HMM 图脉冲推进一轮观测（返回 Top-1 主动推送与推理链）',
  'POST /api/echo/hmm/ack': '确认采纳推送记忆，记入 echo-graph.db gn.calls + 1',
  'POST /api/echo/hmm/reset': '强制回收指定会话的临时图记忆权重',
  // ★ v1.6.0：Aurabot QQ 一键打通连接与内嵌 Harness 换气检查点压缩写面
  'POST /api/aurabot/qq-connect': '一键打通 Aurabot QQ / OneBot 连接：原子写 config.json 并热重连入出站通道',
  'POST /api/internal/aurabot/turn': 'Pure-Rust AuraBot 内部回环回合回调：经 SocialToolGuard + Core AgentLoop/LlmClient 生成社交安全回复',
  'POST /api/harness/compact': '对指定原生 Harness 会话执行换气检查点压缩：只追加写入 summary 与审计事件帧',
  // ★ v2.0.0：图记忆跨平台织网 / 候选《墨》审核 / 会话模型与思考强度 / 四域库维护 / 灵魂方舟 Soul Ark
  'POST /api/echo/graph/enrich': '增量构建 echo-graph.db 三类跨平台拓扑桥边（mo_anchor / semantic_bridge / co_entity）',
  'POST /api/echo/hmm/candidates/decide': '审核决定候选《墨》（accept 写入 SQLite mo_ledger 或 dismiss 忽略，promise 硬拒）',
  'POST /api/harness/model': '按会话持久化设置模型供应商、模型与思考强度（off/low/medium/high/max）',
  'POST /api/storage/maintain': '对记忆库执行 ANALYZE / PRAGMA optimize 维护优化',
  'POST /api/ark/export': '导出 Soul Ark 脱敏可迁徙灵魂方舟包（严禁明文凭据）',
  'POST /api/ark/import': '从 Soul Ark 灵魂方舟校验并恢复至指定目录',
  // ★ PR #45 安全后端：自定义模型供应商 / 快捷模型清单同步 / 端点探测写面
  'POST /api/llm/probe-models': '按协议向指定模型端点发起模型探测（携带鉴权上下文与外呼请求）',
  'POST /api/llm/custom-providers': '增/改/删自定义模型供应商（DPAPI 存密 + 原子写 config.json + 热重载）',
  'POST /api/llm/provider-models': '更新指定供应商的快捷模型清单（原子写 config.json + 热重载）',
  // ★ v2.2：Artifact 审阅账本写面与原生认知哨兵写面
  'POST /api/artifacts': '登记新 Artifact 元数据（含托管内联正文落盘）至 meta.sqlite artifacts 表',
  'POST /api/cognitive/query': '融合 HMM 认知状态加权执行既视感召回与风险/经验提示',
  'POST /api/cognitive/feedback': '记录认知哨兵采纳/忽略反馈并持久化至 DejaVu belief_events 与 HMM 图节点正反馈',
  // ★ v2.5：无痛版本更新下载与应用写面 + 对话区一键优雅换气写面 + 社区皮肤中心打包/PR 写面
  'POST /api/update/download': '从 GitHub 白名单域名流式下载指定发行版安装包与 SHA256SUMS.txt 至 <dataDir>/updates/',
  'POST /api/update/apply': '校验 SHA256 后打开更新目录、启动安装包或触发便携版就地更新脚本',
  'POST /api/context/huanqi': '对指定原生会话执行一键优雅换气检查点压缩：追加写入 summary 帧',
  'POST /api/themes/package': '校验并打包用户主题为 .soultheme 单文件落盘至 <dataDir>/themes/exports/',
  'POST /api/themes/prepare-pr': '生成符合 v4main 规范的 themes/<slug>/ 投稿目录与 PR 模板落盘至 <dataDir>/themes/pr-submissions/',
  'POST /api/themes/validate-microrig': '只读校验本地 .microrig 活体包魔数/清单/隐私红线（POST 传路径故需鉴权）',
  // ★ v2.6：在线社区主题商店与 GitHub CLI 社区协作（一键反馈提 Issue / 主题 PR / 脱敏诊断快照）
  'POST /api/themes/store/install': '从白名单 GitHub 域名拉取并校验 WCAG/体积/隐私后安装社区主题至 <dataDir>/themes/',
  'POST /api/themes/store/uninstall': '卸载用户已安装的社区主题（内置主题不可删除）',
  'POST /api/themes/store/external-asset': '按需下载并校验 SHA256 后安全解压外置主题大资源（如 P3R 4K 壁纸包）至用户壁纸目录',
  'POST /api/github/install-hint': '返回 GitHub CLI (gh) 一键安装与 OAuth 登录指引',
  'POST /api/github/auth-login': '安全唤起本机 gh auth login --web 浏览器授权登录',
  'POST /api/github/diagnostics': '收集强制经 privacy-guard 脱敏的系统诊断快照供提交 Issue 前预览',
  'POST /api/github/issue': '双重脱敏后通过本机 gh CLI 创建 GitHub Issue（支持拖放附件脱敏/去 EXIF 或降级生成预填 URL）',
  'POST /api/github/pr': '双重脱敏与白名单路径校验后通过本机 gh CLI 创建社区 PR（支持拖放图片/补丁/文档附件）',
  'POST /api/github/theme-pr': '校验 WCAG/体积/隐私三门禁后通过 gh CLI 提交社区主题 PR 至 v4main',
  // ★ v3.1：ECHO v3.1 可逆记忆自净 / 条件级负路由 / 元认知盲区地图写面
  'POST /api/echo/v31/hygiene/scan': '触发 ECHO v3.1 历史脏库污染扫描（POST 操作入口，记录扫描遥测）',
  'POST /api/echo/v31/hygiene/purify': '零删除可逆记忆自净：向旁路表 echo_hygiene_quarantine 写入隔离记录并沉降生态位',
  'POST /api/echo/v31/hygiene/restore': '可逆恢复 echo_hygiene_quarantine 旁路表隔离条目（更新 restored_at）',
  'POST /api/echo/v31/conditions': '向旁路表 mo_ledger_conditions 登记《墨》条件级负路由规则（零触碰 MO_APPEND_ONLY）',
  'POST /api/echo/v31/blindspots/resolve': '将元认知盲区地图（echo-blindspots.json）指定主题标记为已解盲',
  // ★ v3.1.1：ECHO 多底座 Embedding 升级体系（受控下载、底座激活与后台句窗向量构建写面）
  'POST /api/echo/embedder/install': '从白名单镜像站按需流式下载旗舰向量底座（Qwen3-Embedding-0.6B ONNX INT8）至本地模型目录',
  'POST /api/echo/embedder/activate': '原子写入 <dataDir>/echo-embedder.json 切换活跃向量底座（并可选启动后台句窗构建）',
  'POST /api/echo/embedder/build-windows': '在后台非阻塞启动指定向量底座的句窗向量增量构建任务（绝不覆盖旧模型向量）',
  // ★ v3.2.0：补全全部 ECHO v3 神经总线 / Darwin 进化 / ONNX Reranker 写面路由（100% 对齐 echo-query-http & reranker-http）
  'POST /api/memory/pulse': '配对端更新已共享的图脉冲约定与复核状态',
  'POST /api/echo/pulse-review': '图脉冲约定复核与用户确认',
  'POST /api/echo/kernel/recall': '交互式触发 ECHO v3 神经反射弧透视召回（L0/L1/L2，非只读态同步更新轨迹与盲区地图）',
  'POST /api/echo/kernel/fitness/action': '人工生态位干预：置顶 L0 金牌 (pin) / 唤醒 L2 休眠 (wake) / 手动降噪休眠 (dormant) 并落盘 echo-fitness.json',
  'POST /api/echo/darwin/evolve': '手动启动一轮 Darwin-ECHO 权重竞争进化并按双闸门落盘 echo-genome.json',
  'POST /api/echo/darwin/rollback': '将 Darwin-ECHO 参数基因组一键原子回滚至历史任意一代',
  'POST /api/echo/darwin/policy': '更新 Darwin-ECHO 每周空闲自动进化开关与单轮判官题数上限',
  // ★ v4.0 Wave 4：GeneVault 只追加版本仓受控激活与回滚写面
  'POST /api/echo/vault/approve': '受发布票与主体签认保护的 GeneVault 事务化激活（支持 expectedActiveEpoch CAS）',
  'POST /api/echo/vault/rollback': '携带目标兼容版本与预期活跃代的 GeneVault 只追加原子回滚',
  'POST /api/echo/reranker/install': '从受控白名单按需流式下载本机 Cross-Encoder 精排模型至 <dataDir>/models/reranker/',
  'POST /api/echo/reranker/cancel': '取消进行中的精排模型按需下载并清理临时文件',
  'POST /api/echo/reranker/uninstall': '安全卸载指定档位精排模型目录',
  // ★ v3.2.0：原生 Preset 持久化与会话级 Preset / 按需 PTC 开关写面
  'POST /api/harness/presets': '新增或更新自定义 Harness Preset 并原子写入 <dataDir>/harness-presets.json',
  'POST /api/harness/session/preset': '设置指定会话的活跃 Preset 与按需 PTC 开关（social-readonly 下强制禁用 PTC）',
  // ★ v3.3.0：T-Harness CCP 聚焦态（FocusState）持久化与置顶写面
  'POST /api/harness/focus': '更新指定会话 FocusState 并原子写入 <sessionDir>/focus.json（受 loopback + 只读门禁保护）',
  'POST /api/harness/focus/pin': '置顶指定会话 FocusState 项并原子写入 <sessionDir>/focus.json（受 loopback + 只读门禁保护）',
  // ★ v4.0 Wave 6.5：Codex 风格 Coding 控制面与统一开发者账号代理写面（与 coding-http / dev-account-http 逐条对齐）
  'PUT /api/coding/config': '更新 Codex 风格编码与自动审查配置',
  'POST /api/coding/config': '更新 Codex 风格编码与自动审查配置',
  'POST /api/coding/hooks': '更新编码生命周期钩子配置',
  'PUT /api/coding/hooks': '更新编码生命周期钩子配置',
  'POST /api/coding/hooks/test': '受控测试运行编码生命周期钩子',
  'POST /api/coding/review/trigger': '触发独立代码审查任务',
  'POST /api/coding/review/triggers/evaluate': '评估代码审查触发器条件并按策略派发审查任务',
  'POST /api/coding/worktrees': '创建隔离工程 Worktree',
  'POST /api/coding/runs': '创建持久工程运行任务',
  'POST /api/dev-account/device/start': '发起 RFC 8628 设备码授权流程',
  'POST /api/dev-account/device/poll': '轮询设备码授权状态并原子换取会话',
  'POST /api/dev-account/device/cancel': '取消当前设备码授权流程',
  'POST /api/dev-account/email/activate': '请求邮箱发送官网激活链接，不接收密码',
  'POST /api/dev-account/highest-debug-mode': '受开发者权限门控切换最高级调试模式',
  'POST /api/dev-account/logout': '登出开发者账号并清理本地 SecretStore',
  'POST /api/dev-account/developer-mode': '切换本机开发者模式状态',
  'POST /api/dev-account/submissions/preflight': '执行本地隐私预检并生成规范化 Manifest',
  'POST /api/dev-account/submissions': '通过 agentsoul.ink 代理提交产物并创建审核 PR',
  // ★ v4.1：开发者生态 Hub 与插件商店写面（与 dev-hub-http / plugin-marketplace-http 逐条对齐）
  'POST /api/dev/messages': '经隐私拦截后通过已认证开发者账号向交流室发布消息',
  'POST /api/dev/debug/export': '经最高级调试权限门控生成本地脱敏诊断包预览（只读快照，禁止在只读模式外越权调用）',
  'POST /api/plugins/install': '经官网目录与安全审计门禁校验后安装/启用插件',
  'POST /api/plugins/uninstall': '经用户显式确认后安全卸载/停用本机插件（支持离线与吊销插件清理）',
  'POST /api/plugins/reload': '经用户显式确认后热重载本机已安装插件',
  // ★ v4.0 Wave 7：多宿主配对与跨宿主协调作业写面（精确路径）
  'POST /api/federation/jobs': '创建 Wave 7 跨宿主隔离草稿与受控执行协调作业',
  'POST /api/federation/coordination/pause': '切换 Wave 7 跨宿主协调紧急暂停 / 恢复状态（落盘 drafts.paused，恢复不自动重放）',
  // ★ v4.0 Wave 8：灵犀（Presence）原生事件与外联写面（与 src/presence/http.mjs PRESENCE_WRITE_ROUTES 逐条对齐）
  'PUT /api/presence/config': '原子更新灵犀（Presence）规范配置并返回零凭据 Public DTO',
  'POST /api/presence/migrate': '一次性无损迁移旧 AuraBot 配置至灵犀配置目录或安全回滚',
  'POST /api/presence/leases/acquire': '申请通道单一所有权租约（单调递增 leaseEpoch，冲突返回 409）',
  'POST /api/presence/leases/renew': '续约通道租约心跳（过期/旧纪元 fail-closed 拒绝）',
  'POST /api/presence/leases/release': '释放通道单一所有权租约',
  'POST /api/presence/companion/evaluate': '评估 Layer 2 认知陪伴候选意图并按滑动窗口扣减打扰预算',
  'POST /api/presence/outbox/dispatch': '经唯一 Core Outbox 网关校验动作白名单与有效通道租约 epoch 后投递外部消息/动作',
  // ★ v4.0 Wave 9：.soultheme v1.1 与三红线自动审核写/审核入口（POST 传包体需鉴权与只读门禁）
  'POST /api/themes/audit': '对主题清单或 .soultheme v1/v1.1 主题包执行三红线（安全/对比度/资产规范）自动审核',
  // ★ v4.0 Wave 10：Live2D 与桌宠浮窗统一 HTTP 控制面写面（与 src/web/live2d-pet-http.mjs LIVE2D_PET_WRITE_ROUTES 逐条对齐）
  'PUT /api/live2d/config': '更新 Live2D 与桌宠统一设置（支持 expectedRevision 乐观锁与原子落盘）',
  'POST /api/live2d/config': '更新 Live2D 与桌宠统一设置（同 PUT，兼容客户端）',
  'POST /api/live2d/active': '切换当前活动 Live2D / 桌宠模型（任一校验或落盘失败自动原子回滚）',
  'POST /api/live2d/import': '从 Creative Studio 启动异步角色模型导入与 QA Gate 任务（202 Accepted）',
  // ★ v4.2.8-preview.2：原生专家团队 Soul 本体唤起与双引擎联合作战写面
  'POST /api/team/soul/spawn': '在原生专家团队群聊中一键唤起 AgentSoul 本体会话分身',
  'POST /api/team/dual-spawn': '双引擎并发拉起 CLI 侧与 Soul 本体侧两批专家进入联合作战群',
  // ★ v4.3.2 Wave 11：双轨更新偏好/忽略、开发者账号注册登录与插件工坊、Harness 排空、Companion 独立隔离写面
  'POST /api/update/prefs': '原子持久化双轨更新渠道与预览版更新开关偏好至 <dataDir>/update-prefs.json',
  'POST /api/update/dismiss': '记录或清除已忽略的更新提醒版本号至 <dataDir>/update-prefs.json',
  'POST /api/dev-account/apply': '向 agentsoul.ink 提交开发者注册申请',
  'POST /api/dev-account/login': '登录已审批开发者账号并自动解锁本机开发者模式',
  'POST /api/dev-account/workshop/install': '从插件工坊校验 SHA-256 并安全安装已审核插件',
  'POST /api/dev-account/workshop/submit': '从开发者工作台一键投稿插件至插件工坊审批队列',
  'POST /api/harness/drain': '通知原生 Harness 运行态进入或取消重启前安全排空状态',
  'POST /api/companion/scene': '在独立隔离 companion.sqlite 中初始化/推进/同步 Companion 场景状态机',
  'POST /api/companion/scene/stop': '在独立隔离 companion.sqlite 中立即中止当前 Companion 场景',
  'POST /api/companion/scene/resume': '在独立隔离 companion.sqlite 中受控恢复已停止的 Companion 场景',
  'POST /api/companion/preferences': '在独立隔离 companion.sqlite 中写入或重试删除作用域偏好',
  'PUT /api/companion/preferences': '在独立隔离 companion.sqlite 中更新作用域偏好',
  'DELETE /api/companion/preferences': '在独立隔离 companion.sqlite 中删除作用域偏好',
  'POST /api/companion/assemble': '按严格作用域组装 Companion Prompt（仅受控访问 companion.sqlite）',
  // ★ Desktop Pet Companion：桌宠独立轻量人格与偏好持久化（绝不修改主 config.json）
  'POST /api/companion/persona': '保存桌宠独立精简人格文件 <dataDir>/companion-persona.md（可选切换 personaMode）',
  'POST /api/companion/config': '保存桌宠偏好至 <dataDir>/companion-prefs.json（支持 DPAPI 加密语音密钥）',
  'POST /api/companion/asr': '转写桌宠按键说话 16kHz WAV 语音（临时文件即时销毁，不留录音残余）',
  // ★ Phase 1：桌宠双脑路线切换与后台委派固定工作会话控制写面
  'POST /api/companion/brain-mode': '切换桌宠双脑路线（route_a / route_b）与附身绑定会话，持久化偏好并同步防自扰仲裁状态',
  'POST /api/companion/delegation/abort': '中止后台委派固定工作会话当前运行任务（可选立即续跑排队任务）',
  'POST /api/companion/delegation/replace': '覆写替换后台委派固定工作会话中的排队任务',
  'POST /api/companion/delegation/close-modal': '关闭后台委派任务接管弹窗，写入 0-LLM delegated_task_closed 事件帧并按边界折叠与解除弹窗抑制',
  // ★ Phase 0：受控多模态附件原始二进制暂存（魔数校验 + 8MB 上限 + 内容寻址原子落盘）
  'POST /api/attachments/stage': '暂存原始二进制图像附件至 <dataDir>/attachments/<id>.bin 与 <id>.meta.json（只读模式一律拒写 SOUL_READONLY）',
  // ★ Phase 2：会话级外部只读白名单授权（只读模式按写面拒绝 SOUL_READONLY，严禁授予写权限）
  'POST /api/companion/grant-read-paths': '向指定会话的只读路径白名单追加经校验的外部文件/目录授权（严禁写权限，只读模式拒绝）',
  // ★ Live2D 桌宠统一开放总线写面（0-Token 直推 + 陪伴会话模型请求；只读模式一律拒写 SOUL_READONLY）
  'POST /api/companion/bus/emit': '向 Live2D 桌宠发起 0-Token 直接气泡/动作推送，并向活跃陪伴会话写入 <=120 字 0-LLM 简记帧',
  'POST /api/companion/bus/ask': '向活跃陪伴会话串行发起受控伴聊模型请求（默认禁委派、限流与免打扰仲裁）',
  'POST /api/companion/bus/invoke': '主动触发已注册到桌宠开放总线的 @ 插件小指令（支持 0-Token 气泡直推与简记落盘）',
  // ★ v4.5.0：ECHO 事件世界诊断 POST 入口与 Soul VM / Team / Swarm v2 / Harness / Companion 控制面写路由
  'POST /api/answer': '回复运行中会话向用户提出的阻塞式交互问答并推进后续执行',
  'POST /api/harness/session/side': '为当前原生 Harness 会话启动隔离侧线探索任务',
  'POST /api/harness/session/resume': '恢复并接管指定原生 Harness 历史会话状态',
  'POST /api/harness/permission': '提交原生 Harness 高危工具执行权限审批决策',
  'POST /api/companion/watch/test': '触发桌宠陪伴观察器测试脉冲事件',
  'POST /api/companion/desktop/report': '上报桌宠桌面端运行态与交互事件',
  'POST /api/companion/desktop/test': '触发桌宠桌面端联动测试指令',
  'POST /api/team/codex/spawn': '在原生专家团队中拉起外部 Codex/CLI 专家节点',
  'POST /api/team/codex/council': '发起外部 CLI 专家多席位圆桌辩论任务',
  'POST /api/team/codex/pipeline': '创建并启动外部 CLI 专家串行流水线任务',
  'POST /api/team/codex/clear': '清理已结束的外部 CLI 专家会话记录',
  'POST /api/team/codex/sessions/resume': '恢复历史外部 CLI 专家会话',
  'POST /api/p/soul-swarm/chat-rooms': '创建 Swarm v2 多智能体协作聊天室',
  'POST /api/p/soul-swarm/chat-rooms/hosts/antigravity/install-hook': '为 Antigravity 宿主安装 Swarm v2 聊天室协作 Hook',
  // ★ v4.5.1：补齐 Waker 台账写面、主题按 query 删除与手机通道写面登记
  'POST /api/waker/decide': '对唤醒台账记录提交人工拍板决策并持久化',
  'POST /api/waker/decide/drill': '在唤醒台账中创建安全演练记录并持久化',
  'POST /api/waker/decide/ingest': '向唤醒台账录入新的待拍板唤醒条目',
  'DELETE /api/themes': '按查询参数 id 删除用户自定义主题包目录（内置主题不可删除）',
  'POST /api/send': '手机通道向当前会话发送消息并唤醒 Agent 回合（由手机配对 X-Chat-Token 鉴权）',
  'POST /api/memory/recall': '手机通道联邦记忆混合召回入口（由手机配对 X-Chat-Token 鉴权）',
  'POST /api/echo/event-diagnose': 'ECHO 4.5 只读事件世界与因果边界诊断（POST 传参，纯内存零落盘）',
  'POST /api/vms': 'Soul VM 新建虚拟机配置与磁盘镜像',
  'POST /api/vms/settings': 'Soul VM 修改默认存储根目录并落盘 soul-vm.config.json',
  'POST /api/vms/engine/install': 'Soul VM 按需下载安装 QEMU 引擎',
  'POST /api/vms/engine/import': 'Soul VM 导入本地 QEMU 引擎目录',
  'POST /api/vms/engine/select': 'Soul VM 切换当前激活 QEMU 引擎',
  'POST /api/vms/engine/remove': 'Soul VM 移除本地 QEMU 引擎记录',
  'POST /api/vms/iso/save': 'Soul VM 保存镜像 ISO 记录',
  'POST /api/vms/iso/remove': 'Soul VM 移除镜像 ISO 记录',
};

/** 带路径参数的 HTTP 写面模式（如 /api/sessions/:id/archive 等）。 */
export const HTTP_WRITE_ROUTE_PATTERNS = Object.freeze([
  {
    method: 'POST',
    route: 'POST /api/sessions/:id/archive',
    pattern: /^\/api\/sessions\/[^/]+\/archive$/,
    why: '归档会话目录至 <dataDir>/sessions-archive/<id>',
  },
  {
    method: 'POST',
    route: 'POST /api/sessions/:id/restore',
    pattern: /^\/api\/sessions\/[^/]+\/restore$/,
    why: '从 <dataDir>/sessions-archive/<id> 恢复会话目录至 sessions/',
  },
  {
    method: 'DELETE',
    route: 'DELETE /api/sessions/:id',
    pattern: /^\/api\/sessions\/[^/]+$/,
    why: '彻底删除活跃或已归档的会话目录（不可恢复）',
  },
  {
    method: 'PATCH',
    route: 'PATCH /api/sessions/:id',
    pattern: /^\/api\/sessions\/[^/]+$/,
    why: '更新会话标题、置顶或归档状态（写 meta.json 与 _sessions.overlay.json）',
  },
  {
    method: 'POST',
    route: 'POST /api/artifacts/:id/review',
    pattern: /^\/api\/artifacts\/[^/]+\/review$/,
    why: '持久化 Artifact 审阅状态与行内批注并向关联会话上下文队列注入审阅反馈',
  },
  {
    method: 'POST',
    route: 'POST /api/p/soul-swarm/swarms/:id/steer',
    pattern: /^\/api\/p\/soul-swarm\/swarms\/[^/]+\/steer$/,
    why: '向 Swarm 指定 Worker 或全体成员写入纠偏指令板报并尝试实时插话/唤醒',
  },
  {
    method: 'POST',
    route: 'POST /api/p/soul-swarm/swarms/:id/kill',
    pattern: /^\/api\/p\/soul-swarm\/swarms\/[^/]+\/kill$/,
    why: '安全终止 Swarm 指定 Worker 或整个 Swarm 实例并写入审计事件',
  },
  {
    method: 'POST',
    route: 'POST /api/team/instances/:kind/:id/steer',
    pattern: /^\/api\/team\/instances\/[^/]+\/[^/]+\/steer$/,
    why: '统一向 Swarm / Committee 团队或指定成员写入纠偏指令并实时插话/唤醒',
  },
  {
    method: 'POST',
    route: 'POST /api/team/instances/:kind/:id/kill',
    pattern: /^\/api\/team\/instances\/[^/]+\/[^/]+\/kill$/,
    why: '统一安全终止 Swarm / Committee 指定成员或解散整个团队并记录审计事件',
  },
  {
    method: 'DELETE',
    route: 'DELETE /api/themes/:id',
    pattern: /^\/api\/themes\/[^/]+$/,
    why: '删除用户自定义主题包目录 <dataDir>/themes/<id>（内置主题返回 403 不可删除）',
  },
  {
    method: 'DELETE',
    route: 'DELETE /api/harness/presets/:id',
    pattern: /^\/api\/harness\/presets\/[^/]+$/,
    why: '删除用户自定义 Harness Preset 或还原被覆盖的内置 Preset（纯内置返回 400 保护）',
  },
  {
    method: 'DELETE',
    route: 'DELETE /api/harness/focus/pin/:id',
    pattern: /^\/api\/harness\/focus\/pin\/[^/]+$/,
    why: '取消置顶指定会话 FocusState 项并原子写入 <sessionDir>/focus.json（受 loopback + 只读门禁保护）',
  },
  // ★ v4.0 Wave 6.5：Coding 控制面带路径参数写面（Worktrees & Engineering Runs）
  {
    method: 'POST',
    route: 'POST /api/coding/worktrees/:id/hunks/:hunkId/revert',
    pattern: /^\/api\/coding\/worktrees\/[^/]+\/hunks\/[^/]+\/revert$/,
    why: '撤销指定 Worktree 中的单个选定 hunk 变更',
  },
  {
    method: 'POST',
    route: 'POST /api/coding/worktrees/:id/cleanup',
    pattern: /^\/api\/coding\/worktrees\/[^/]+\/cleanup$/,
    why: '安全回收工程 Worktree',
  },
  {
    method: 'POST',
    route: 'POST /api/coding/worktrees/:id/integrate',
    pattern: /^\/api\/coding\/worktrees\/[^/]+\/integrate$/,
    why: '整合工程 Worktree 变更',
  },
  {
    method: 'DELETE',
    route: 'DELETE /api/coding/worktrees/:id',
    pattern: /^\/api\/coding\/worktrees\/[^/]+$/,
    why: '安全回收工程 Worktree',
  },
  {
    method: 'POST',
    route: 'POST /api/coding/runs/:id/pause',
    pattern: /^\/api\/coding\/runs\/[^/]+\/pause$/,
    why: '暂停工程运行任务',
  },
  {
    method: 'POST',
    route: 'POST /api/coding/runs/:id/resume',
    pattern: /^\/api\/coding\/runs\/[^/]+\/resume$/,
    why: '恢复工程运行任务',
  },
  {
    method: 'POST',
    route: 'POST /api/coding/runs/:id/abort',
    pattern: /^\/api\/coding\/runs\/[^/]+\/abort$/,
    why: '级联中止工程运行任务',
  },
  // ★ v4.0 Wave 7：宿主 Ed25519 配对、隔离 9 字节闭环验收与跨宿主作业审批/取消带路径参数写面
  {
    method: 'POST',
    route: 'POST /api/harnesses/:id/pair',
    pattern: /^\/api\/harnesses\/[^/]+\/pair$/,
    why: 'Wave 7 宿主 Ed25519 公钥配对生命周期写面（begin / confirm / rotate / revoke）',
  },
  {
    method: 'POST',
    route: 'POST /api/harnesses/:id/verify-loop',
    pattern: /^\/api\/harnesses\/[^/]+\/verify-loop$/,
    why: '启动 Wave 7 隔离 9 字节 receipt.txt 闭环验收（一次性空工作区）',
  },
  {
    method: 'POST',
    route: 'POST /api/federation/jobs/:jobId/decision',
    pattern: /^\/api\/federation\/jobs\/[^/]+\/decision$/,
    why: '提交源宿主 Ed25519 签署的跨宿主作业审批/拒绝决策（原子消费单次 approvalId）',
  },
  {
    method: 'POST',
    route: 'POST /api/federation/jobs/:jobId/cancel',
    pattern: /^\/api\/federation\/jobs\/[^/]+\/cancel$/,
    why: '对指定跨宿主协调作业执行定点取消（绝不触碰活跃桌面聊天）',
  },
  // ★ v4.0 Wave 8：灵犀入站 Webhook 写入路由（默认关闭，强制 HMAC-SHA256 + 时间窗 + 防重放）
  {
    method: 'POST',
    route: 'POST /api/presence/webhook/:channelId',
    pattern: /^\/api\/presence\/webhook\/[^/]+$/,
    why: 'Wave 8 灵犀入站 Webhook 事件写入（默认关闭，强制 HMAC-SHA256 + 时间窗 + 防重放校验）',
  },
  {
    method: 'POST',
    route: 'POST /api/presence/proposals/:id/approve',
    pattern: /^\/api\/presence\/proposals\/[^/]+\/approve$/,
    why: 'Wave 8 灵犀紧急唤醒提案经 Waker 决策核验与 Wave 7 签名验签双闸审批派发',
  },
  // ★ v4.0 Wave 10：Live2D 与桌宠异步导入任务取消写面
  {
    method: 'POST',
    route: 'POST /api/live2d/import/:jobId/cancel',
    pattern: /^\/api\/live2d\/import\/[^/]+\/cancel$/,
    why: '取消进行中的 Live2D / 桌宠 Creative Studio 异步模型导入任务',
  },
  // ★ v4.2.1：换气检查点时间旅行（创建手动书签与带 pre-rewind 保护快照的安全回溯）
  {
    method: 'POST',
    route: 'POST /api/sessions/:id/checkpoints',
    pattern: /^\/api\/sessions\/[^/]+\/checkpoints$/,
    why: '向指定会话只追加一个手动换气/阶段检查点书签',
  },
  {
    method: 'POST',
    route: 'POST /api/sessions/:id/checkpoints/:cpId/rewind',
    pattern: /^\/api\/sessions\/[^/]+\/checkpoints\/[^/]+\/rewind$/,
    why: '自动生成 pre-rewind-safety 保护快照并以只追加控制帧安全回溯会话活跃视图（零丢原话）',
  },
  // ★ v4.5.0：Soul VM 单台虚拟机生命周期与 QMP 操控带路径参数写面
  {
    method: 'PATCH',
    route: 'PATCH /api/vms/:id',
    pattern: /^\/api\/vms\/[^/]+$/,
    why: 'Soul VM 更新单台虚拟机配置',
  },
  {
    method: 'PUT',
    route: 'PUT /api/vms/:id',
    pattern: /^\/api\/vms\/[^/]+$/,
    why: 'Soul VM 更新单台虚拟机配置',
  },
  {
    method: 'DELETE',
    route: 'DELETE /api/vms/:id',
    pattern: /^\/api\/vms\/[^/]+$/,
    why: 'Soul VM 删除单台虚拟机配置与磁盘',
  },
  {
    method: 'POST',
    route: 'POST /api/vms/:id/:action',
    pattern: /^\/api\/vms\/[^/]+\/(?:start|stop|focus|mouse|key|snapshots|restore)$/,
    why: 'Soul VM 启停/聚焦/键鼠/快照/恢复虚拟机操控动作',
  },
  {
    method: 'GET',
    route: 'GET /api/vms/:id/screen.png',
    pattern: /^\/api\/vms\/[^/]+\/screen\.png$/,
    why: 'Soul VM 通过 QMP screendump 截屏落盘并回传实时桌面图像（存在写盘与屏幕敏感数据，只读模式拒绝）',
  },
  // ★ v4.5.0：Swarm v2（留言板 / 计划 / 频道 / 换模 / 席位 / 敲门 / 卡死检查 / 群聊）带路径参数写面
  {
    method: 'POST',
    route: 'POST /api/p/soul-swarm/swarms/:id/:action',
    pattern: /^\/api\/p\/soul-swarm\/swarms\/[^/]+\/(?:board|plan|channels|knock|stall-check)$/,
    why: 'Swarm v2 向共享留言板发帖、更新执行计划、创建频道或触发敲门/卡死巡检',
  },
  {
    method: 'POST',
    route: 'POST /api/p/soul-swarm/swarms/:id/members/:name/:action',
    pattern: /^\/api\/p\/soul-swarm\/swarms\/[^/]+\/members\/[^/]+\/(?:model|seat)$/,
    why: 'Swarm v2 在线切换指定成员模型或调整席位状态',
  },
  {
    method: 'POST',
    route: 'POST /api/team/instances/:kind/:id/:action',
    pattern: /^\/api\/team\/instances\/[^/]+\/[^/]+\/(?:board|plan|channels|knock|stall-check)$/,
    why: '统一团队控制面向 Swarm/Team 写入留言板、计划、频道或触发敲门/卡死巡检',
  },
  {
    method: 'POST',
    route: 'POST /api/team/instances/:kind/:id/members/:name/:action',
    pattern: /^\/api\/team\/instances\/[^/]+\/[^/]+\/members\/[^/]+\/(?:model|seat)$/,
    why: '统一团队控制面在线切换指定成员模型或调整席位状态',
  },
  {
    method: 'POST',
    route: 'POST /api/p/soul-swarm/chat-rooms/:id/:action',
    pattern: /^\/api\/p\/soul-swarm\/chat-rooms\/[^/]+\/(?:messages|members|control|files|pin|settings)$/,
    why: 'Swarm v2 协作聊天室发消息、增删成员、控制开关、上传文件、置顶或更新房间配置',
  },
  {
    method: 'POST',
    route: 'POST /api/p/soul-swarm/chat-rooms/:id/members/:memberId/rename',
    pattern: /^\/api\/p\/soul-swarm\/chat-rooms\/[^/]+\/members\/[^/]+\/rename$/,
    why: 'Swarm v2 协作聊天室重命名指定成员',
  },
  {
    method: 'POST',
    route: 'POST /api/p/soul-swarm/chat-rooms/hosts/:host/register',
    pattern: /^\/api\/p\/soul-swarm\/chat-rooms\/hosts\/[^/]+\/register$/,
    why: 'Swarm v2 协作聊天室注册外部宿主连接节点',
  },
  {
    method: 'POST',
    route: 'POST /api/p/always-on-intent/*',
    pattern: /^\/api\/p\/always-on-intent\/.+$/,
    why: 'Always-On Intent 意图感知插件策略、规则、触发器、画像、情绪与传感器写面',
  },
  {
    method: 'PATCH',
    route: 'PATCH /api/p/soul-swarm/chat-rooms/:id',
    pattern: /^\/api\/p\/soul-swarm\/chat-rooms\/[^/]+$/,
    why: 'Swarm v2 更新协作聊天室配置',
  },
  {
    method: 'DELETE',
    route: 'DELETE /api/p/soul-swarm/chat-rooms/:id',
    pattern: /^\/api\/p\/soul-swarm\/chat-rooms\/[^/]+$/,
    why: 'Swarm v2 删除协作聊天室',
  },
]);

/** 控制面例外 —— 不属于写面，但必须在 manifest 里有一格（否则「manifest 外无隐式放行」这句话有洞）。 */
export const HTTP_CONTROL_ROUTES = {
  'POST /api/shutdown': 'loopback-only 优雅关闭（index.mjs:362-396）：只认回环 + 只认 POST；只读模式不拦它',
  'POST /api/system/restart-core': 'loopback-only + token 优雅重启 Core（落盘后以退出码 75 交由守护进程/自拉起重启）',
};

/** 「方法即读」的两条。★ 这一条有边界，写在下面 §三。 */
export const HTTP_READ_METHODS = ['GET', 'HEAD'];

/** 这两个路由**不判方法**（server.mjs 里只比 p，不看 req.method）—— 只读模式下非 GET 必须拒。 */
export const HTTP_METHOD_RESTRICTED = {
  '/api/diagnose': 'server.mjs:923 只判路径不判方法；只读模式要求非 GET 拒绝',
  '/api/control': 'server.mjs:956 同上',
};

/** MCP over HTTP 的路径 —— 它的 POST 不在这里判，交给 MCP manifest 逐调用判。 */
export const HTTP_MCP_PATH = '/mcp';

/**
 * §三 · 「GET = 读」这条判断的边界（写给下一个改这里的人）
 *
 * ★ server.mjs 里全部 GET 路由逐个核过，都不写盘（2026-11-10 静态审 + 隔离实测）：
 *   /  /index.html  /chat  /params  /settings  /organs  /diary  /yantai  /status
 *   /aurora.css  /aurora.js  /api/live  /api/overview  /api/yantai  /api/status
 *   /api/diary/list  /api/diary/doc  /api/organs  /api/diagnose  /api/control
 *   /api/health  /api/events  /api/persona  /api/config  /api/sessions
 *   /api/session/<id>/frames  /api/search
 * ★ /api/events 现在是事件接入的状态读口（ingress 状态 + 最近元数据），仍然只读、不下盘。
 * ★ 唯一带副作用的是 /api/overview —— store.buildIndex() 会**建内存索引**（不下盘），
 *   代价是占住事件循环 3–40 秒。那不是写面，但它是「读不等于无副作用」，本文件不假装它没有。
 * ★ 所以这条判断现在成立，**但它不是永久成立**：
 *   以后新加一条 GET 路由，如果它写盘，就必须改这里 —— 上面的清单是判据，不是装饰。
 */
export const HTTP_GET_READ_ROUTES = [
  '/', '/index.html', '/chat', '/onechat', '/onechat/', '/params', '/settings', '/organs', '/diary', '/yantai', '/status',
  '/aurora.css', '/aurora.js',
  '/api/live', '/api/overview', '/api/yantai', '/api/status',
  '/api/diary/list', '/api/diary/doc', '/api/organs',
  '/api/diagnose', '/api/control', '/api/health', '/api/events', '/api/persona',
  '/api/config', '/api/sessions', '/api/search', '/api/manager-proof',
  // ★ 2026-11-10：概览的运行状态口。只读的 GET —— 它读的是**别的进程**（DSH 的
  //   /mcp-hub/servers 与 /heartbeat/auto），自己不落盘、不改配置、不重连。
  //   登记在这里是因为上面那张清单是判据：新加一条 GET 就要回答一次「它写不写盘」。
  '/api/runtime-status',
  // ★ 2026-11-11：出站口的只读视图。**不写盘**：读的是进程内的计数与环形缓冲
  //   （src/adapters/outbox.mjs 的 view()），正文在记录里就已被截断成前 40 字。
  '/api/outbox',
  // ★ 2026-11-11：QQ 只读面的接线视图。**不写盘**：读的是两个客户端（adapters/qq/client.mjs）
  //   的进程内计数与地址，令牌两格都进不来。与 /api/outbox 同一条规矩。
  '/api/qq',
  // ★ 2026-12-02：首启向导 / 手机配对两页与状态口，及索引、资源、能力、五平台宿主、角色列表只读视图。
  '/setup', '/pairing', '/vital', '/events', '/plugins',
  '/api/setup/status', '/api/chat/status', '/api/index/status', '/api/resources', '/api/capabilities',
  '/api/harnesses', '/api/sessions/search', '/api/avatars',
  // ★ 2.6：记忆同步开关的只读视图（不生成 instance-id.json，只读状态文件）
  '/api/chat/memsync',
  '/api/plugins', '/api/plugins/snapshots', '/api/harness/status',
  '/api/federation/peers', '/api/federation/topology', '/api/federation/messages', '/api/federation/inbox', '/api/federation/workspaces',
  '/api/p/dsh/status', '/api/p/watchdog/status', '/api/p/soul-echo-telemetry/status',
  '/api/dsh-turbo/status',
  // ★ v1.5.0：《墨》SQLite 主动记忆与 ECHO 真检索 / HMM 图脉冲只读面
  '/api/ledger/list', '/api/ledger/stats', '/api/ledger/migration-status', '/api/ledger/trace',
  '/api/echo/search', '/api/echo/graph', '/api/echo/open', '/api/echo/hmm/state',
  // ★ v1.6.0：Aurabot QQ / OneBot 只读四态探诊（0 写盘，不回显 token）
  '/api/aurabot/qq-probe',
  // ★ v2.0.0：图记忆 3D 星图拓扑 / 候选《墨》 / 可选模型与思考强度 / 引擎六槽位与缓存遥测 / 四域存储健康 / 灵魂方舟只读校验 / 应急健康页
  '/api/echo/graph/topology', '/api/echo/hmm/candidates', '/api/models',
  '/api/harness/engine', '/api/storage/health', '/api/ark/verify', '/health-ui',
  // ★ v2.2.0：Artifact 只读列举与详情、工具完整输出按需只读拉取、Swarm 只读看板、原生团队与认知哨兵只读面
  '/api/artifacts', '/api/p/soul-swarm/swarms',
  '/api/team/overview', '/api/team/instances',
  '/api/cognitive/overview', '/api/cognitive/timeline',
  // ★ v2.4 / v2.5 / v2.6：主题中心、在线主题商店、GitHub CLI 状态、无痛检测更新与对话区肺活量只读视图
  '/themes', '/api/themes', '/api/themes/store', '/api/github/status', '/api/update/check', '/api/update/download-status', '/api/context/vitals',
  // ★ v3.1：ECHO v3.1 卫生治理总览、条件负路由清单与元认知盲区地图只读视图
  '/api/echo/v31/overview', '/api/echo/v31/conditions', '/api/echo/v31/blindspots',
  // ★ v3.1.1：ECHO 多底座 Embedding 硬件推荐、安装状态、句窗覆盖率与后台进度只读视图
  '/api/echo/embedder/status',
  // ★ v3.2.0：补全全部 ECHO v3 混合检索 / 神经总线 / Darwin / ONNX Reranker 只读视图（100% 对齐 echo-query-http & reranker-http）
  '/api/echo/hybrid-search',
  '/api/echo/workspace', '/api/onechat', '/api/echo/kernel/status', '/api/echo/pulse-review', '/api/memory/pulse', '/api/echo/cold-review',
  '/api/echo/kernel/traces',
  '/api/echo/kernel/fitness',
  '/api/echo/darwin/status',
  '/api/echo/vault/status',
  '/api/echo/vault/history',
  '/api/echo/vault/proposals',
  '/api/echo/isotropy/status',
  '/api/echo/reranker/status',
  // ★ v3.2.0：Harness 原生 Preset 列表与会话级预设只读视图
  '/api/harness/presets',
  '/api/harness/session/preset',
  // ★ v3.3.0：T-Harness CCP 聚焦态与编译清单只读视图（0 写盘）
  '/api/harness/focus',
  '/api/harness/manifests',
  // ★ v4.0 Wave 4：ECHO GeneVault 与 Isotropy 几何校准只读观测视图（0 写盘，与 echo-query-http.mjs 100% 对齐）
  '/api/echo/vault/status',
  '/api/echo/vault/history',
  '/api/echo/vault/proposals',
  '/api/echo/isotropy/status',
  // ★ v4.0 Wave 6.5：Coding 控制面与统一开发者账号只读视图（0 写盘）
  '/api/coding/config',
  '/api/coding/project-config',
  '/api/coding/hooks',
  '/api/coding/review/runs',
  '/api/coding/review/triggers',
  '/api/coding/git/status',
  '/api/coding/worktrees',
  '/api/coding/worktrees/:id/hunks',
  '/api/coding/runs',
  '/api/dev-account/status',
  '/api/dev-account/me',
  '/api/dev-account/submissions',
  // ★ v4.1：开发者生态 Hub 与插件商店只读视图（0 写盘）
  '/api/dev/feed',
  '/api/dev/messages',
  '/api/dev/debug/status',
  '/api/dev/debug/probe',
  '/api/dev/gh/status',
  '/api/dev/gh/guide',
  '/api/plugins/catalog',
  // ★ v4.0 Wave 7：多宿主自接入提示词、闭环验收状态查询与跨宿主协调作业只读视图（0 写盘）
  '/api/harnesses/:id/onboarding-prompt',
  '/api/harnesses/:id/verify-loop/:vid',
  '/api/federation/jobs',
  '/api/federation/jobs/:jobId',
  // ★ v4.0 Wave 8：灵犀（Presence）状态、零凭据配置、租约、事件投影与出站审计只读视图（0 写盘）
  '/api/presence/status',
  '/api/presence/config',
  '/api/presence/leases',
  '/api/presence/events',
  '/api/presence/outbox',
  '/api/presence/proposals',
  // ★ v4.0 Wave 9：确定性 ThemeSnapshot 运行期投影与 .soultheme v1/v1.1 导出/受控产物下载只读视图（0 写盘）
  '/api/themes/runtime/:id',
  '/api/themes/export/:id',
  '/api/themes/package/:packageId',
  // ★ v4.0 Wave 10：Live2D 与桌宠统一配置、模型清单、异步导入进度与运行时遥测只读视图（0 写盘）
  '/api/live2d/config',
  '/api/live2d/models',
  '/api/live2d/import/:jobId',
  '/api/live2d/runtime-status',
  // ★ v4.2：六槽位 / Prefix Cache 锁死边界 / dSB 三态记忆决策实时遥测只读视图（0 写盘）
  '/api/huanqi/panel',
  '/api/sessions/:id/vitals',
  // ★ v4.2.1：桌面端手机配对与远程 ACP 只读状态视图（0 写盘，零凭据泄露）
  '/api/pairing/status',
  // ★ v4.2.1：换气检查点时间旅行列表与结构化 Diff 只读视图（0 写盘）
  '/api/sessions/:id/checkpoints',
  '/api/sessions/:id/checkpoints/diff',
  // ★ v4.3.2 Wave 11：双轨更新偏好、插件工坊目录、Harness 就绪度/工作区巡检与 Companion 只读视图（0 写盘）
  '/api/update/prefs',
  '/api/dev-account/workshop/plugins',
  '/api/harness/readiness',
  '/api/harness/workspace',
  '/api/companion/presets',
  '/api/companion/selfs',
  '/api/companion/scene',
  '/api/companion/preferences',
  // ★ Desktop Pet Companion：桌宠状态 / 独立轻量人格 / 偏好 / Phase 1 后台委派状态 / Phase 2 只读路径白名单查询 / 开放总线只读状态（0 写盘）
  '/api/companion', '/api/companion/state', '/api/companion/persona', '/api/companion/config',
  '/api/companion/delegation/status',
  '/api/companion/grant-read-paths',
  '/api/companion/bus/status',
  '/api/companion/bus/commands',
  // ★ Phase 0：受控多模态附件只读二进制回取（GET /api/attachments/:id）：0 写盘，且全方法强制 header-only x-soul-token 鉴权（严禁 query ?token=）
  '/api/attachments',
  // ★ v4.5.0：ECHO 最近真实回合三段回执、主题现状卡只读投影、Soul VM 只读探针与 Harness 项目执行账本只读查询（0 写盘）
  '/api/echo/last-turn-receipt',
  '/api/echo/topic-card',
  '/api/vms',
  '/api/vms/env',
  '/api/vms/engine/progress',
  '/api/vms/:id',
  '/api/harness/projects',
];

/**
 * 判一条 HTTP 请求。
 * 返回 verdict：'read' | 'write' | 'control' | 'delegate' | 'unknown'
 */
export const HTTP_POST_READ_ROUTES = Object.freeze({
  'POST /api/echo/workspace': 'Authenticated read-only comparison and evidence inspection. No storage or tuning.',
  'POST /api/echo/evidence-review': 'Authenticated read-only review. Body protects the query from URL logs.',
});

export function classifyHttp(method, pathname) {
  const m = String(method == null ? '' : method).toUpperCase();
  const p = String(pathname == null ? '' : pathname);
  const key = m + ' ' + p;

  if (p === HTTP_MCP_PATH) {
    return { verdict: 'delegate', surface: 'mcp', key: m + ' ' + p, why: 'POST /mcp 交给 MCP manifest 逐调用判' };
  }
  if (Object.hasOwn(HTTP_POST_READ_ROUTES,key)) {
    return {verdict:'read',key,why:HTTP_POST_READ_ROUTES[key]};
  }
  if (HTTP_CONTROL_ROUTES[key]) {
    return { verdict: 'control', key, why: HTTP_CONTROL_ROUTES[key] };
  }
  if (HTTP_WRITE_ROUTES[key]) {
    return { verdict: 'write', key, route: key, why: HTTP_WRITE_ROUTES[key] };
  }
  for (const spec of HTTP_WRITE_ROUTE_PATTERNS) {
    if (spec.method === m && spec.pattern.test(p)) {
      return { verdict: 'write', key, route: spec.route, why: spec.why };
    }
  }
  if (HTTP_READ_METHODS.includes(m)) {
    const restricted = HTTP_METHOD_RESTRICTED[p];
    return { verdict: 'read', key, why: restricted ? ('GET 是读；' + restricted) : '读方法（GET/HEAD）' };
  }
  return {
    verdict: 'unknown', key,
    why: 'manifest 里没有这条「方法 + 路由」—— 只读模式下默认拒绝。'
      + '真要放行，先证明它不写盘，再登记到 HTTP_WRITE_ROUTES / HTTP_CONTROL_ROUTES / HTTP_READ_METHODS 里。',
  };
}

// ═══════════════════════════════════════════════════════════════════════
// 三 · 拒绝体 —— 两条腿**同一个形状**（这样上游只写一次解析）
//
// ★ reason=UNAVAILABLE 是口径：**服务在线，但这件事现在不可用。**
// ★ 不是 SOUL_OFFLINE：那个码的处置是「去起主服务」，而这里主服务就在。
// ═══════════════════════════════════════════════════════════════════════
export function rejection(surface, detail, extra) {
  const d = detail || {};
  const e = extra || {};
  const body = {
    ok: false,
    status: 'rejected',
    reason: 'UNAVAILABLE',
    code: 'SOUL_READONLY',
    readonly: true,
    service: 'online',
    surface: String(surface || ''),
    manifest: MANIFEST_ID,
    why: d.why || 'AGENT_SOUL_READONLY=1：本进程处于显式只读模式，写面按 manifest 一律拒绝。',
    note: '★ 这不是离线降级（不是 SOUL_OFFLINE）：服务在线，只是写被显式关掉了。'
      + '上游看到这个形状应当**当成拒绝**，不要重试、不要去找主服务。',
    howToFix: [
      '确实需要写：去掉 AGENT_SOUL_READONLY=1 后重启本进程（生产上这要有人批准）。',
      '只是想知道能不能写：GET /api/health 或 GET /mcp 会带 readonly 标记。',
    ],
  };
  if (d.tool) body.tool = d.tool;
  if (d.action) body.action = d.action;
  if (d.verdict) body.verdict = d.verdict;
  if (d.key) body.key = d.key;
  if (d.write != null) body.write = Boolean(d.write);
  return { ...body, ...e };
}
