/**
 * context-contract.mjs —— v4 与 pruner 共享的唯一契约
 * ==================================================
 *
 * ★ 为什么要单独一个模块
 * ----------------------
 * 设计 §3.1 要求：「sha256 的输入必须和 pruner 执行校验时使用同一个
 * canonicalText 函数与同一份测试向量」。v4（S3）也要在 commit 前算同一个 hash。
 * 两边各写一份 = 必然漂移，而且漂移的表现是「hash 永远不符 → 永远 stale」，
 * 那种 bug 最贵：不报错，只是让整套保护失效。
 *
 * 所以：**算法只在这里有一份**，pruner 与 v4 都 import 它。
 * 口径变了就改这里 + 改 HASH_TEST_VECTORS，两边测试同时炸 → 强制同步。
 *
 * ★ 三条硬规矩
 * -------------
 * 1. **不拿 JSON 凑 hash**。取不出文本（空正文、形状无法规范化）就
 *    `supported:false` + `sha256:null`，宁可不给 hash，也不给一个看似有效的假指纹。
 * 2. **不碰正文写盘**。本模块只做计算；快照只落元数据（见 index.js）。
 * 3. **纯函数**。除 node:crypto 外无依赖，v4 可以直接 node --import 用。
 *
 * @module context-contract
 */
import crypto from 'node:crypto'

/**
 * 契约版本：算法或字段语义变更时 +1（v4 可据此拒读旧快照）。
 *
 * ★ 2026-11-08（S2.1）从 1 → 2：
 *   ① 快照节点新增 `mixed` 字段 —— 混排帧（含图片/附件）第一次可见；
 *   ② expectMatches 对混排帧改为**保守拒绝**（理由见 MIXED_FRAME_REASON）；
 *   ③ 父类剪不动的 tool/result 形状不再发指纹（reason 'prune-unsupported-shape'）。
 *   字段只增不改，但「同一个字段意味着什么」扩了 —— v4 必须按 2 读。
 */
export const CONTRACT_VERSION = 2

/** 表面快照 schema 版本（设计 §3.1）。 */
export const SURFACE_SNAPSHOT_VERSION = 1

/** 指令 schema 的 v2 门线：v >= 2 的指令必须带 expect。 */
export const FIX_V2 = 2

/** drop 目前只允许点 tool/result（设计 §0「本版边界」）。 */
export const SUPPORTED_EXPECT_TYPES = Object.freeze(['tool/result'])

/**
 * ★ S2.1（F1）：混排帧的拒绝理由。
 *
 * 本版指纹（canonicalEventText → sha256）**只覆盖 text 块**，图片/附件不参与。
 * 所以「同样的文本 + 不同的图片」会得到同一个 sha256 —— 拿它当身份证明，
 * 等于给误剪发许可证。Lead 决定（2026-11-08）：带 expect 的混排帧一律保守拒绝。
 *
 * 分类阶段（classifyCommands）与执行前复核（expectMatches）**必须用同一句**，
 * 否则同一件事会落成两个终态，审计对不上。
 */
export const MIXED_FRAME_REASON =
  '混排帧（含图片/附件）：本版指纹只覆盖文本块，不能证明仍是同一段，保守不动刀'

/**
 * ★ S2.1（F3）：事件读不出来时的统一理由。
 *
 * 「surface 里有这个 seq，但 eventAt 取不到事件」= 索引/日志异常，
 * 不是「内容变了」（stale 会让人白白换 commandId 重试），也不是「不在了」（missed）。
 * 分类阶段与执行前复核都落这一句，两阶段终态统一为 error。
 */
export function unreadableEventReason(seq) {
  return `eventAt(${Number(seq)}) 取不到事件：surface 与日志不一致（索引/日志异常），不动刀`
}

/**
 * 判断「这一条已经是带门牌的裁剪标记」用的子串。
 * 第一条是官方 PRUNE_MARKER 的正文；第二条是我们换上去的门牌。
 */
export const PRUNE_MARKER_NEEDLES = Object.freeze([
  '[... tool result middle pruned ...]',
  '中间被裁',
])

