// 受控内容寻址多模态附件暂存库（Phase 0 · 2026-12-06）
//
// ★ 磁盘布局：<dataDir>/attachments/
//     - <id>.bin        原始二进制（严禁静默有损转码压缩）
//     - <id>.meta.json  元数据（含 createdAt / updatedAt / pinned / refs，不含 stagedPath 与 base64）
//
// ★ 共享轻量 AttachmentRef 唯一合法契约（单条 JSON 严格 <= 4096 字节，绝不含 stagedPath / base64）：
//     {
//       id: "att_<24hex>",
//       sha256: "<64hex>",
//       mime: "image/png" | "image/jpeg" | "image/webp" | "image/gif",
//       bytes: <int>,
//       kind: "image",
//       ...(filename ? { filename } : {})
//     }

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';

export const ATTACHMENT_ID_RE = /^att_[a-f0-9]{16,32}$/;
export const SHA256_HEX_RE = /^[a-f0-9]{64}$/;
export const MAX_STAGE_BYTES = 8 * 1024 * 1024;
export const MAX_INLINE_IMAGE_BYTES = Math.floor(5.5 * 1024 * 1024); // 5767168
export const MAX_ATTACHMENT_REF_BYTES = 4096;
export const ALLOWED_IMAGE_MIMES = Object.freeze([
  'image/png',
  'image/jpeg',
  'image/webp',
  'image/gif',
]);

const ALLOWED_IMAGE_MIME_SET = new Set(ALLOWED_IMAGE_MIMES);
const MAX_FILENAME_CHARS = 120;
const MAX_INLINE_BASE64_CHARS = Math.ceil(MAX_INLINE_IMAGE_BYTES / 3) * 4;

function makeAttachmentError(message, code, statusCode, extra = null) {
  const err = new Error(message);
  err.code = code;
  err.statusCode = statusCode;
  if (extra && typeof extra === 'object') Object.assign(err, extra);
  return err;
}

/**
 * 真实校验文件头魔数（绝不轻信客户端 Content-Type）：
 *   - PNG : 89 50 4E 47 0D 0A 1A 0A
 *   - JPEG: FF D8 FF
 *   - GIF : GIF87a / GIF89a
 *   - WEBP: RIFF....WEBP
 */
export function detectImageMagic(input) {
  let buf = null;
  if (Buffer.isBuffer(input)) {
    buf = input;
  } else if (input instanceof Uint8Array) {
    buf = Buffer.from(input.buffer, input.byteOffset, input.byteLength);
  } else {
    return null;
  }
  if (buf.length >= 8
    && buf[0] === 0x89
    && buf[1] === 0x50
    && buf[2] === 0x4E
    && buf[3] === 0x47
    && buf[4] === 0x0D
    && buf[5] === 0x0A
    && buf[6] === 0x1A
    && buf[7] === 0x0A) {
    return 'image/png';
  }
  if (buf.length >= 3
    && buf[0] === 0xFF
    && buf[1] === 0xD8
    && buf[2] === 0xFF) {
    return 'image/jpeg';
  }
  if (buf.length >= 6) {
    const hdr6 = buf.subarray(0, 6).toString('ascii');
    if (hdr6 === 'GIF87a' || hdr6 === 'GIF89a') return 'image/gif';
  }
  if (buf.length >= 12
    && buf.subarray(0, 4).toString('ascii') === 'RIFF'
    && buf.subarray(8, 12).toString('ascii') === 'WEBP') {
    return 'image/webp';
  }
  return null;
}

/**
 * 将原始文件名清洗为纯 basename：
 * 剥离路径前缀与分隔符、去除控制字符、拒绝 "." / ".."、上限 120 字符。
 */
export function sanitizeFilename(raw) {
  if (raw === null || raw === undefined) return '';
  const str = String(raw).trim();
  if (!str) return '';
  // 同时兼容 POSIX `/` 与 Windows `\` 路径分隔符
  const normalized = str.replace(/\\/g, '/');
  const parts = normalized.split('/').filter(Boolean);
  let base = parts.length ? parts[parts.length - 1] : '';
  // 清除所有 ASCII 控制字符与残留路径分隔符
  base = base.replace(/[\x00-\x1f\x7f/\\]/g, '').trim();
  if (!base || base === '.' || base === '..') return '';
  if (base.length > MAX_FILENAME_CHARS) {
    base = base.slice(0, MAX_FILENAME_CHARS).trim();
  }
  if (!base || base === '.' || base === '..') return '';
  return base;
}

