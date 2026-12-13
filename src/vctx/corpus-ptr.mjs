// src/vctx/corpus-ptr.mjs —— VCTX-100M 语料门牌（corpus:）编解码与防穿越校验。
//
// 门牌形状：
//   corpus:<corpusId>#p=00001          → 只读 L0 逻辑页（2 KiB/页，1-based，5 位零填充规范形态）
//   corpus:<corpusId>#result=<hash>    → 三级输出契约 Tier 2 落盘结果（8..64 位小写 hex）
//
// 独立模块设计：供合流阶段由 src/db/ptr.mjs 1 行重导出，错误码严格复用 CODES.PTR_MALFORMED。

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
  makeCorpusResultPtr,
  makeCorpusPtr,
  tryParseCorpusPtr,
  parseCorpusPtr,
  isCorpusPtr,
  isCorpusPagePtr,
  isCorpusResultPtr,
};
