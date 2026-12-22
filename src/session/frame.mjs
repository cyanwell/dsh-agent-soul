// 一帧 = 一个索引单位。
// ★ 这是解耦后的核心约定：写入路径同时产出「可读内容」和「可检索索引」，
//   索引不再依赖任何压缩动作。

import crypto from 'node:crypto';

/** 帧类型 —— 与旧系统的概念对齐，但字段是我们自己的 */
export const FRAME = {
  SESSION: 'session',   // 第 0 帧：会话头
  USER: 'user',
  ASSISTANT: 'assistant',
  TOOL_CALL: 'tool_call',
  TOOL_RESULT: 'tool_result',
  SYSTEM: 'system',
  ERROR: 'error',
  EVENT: 'event',   // 事件层产生的事件，也进索引
};

export function nowMs() { return Date.now(); }

export function newSessionId() {
  return 's_' + crypto.randomBytes(8).toString('hex');
}

/** 第 0 帧：会话头。cwd 写在这里，所以会话目录不能物理搬移。 */
export function sessionHeader(id, cwd, persona, title) {
  const cleanTitle = typeof title === 'string'
    ? title.replace(/[\r\n\x00-\x1f\x7f]/g, ' ').trim().slice(0, 120)
    : '';
  return {
    seq: 0,
    t: nowMs(),
    type: FRAME.SESSION,
    v: 1,
    id,
    cwd,
    persona: persona || null,
    ...(cleanTitle ? { title: cleanTitle } : {}),
  };
}

/** 附件暂存 ID 合法正则（严格禁止路径穿越、分隔符或绝对路径） */
export const ATTACHMENT_ID_RE = /^att_[a-f0-9]{16,32}$/;

/** 单条轻量 AttachmentRef 序列化 JSON 字节上限（严格 <= 4KB） */
export const MAX_ATTACHMENT_REF_BYTES = 4096;

/** 允许落盘的轻量附件类别 */
export const ALLOWED_ATTACHMENT_KINDS = new Set(['image', 'file']);

const ATTACHMENT_SHA256_RE = /^[a-f0-9]{64}$/;
const MAX_ATTACHMENT_FILENAME_CHARS = 120;

/**
 * 将原始文件名清洗为纯 basename（与 attachment-store.mjs 保持逐字节一致）：
 * 剥离 POSIX `/` 与 Windows `\` 路径前缀、去除 ASCII 控制字符、拒收 `.` / `..`、上限 120 字符。
 */
export function sanitizeAttachmentFilename(raw) {
  if (raw === null || raw === undefined) return '';
  const str = String(raw).trim();
  if (!str) return '';
  const normalized = str.replace(/\\/g, '/');
  const parts = normalized.split('/').filter(Boolean);
  let base = parts.length ? parts[parts.length - 1] : '';
  base = base.replace(/[\x00-\x1f\x7f/\\]/g, '').trim();
  if (!base || base === '.' || base === '..') return '';
  if (base.length > MAX_ATTACHMENT_FILENAME_CHARS) {
    base = base.slice(0, MAX_ATTACHMENT_FILENAME_CHARS).trim();
  }
  if (!base || base === '.' || base === '..') return '';
  return base;
}

/**
 * 规范化并校验单条轻量 AttachmentRef（纯函数）：
 * - 严格白名单保留 `{ id, sha256, mime, bytes, kind, ...(filename ? { filename } : {}) }`，
 *   自动剥离 `stagedPath`、`base64`、`dataUrl` 等危险或大体积字段，并对 `filename` 执行纯 basename 清洗；
 * - 校验 `id` 匹配 `ATTACHMENT_ID_RE`、`sha256` 为 64 位十六进制、`bytes` 为正整数、
 *   `mime` 非空、`kind` 属于 `ALLOWED_ATTACHMENT_KINDS`、序列化 JSON 字节 `<= MAX_ATTACHMENT_REF_BYTES`；
 * - 任一校验失败返回 `null`。
 */