/**
 * sha256（小写 hex）。
 * ★ 空字符串 / 非字符串一律返回 null —— 不返回 e3b0c442…（那是「空」的 hash，
 *   会被误当成一个有效指纹）。
 */
export function sha256Hex(text) {
  if (typeof text !== 'string' || text.length === 0) return null
  return crypto.createHash('sha256').update(text, 'utf8').digest('hex')
}

/** 规范化 sha256：接受大小写，校验 64 位 hex；不合法返回 null。 */
export function normalizeSha256(v) {
  if (typeof v !== 'string') return null
  const s = v.trim().toLowerCase()
  return /^[0-9a-f]{64}$/.test(s) ? s : null
}

/** 文本里是否已有裁剪门牌。 */
export function hasPruneMarker(text) {
  if (typeof text !== 'string' || !text) return false
  for (const n of PRUNE_MARKER_NEEDLES) if (text.indexOf(n) >= 0) return true
  return false
}

/** 回原始日志的门牌。拿不到会话号就返回 null —— 绝不猜。 */
export function framePtr(session, seq) {
  const sid = typeof session === 'string' ? session : session == null ? '' : String(session)
  const n = Number(seq)
  if (!sid || !Number.isFinite(n)) return null
  return `log:${sid}#seq=${n}`
}

/**
 * 会话号 → 单段安全文件名（设计 §3.1）。
 *
 * 规则：只保留 [A-Za-z0-9_-]，其余一律映射成 _。于是
 * / \ : . * ? " < > | 和控制字符全部消失 —— 映射结果不含路径分隔符，
 * 也就不可能靠 ../ 或 C:\ 跳目录。再砍到 128 字符以内。
 *
 * Windows 保留设备名（CON/NUL/COM1…）会被加 `_` 前缀，避免生成
 * 一个永远打不开的文件。
 */
const WIN_RESERVED = new Set([
  'con', 'prn', 'aux', 'nul',
  'com1', 'com2', 'com3', 'com4', 'com5', 'com6', 'com7', 'com8', 'com9',
  'lpt1', 'lpt2', 'lpt3', 'lpt4', 'lpt5', 'lpt6', 'lpt7', 'lpt8', 'lpt9',
])

export function safeSessionId(session) {
  const raw = session === undefined || session === null ? '' : String(session)
  let s = raw.replace(/[^A-Za-z0-9_-]/g, '_').slice(0, 128)
  if (!s) s = '_'
  if (WIN_RESERVED.has(s.toLowerCase())) s = '_' + s
  return s
}

/**
 * canonicalEventText —— 唯一的事件正文 + 指纹算法。
 *
 * ★ 与旧 `eventText`（S1）的取法逐字对齐的两种情况：
 *   T1: `data.message.content[0].content` 是块数组 → 拼 type==='text' 的块
 *   T2: `data.content | data.result.content | data.output | data.text` 是字符串
 * 这两条是官方 pruneContent 真正会剪的形状，也是我们敢给 hash 的形状。
 *
 * ★ 其它形状（块里是对象但没有 text、content 是数组但元素形状不明）：
 *   标 supported:false，**不给 hash**。理由：那种形状下「正文」本身是
 *   我们拼出来的近似物，拿它当指纹等于给误剪发许可证。
 *
 * 返回 { supported, text, chars, sha256, reason, mixed, blocks }
 *   text     —— 能提取出来的正文（supported:false 时可能非空，仅供展示/统计）
 *   chars    —— text.length（UTF-16 码元；与 eventText 用同一把尺子）
 *   sha256   —— 仅 supported:true 时非 null
 *   reason   —— supported:false 的原因（'no-event' | 'empty-text' | 'un-normalizable-blocks'）
 *   mixed    —— 正文里还夹着非文本块（图/附件），hash 只覆盖文本部分
 */
