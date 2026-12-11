// 句子级窗口切分 + 写入 —— 第二套向量层（v12）。
//
// ★ 设计依据（不是拍脑袋，是看真实文本形状定的）：
//   实测 echo_words：平均 3,895 字，最大 32,569 字。
//   真实文本里长段是**任务书 / 系统注入块**，不是自然语言段落 ——
//   按句末标点切，600 字能切出 5~12 句，句长 12~281 字不等。
//
// ★ 为什么窗口不是「句子」而是「句子 + 邻近合并」：
//   short 句子（"好的。" / "继续吧。"）单独成向量几乎没有语义，检索会噪声化。
//   所以按**目标字符数**滑动合并：凑够 TARGET 就切一刀，但不跨过超长单句。
//   ★ 参数据实测：BGE 的 maxInputChars=1000，但语义密度在 128~256 字就基本饱和；
//     窗口太小 → 噪声多；窗口太大 → 又退化成「整段平均」。取 192 作目标。
//
// ★ 注入块：默认跳过。实测 67,509/122,630 行是注入块，占 90.5% 字符 ——
//   给它们建窗口 = 烧 90% 算力产出几万份近乎相同的向量，还会淹没真实结果。

import { createHash } from 'node:crypto';
import {
  INJECTED_PREFIXES,
  isInjectedText,
  injectedSqlWhere,
  classifyEchoText,
  isSecondhandTranscript,
  stripPromptWrappers,
} from './echo-injection-guard.mjs';
import {
  openVectorsStoreForMetaDb,
  ensureVectorsSchema,
  upsertWindowVectors,
  recordVectorsSourceGeneration,
} from './vectors-store.mjs';
import { invalidateVectorCache } from './echo-vector-cache.mjs';
import { invalidateTernaryKernel } from './echo-ternary-client.mjs';

function notifyWindowCacheInvalidated(metaDb, echoSourceId, modelKey) {
  try {
    invalidateVectorCache(metaDb, echoSourceId, modelKey);
  } catch { /* ignore */ }
  try {
    const rows = metaDb && typeof metaDb.prepare === 'function'
      ? metaDb.prepare('PRAGMA database_list').all()
      : [];
    const main = rows.find((r) => r.name === 'main') || rows[0];
    const dbPath = main && main.file ? String(main.file).trim() : '';
    if (dbPath && dbPath !== ':memory:') {
      invalidateTernaryKernel({ dbPath, echoSourceId, modelKey }).catch(() => {});
    }
  } catch { /* ignore */ }
}

const sha256 = (s) => createHash('sha256').update(s).digest('hex');

function withWindowVectorDb(metaDb, options, fn, { readOnly = false } = {}) {
  const opts = options || {};
  if (opts.vectorDb) {
    if (!readOnly) ensureVectorsSchema(opts.vectorDb);
    return fn(opts.vectorDb, true);
  }
  if (opts.preferMetaOnly !== true) {
    const extStore = openVectorsStoreForMetaDb(metaDb, { readOnly });
    if (extStore) {
      try {
        return fn(extStore.db, true);
      } finally {
        extStore.close();
      }
    }
  }
  return fn(metaDb, false);
}

/** 换行符。用常量而不是字面反斜杠 —— 见下面切句那一处的说明。 */
const NL = String.fromCharCode(10);

const SENSITIVE_PATH_SEGMENTS = new Set([
  'users',
  'home',
  'desktop',
  'documents',
  'downloads',
  'appdata',
  'local',
  'roaming',
  'temp',
  'tmp',
  'root',
]);