export function sanitizeAttachmentRef(raw) {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;

  const id = typeof raw.id === 'string' ? raw.id : '';
  if (!ATTACHMENT_ID_RE.test(id)) return null;

  const sha256 = typeof raw.sha256 === 'string' ? raw.sha256.trim().toLowerCase() : '';
  if (!ATTACHMENT_SHA256_RE.test(sha256)) return null;

  const mime = typeof raw.mime === 'string' ? raw.mime.trim().toLowerCase() : '';
  if (!mime || /[\r\n\0]/.test(mime)) return null;

  const bytes = raw.bytes;
  if (!Number.isSafeInteger(bytes) || bytes <= 0) return null;

  const kind = typeof raw.kind === 'string' ? raw.kind.trim().toLowerCase() : '';
  if (!ALLOWED_ATTACHMENT_KINDS.has(kind)) return null;

  let filename = '';
  if (raw.filename !== undefined && raw.filename !== null) {
    if (typeof raw.filename !== 'string') return null;
    filename = sanitizeAttachmentFilename(raw.filename);
  }

  const ref = {
    id,
    sha256,
    mime,
    bytes,
    kind,
    ...(filename ? { filename } : {}),
  };

  if (Buffer.byteLength(JSON.stringify(ref), 'utf8') > MAX_ATTACHMENT_REF_BYTES) {
    return null;
  }
  return ref;
}

/** 批量规范化轻量 AttachmentRef 列表，过滤非法条目。 */
export function sanitizeAttachmentRefs(list) {
  if (!Array.isArray(list) || list.length === 0) return [];
  const out = [];
  for (const item of list) {
    const clean = sanitizeAttachmentRef(item);
    if (clean) out.push(clean);
  }
  return out;
}

/** 造一帧（自动分配 seq / 时间） */
export function makeFrame(seq, type, payload) {
  const base = payload && typeof payload === 'object' ? { ...payload } : {};
  if (type === FRAME.USER && base.attachments !== undefined) {
    const clean = sanitizeAttachmentRefs(base.attachments);
    if (clean.length) base.attachments = clean;
    else delete base.attachments;
  }
  return { seq, t: nowMs(), type, ...base };
}

/**
 * 从一帧里抽出「可检索文本」。
 * ★ 索引就是这一步的产物 —— 与压缩无关。
 * ★ 约定：FRAME.USER 的 `attachments` 不参与索引文本；
 *   FRAME.EVENT 未设 `text` 时仅返回 `'[事件] ' + (frame.eventType || '')`，绝不将 `projectedNote` 污染进 index.jsonl。
 */
export function extractText(frame) {
  if (!frame || typeof frame !== 'object') return '';
  switch (frame.type) {
    case FRAME.USER: return frame.text || '';
    case FRAME.ASSISTANT: return frame.text || (frame.reasoning ? '' : '');
    case FRAME.SYSTEM: return frame.text || '';
    case FRAME.TOOL_CALL: return '[工具] ' + (frame.name || '') + ' ' + safeJson(frame.foldedArgs ?? frame.args);
    case FRAME.TOOL_RESULT: {
      const body = (typeof frame.inlineContent === 'string' && frame.inlineContent)
        ? frame.inlineContent
        : (typeof frame.pointerText === 'string' && frame.pointerText ? frame.pointerText : String(frame.content ?? ''));
      return '[结果] ' + truncate(body, 2000);
    }
    case FRAME.ERROR: return '[错误] ' + (frame.message || '');
    case FRAME.EVENT: return frame.text || ('[事件] ' + (frame.eventType || ''));
    default: return '';
  }
}

function safeJson(o) {
  try { return truncate(JSON.stringify(o), 500); } catch { return ''; }
}
function truncate(s, n) { return s.length > n ? s.slice(0, n) + '…' : s; }