/**
 * 规范化并严格校验轻量 AttachmentRef（绝不包含 stagedPath / base64 / dataUrl，且 JSON <= 4096B）。
 * 默认仅允许 `kind === 'image'`（严格校验图像 MIME）；可通过 `opts.allowKinds` 放开 `'file'`。
 */
export function sanitizeAttachmentRef(raw, { allowKinds = ['image'] } = {}) {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const id = typeof raw.id === 'string' ? raw.id.trim() : '';
  if (!ATTACHMENT_ID_RE.test(id)) return null;
  const sha256 = typeof raw.sha256 === 'string' ? raw.sha256.trim().toLowerCase() : '';
  if (!SHA256_HEX_RE.test(sha256)) return null;
  const allowedKinds = allowKinds instanceof Set
    ? allowKinds
    : new Set(Array.isArray(allowKinds) ? allowKinds.map((k) => String(k).trim().toLowerCase()) : ['image']);
  const kind = raw.kind === undefined ? 'image' : String(raw.kind).trim().toLowerCase();
  if (!allowedKinds.has(kind)) return null;
  const mime = typeof raw.mime === 'string' ? raw.mime.trim().toLowerCase() : '';
  if (!mime || /[\r\n\0]/.test(mime)) return null;
  if (kind === 'image' && !ALLOWED_IMAGE_MIME_SET.has(mime)) return null;
  const bytes = Number(raw.bytes);
  if (!Number.isInteger(bytes) || bytes <= 0 || bytes > MAX_STAGE_BYTES) return null;

  const filename = sanitizeFilename(raw.filename);
  const ref = {
    id,
    sha256,
    mime,
    bytes,
    kind,
    ...(filename ? { filename } : {}),
  };
  if (Buffer.byteLength(JSON.stringify(ref), 'utf8') > MAX_ATTACHMENT_REF_BYTES) return null;
  return ref;
}

function writeFileAtomicSync(filePath, data, { isContentAddressed = false, expectedBytes = null } = {}) {
  const dir = path.dirname(filePath);
  fs.mkdirSync(dir, { recursive: true });
  const tmp = `${filePath}.${process.pid}.${crypto.randomBytes(4).toString('hex')}.tmp`;
  try {
    fs.writeFileSync(tmp, data);
    let lastErr = null;
    for (let attempt = 0; attempt < 3; attempt++) {
      try {
        fs.renameSync(tmp, filePath);
        return;
      } catch (e) {
        lastErr = e;
        if (isContentAddressed && expectedBytes !== null) {
          try {
            const st = fs.statSync(filePath);
            if (st.isFile() && st.size === expectedBytes) {
              try { fs.unlinkSync(tmp); } catch { /* ignore */ }
              return;
            }
          } catch { /* keep retrying */ }
        }
        if (e && (e.code === 'EPERM' || e.code === 'EBUSY')) continue;
        throw e;
      }
    }
    throw lastErr;
  } catch (e) {
    try { if (fs.existsSync(tmp)) fs.unlinkSync(tmp); } catch { /* ignore */ }
    throw e;
  }
}

export class AttachmentStore {
  constructor(opts = {}) {
    const normalized = typeof opts === 'string' ? { dataDir: opts } : (opts || {});
    this.dataDir = normalized.dataDir ? path.resolve(String(normalized.dataDir)) : path.resolve('.');
    this.dir = normalized.dir ? path.resolve(String(normalized.dir)) : path.join(this.dataDir, 'attachments');
  }