function cleanHeaderToken(raw, maxLen = 40) {
  if (raw === null || raw === undefined) return '';
  return String(raw)
    .replace(/[\r\n\t\0[\]|]+/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
    .slice(0, maxLen);
}

function extractIsoDate(ts) {
  if (ts === null || ts === undefined || ts === '') return '';
  if (ts instanceof Date) {
    return Number.isNaN(ts.getTime()) ? '' : ts.toISOString().slice(0, 10);
  }
  if (typeof ts === 'number' && Number.isFinite(ts)) {
    const d = new Date(ts);
    return Number.isNaN(d.getTime()) ? '' : d.toISOString().slice(0, 10);
  }
  const str = String(ts).trim();
  if (!str) return '';
  const m = /^(\d{4}-\d{2}-\d{2})/.exec(str);
  if (m) return m[1];
  const ms = Date.parse(str);
  if (!Number.isNaN(ms)) return new Date(ms).toISOString().slice(0, 10);
  return '';
}

/**
 * 清洗工作区路径：绝不将盘符、用户目录或完整本机路径塞进上下文头，仅提取安全的项目/目录名。
 */
export function sanitizeWorkspaceLabel(workspace) {
  if (workspace === null || workspace === undefined) return '';
  const raw = String(workspace).trim();
  if (!raw) return '';
  const parts = raw
    .split(/[\\/]+/)
    .map((p) => p.trim())
    .filter((p) => p && !/^[A-Za-z]:$/.test(p) && p !== '.' && p !== '..');
  if (parts.length === 0) return '';
  // 拦截 C:\Users\<username> 或 /home/<username> 这类纯用户主目录，绝不泄露本机用户名
  if (parts.length === 2 && (parts[0].toLowerCase() === 'users' || parts[0].toLowerCase() === 'home')) {
    return '';
  }
  const base = parts[parts.length - 1];
  if (SENSITIVE_PATH_SEGMENTS.has(base.toLowerCase())) return '';
  return cleanHeaderToken(base, 40);
}

/**
 * 零 LLM 成本 Contextual Window Header（ECHO P0）：
 * 在句窗编码送入 Embedding 模型前自动拼装简洁结构化上下文头，如：
 *   [2026-12-10 | role=user | ws=agent-soul | session=sess-abc]
 *
 * 严格隐私铁律：workspace 仅取安全目录基名，绝不暴露盘符、用户名或全路径。
 * 严格坐标铁律：此头仅用于生成 encodeText，绝不改写原文 text 与 char_start / char_end。
 */
export function buildContextualWindowHeader({ session, role, ts, t, workspace, ws, title } = {}) {
  const parts = [];
  const datePart = extractIsoDate(ts !== undefined ? ts : t);
  if (datePart) parts.push(datePart);

  const rolePart = cleanHeaderToken(role, 24).toLowerCase();
  if (rolePart) parts.push('role=' + rolePart);

  const wsPart = sanitizeWorkspaceLabel(workspace !== undefined ? workspace : ws);
  if (wsPart) parts.push('ws=' + wsPart);

  const sessionPart = cleanHeaderToken(session, 36);
  if (sessionPart) parts.push('session=' + sessionPart);

  const titlePart = cleanHeaderToken(title, 48);
  if (titlePart) parts.push('title=' + titlePart);

  return parts.length > 0 ? '[' + parts.join(' | ') + ']' : '';
}

/**
 * 将上下文头（对象或已拼好的字符串）与原始窗口文本拼成供向量编码使用的 encodeText。
 * 原文 text 与 char_start/char_end 保持零偏移。
 */
export function buildWindowEncodeText(windowText, contextOrHeader = null) {
  const body = String(windowText || '');
  if (!contextOrHeader) return body;
  const header = typeof contextOrHeader === 'string'
    ? contextOrHeader.trim()
    : buildContextualWindowHeader(contextOrHeader);
  return header ? header + NL + body : body;
}

/**
 * 注入块判据 —— 统一复用 echo-injection-guard.mjs 单一真相源（v3.1），
 * 保持全部已有导出（INJECTED_PREFIXES / isInjectedText / injectedSqlWhere）100% 兼容。
 */
export {
  INJECTED_PREFIXES,
  isInjectedText,
  injectedSqlWhere,
  classifyEchoText,
  isSecondhandTranscript,
  stripPromptWrappers,
};

export const DEFAULT_WINDOW_TARGET_CHARS = 225;
export const DEFAULT_WINDOW_OVERLAP_CHARS = 35;
export const DEFAULT_WINDOW_MAX_CHARS = 512;

// Completion helper for crash recovery and incremental no-op detection.
export function windowIncrementalCompletion(db, echoSourceId, modelKey, { includeInjected = false, targetChars = DEFAULT_WINDOW_TARGET_CHARS, overlapChars = DEFAULT_WINDOW_OVERLAP_CHARS, maxChars = DEFAULT_WINDOW_MAX_CHARS, vectorDb = null, preferMetaOnly = false } = {}) {
  return withWindowVectorDb(db, { vectorDb, preferMetaOnly }, (vecDb) => {
    const lastRow = vecDb.prepare(
      'SELECT MAX(word_ord) AS v FROM echo_word_windows WHERE echo_source_id=? AND model_key=?'
    ).get(echoSourceId, modelKey);
    const lastVectorized = lastRow && lastRow.v != null ? Number(lastRow.v) : -1;
    let pendingWordOrd = null;
    if (lastVectorized >= 0) {
      const last = db.prepare('SELECT content_hash,text FROM echo_words WHERE echo_source_id=? AND word_ord=?').get(echoSourceId, lastVectorized);
      const expected = last ? ((!includeInjected && isInjectedText(last.text)) ? [] : windowsOf(last.text, { targetChars, overlapChars, maxChars }).filter((w) => String(w.text).trim())) : [];
      const actual = vecDb.prepare('SELECT window_ord,char_start,char_end,window_text_sha256,source_content_hash FROM echo_word_windows WHERE echo_source_id=? AND model_key=? AND word_ord=? ORDER BY window_ord').all(echoSourceId, modelKey, lastVectorized);
      const intact = Boolean(last) && expected.length === actual.length && expected.every((w, i) => Number(actual[i].window_ord) === Number(w.index) && Number(actual[i].char_start) === Number(w.start) && Number(actual[i].char_end) === Number(w.end) && actual[i].window_text_sha256 === sha256(w.text) && actual[i].source_content_hash === last.content_hash);
      if (!intact) pendingWordOrd = lastVectorized;
    }
    if (pendingWordOrd === null) {
      const injectionFilter = includeInjected ? '' : ' AND NOT (' + injectedSqlWhere('text') + ')';
      const pending = db.prepare('SELECT word_ord,text FROM echo_words WHERE echo_source_id=? AND word_ord>?' + injectionFilter + ' ORDER BY word_ord').all(echoSourceId, lastVectorized);
      for (const row of pending) {
        const wins = windowsOf(row.text, { targetChars, overlapChars, maxChars }).filter((w) => String(w.text).trim());
        if (wins.length) { pendingWordOrd = Number(row.word_ord); break; }
      }
    }
    const headRow = db.prepare('SELECT MAX(word_ord) AS v FROM echo_words WHERE echo_source_id=?').get(echoSourceId);
    const head = headRow && headRow.v != null ? Number(headRow.v) : -1;
    return { complete: pendingWordOrd === null, lastVectorized, head, pendingWordOrd };
  }, { readOnly: true });
}

/** 切句：保留标点，空句丢掉。 */
export function splitSentences(text) {
  const raw = String(text || '');
// ★ 用 NL 常量拼正则，不写字面反斜杠：上一版在模板字符串里多一层，
//   结果正则匹配的是「反斜杠或字母 n」，会把含 n 的文本静默切碎（语法检查看不出来）。
  const parts = raw.split(new RegExp('(?<=[。！？；' + NL + '])'));
  const out = [];
  let cursor = 0;
  for (const p of parts) {
    const len = p.length;
    if (!p) { cursor += len; continue; }
    if (p.trim()) out.push({ text: p, start: cursor, end: cursor + len });
    cursor += len;
  }
  return out;
}

/**
 * 把一段文本切成窗口（v3.2.0 固化默认 targetChars = 225, overlapChars = 35 纯正文细窗）。
 * @param {string} text
 * @param {{targetChars?:number, overlapChars?:number, maxChars?:number, context?:object, header?:string, includeEncodeText?:boolean}} opts
 *   targetChars：凑够这么多字就切一刀（默认 225）
 *   overlapChars：相邻窗口回叠字符数（默认 35，<= targetChars/2），严格保持 raw.slice(start, end) === text
 *   maxChars：单窗口硬上限（默认 512）；超长单句会被硬切
 *   context / header：可选 Contextual Window Header 元数据（512d 默认严禁拼头，保留 1024d 可选测试能力）；
 *     提供时在每个窗口附带 encodeText，但 start / end / text 严格保持指向原文零偏移。
 * @returns {{index:number, start:number, end:number, text:string, header?:string, encodeText?:string}[]}
 */
export function windowsOf(text, opts = {}) {
  const target = Math.max(32, Number(opts.targetChars) || DEFAULT_WINDOW_TARGET_CHARS);
  const maxChars = Math.max(target, Number(opts.maxChars) || DEFAULT_WINDOW_MAX_CHARS);
  const rawOverlap = opts.overlapChars !== undefined ? Number(opts.overlapChars) : DEFAULT_WINDOW_OVERLAP_CHARS;
  const overlap = Number.isFinite(rawOverlap) && rawOverlap > 0
    ? Math.min(Math.floor(target / 2), Math.floor(rawOverlap))
    : 0;
  const raw = String(text || '');
  const wantEncodeText = Boolean(
    opts && (opts.includeEncodeText === true || opts.context || (typeof opts.header === 'string' && opts.header.trim())),
  );
  const header = wantEncodeText
    ? (typeof opts.header === 'string' ? opts.header.trim() : buildContextualWindowHeader(opts.context || {}))
    : '';
  const makeWin = (index, start, end, winText) => {
    const win = { index, start, end, text: winText };
    if (wantEncodeText) {
      if (header) win.header = header;
      win.encodeText = header ? header + NL + winText : winText;
    }
    return win;
  };
  const baseChunks = [];
  let buf = null;
  const flush = () => { if (buf) { baseChunks.push({ start: buf.start, end: buf.end }); buf = null; } };

  for (const s of splitSentences(raw)) {
    // 超长单句：先 flush 缓冲区，再硬切成若干块（每块 maxChars）
    if (s.text.length > maxChars) {
      flush();
      const step = Math.max(32, maxChars - overlap);
      for (let i = 0; i < s.text.length; i += step) {
        const piece = s.text.slice(i, i + maxChars);
        if (!piece.trim()) continue;
        baseChunks.push({ start: s.start + i, end: s.start + i + piece.length, alreadyOverlapped: i > 0 });
        if (i + maxChars >= s.text.length) break;
      }
      continue;
    }
    if (!buf) buf = { text: s.text, start: s.start, end: s.end };
    else { buf.text += s.text; buf.end = s.end; }
    if (buf.text.length >= target) flush();
  }
  flush();

  const out = [];
  for (let i = 0; i < baseChunks.length; i += 1) {
    const cur = baseChunks[i];
    let start = cur.start;
    const end = cur.end;
    if (overlap > 0 && i > 0 && !cur.alreadyOverlapped) {
      const prev = baseChunks[i - 1];
      const desiredStart = Math.max(prev.start, start - overlap);
      if (end - desiredStart <= maxChars) {
        start = desiredStart;
      }
    }
    const piece = raw.slice(start, end);
    if (!piece.trim()) continue;
    out.push(makeWin(out.length, start, end, piece));
  }
  return out;
}

function ensureWindowStateTable(db) {
  db.exec('CREATE TABLE IF NOT EXISTS echo_window_state (echo_source_id TEXT NOT NULL, model_key TEXT NOT NULL, revision INTEGER NOT NULL DEFAULT 0 CHECK(revision>=0), rebuild_revision INTEGER NOT NULL DEFAULT 0 CHECK(rebuild_revision>=0), rebuilding INTEGER NOT NULL DEFAULT 0 CHECK(rebuilding IN (0,1)), PRIMARY KEY(echo_source_id,model_key))');
}
function ensureWindowStateRow(db, echoSourceId, modelKey) {
  db.prepare('INSERT OR IGNORE INTO echo_window_state (echo_source_id,model_key,revision,rebuild_revision,rebuilding) VALUES (?,?,0,0,0)').run(echoSourceId, modelKey);
}
export function readWindowVectorState(db, echoSourceId, modelKey, options = {}) {
  return withWindowVectorDb(db, options, (vecDb) => {
    try {
      const r = vecDb.prepare('SELECT revision,rebuild_revision,rebuilding FROM echo_window_state WHERE echo_source_id=? AND model_key=?').get(echoSourceId, modelKey);
      return r ? { revision: Number(r.revision), rebuildRevision: Number(r.rebuild_revision), rebuilding: Number(r.rebuilding) === 1 } : { revision: 0, rebuildRevision: 0, rebuilding: false };
    } catch (e) {
      if (/no such table/i.test(String(e && e.message))) return { revision: 0, rebuildRevision: 0, rebuilding: false };
      throw e;
    }
  }, { readOnly: true });
}
export function beginWindowRebuild(db, echoSourceId, modelKey, options = {}) {
  return withWindowVectorDb(db, options, (vecDb) => {
    ensureWindowStateTable(vecDb);
    vecDb.exec('BEGIN IMMEDIATE');
    try {
      ensureWindowStateRow(vecDb, echoSourceId, modelKey);
      vecDb.prepare('UPDATE echo_window_state SET revision=revision+1,rebuild_revision=rebuild_revision+1,rebuilding=1 WHERE echo_source_id=? AND model_key=?').run(echoSourceId, modelKey);
      vecDb.exec('COMMIT');
    } catch (e) { try { vecDb.exec('ROLLBACK'); } catch {} throw e; }
  }, { readOnly: false });
}

export function clearWindowVectors(db, echoSourceId, modelKey, options = {}) {
  return withWindowVectorDb(db, options, (vecDb) => {
    ensureWindowStateTable(vecDb);
    vecDb.exec('BEGIN IMMEDIATE');
    try {
      ensureWindowStateRow(vecDb, echoSourceId, modelKey);
      vecDb.prepare('UPDATE echo_window_state SET revision=revision+1,rebuild_revision=rebuild_revision+1,rebuilding=1 WHERE echo_source_id=? AND model_key=?').run(echoSourceId, modelKey);
      const out = vecDb.prepare('DELETE FROM echo_word_windows WHERE echo_source_id=? AND model_key=?').run(echoSourceId, modelKey);
      vecDb.exec('COMMIT');
      notifyWindowCacheInvalidated(db, echoSourceId, modelKey);
      return Number(out.changes || 0);
    } catch (e) { try { vecDb.exec('ROLLBACK'); } catch {} throw e; }
  }, { readOnly: false });
}
export function finishWindowRebuild(db, echoSourceId, modelKey, options = {}) {
  return withWindowVectorDb(db, options, (vecDb) => {
    ensureWindowStateTable(vecDb);
    vecDb.exec('BEGIN IMMEDIATE');
    try {
      ensureWindowStateRow(vecDb, echoSourceId, modelKey);
      vecDb.prepare('UPDATE echo_window_state SET revision=revision+1,rebuilding=0 WHERE echo_source_id=? AND model_key=?').run(echoSourceId, modelKey);
      vecDb.exec('COMMIT');
    } catch (e) { try { vecDb.exec('ROLLBACK'); } catch {} throw e; }
  }, { readOnly: false });
}

/**
 * 把窗口向量写进库。
 * ★ 陈旧检测与 echo_word_vectors 同一口径：source_content_hash 必须等于当前 word 的 content_hash。
 * ★ v2.6.2 统一写路由：同目录存在 vectors.sqlite（或显式传 vectorDb）时，统一写入 vectors.sqlite（含 int8 量化），绝不再写回 meta.sqlite 造成双库分裂。
 */
export function putWindowVectors(db, echoSourceId, modelKey, dimension, rows, options = {}) {
  if (options && Object.prototype.hasOwnProperty.call(options, 'finish')) throw new TypeError('putWindowVectors does not accept finish callbacks; complete rebuilds after commit');
  if (!Array.isArray(rows)) throw new TypeError('rows must be an array');
  const mode = options.mode === 'upsert' ? 'upsert' : 'replace';
  const dim = Number(dimension);

  // 先在权威 meta.sqlite 上校验每一行的词与 content_hash，并完成 Float32 序列化
  const selWord = db.prepare('SELECT content_hash FROM echo_words WHERE echo_source_id=? AND word_ord=?');
  const prepared = [];
  for (const r of rows) {
    const w = selWord.get(echoSourceId, r.wordOrd);
    if (!w) throw Object.assign(new Error('window vector has no matching ECHO word'), { code: 'ECHO_WINDOW_WORD_NOT_FOUND', wordOrd: r.wordOrd });
    if (w.content_hash !== r.sourceContentHash) {
      throw Object.assign(new Error('source word changed before window vector commit'), { code: 'ECHO_WINDOW_STALE', wordOrd: r.wordOrd });
    }
    const vals = r.vector;
    if (!vals || vals.length !== dim) throw new TypeError('vector dimension mismatch');
    const blob = Buffer.allocUnsafe(dim * 4);
    for (let i = 0; i < dim; i += 1) {
      const n = Number(vals[i]);
      if (!Number.isFinite(n)) throw new TypeError('vector value not finite');
      blob.writeFloatLE(n, i * 4);
    }
    prepared.push({
      wordOrd: r.wordOrd,
      windowOrd: r.windowOrd,
      charStart: r.charStart,
      charEnd: r.charEnd,
      windowTextSha256: sha256(r.text),
      sourceContentHash: r.sourceContentHash,
      blob,
      vectorSha256: sha256(blob),
    });
  }

  return withWindowVectorDb(db, options, (vecDb, isExternal) => {
    const now = new Date().toISOString();
    if (isExternal) {
      let srcGen = null;
      try {
        const srcRow = db.prepare('SELECT generation FROM echo_index_sources WHERE echo_source_id=?').get(echoSourceId);
        if (srcRow && Number.isFinite(Number(srcRow.generation))) srcGen = Number(srcRow.generation);
      } catch { /* ignore */ }
      ensureVectorsSchema(vecDb);
      ensureWindowStateTable(vecDb);
      vecDb.exec('BEGIN IMMEDIATE');
      try {
        ensureWindowStateRow(vecDb, echoSourceId, modelKey);
        let rebuildRevision = mode === 'replace';
        if (mode === 'replace') {
          vecDb.prepare('DELETE FROM echo_word_windows WHERE echo_source_id=? AND model_key=?').run(echoSourceId, modelKey);
        } else if (prepared.length > 0) {
          const existsWindow = vecDb.prepare('SELECT 1 FROM echo_word_windows WHERE echo_source_id=? AND word_ord=? AND window_ord=? AND model_key=?');
          for (const r of prepared) {
            if (existsWindow.get(echoSourceId, r.wordOrd, r.windowOrd, modelKey)) {
              rebuildRevision = true;
              break;
            }
          }
        }
        const written = prepared.length > 0
          ? upsertWindowVectors(vecDb, prepared.map((r) => ({
              echoSourceId,
              wordOrd: r.wordOrd,
              windowOrd: r.windowOrd,
              modelKey,
              charStart: r.charStart,
              charEnd: r.charEnd,
              windowTextSha256: r.windowTextSha256,
              sourceContentHash: r.sourceContentHash,
              vectorDimension: dim,
              vectorBlob: r.blob,
              vectorSha256: r.vectorSha256,
              createdAt: now,
            })), { inTransaction: true, withQ8: true, now })
          : 0;
        if (written > 0 || mode === 'replace') {
          vecDb.prepare('UPDATE echo_window_state SET revision=revision+1,rebuild_revision=rebuild_revision+? WHERE echo_source_id=? AND model_key=?').run(rebuildRevision ? 1 : 0, echoSourceId, modelKey);
        }
        if (srcGen !== null) recordVectorsSourceGeneration(vecDb, echoSourceId, srcGen, now);
        vecDb.exec('COMMIT');
        if (mode === 'replace' || rebuildRevision) {
          notifyWindowCacheInvalidated(db, echoSourceId, modelKey);
        }
        return { written, mode, store: 'vectors.sqlite' };
      } catch (err) {
        try { vecDb.exec('ROLLBACK'); } catch { /* 已回滚 */ }
        throw err;
      }
    }

    ensureWindowStateTable(vecDb);
    vecDb.exec('BEGIN IMMEDIATE');
    try {
      ensureWindowStateRow(vecDb, echoSourceId, modelKey);
      let rebuildRevision = mode === 'replace';
      if (mode === 'replace') {
        vecDb.prepare('DELETE FROM echo_word_windows WHERE echo_source_id=? AND model_key=?').run(echoSourceId, modelKey);
      }
      const existsWindow = mode === 'upsert' ? vecDb.prepare('SELECT 1 FROM echo_word_windows WHERE echo_source_id=? AND word_ord=? AND window_ord=? AND model_key=?') : null;
      const ins = vecDb.prepare([
        'INSERT INTO echo_word_windows (echo_source_id, word_ord, window_ord, model_key, char_start, char_end,',
        '  window_text_sha256, source_content_hash, vector_dimension, vector_blob, vector_sha256, created_at)',
        'VALUES (?,?,?,?,?,?,?,?,?,?,?,?)',
        'ON CONFLICT(echo_source_id, word_ord, window_ord, model_key) DO UPDATE SET',
        '  char_start=excluded.char_start, char_end=excluded.char_end, window_text_sha256=excluded.window_text_sha256,',
        '  source_content_hash=excluded.source_content_hash, vector_dimension=excluded.vector_dimension,',
        '  vector_blob=excluded.vector_blob, vector_sha256=excluded.vector_sha256, created_at=excluded.created_at',
      ].join(' '));
      let written = 0;
      for (const r of prepared) {
        if (existsWindow && existsWindow.get(echoSourceId, r.wordOrd, r.windowOrd, modelKey)) rebuildRevision = true;
        ins.run(echoSourceId, r.wordOrd, r.windowOrd, modelKey, r.charStart, r.charEnd,
          r.windowTextSha256, r.sourceContentHash, dim, r.blob, r.vectorSha256, now);
        written += 1;
      }
      if (written > 0 || mode === 'replace') {
        vecDb.prepare('UPDATE echo_window_state SET revision=revision+1,rebuild_revision=rebuild_revision+? WHERE echo_source_id=? AND model_key=?').run(rebuildRevision ? 1 : 0, echoSourceId, modelKey);
      }
      vecDb.exec('COMMIT');
      if (mode === 'replace' || rebuildRevision) {
        notifyWindowCacheInvalidated(db, echoSourceId, modelKey);
      }
      return { written, mode, store: 'meta.sqlite' };
    } catch (err) {
      try { vecDb.exec('ROLLBACK'); } catch { /* 已回滚 */ }
      throw err;
    }
  }, { readOnly: false });
}

/** 读一个源的窗口向量（检索用）。返回 blob + 元数据，不返回原文本（那条要走账本）。 */
export function listWindowVectors(db, echoSourceId, modelKey, limit = 0, options = {}) {
  return withWindowVectorDb(db, options, (vecDb) => {
    const sql = [
      'SELECT word_ord, window_ord, char_start, char_end, vector_dimension, vector_blob',
      'FROM echo_word_windows WHERE echo_source_id=? AND model_key=?',
      'ORDER BY word_ord, window_ord',
    ].join(' ');
    const rows = vecDb.prepare(sql).all(echoSourceId, modelKey);
    return limit > 0 ? rows.slice(0, limit) : rows;
  }, { readOnly: true });
}