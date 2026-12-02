// 把模型的一轮回复拆成要发到 QQ 的「一条条消息」。
//
// 模型输出约定（写在人格卡里）：
//   - `|||` 分隔多条气泡
//   - `<voice>…</voice>` 包住的内容发成语音
//   - `<sticker:标签>` 发一张表情（可写 `<sticker:标签></sticker>`）
//   - `<poke>` = 戳一戳对方
//   - `<reply:编号>` 写在某句前面 = 这句以「引用回复」发出（群聊里引用提示词中带编号的那条消息）
//   - 整轮只输出 `[沉默]`（或空）= 这次不说话（群聊插话用）
// 另外顺手把模型偶尔漏出来的 Markdown 洗掉——QQ 不渲染 Markdown。

export const SILENCE = '[沉默]'

const THINKING_TAGS = 'thinking|思考|reasoning|analysis|summary'
const MACHINE_SUMMARY_TAGS = 'compacted-summary|checkpoint'
const MACHINE_SUMMARY_PREFIX_RE = /^(?:<!--\s*compacted-summary\b[\s\S]*?-->\s*|\[compacted-summary\]|【compacted-summary】|【会话压缩摘要】|\[checkpoint\]|===\s*COMPACTED SUMMARY\s*===|This session is being continued from a previous conversation\b|Conversation compacted\b|Context checkpoint\s*:)/i

/**
 * 剥离模型泄漏的推理/分析标签与机器内部摘要（compacted-summary / checkpoint），
 * 同时保护 Markdown 代码块（```...```）内的原样内容和普通中文正文。
 *
 * 覆盖三种标签形态：
 *   ① 成对标签（含跨行、非贪婪）
 *   ② 只剩闭合标签（开标签被上游截断时，闭合标签前全都是推理）
 *   ③ 只有开标签（未闭合的半截推理，开标签后全都是推理）
 */
export function stripThinking(text) {
  let s = String(text || '')
  if (!s) return ''

  // 先把成对 fenced code blocks 暂时占位，避免误伤代码块里的示例代码标签；
  // 若整个代码块位于外部 <thinking>...</thinking> 内部，占位符会随外部标签一并被剥掉。
  const codeBlocks = []
  s = s.replace(/```[\s\S]*?```/g, (m) => {
    const idx = codeBlocks.length
    codeBlocks.push(m)
    return `\uE000CODEBLOCK_${idx}\uE001`
  })

  // ① 成对标签（含思维标签与机器摘要标签，跨行非贪婪）
  const pairedRe = new RegExp(`<(?:${THINKING_TAGS}|${MACHINE_SUMMARY_TAGS})(?:\\s[^>]*)?>[\\s\\S]*?<\\/(?:${THINKING_TAGS}|${MACHINE_SUMMARY_TAGS})\\s*>`, 'gi')
  // 按同标签名精确配对（防止 <thinking>...<\/summary> 跨标签误吞）
  const exactPairedRe = new RegExp(`<(${THINKING_TAGS}|${MACHINE_SUMMARY_TAGS})(?:\\s[^>]*)?>[\\s\\S]*?<\\/\\1\\s*>`, 'gi')
  let prev
  do {
    prev = s
    s = s.replace(exactPairedRe, '')
  } while (s !== prev)

  // ② 只剩闭合标签：前面都是被截断的推理/摘要
  const closeOnlyRe = new RegExp(`^[\\s\\S]*?<\\/(?:${THINKING_TAGS}|${MACHINE_SUMMARY_TAGS})\\s*>`, 'i')
  while (closeOnlyRe.test(s)) {
    s = s.replace(closeOnlyRe, '')
  }

  // ③ 只有开标签：后面都是未写完的推理/摘要
  const openOnlyRe = new RegExp(`<(?:${THINKING_TAGS}|${MACHINE_SUMMARY_TAGS})(?:\\s[^>]*)?>[\\s\\S]*$`, 'i')
  s = s.replace(openOnlyRe, '')

  // 兜底：同组标签交叉残留（仅当真存在异名闭合时才处理，不影响正常文本）
  if (pairedRe.test(s)) s = s.replace(pairedRe, '')

  // 过滤机器内部压缩摘要 / checkpoint 整段或带标记的前缀块（保护普通聊天中提到这些词的句子）
  const trimmed = s.trim()
  if (MACHINE_SUMMARY_PREFIX_RE.test(trimmed)) {
    // 若仅是 HTML 注释头后面跟着机器摘要或整段就是 checkpoint 续接文本，直接剥除整段
    s = ''
  }

  // 还原受保护的代码块
  s = s.replace(/\uE000CODEBLOCK_(\d+)\uE001/g, (_, i) => codeBlocks[Number(i)] ?? '')
  return s.trim()
}