  #ensureDir() {
    fs.mkdirSync(this.dir, { recursive: true });
  }

  #pathsOf(id) {
    if (typeof id !== 'string' || !ATTACHMENT_ID_RE.test(id)) return null;
    const baseDir = path.resolve(this.dir);
    const binPath = path.resolve(baseDir, `${id}.bin`);
    const metaPath = path.resolve(baseDir, `${id}.meta.json`);
    if (!binPath.startsWith(baseDir + path.sep) || !metaPath.startsWith(baseDir + path.sep)) {
      return null;
    }
    return { binPath, metaPath };
  }

  #readMetaFile(metaPath) {
    try {
      if (!fs.existsSync(metaPath)) return null;
      const parsed = JSON.parse(fs.readFileSync(metaPath, 'utf8'));
      return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : null;
    } catch {
      return null;
    }
  }

  /**
   * 原始二进制暂存：
   *   - 空 buffer → 400
   *   - > 8MB → 413 ATTACHMENT_TOO_LARGE（严禁静默有损压缩）
   *   - 魔数校验（PNG/JPEG/WEBP/GIF），不匹配 → 415 UNSUPPORTED_MEDIA_TYPE
   *   - 内容寻址 id = 'att_' + sha256.slice(0, 24)，原子落盘 <id>.bin + <id>.meta.json
   *   - 返回干净 AttachmentRef（无 stagedPath）
   */
  stageBuffer(inputBuf, { mime = '', filename = '', sessionId = '', pin = false, pinned = false, nowMs = Date.now() } = {}) {
    const buf = Buffer.isBuffer(inputBuf)
      ? inputBuf
      : (inputBuf instanceof Uint8Array ? Buffer.from(inputBuf.buffer, inputBuf.byteOffset, inputBuf.byteLength) : null);
    if (!buf || buf.length === 0) {
      throw makeAttachmentError('附件内容不能为空', 'EMPTY_ATTACHMENT', 400);
    }
    if (buf.length > MAX_STAGE_BYTES) {
      throw makeAttachmentError(
        `附件大小超过 8MB 上限（当前 ${buf.length} 字节，最大 ${MAX_STAGE_BYTES} 字节）`,
        'ATTACHMENT_TOO_LARGE',
        413,
        { bytes: buf.length, limit: MAX_STAGE_BYTES }
      );
    }

    const detectedMime = detectImageMagic(buf);
    if (!detectedMime) {
      throw makeAttachmentError(
        '不支持的附件格式：文件头魔数未匹配 PNG / JPEG / WEBP / GIF',
        'UNSUPPORTED_MEDIA_TYPE',
        415,
        { claimedMime: mime ? String(mime) : null }
      );
    }

    const sha256 = crypto.createHash('sha256').update(buf).digest('hex');
    const id = 'att_' + sha256.slice(0, 24);
    const cleanFilename = sanitizeFilename(filename);
    const ref = sanitizeAttachmentRef({
      id,
      sha256,
      mime: detectedMime,
      bytes: buf.length,
      kind: 'image',
      ...(cleanFilename ? { filename: cleanFilename } : {}),
    });
    if (!ref) {
      throw makeAttachmentError('附件引用不符合轻量契约或超出 4096 字节上限', 'INVALID_ATTACHMENT_REF', 400);
    }

    const paths = this.#pathsOf(id);
    if (!paths) {
      throw makeAttachmentError('非法的附件标识', 'INVALID_ATTACHMENT_ID', 400);
    }

    this.#ensureDir();
    writeFileAtomicSync(paths.binPath, buf, { isContentAddressed: true, expectedBytes: buf.length });

    const ts = Number.isFinite(Number(nowMs)) ? Number(nowMs) : Date.now();
    const prevMeta = this.#readMetaFile(paths.metaPath);
    const prevRefs = (prevMeta && prevMeta.refs && typeof prevMeta.refs === 'object' && !Array.isArray(prevMeta.refs))
      ? { ...prevMeta.refs }
      : {};
    const effectivePinned = Boolean(pin === true || pinned === true || (prevMeta && prevMeta.pinned === true));
    const cleanSid = typeof sessionId === 'string' ? sessionId.trim() : '';

    // 若重复暂存同一内容且这次没传 filename，保留已有合法 filename（如已有）
    const persistedFilename = ref.filename || sanitizeFilename(prevMeta && prevMeta.filename);
    const meta = {
      id: ref.id,
      sha256: ref.sha256,
      mime: ref.mime,
      bytes: ref.bytes,
      kind: ref.kind,
      ...(persistedFilename ? { filename: persistedFilename } : {}),
      createdAt: (prevMeta && Number.isFinite(Number(prevMeta.createdAt))) ? Number(prevMeta.createdAt) : ts,
      updatedAt: ts,
      pinned: effectivePinned,
      refs: prevRefs,
      ...(cleanSid ? { lastSessionId: cleanSid } : (prevMeta && prevMeta.lastSessionId ? { lastSessionId: prevMeta.lastSessionId } : {})),
    };
    writeFileAtomicSync(paths.metaPath, JSON.stringify(meta, null, 2) + '\n');

    return ref;
  }

  /**
   * 内联 base64 / dataUrl 兼容暂存：
   *   - 解码前先做粗长度保护防爆内存
   *   - 解码后校验原始字节 <= 5.5MB（5767168 B），超限抛 413 INLINE_ATTACHMENT_TOO_LARGE（严禁静默转码）
   *   - 通过后走 stageBuffer 同一魔数校验与原子落盘路径
   */
  stageInlineImage({ base64 = '', dataUrl = '', mime = '', filename = '', sessionId = '', pin = false, pinned = false, nowMs = Date.now() } = {}) {
    let rawB64 = '';
    let claimedMime = typeof mime === 'string' ? mime.trim() : '';

    if (typeof dataUrl === 'string' && dataUrl.trim()) {
      const m = /^data:([^;,]+)?(?:;charset=[^;,]+)?;base64,([\s\S]+)$/i.exec(dataUrl.trim());
      if (!m) {
        throw makeAttachmentError('无效的 dataUrl：必须为 data:<mime>;base64,<payload> 格式', 'INVALID_INLINE_IMAGE', 400);
      }
      if (!claimedMime && m[1]) claimedMime = m[1].trim();
      rawB64 = m[2];
    } else if (typeof base64 === 'string' && base64.trim()) {
      rawB64 = base64;
    } else {
      throw makeAttachmentError('内联图片缺少 base64 或 dataUrl 字段', 'INVALID_INLINE_IMAGE', 400);
    }

    // 解码前粗长度检查（先剥离空白前若长度异常过大直接拦截防爆内存）
    if (rawB64.length > MAX_INLINE_BASE64_CHARS * 2) {
      throw makeAttachmentError(
        '单张内联图片超过 5.5MB，请改用 POST /api/attachments/stage 原始流上传或压缩后再试',
        'INLINE_ATTACHMENT_TOO_LARGE',
        413,
        { limit: MAX_INLINE_IMAGE_BYTES }
      );
    }

    const cleaned = rawB64.replace(/\s+/g, '');
    if (!cleaned) {
      throw makeAttachmentError('内联图片 base64 内容不能为空', 'EMPTY_ATTACHMENT', 400);
    }

    const padding = cleaned.endsWith('==') ? 2 : (cleaned.endsWith('=') ? 1 : 0);
    const approxBytes = Math.floor((cleaned.length * 3) / 4) - padding;
    if (cleaned.length > MAX_INLINE_BASE64_CHARS + 4 || approxBytes > MAX_INLINE_IMAGE_BYTES) {
      throw makeAttachmentError(
        '单张内联图片超过 5.5MB，请改用 POST /api/attachments/stage 原始流上传或压缩后再试',
        'INLINE_ATTACHMENT_TOO_LARGE',
        413,
        { approxBytes, limit: MAX_INLINE_IMAGE_BYTES }
      );
    }

    if (cleaned.length % 4 === 1 || !/^[A-Za-z0-9+/]*={0,2}$/.test(cleaned)) {
      throw makeAttachmentError('无效的 base64 编码内容', 'INVALID_BASE64', 400);
    }

    const buf = Buffer.from(cleaned, 'base64');
    if (buf.length === 0) {
      throw makeAttachmentError('内联图片解码后为空', 'EMPTY_ATTACHMENT', 400);
    }
    if (buf.length > MAX_INLINE_IMAGE_BYTES) {
      throw makeAttachmentError(
        '单张内联图片超过 5.5MB，请改用 POST /api/attachments/stage 原始流上传或压缩后再试',
        'INLINE_ATTACHMENT_TOO_LARGE',
        413,
        { bytes: buf.length, limit: MAX_INLINE_IMAGE_BYTES }
      );
    }

    return this.stageBuffer(buf, { mime: claimedMime, filename, sessionId, pin, pinned, nowMs });
  }

  /**
   * 读取已暂存附件（严格校验 ATTACHMENT_ID_RE，读 <id>.meta.json + <id>.bin），不存在返回 null。
   */
  get(id) {
    const paths = this.#pathsOf(id);
    if (!paths) return null;
    if (!fs.existsSync(paths.metaPath) || !fs.existsSync(paths.binPath)) return null;
    const meta = this.#readMetaFile(paths.metaPath);
    if (!meta) return null;
    const ref = sanitizeAttachmentRef(meta);
    if (!ref) return null;
    let buffer;
    try {
      buffer = fs.readFileSync(paths.binPath);
    } catch {
      return null;
    }
    if (buffer.length !== ref.bytes) return null;
    return { ref, buffer, meta };
  }

  /**
   * 绑定附件到指定会话的帧 seq（或显式设置 pinned）。
   */
  bindToFrame(id, { sessionId = '', seq = undefined, pinned = undefined, nowMs = Date.now() } = {}) {
    const paths = this.#pathsOf(id);
    if (!paths) return null;
    if (!fs.existsSync(paths.metaPath) || !fs.existsSync(paths.binPath)) return null;
    const meta = this.#readMetaFile(paths.metaPath);
    if (!meta) return null;
    const ref = sanitizeAttachmentRef(meta);
    if (!ref) return null;

    const refs = (meta.refs && typeof meta.refs === 'object' && !Array.isArray(meta.refs))
      ? { ...meta.refs }
      : {};
    const sid = typeof sessionId === 'string' ? sessionId.trim() : '';
    const hasSeq = seq !== undefined && seq !== null && seq !== '' && Number.isFinite(Number(seq));
    if (sid && hasSeq) {
      const nSeq = Math.floor(Number(seq));
      const existing = Array.isArray(refs[sid])
        ? refs[sid].filter((x) => Number.isFinite(Number(x))).map((x) => Math.floor(Number(x)))
        : [];
      if (!existing.includes(nSeq)) {
        existing.push(nSeq);
        existing.sort((a, b) => a - b);
      }
      refs[sid] = existing;
      meta.lastSessionId = sid;
    }

    if (pinned === true) meta.pinned = true;
    else if (pinned === false) meta.pinned = false;

    meta.refs = refs;
    meta.updatedAt = Number.isFinite(Number(nowMs)) ? Number(nowMs) : Date.now();
    // 确保 meta 永远不残留 stagedPath / base64
    delete meta.stagedPath;
    delete meta.base64;
    delete meta.dataUrl;

    writeFileAtomicSync(paths.metaPath, JSON.stringify(meta, null, 2) + '\n');
    return { ok: true, id: ref.id, ref, pinned: Boolean(meta.pinned), refs: meta.refs };
  }

  /**
   * 检查点安全 TTL 清理：
   * 仅清理同时满足以下条件的附件：
   *   1. 已超过 ttlMs（nowMs - createdAt >= ttlMs）
   *   2. pinned !== true
   *   3. 从未被帧引用（孤儿附件），或对全部引用会话均满足所有 refSeq <= coveredSeqBySession[sid]
   * 绝不误删当前活跃检查点段（seq > coveredSeqBySession[sid] 或无检查点记录）中被引用的图片！
   */
  pruneExpired({ nowMs = Date.now(), ttlMs = 24 * 3600 * 1000, coveredSeqBySession = {} } = {}) {
    const now = Number.isFinite(Number(nowMs)) ? Number(nowMs) : Date.now();
    const ttl = Number.isFinite(Number(ttlMs)) ? Math.max(0, Number(ttlMs)) : 24 * 3600 * 1000;
    const coveredMap = (coveredSeqBySession && typeof coveredSeqBySession === 'object') ? coveredSeqBySession : {};

    const deleted = [];
    const preserved = [];
    let scanned = 0;

    if (!fs.existsSync(this.dir)) {
      return { deleted, preserved, scanned };
    }

    let entries;
    try {
      entries = fs.readdirSync(this.dir);
    } catch {
      return { deleted, preserved, scanned };
    }

    for (const name of entries) {
      if (!name.endsWith('.meta.json')) continue;
      const id = name.slice(0, -'.meta.json'.length);
      if (!ATTACHMENT_ID_RE.test(id)) continue;
      const paths = this.#pathsOf(id);
      if (!paths) continue;

      scanned += 1;
      const meta = this.#readMetaFile(paths.metaPath);
      if (!meta) {
        preserved.push(id);
        continue;
      }

      if (meta.pinned === true) {
        preserved.push(id);
        continue;
      }

      let createdAt = Number(meta.createdAt);
      if (!Number.isFinite(createdAt)) {
        try { createdAt = fs.statSync(paths.metaPath).mtimeMs; } catch { createdAt = now; }
      }
      const expired = (now - createdAt) >= ttl;
      if (!expired) {
        preserved.push(id);
        continue;
      }

      const refsObj = (meta.refs && typeof meta.refs === 'object' && !Array.isArray(meta.refs)) ? meta.refs : {};
      const refEntries = Object.entries(refsObj).filter(([, seqs]) => Array.isArray(seqs) && seqs.length > 0);

      let safeToDelete = true;
      for (const [sid, seqs] of refEntries) {
        const coveredRaw = coveredMap[sid];
        const covered = (coveredRaw !== undefined && coveredRaw !== null && coveredRaw !== '') ? Number(coveredRaw) : NaN;
        if (!Number.isFinite(covered)) {
          safeToDelete = false;
          break;
        }
        for (const seqVal of seqs) {
          const nSeq = Number(seqVal);
          if (!Number.isFinite(nSeq) || nSeq > covered) {
            safeToDelete = false;
            break;
          }
        }
        if (!safeToDelete) break;
      }

      if (safeToDelete) {
        try { if (fs.existsSync(paths.binPath)) fs.unlinkSync(paths.binPath); } catch { /* ignore */ }
        try { if (fs.existsSync(paths.metaPath)) fs.unlinkSync(paths.metaPath); } catch { /* ignore */ }
        deleted.push(id);
      } else {
        preserved.push(id);
      }
    }

    return { deleted, preserved, scanned };
  }
}
