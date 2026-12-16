// src/vctx/corpus-ptr.mjs —— VCTX-100M 语料门牌（corpus:）编解码与防穿越校验。
//
// 门牌形状：
//   corpus:<corpusId>#p=00001          → 只读 L0 逻辑页（2 KiB/页，1-based，5 位零填充规范形态）
//   corpus:<corpusId>#result=<hash>    → 三级输出契约 Tier 2 落盘结果（8..64 位小写 hex）
//
// 独立模块设计：供合流阶段由 src/db/ptr.mjs 1 行重导出，错误码严格复用 CODES.PTR_MALFORMED。

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fail, CODES } from '../db/errors.mjs';

export const CORPUS_NAMESPACE = 'corpus';
export const MAX_CORPUS_PAGE = 99_999_999;

// 严格白名单字符集：首字符必须为 ASCII 字母或数字，后续仅允许字母/数字/点/下划线/连字符，总长 1..128。
const CORPUS_ID_RE = /^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$/;
const CORPUS_PAGE_DIGITS_RE = /^\d{1,8}$/;
const CORPUS_RESULT_HASH_RE = /^[a-f0-9]{8,64}$/;

/**
 * 校验 corpusId 是否合法且无任何路径穿越风险。
 * 拒绝：空值、含 ".."、"/"、"\"、NUL、":"、"#"、"%" 或超出白名单字符集的字符串。
 */
export function isValidCorpusId(corpusId) {
  if (typeof corpusId !== 'string' || corpusId.length === 0 || corpusId.length > 128) {
    return false;
  }
  if (corpusId.includes('..') || corpusId.includes('/') || corpusId.includes('\\') || corpusId.includes('\0')) {
    return false;
  }
  if (corpusId === '.' || corpusId === '..') return false;
  return CORPUS_ID_RE.test(corpusId);
}

export function assertValidCorpusId(corpusId) {
  if (!isValidCorpusId(corpusId)) {
    fail(
      CODES.PTR_MALFORMED,
      'corpusId must match /^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$/ without path traversal: ' + String(corpusId),
      { corpusId }
    );
  }
  return corpusId;
}

/**
 * 校验相对路径绝不会穿越出 rootDir（防 ../、绝对路径、NUL、盘符逃逸）。
 * 当 verifyRealpath=true 时，额外通过 fs.lstatSync 与 fs.realpathSync 校验根与目标路径（含父目录链），
 * 拦截任何符号链接/junction/reparse point 逃逸 rootDir。
 */
export function resolveSafeCorpusPath(rootDir, relPath, { verifyRealpath = false } = {}) {
  if (typeof rootDir !== 'string' || rootDir.length === 0) {
    fail(CODES.INVALID_INPUT, 'rootDir must be a non-empty string', { rootDir });
  }
  if (typeof relPath !== 'string' || relPath.length === 0 || relPath.includes('\0')) {
    fail(CODES.PTR_MALFORMED, 'corpus relative path is empty or contains NUL byte', { relPath });
  }
  if (path.isAbsolute(relPath) || /^[A-Za-z]:/.test(relPath) || relPath.startsWith('\\\\')) {
    fail(CODES.PTR_MALFORMED, 'corpus relative path must not be absolute: ' + relPath, { relPath });
  }
  const segments = relPath.split(/[\\/]+/);
  if (segments.some((seg) => seg === '..')) {
    fail(CODES.PTR_MALFORMED, 'corpus relative path must not contain "..": ' + relPath, { relPath });
  }
  const absRoot = path.resolve(rootDir);
  const absTarget = path.resolve(absRoot, relPath);
  const rel = path.relative(absRoot, absTarget);
  if (rel.startsWith('..') || path.isAbsolute(rel)) {
    fail(CODES.PTR_MALFORMED, 'resolved corpus path escapes rootDir', { rootDir: absRoot, relPath });
  }

  if (verifyRealpath) {
    assertRealpathWithinRoot(absRoot, absTarget);
  }
  return absTarget;
}

/**
 * 基于真实文件系统（fs.lstatSync + fs.realpathSync）校验 targetPath 不经符号链接逃逸 rootDir。
 */