export function canonicalEventText(event) {
  const no = (reason, text = '') => ({
    supported: false, text, chars: text.length, sha256: null, reason, mixed: false, blocks: 0,
  })
  if (!event || typeof event !== 'object' || typeof event.type !== 'string' || !event.type) {
    return no('no-event')
  }
  const d = event.data && typeof event.data === 'object' ? event.data : null

  let text = ''
  let nonTextBlocks = 0
  let unknownBlocks = 0
  let sawShape = false

  // ---- T1：官方 pruneContent 的取法 ----
  const first = d && d.message && Array.isArray(d.message.content) ? d.message.content[0] : undefined
  const blocks = first && Array.isArray(first.content) ? first.content : undefined
  if (blocks) {
    sawShape = true
    for (const b of blocks) {
      const kind = classifyBlock(b)
      if (kind === 'text') text += b.text
      else if (kind === 'nontext') nonTextBlocks += 1
      else unknownBlocks += 1
    }
    return finish(text, unknownBlocks, nonTextBlocks, sawShape)
  }

  // ---- T2：字符串 / 规整文本块数组 ----
  const c = d ? (d.content !== undefined ? d.content
    : d.result && d.result.content !== undefined ? d.result.content
      : d.output !== undefined ? d.output
        : d.text) : undefined

  // ★ S2.1（F6）：父类 `pruneSession` 只认 `event.data.message.content[0].content`
  //   （官方 lib/index.js:150-151）。不等于这个形状的 tool/result，**父类根本剪不动**：
  //   它会在读 `.content` 时抛 TypeError。给这种形状发指纹 = 承诺一个到不了的终点，
  //   指令只能以异常收场。所以这里直接判 unsupported，不给 hash。
  //   （不改变无 expect 的旧指令行为：那些走 S1 路径，不经过指纹。）
  if (event.type === 'tool/result') {
    return no('prune-unsupported-shape', typeof c === 'string' ? c : '')
  }

  if (typeof c === 'string') {
    return finish(c, 0, 0, true)
  }
  if (Array.isArray(c)) {
    sawShape = true
    for (const b of c) {
      if (typeof b === 'string') { text += b; continue }
      const kind = classifyBlock(b)
      if (kind === 'text' || (b && typeof b === 'object' && typeof b.text === 'string' && typeof b.type !== 'string')) text += b.text
      else if (kind === 'nontext') nonTextBlocks += 1
      else unknownBlocks += 1
    }
    return finish(text, unknownBlocks, nonTextBlocks, sawShape)
  }

  return no(sawShape ? 'empty-text' : 'un-normalizable-blocks')
}

/**
 * 一个 content 块的归类。
 *   'text'    —— 能取正文
 *   'nontext' —— 认识的「非文本但合法」块（图/附件）；skip 但记 mixed
 *   'unknown' —— 形状不认识 → 整条事件不可规范化（不给 hash）
 */
const NON_TEXT_BLOCK_TYPES = new Set(['image', 'image_url', 'image-ref', 'attachment'])
function classifyBlock(b) {
  if (!b || typeof b !== 'object') return 'unknown'
  if (typeof b.type === 'string' && b.type === 'text' && typeof b.text === 'string') return 'text'
  if (typeof b.type === 'string' && NON_TEXT_BLOCK_TYPES.has(b.type)) return 'nontext'
  return 'unknown'
}

function finish(text, unknownBlocks, nonTextBlocks, sawShape) {
  const base = { text, chars: text.length, mixed: nonTextBlocks > 0, blocks: nonTextBlocks }
  if (unknownBlocks > 0) {
    return { supported: false, sha256: null, reason: 'un-normalizable-blocks', ...base }
  }
  if (!sawShape || text.length === 0) {
    return { supported: false, sha256: null, reason: 'empty-text', ...base }
  }
  return { supported: true, sha256: sha256Hex(text), reason: null, ...base }
}

/** 事件指纹（快照用的那几列）。★ S2.1：与 surfaceNodeMeta 同步暴露 mixed。 */
export function eventFingerprint(event) {
  const c = canonicalEventText(event)
  const type = event && typeof event.type === 'string' && event.type ? event.type : null
  return {
    type,
    chars: c.chars,
    sha256: c.sha256,
    mixed: c.mixed === true,
    supported: c.supported === true,
    reason: c.reason,
  }
}