/** 去掉 Markdown 痕迹，保留文字本身。 */
export function stripMarkdown(text) {
  return String(text || '')
    .replace(/```[a-zA-Z0-9_-]*\n?([\s\S]*?)```/g, '$1')
    .replace(/`([^`\n]+)`/g, '$1')
    .replace(/\*\*([^*\n]+)\*\*/g, '$1')
    .replace(/__([^_\n]+)__/g, '$1')
    .replace(/(^|[^*])\*([^*\n]+)\*(?!\*)/g, '$1$2')
    .replace(/^#{1,6}\s+/gm, '')
    .replace(/^\s*[-*+]\s+/gm, '')
    .replace(/^\s*>\s?/gm, '')
    .replace(/\[([^\]\n]+)\]\((https?:\/\/[^)\s]+)\)/g, '$1 $2')
    .replace(/[ \t]+$/gm, '')
    .replace(/\n{3,}/g, '\n\n')
    .trim()
}

/** 是不是「这次不说话」。 */
export function isSilence(text) {
  const t = String(text || '').trim()
  return t === '' || t === SILENCE || t === '［沉默］' || t === '(沉默)' || t === '（沉默）'
}

/**
 * 解析一轮回复。
 * @param {string} text 模型这一轮的最终正文
 * @returns {{silent: boolean, items: Array<{kind:'text'|'voice'|'sticker'|'image', value:string, replyTo?:string}>}}
 */
export function parseReply(text) {
  const raw = stripThinking(String(text || '')).trim()
  if (isSilence(raw)) return { silent: true, items: [] }
  const items = []
  let replyTo = '' // 等着挂到下一条气泡上的「引用回复」编号
  const attach = (from) => {
    if (replyTo && items.length > from) {
      items[from].replyTo = replyTo
      replyTo = ''
    }
  }
  for (const bubble of raw.split('|||')) {
    const part = bubble.trim()
    if (!part) continue
    // 依次切出 reply / voice / sticker / markdown 图片，其余是文字
    const re = /<poke\s*\/?>|<reply:\s*(\d+)\s*>|<voice>([\s\S]*?)<\/voice>|<sticker:([^>]+?)>(?:\s*<\/sticker>)?|!\[[^\]]*\]\(\s*([^)\s]+)\s*\)/g
    let last = 0
    let m
    while ((m = re.exec(part)) !== null) {
      let from = items.length
      pushText(items, part.slice(last, m.index))
      attach(from)
      from = items.length
      if (m[0].startsWith('<poke')) {
        if (!items.some((i) => i.kind === 'poke')) items.push({ kind: 'poke', value: '' })
      } else if (m[1] !== undefined) {
        replyTo = m[1]
      } else if (m[2] !== undefined) {
        const v = stripMarkdown(m[2])
        if (v) items.push({ kind: 'voice', value: v })
      } else if (m[3] !== undefined) {
        const v = m[3].trim()
        if (v) items.push({ kind: 'sticker', value: v })
      } else if (m[4] !== undefined) {
        items.push({ kind: 'image', value: m[4] })
      }
      attach(from)
      last = re.lastIndex
    }
    const from = items.length
    pushText(items, part.slice(last))
    attach(from)
  }
  // 一轮最多引用一次，多的去掉（大多数时候正常发就好）
  let quoted = false
  for (const it of items) {
    if (!it.replyTo) continue
    if (quoted) delete it.replyTo
    quoted = true
  }
  if (items.length === 0) return { silent: true, items: [] }
  return { silent: false, items: capBubbles(items) }
}

const MAX_BUBBLES = 5

/** 文字气泡最多 5 条，多出来的并进最后一条（防止刷屏）。 */
function capBubbles(items) {
  const texts = items.filter((i) => i.kind === 'text')
  if (texts.length <= MAX_BUBBLES) return items
  const keep = new Set(texts.slice(0, MAX_BUBBLES - 1))
  const tail = texts.slice(MAX_BUBBLES - 1)
  const merged = { kind: 'text', value: tail.map((t) => t.value).join('\n') }
  const out = []
  let placed = false
  for (const it of items) {
    if (it.kind !== 'text' || keep.has(it)) out.push(it)
    else if (!placed) { out.push(merged); placed = true }
  }
  return out
}

/**
 * 一段文字拆成几条气泡：真人打字是一行一条发出去的。
 * 有代码块、或者是长篇内容（比如帮主人查东西的结果）就整段发，不拆。
 */
export function splitLines(text) {
  const t = String(text || '').trim()
  if (!t) return []
  if (t.includes('```') || t.length > 240) return [t]
  const lines = t.split(/\n+/).map((s) => s.trim()).filter(Boolean)
  if (lines.length <= 1) return lines
  // 像列表 / 步骤的多行内容（一大半以数字或符号开头）也整段发
  const listy = lines.filter((l) => /^(\d+[.、)]|[-*•·])/.test(l)).length
  if (listy >= Math.ceil(lines.length / 2)) return [t]
  return lines
}

function pushText(items, s) {
  const t = stripMarkdown(stripThinking(String(s || '')).replace(/<\/?reply[^>]*>/g, '')) // 写坏的引用标签与残留思考标签直接去掉
  if (!t || isSilence(t)) return
  for (const line of splitLines(t)) if (!isSilence(line)) items.push({ kind: 'text', value: line })
}

/** 对方是不是明确要她发语音（「用语音说」「发个语音」「语音回我」……）。 */
export function wantsVoice(text) {
  const t = String(text || '')
  if (t.includes('不要语音') || t.includes('别发语音')) return false
  return /(用|发|来|给我|录)[^，。？！\n]{0,4}语音|语音[^，。？！\n]{0,4}(说|发|讲|回|念|唱)/.test(t)
}

/**
 * 发下一条之前停多久（毫秒）：按「打字速度」算——下一条越长停越久，再加一点随机抖动。
 * @param {string} [next] 下一条要发的内容
 */
export function bubbleDelay(next = '', rand = Math.random) {
  if (typeof next === 'function') { rand = next; next = '' }
  const len = String(next || '').length
  const typing = 350 + len * 110 // 大约每秒 9 个字
  return Math.round(Math.min(4500, Math.max(700, typing)) * (0.8 + rand() * 0.5))
}