export function assertRealpathWithinRoot(rootDir, targetPath) {
  const absRoot = path.resolve(rootDir);
  const absTarget = path.resolve(targetPath);

  if (!fs.existsSync(absRoot)) {
    return absTarget;
  }
  const rootLstat = fs.lstatSync(absRoot);
  if (rootLstat.isSymbolicLink()) {
    fail(CODES.ARTIFACT_PATH_ESCAPE, 'corpus root directory must not be a symlink', { rootDir: absRoot });
  }
  const realRoot = fs.realpathSync(absRoot);

  // 逐级检查已存在的目录/文件节点：拒绝任意符号链接或 realpath 逃逸
  const relFromRoot = path.relative(absRoot, absTarget);
  if (relFromRoot.startsWith('..') || path.isAbsolute(relFromRoot)) {
    fail(CODES.ARTIFACT_PATH_ESCAPE, 'corpus path escapes root directory', { rootDir: absRoot, targetPath: absTarget });
  }
  const parts = relFromRoot ? relFromRoot.split(path.sep).filter(Boolean) : [];
  let cur = absRoot;
  for (const part of parts) {
    cur = path.join(cur, part);
    if (!fs.existsSync(cur)) {
      // 目标尚未创建，已校验所有已存在的父目录在 realRoot 内
      break;
    }
    const st = fs.lstatSync(cur);
    if (st.isSymbolicLink()) {
      fail(CODES.ARTIFACT_PATH_ESCAPE, 'corpus path traverses a symlink/reparse point', { path: cur });
    }
    const realCur = fs.realpathSync(cur);
    const relReal = path.relative(realRoot, realCur);
    if (relReal.startsWith('..') || path.isAbsolute(relReal)) {
      fail(CODES.ARTIFACT_PATH_ESCAPE, 'corpus realpath escapes real root directory', { realRoot, realCur });
    }
  }
  return absTarget;
}

/**
 * 格式化页码为规范 5 位零填充字符串（1 → "00001"，100000 → "100000"）。
 */
export function formatCorpusPage(page) {
  const n = Number(page);
  if (!Number.isSafeInteger(n) || n < 1 || n > MAX_CORPUS_PAGE) {
    fail(
      CODES.PTR_MALFORMED,
      `corpus page must be an integer in 1..${MAX_CORPUS_PAGE}: ${String(page)}`,
      { page, max: MAX_CORPUS_PAGE }
    );
  }
  return String(n).padStart(5, '0');
}

/**
 * 构造 L0 页门牌：corpus:<id>#p=00001
 */
export function makeCorpusPagePtr(corpusId, page) {
  const id = assertValidCorpusId(corpusId);
  const pageText = formatCorpusPage(page);
  return `${CORPUS_NAMESPACE}:${id}#p=${pageText}`;
}

/**
 * 构造落盘结果门牌：corpus:<id>#result=<hash>
 */
export function makeCorpusResultPtr(corpusId, resultHash) {
  const id = assertValidCorpusId(corpusId);
  if (typeof resultHash !== 'string' || !CORPUS_RESULT_HASH_RE.test(resultHash)) {
    fail(
      CODES.PTR_MALFORMED,
      'corpus result hash must be 8..64 lowercase hex characters: ' + String(resultHash),
      { resultHash }
    );
  }
  return `${CORPUS_NAMESPACE}:${id}#result=${resultHash}`;
}

/**
 * 统一格式化入口（formatCorpusPtr）：支持
 *   - formatCorpusPtr(corpusId, 1)
 *   - formatCorpusPtr(corpusId, { page: 1 })
 *   - formatCorpusPtr(corpusId, { resultHash: '<hex>' })
 *   - formatCorpusPtr({ corpusId, page: 1 })
 *   - formatCorpusPtr({ corpusId, resultHash: '<hex>' })
 */
export function formatCorpusPtr(corpusIdOrSpec, maybeSpec) {
  if (corpusIdOrSpec && typeof corpusIdOrSpec === 'object') {
    const id = corpusIdOrSpec.corpusId;
    return makeCorpusPtr(id, corpusIdOrSpec);
  }
  if (typeof maybeSpec === 'number') {
    return makeCorpusPagePtr(corpusIdOrSpec, maybeSpec);
  }
  return makeCorpusPtr(corpusIdOrSpec, maybeSpec);
}

/**
 * 统一构造入口：支持 { page } 或 { resultHash }。
 */