/**
 * 一条 surface 节点的元数据（设计 §3.1 的字段 + S2.1 新增 mixed）。
 * ★ 不复制正文 —— chars 是长度，sha256 是哈希。
 * ★ mixed：这一帧除了文本还有图片/附件，而 sha256 **只覆盖文本块**。
 *   v4 看见 mixed:true 就该知道：这个指纹证明不了「还是那一段」。
 */
export function surfaceNodeMeta(event, seq, session) {
  const n = Number(seq)
  const type = event && typeof event.type === 'string' && event.type ? event.type : null
  const c = canonicalEventText(event)
  return {
    seq: n,
    type,
    chars: c.chars,
    sha256: c.sha256,
    mixed: c.mixed === true,
    marker: hasPruneMarker(c.text),
    ptr: framePtr(session, n),
    supported: c.supported === true,
  }
}

/** 从指令里取 expect（不存在 → null）。 */
export function expectOf(cmd) {
  const e = cmd && typeof cmd === 'object' ? cmd.expect : undefined
  if (!e || typeof e !== 'object' || Array.isArray(e)) return null
  return e
}

/**
 * 指令 schema 校验（**唯一一份**，v4 的 validate/commit 与 pruner 执行前的
 * 复查都调它）。
 *
 * opts.requireExpect —— commit 侧传 true：「新指令必须有 expect」。
 *   执行侧不传（旧的无 expect 指令要走兼容路径，S1 行为不变）。
 *
 * 返回 { ok, errors: string[], cmd }。cmd 是规范化后的副本（不合法也返回，便于记 rejected）。
 */
export function validateFixCommand(input, opts = {}) {
  const errors = []
  if (!input || typeof input !== 'object' || Array.isArray(input)) {
    return { ok: false, errors: ['not a JSON object'], cmd: {} }
  }
  const cmd = { ...input }

  // v：缺省视为 1（S1 时代的手写指令）
  const vRaw = cmd.v
  let v = 1
  if (vRaw !== undefined && vRaw !== null) {
    const n = Number(vRaw)
    if (!Number.isInteger(n) || n < 1) errors.push(`invalid v: ${String(vRaw)}`)
    else v = n
  }
  cmd.v = v

  const action = String(cmd.action ?? '')
  if (action !== 'drop') errors.push(`unsupported action: ${action || '(missing)'}`)

  const sid = typeof cmd.session === 'string' ? cmd.session.trim() : ''
  if (!sid) errors.push('missing session')
  else if (sid.length > 200) errors.push('session too long')
  else cmd.session = sid

  const seq = Number(cmd.seq)
  if (!Number.isInteger(seq) || seq < 1) errors.push('missing or non-integer seq')
  else cmd.seq = seq

  // 不接受自由 replacement 文本（设计 §12）
  for (const banned of ['content', 'replacement', 'insert', 'newText', 'text']) {
    if (cmd[banned] !== undefined) errors.push(`free-text field not allowed: ${banned}`)
  }

  // expect
  const expect = expectOf(cmd)
  const hasExpect = expect !== null
  if (v >= FIX_V2 && !hasExpect) {
    errors.push('v2 command must carry expect:{type,sha256}')
  }
  if (opts.requireExpect === true && !hasExpect) {
    if (!errors.some((e) => e.startsWith('v2 command must carry'))) {
      errors.push('new commit must carry expect:{type,sha256}')
    }
  }
  if (hasExpect) {
    const t = typeof expect.type === 'string' ? expect.type.trim() : ''
    const h = normalizeSha256(expect.sha256)
    if (!t) errors.push('expect.type missing')
    else if (!SUPPORTED_EXPECT_TYPES.includes(t)) errors.push(`unsupported expect.type: ${t}`)
    if (!h) errors.push('expect.sha256 must be 64 hex chars')
    cmd.expect = { type: t, sha256: h }
  } else {
    cmd.expect = null
  }

  if (cmd.why !== undefined && (typeof cmd.why !== 'string' || cmd.why.length > 2000)) {
    errors.push('why must be a string (<= 2000 chars)')
  }
  if (cmd.diagnosis !== undefined && (!cmd.diagnosis || typeof cmd.diagnosis !== 'object' || Array.isArray(cmd.diagnosis))) {
    errors.push('diagnosis must be an object')
  }
  return { ok: errors.length === 0, errors, cmd }
}