export function makeCorpusPtr(corpusId, spec) {
  if (!spec || typeof spec !== 'object') {
    fail(CODES.PTR_MALFORMED, 'corpus ptr spec must specify either page or resultHash', { spec });
  }
  const hasPage = spec.page !== undefined && spec.page !== null;
  const hasHash = spec.resultHash !== undefined && spec.resultHash !== null;
  if (hasPage === hasHash) {
    fail(CODES.PTR_MALFORMED, 'corpus ptr spec must specify exactly one of page or resultHash', { spec });
  }
  return hasPage
    ? makeCorpusPagePtr(corpusId, spec.page)
    : makeCorpusResultPtr(corpusId, spec.resultHash);
}

/**
 * 安全解析 corpus: 门牌；不合法返回 null，不抛异常。
 */
export function tryParseCorpusPtr(ptr) {
  if (typeof ptr !== 'string') return null;
  if (!ptr.startsWith(`${CORPUS_NAMESPACE}:`)) return null;
  if (ptr.includes('\0') || ptr.includes('/') || ptr.includes('\\') || ptr.includes('..')) {
    return null;
  }

  const rest = ptr.slice(CORPUS_NAMESPACE.length + 1);
  const hashIdx = rest.indexOf('#');
  if (hashIdx <= 0) return null;
  // 禁止出现第二个 '#'
  if (rest.indexOf('#', hashIdx + 1) >= 0) return null;

  const corpusId = rest.slice(0, hashIdx);
  if (!isValidCorpusId(corpusId)) return null;

  const fragment = rest.slice(hashIdx + 1);
  if (fragment.startsWith('p=')) {
    const pageText = fragment.slice(2);
    if (!CORPUS_PAGE_DIGITS_RE.test(pageText)) return null;
    const page = Number(pageText);
    if (!Number.isSafeInteger(page) || page < 1 || page > MAX_CORPUS_PAGE) return null;
    return {
      raw: ptr,
      canonical: makeCorpusPagePtr(corpusId, page),
      namespace: CORPUS_NAMESPACE,
      corpusId,
      kind: 'page',
      page,
      resultHash: null,
      contentEpoch: null,
      contentHash: null,
    };
  }

  if (fragment.startsWith('result=')) {
    const resultHash = fragment.slice(7);
    if (!CORPUS_RESULT_HASH_RE.test(resultHash)) return null;
    return {
      raw: ptr,
      canonical: `${CORPUS_NAMESPACE}:${corpusId}#result=${resultHash}`,
      namespace: CORPUS_NAMESPACE,
      corpusId,
      kind: 'result',
      page: null,
      resultHash,
      contentEpoch: null,
      contentHash: null,
    };
  }

  return null;
}

/**
 * 严格解析 corpus: 门牌；非法抛出 CODES.PTR_MALFORMED。
 */
export function parseCorpusPtr(ptr) {
  if (typeof ptr !== 'string') {
    fail(CODES.PTR_MALFORMED, 'corpus ptr must be a string', { ptr });
  }
  const parsed = tryParseCorpusPtr(ptr);
  if (!parsed) {
    fail(
      CODES.PTR_MALFORMED,
      'corpus ptr must look like corpus:<id>#p=00001 or corpus:<id>#result=<hex>',
      { ptr }
    );
  }
  return parsed;
}

export function isCorpusPtr(value) {
  return tryParseCorpusPtr(value) !== null;
}

export function isCorpusPagePtr(value) {
  const parsed = tryParseCorpusPtr(value);
  return parsed !== null && parsed.kind === 'page';
}

export function isCorpusResultPtr(value) {
  const parsed = tryParseCorpusPtr(value);
  return parsed !== null && parsed.kind === 'result';
}

// ── RFC v4.3 §1.3 门牌服务端解析记录（contentEpoch + contentHash 绑定） ────────────