/**
 * 执行前 / validate 时的比对：expect 与「当前这条事件」是否仍匹配。
 *
 * 返回 { ok, stale, actual:{type,sha256}, reason }
 *   stale:true   —— seq 还在，但内容/类型变了（必须重新诊断、换新 commandId）
 *   stale:false  —— expect 本身不合法（rejected 那一类，不是内容漂移）
 *
 * ★ 绝不返回正文 —— 回执里只落 type/sha256。
 */
export function expectMatches(expect, event) {
  const actualType = event && typeof event.type === 'string' && event.type ? event.type : null
  const c = canonicalEventText(event)
  const actual = { type: actualType, sha256: c.sha256 }
  if (!expect || typeof expect !== 'object') {
    return { ok: false, stale: false, actual, reason: '缺少 expect，不能执行' }
  }
  const t = typeof expect.type === 'string' ? expect.type.trim() : ''
  const h = normalizeSha256(expect.sha256)
  if (!t || !h) {
    return { ok: false, stale: false, actual, reason: 'expect 不完整（type / sha256）' }
  }
  if (!SUPPORTED_EXPECT_TYPES.includes(t)) {
    return { ok: false, stale: false, actual, reason: `不支持的 expect.type: ${t}` }
  }
  if (actualType !== t) {
    return { ok: false, stale: true, actual, reason: `类型不符：expect ${t}，actual ${actualType ?? 'unknown'}` }
  }
  // ★ S2.1（F1）：混排帧一律保守拒绝 —— 文本 hash 相同也**不能**判匹配。
  //   这是「同一件事在两个阶段必须落同一个终态」的那一句：分类阶段用的是同一个常量。
  //   rejected（不是 stale）：换 commandId 重试也没用，本版就是证明不了。
  if (c.mixed === true) {
    return { ok: false, stale: false, rejected: true, actual, reason: MIXED_FRAME_REASON }
  }
  if (!c.supported) {
    return { ok: false, stale: true, actual, reason: `该节点无法规范化（${c.reason}），不凭 hash 剪` }
  }
  if (c.sha256 !== h) {
    return { ok: false, stale: true, actual, reason: 'canonical hash 不符：同一 seq 的内容已经变了' }
  }
  return { ok: true, stale: false, rejected: false, actual, reason: null }
}

/**
 * ★ 共享测试向量 —— v4 必须拷同一份来断言，两边逐位一致才算契约成立。
 * 口径：sha256Hex(utf8)。空文本 → null（不是 e3b0c442…）。
 */
export const HASH_TEST_VECTORS = Object.freeze([
  { text: '', sha256: null, note: '空文本 → null，不是 e3b0c442…' },
  { text: 'abc', sha256: 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad' },
  { text: '中文测试', sha256: 'e350545d18735c5dd2dec50dcb971f3eb4cdda24b95a79bdb6b553f6a01ceb87' },
  { text: 'line1\nline2\n', sha256: '2751a3a2f303ad21752038085e2b8c5f98ecff61a2e4ebbd43506a941725be80' },
  { text: '   ', sha256: '0aad7da77d2ed59c396c99a74e49f3a4524dcdbcb5163251b1433d640247aeb4', note: '只有空白也算有内容' },
  { text: 'x'.repeat(2000), sha256: '5c0e0ea421571c300b5df6aec0a118b5c3dc02e0683a546341d5efc689df2f58' },
  { text: '[... tool result middle pruned ...]', sha256: '379f0c10d8eb38a70ed118a4305207892a487aec69403add4cd9dbc2c5c39c2c' },
])