const PTR_CONTENT_HASH_RE = /^[a-f0-9]{8,64}$/i;
const V4LOG_PTR_RE = /^(v4log|log):([^#?]+)#(?:seq=)?(\d+)(?:-(\d+))?$/i;
const MO_PTR_RE = /^(?:mo|ledger|墨):(\d+)$/i;

export function computePtrContentHash(content) {
  if (content === null || content === undefined) return null;
  const buf = Buffer.isBuffer(content) ? content : Buffer.from(String(content), 'utf8');
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function normalizeEpochValue(raw, fallback = 1) {
  if (raw === null || raw === undefined || raw === '') return fallback;
  if (typeof raw === 'number') {
    const intVal = normalizeOptionalInt(raw);
    return intVal !== null ? intVal : fallback;
  }
  const s = String(raw).trim();
  if (!s) return fallback;
  if (/^[+-]?\d+(?:\.\d+)?(?:e[+-]?\d+)?$/i.test(s)) {
    const intVal = normalizeOptionalInt(s);
    return intVal !== null ? intVal : fallback;
  }
  return s;
}

function normalizeOptionalHash(raw) {
  if (raw === null || raw === undefined || raw === '') return null;
  const s = String(raw).trim().toLowerCase();
  return PTR_CONTENT_HASH_RE.test(s) ? s : null;
}

function normalizeOptionalInt(raw) {
  if (raw === null || raw === undefined || raw === '') return null;
  const n = Number(raw);
  return Number.isSafeInteger(n) && n >= 0 ? n : null;
}

/**
 * 解析兼容旧门牌字符串与带 `?e=<contentEpoch>&h=<contentHash>` 绑定参数的门牌或解析记录对象。
 * 绝不破坏 `tryParseCorpusPtr` 对旧畸形串的严格拒收规则。
 */
export function parseBoundPtr(ptrOrRecord) {
  if (ptrOrRecord && typeof ptrOrRecord === 'object') {
    const basePtr = String(ptrOrRecord.ptr ?? ptrOrRecord.canonical ?? ptrOrRecord.ref ?? '').trim();
    const parsedBase = basePtr ? parseBoundPtr(basePtr) : null;
    const contentEpoch = ptrOrRecord.contentEpoch !== undefined && ptrOrRecord.contentEpoch !== null
      ? normalizeEpochValue(ptrOrRecord.contentEpoch, parsedBase?.contentEpoch ?? 1)
      : (parsedBase?.contentEpoch ?? null);
    const contentHash = normalizeOptionalHash(ptrOrRecord.contentHash)
      ?? (ptrOrRecord.content !== undefined ? computePtrContentHash(ptrOrRecord.content) : null)
      ?? (parsedBase?.contentHash ?? null);
    return {
      ptr: parsedBase?.ptr ?? (basePtr || null),
      namespace: ptrOrRecord.namespace ?? parsedBase?.namespace ?? null,
      sessionId: ptrOrRecord.sessionId ?? ptrOrRecord.corpusId ?? parsedBase?.sessionId ?? null,
      seqStart: normalizeOptionalInt(ptrOrRecord.seqStart) ?? parsedBase?.seqStart ?? null,
      seqEnd: normalizeOptionalInt(ptrOrRecord.seqEnd) ?? parsedBase?.seqEnd ?? null,
      byteStart: normalizeOptionalInt(ptrOrRecord.byteStart),
      byteEnd: normalizeOptionalInt(ptrOrRecord.byteEnd),
      sourceId: ptrOrRecord.sourceId ?? ptrOrRecord.echoSourceId ?? null,
      aclScope: ptrOrRecord.aclScope ?? 'default',
      contentEpoch,
      contentHash,
    };
  }

  if (typeof ptrOrRecord !== 'string') return null;
  const raw = ptrOrRecord.trim();
  if (!raw || raw.includes('\0')) return null;

  let base = raw;
  let contentEpoch = null;
  let contentHash = null;
  const qIdx = raw.indexOf('?');
  if (qIdx > 0) {
    // Reject extra '?' query markers
    if (raw.indexOf('?', qIdx + 1) >= 0) return null;
    base = raw.slice(0, qIdx);
    const qs = raw.slice(qIdx + 1);
    const params = new URLSearchParams(qs);
    // P2-01: Reject duplicate binding parameters (`e` / `h`) and enforce symmetric safe-integer epoch bounds
    const eVals = params.getAll('e');
    const hVals = params.getAll('h');
    if (eVals.length > 1 || hVals.length > 1) return null;
    if (eVals.length === 1) {
      const rawE = eVals[0];
      if (!/^\d+$/.test(rawE || '')) return null;
      const parsedEpoch = normalizeOptionalInt(rawE);
      if (parsedEpoch === null) return null;
      contentEpoch = parsedEpoch;
    }
    if (hVals.length === 1) {
      const h = normalizeOptionalHash(hVals[0]);
      if (!h) return null;
      contentHash = h;
    }
  }

  const corpusParsed = tryParseCorpusPtr(base);
  if (corpusParsed) {
    return {
      ptr: corpusParsed.canonical,
      raw,
      namespace: CORPUS_NAMESPACE,
      sessionId: corpusParsed.corpusId,
      seqStart: corpusParsed.page,
      seqEnd: corpusParsed.page,
      byteStart: null,
      byteEnd: null,
      sourceId: null,
      aclScope: 'default',
      contentEpoch,
      contentHash: contentHash ?? corpusParsed.resultHash ?? null,
    };
  }

  const logMatch = V4LOG_PTR_RE.exec(base);
  if (logMatch) {
    const seqStart = Number(logMatch[3]);
    const seqEnd = logMatch[4] !== undefined ? Number(logMatch[4]) : seqStart;
    if (!Number.isSafeInteger(seqStart) || !Number.isSafeInteger(seqEnd) || seqEnd < seqStart) return null;
    const ns = logMatch[1].toLowerCase();
    const sess = logMatch[2];
    const canonical = seqEnd === seqStart ? `${ns}:${sess}#seq=${seqStart}` : `${ns}:${sess}#seq=${seqStart}-${seqEnd}`;
    return {
      ptr: canonical,
      raw,
      namespace: ns,
      sessionId: sess,
      seqStart,
      seqEnd,
      byteStart: null,
      byteEnd: null,
      sourceId: null,
      aclScope: 'default',
      contentEpoch,
      contentHash,
    };
  }

  const moMatch = MO_PTR_RE.exec(base);
  if (moMatch) {
    const rowId = Number(moMatch[1]);
    return {
      ptr: `mo:${rowId}`,
      raw,
      namespace: 'mo',
      sessionId: null,
      seqStart: rowId,
      seqEnd: rowId,
      byteStart: null,
      byteEnd: null,
      sourceId: null,
      aclScope: 'default',
      contentEpoch,
      contentHash,
    };
  }

  return null;
}

/**
 * 构造携带可选 `contentEpoch` 与 `contentHash` 绑定的 corpus 页门牌（不传时退化为标准旧门牌）。
 */
export function makeBoundCorpusPagePtr(corpusId, page, { contentEpoch = null, contentHash = null } = {}) {
  const base = makeCorpusPagePtr(corpusId, page);
  const parts = [];
  if (contentEpoch !== null && contentEpoch !== undefined) {
    const ep = normalizeOptionalInt(contentEpoch);
    if (ep === null) {
      fail(CODES.PTR_MALFORMED, `contentEpoch must be a non-negative safe integer: ${String(contentEpoch)}`, { contentEpoch });
    }
    parts.push(`e=${ep}`);
  }
  if (contentHash !== null && contentHash !== undefined) {
    const h = normalizeOptionalHash(contentHash);
    if (!h) {
      fail(CODES.PTR_MALFORMED, `contentHash must be 8..64 hex characters: ${String(contentHash)}`, { contentHash });
    }
    parts.push(`h=${h}`);
  }
  return parts.length > 0 ? `${base}?${parts.join('&')}` : base;
}

/**
 * 构造符合 RFC v4.3 §1.3 契约的服务端不可变门牌解析记录：
 * `{ ptr, sourceId, contentEpoch, namespace, sessionId, seqStart, seqEnd, byteStart, byteEnd, aclScope, contentHash }`
 */
export function createPtrResolutionRecord(spec = {}) {
  const parsed = parseBoundPtr(spec);
  const rawPtr = typeof spec === 'string'
    ? (parsed?.ptr ?? spec.trim())
    : String(spec.ptr ?? parsed?.ptr ?? '').trim();
  const contentHash = normalizeOptionalHash(spec?.contentHash)
    ?? (spec?.content !== undefined ? computePtrContentHash(spec.content) : null)
    ?? (parsed?.contentHash ?? null);
  const contentEpoch = normalizeEpochValue(
    spec?.contentEpoch ?? parsed?.contentEpoch,
    1,
  );
  const seqStart = normalizeOptionalInt(spec?.seqStart ?? spec?.seq ?? spec?.page) ?? parsed?.seqStart ?? null;
  const seqEnd = normalizeOptionalInt(spec?.seqEnd ?? spec?.seq ?? spec?.page) ?? parsed?.seqEnd ?? seqStart;
  const byteStart = normalizeOptionalInt(spec?.byteStart);
  const byteEnd = normalizeOptionalInt(spec?.byteEnd);
  const sourceId = spec?.sourceId ?? spec?.echoSourceId ?? parsed?.sourceId ?? null;
  const aclScope = spec?.aclScope != null && String(spec.aclScope).trim() !== ''
    ? String(spec.aclScope).trim()
    : 'default';

  return Object.freeze({
    ptr: rawPtr || null,
    sourceId: sourceId != null && String(sourceId).trim() !== '' ? String(sourceId).trim().toLowerCase() : null,
    contentEpoch,
    namespace: spec?.namespace ?? parsed?.namespace ?? null,
    sessionId: spec?.sessionId ?? spec?.corpusId ?? parsed?.sessionId ?? null,
    seqStart,
    seqEnd,
    byteStart,
    byteEnd,
    aclScope,
    contentHash,
  });
}

/**
 * 校验门牌记录的 `sourceId`、`namespace`、`aclScope`、`contentEpoch`、区间（seq/byte）
 * 与（重新计算的）`contentHash` 是否与服务端原始绑定 `expected` 完全一致（P0-07）。
 * 绝不把 `v4log:` 与 `log:` 混为一谈；若 `record` 自带 `content`，强制重算哈希并拒绝任何篡改。
 */
export function verifyPtrEpochBinding(record, expected = {}, opts = {}) {
  if (!record || typeof record !== 'object') {
    return { ok: false, code: 'PTR_RECORD_INVALID', reason: 'missing_ptr_record' };
  }
  const parsedRawPtr = typeof record.ptr === 'string' ? parseBoundPtr(record.ptr) : null;
  const rawRecordEpoch = record.contentEpoch !== undefined && record.contentEpoch !== null && record.contentEpoch !== ''
    ? record.contentEpoch
    : (parsedRawPtr?.contentEpoch ?? null);
  const rec = createPtrResolutionRecord(record);
  if (!rec || !rec.ptr) {
    return { ok: false, code: 'PTR_RECORD_INVALID', reason: 'missing_ptr_record' };
  }

  // 1. Namespace exact check (`v4log` !== `log`)
  const expNamespace = expected.namespace != null && String(expected.namespace).trim() !== ''
    ? String(expected.namespace).trim().toLowerCase()
    : (typeof expected.ptr === 'string' ? parseBoundPtr(expected.ptr)?.namespace ?? null : null);
  const actualNamespace = rec.namespace != null && String(rec.namespace).trim() !== ''
    ? String(rec.namespace).trim().toLowerCase()
    : (parsedRawPtr?.namespace ?? null);
  if (expNamespace !== null) {
    if (!actualNamespace || actualNamespace !== expNamespace) {
      return {
        ok: false,
        code: 'NAMESPACE_MISMATCH',
        reason: 'namespace_mismatch',
        expectedNamespace: expNamespace,
        actualNamespace,
      };
    }
  }

  // 2. SourceId exact check
  if (expected.sourceId !== undefined && expected.sourceId !== null && String(expected.sourceId).trim() !== '') {
    const expSrc = String(expected.sourceId).trim().toLowerCase();
    if (!rec.sourceId || rec.sourceId !== expSrc) {
      return {
        ok: false,
        code: 'SOURCE_SCOPE_MISMATCH',
        reason: 'source_scope_mismatch',
        expectedSourceId: expSrc,
        actualSourceId: rec.sourceId,
      };
    }
  }

  // 3. ACL scope exact check
  if (expected.aclScope !== undefined && expected.aclScope !== null && String(expected.aclScope).trim() !== '') {
    const expAcl = String(expected.aclScope).trim();
    if (!rec.aclScope || rec.aclScope !== expAcl) {
      return {
        ok: false,
        code: 'ACL_SCOPE_MISMATCH',
        reason: 'acl_scope_mismatch',
        expectedAclScope: expAcl,
        actualAclScope: rec.aclScope,
      };
    }
  }

  // 4. Content epoch check (rejects tampered or out-of-range epochs)
  if (expected.contentEpoch !== undefined && expected.contentEpoch !== null && expected.contentEpoch !== '') {
    const expEpoch = normalizeEpochValue(expected.contentEpoch, null);
    if (expEpoch !== null) {
      if (rawRecordEpoch !== null) {
        const normalizedRawEpoch = normalizeEpochValue(rawRecordEpoch, null);
        if (normalizedRawEpoch === null || normalizedRawEpoch !== expEpoch) {
          return {
            ok: false,
            code: 'CONTENT_EPOCH_MISMATCH',
            reason: 'content_epoch_mismatch',
            expectedEpoch: expEpoch,
            actualEpoch: normalizedRawEpoch ?? rawRecordEpoch,
          };
        }
      } else if (opts.requireExplicitEpoch === true || rec.contentEpoch !== expEpoch) {
        return {
          ok: false,
          code: 'CONTENT_EPOCH_MISMATCH',
          reason: 'content_epoch_mismatch',
          expectedEpoch: expEpoch,
          actualEpoch: rawRecordEpoch,
        };
      }
    }
  }

  // 5. Interval checks (seqStart / seqEnd / byteStart / byteEnd)
  for (const field of ['seqStart', 'seqEnd', 'byteStart', 'byteEnd']) {
    const expVal = normalizeOptionalInt(expected[field]);
    if (expVal !== null) {
      const actVal = normalizeOptionalInt(rec[field]);
      if (actVal === null || actVal !== expVal) {
        return {
          ok: false,
          code: 'RANGE_MISMATCH',
          reason: 'range_mismatch',
          field,
          expectedValue: expVal,
          actualValue: actVal,
        };
      }
    }
  }

  // 6. Content hash check with mandatory recomputation whenever payload text/content is supplied
  const recomputedFromRecord = record.content !== undefined && record.content !== null
    ? computePtrContentHash(record.content)
    : null;
  const declaredRecordHash = record.contentHash !== undefined && record.contentHash !== null && record.contentHash !== ''
    ? normalizeOptionalHash(record.contentHash)
    : null;
  // Reject malformed or self-contradictory declared contentHash on incoming record
  if (record.contentHash !== undefined && record.contentHash !== null && record.contentHash !== '' && !declaredRecordHash) {
    return {
      ok: false,
      code: 'CONTENT_HASH_MISMATCH',
      reason: 'invalid_declared_content_hash',
      expectedHash: normalizeOptionalHash(expected.contentHash),
      actualHash: String(record.contentHash),
    };
  }
  if (recomputedFromRecord !== null && declaredRecordHash !== null && declaredRecordHash !== recomputedFromRecord) {
    return {
      ok: false,
      code: 'CONTENT_HASH_MISMATCH',
      reason: 'tampered_content_hash',
      expectedHash: recomputedFromRecord,
      actualHash: declaredRecordHash,
    };
  }

  const expHash = normalizeOptionalHash(expected.contentHash)
    ?? (expected.content !== undefined && expected.content !== null ? computePtrContentHash(expected.content) : null);
  const actualHash = recomputedFromRecord ?? declaredRecordHash ?? rec.contentHash;
  if (expHash !== null) {
    if (!actualHash || actualHash !== expHash) {
      return {
        ok: false,
        code: 'CONTENT_HASH_MISMATCH',
        reason: 'content_hash_mismatch',
        expectedHash: expHash,
        actualHash,
      };
    }
  }

  return { ok: true, code: null, record: rec };
}

export default {
  CORPUS_NAMESPACE,
  MAX_CORPUS_PAGE,
  isValidCorpusId,
  assertValidCorpusId,
  resolveSafeCorpusPath,
  assertRealpathWithinRoot,
  formatCorpusPage,
  formatCorpusPtr,
  makeCorpusPagePtr,
  makeBoundCorpusPagePtr,
  makeCorpusResultPtr,
  makeCorpusPtr,
  tryParseCorpusPtr,
  parseCorpusPtr,
  parseBoundPtr,
  computePtrContentHash,
  createPtrResolutionRecord,
  verifyPtrEpochBinding,
  isCorpusPtr,
  isCorpusPagePtr,
  isCorpusResultPtr,
};
