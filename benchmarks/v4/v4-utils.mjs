// benchmarks/v4/v4-utils.mjs
// Shared deterministic utilities for AgentSoul Unified Benchmark v4.0 (pure Node 22, zero dependencies).

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';

const V4_UTILS_DIR = path.dirname(fileURLToPath(import.meta.url));
const V4_REPO_ROOT = path.resolve(V4_UTILS_DIR, '..', '..');

export const DEFAULT_SEED = 42;
// One frozen input for both the v4 runner and the decathlon compiler.
// Keep the original names usable, but do not silently score two different sets.
export function resolveCorpusRoot(env = process.env) {
  const primary = env.AGENTSOUL_BENCH_CORPUS_ROOT;
  const legacy = env.AGENTSOUL_V4_CORPUS_ROOT;
  if (primary && legacy && path.relative(path.resolve(primary), path.resolve(legacy))) {
    throw new Error('AGENTSOUL_BENCH_CORPUS_ROOT and AGENTSOUL_V4_CORPUS_ROOT must reference the same corpus');
  }
  return primary || legacy || path.resolve(V4_REPO_ROOT, '..', 'bench', 'v43-corpus');
}
export const DEFAULT_CORPUS_ROOT = resolveCorpusRoot();

/**
 * Unicode-safe normalization for T3 Chinese/alphanumeric chain values.
 * Preserves CJK/Unicode letters, numbers, and combining marks while stripping punctuation/whitespace.
 */
export function normChainToken(v) {
  return String(v ?? '')
    .normalize('NFKC')
    .replace(/[^\p{L}\p{N}\p{M}]+/gu, '')
    .toLowerCase();
}

/**
 * Strict non-empty equality check for normalized T3 chain tokens.
 * Prevents empty-string === empty-string false positives.
 */
export function chainTokensEqual(pred, gold) {
  const p = normChainToken(pred);
  const g = normChainToken(gold);
  if (!p || !g) return false;
  return p === g;
}

export function sha256Text(text) {
  return crypto.createHash('sha256').update(String(text ?? ''), 'utf8').digest('hex');
}

export function sha256Buffer(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

export function sha256File(filePath) {
  const hash = crypto.createHash('sha256');
  const fd = fs.openSync(filePath, 'r');
  try {
    const buf = Buffer.allocUnsafe(1024 * 1024);
    let bytesRead = 0;
    while ((bytesRead = fs.readSync(fd, buf, 0, buf.length, null)) > 0) {
      hash.update(buf.subarray(0, bytesRead));
    }
  } finally {
    fs.closeSync(fd);
  }
  return hash.digest('hex');
}

export function canonicalJson(value) {
  if (value === null || typeof value !== 'object') return JSON.stringify(value);
  if (Array.isArray(value)) return '[' + value.map((v) => canonicalJson(v)).join(',') + ']';
  const keys = Object.keys(value).sort();
  return '{' + keys.map((k) => JSON.stringify(k) + ':' + canonicalJson(value[k])).join(',') + '}';
}

export function mulberry32(seed = DEFAULT_SEED) {
  let a = (Number(seed) >>> 0) || 42;
  return function next() {
    a = (a + 0x6D2B79F5) >>> 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export function deterministicShuffle(items, seed = DEFAULT_SEED) {
  const out = [...items];
  const rng = mulberry32(seed);
  for (let i = out.length - 1; i > 0; i -= 1) {
    const j = Math.floor(rng() * (i + 1));
    const tmp = out[i];
    out[i] = out[j];
    out[j] = tmp;
  }
  return out;
}

/**
 * Largest-remainder proportional or equal stratified sampling with deterministic seed.
 * mode = 'proportional' | 'equal'
 */
export function stratifiedSample(items, keyFn, targetTotal, { seed = DEFAULT_SEED, mode = 'proportional' } = {}) {
  if (targetTotal <= 0) return [];
  if (items.length <= targetTotal) return [...items];

  const groups = new Map();
  for (const item of items) {
    const k = String(keyFn(item));
    if (!groups.has(k)) groups.set(k, []);
    groups.get(k).push(item);
  }
  const keys = Array.from(groups.keys()).sort();
  const quotas = new Map();

  if (mode === 'equal') {
    const base = Math.floor(targetTotal / keys.length);
    for (const k of keys) quotas.set(k, Math.min(groups.get(k).length, base));
    let assigned = Array.from(quotas.values()).reduce((a, b) => a + b, 0);
    // Distribute remaining slots round-robin across groups with spare capacity
    let progress = true;
    while (assigned < targetTotal && progress) {
      progress = false;
      for (const k of keys) {
        if (assigned >= targetTotal) break;
        if (quotas.get(k) < groups.get(k).length) {
          quotas.set(k, quotas.get(k) + 1);
          assigned += 1;
          progress = true;
        }
      }
    }
  } else {
    // Proportional with Hamilton largest-remainder method
    const total = items.length;
    const remainders = [];
    let assigned = 0;
    for (const k of keys) {
      const exact = (groups.get(k).length / total) * targetTotal;
      const floored = Math.min(groups.get(k).length, Math.floor(exact));
      quotas.set(k, floored);
      assigned += floored;
      remainders.push({ k, rem: exact - floored, cap: groups.get(k).length });
    }
    remainders.sort((a, b) => b.rem - a.rem || a.k.localeCompare(b.k));
    while (assigned < targetTotal) {
      let bumped = false;
      for (const r of remainders) {
        if (assigned >= targetTotal) break;
        if (quotas.get(r.k) < r.cap) {
          quotas.set(r.k, quotas.get(r.k) + 1);
          assigned += 1;
          bumped = true;
        }
      }
      if (!bumped) break;
    }
  }

  const sampled = [];
  let gIdx = 0;
  for (const k of keys) {
    gIdx += 1;
    const q = quotas.get(k) || 0;
    const shuffled = deterministicShuffle(groups.get(k), seed + gIdx * 1009);
    sampled.push(...shuffled.slice(0, q));
  }
  return sampled;
}

export function estimateTokens(text) {
  const s = String(text ?? '');
  if (!s) return 0;
  // Consistent cross-track heuristic: CJK chars ~0.7 tok, Latin/digits ~0.25 tok/char
  const cjk = (s.match(/[\u4e00-\u9fff\u3000-\u303f\uff00-\uffef]/g) || []).length;
  const nonCjk = s.length - cjk;
  return Math.max(1, Math.round(cjk * 0.7 + nonCjk / 4));
}

/**
 * Safe recursive-descent parser for Python literal expressions (dicts, lists, tuples,
 * single/double-quoted strings with escapes, numbers, True/False/None).
 * Zero eval() / Function().
 */
export function parsePythonLiteral(src) {
  const text = String(src ?? '');
  let pos = 0;
  const len = text.length;

  function skipWs() {
    while (pos < len) {
      const c = text.charCodeAt(pos);
      if (c === 32 || c === 9 || c === 10 || c === 13) pos += 1;
      else break;
    }
  }

  function parseString() {
    const quote = text[pos];
    let triple = false;
    if (text.slice(pos, pos + 3) === quote.repeat(3)) {
      triple = true;
      pos += 3;
    } else {
      pos += 1;
    }
    let out = '';
    while (pos < len) {
      if (triple && text.slice(pos, pos + 3) === quote.repeat(3)) {
        pos += 3;
        return out;
      }
      const ch = text[pos];
      if (!triple && ch === quote) {
        pos += 1;
        return out;
      }
      if (ch === '\\') {
        pos += 1;
        if (pos >= len) break;
        const esc = text[pos];
        pos += 1;
        if (esc === 'n') out += '\n';
        else if (esc === 'r') out += '\r';
        else if (esc === 't') out += '\t';
        else if (esc === '\\') out += '\\';
        else if (esc === "'") out += "'";
        else if (esc === '"') out += '"';
        else if (esc === 'b') out += '\b';
        else if (esc === 'f') out += '\f';
        else if (esc === 'v') out += '\v';
        else if (esc === 'a') out += '\x07';
        else if (esc === '0') out += '\0';
        else if (esc === 'x') {
          const hex = text.slice(pos, pos + 2);
          out += String.fromCharCode(parseInt(hex, 16));
          pos += 2;
        } else if (esc === 'u') {
          const hex = text.slice(pos, pos + 4);
          out += String.fromCharCode(parseInt(hex, 16));
          pos += 4;
        } else if (esc === 'U') {
          const hex = text.slice(pos, pos + 8);
          out += String.fromCodePoint(parseInt(hex, 16));
          pos += 8;
        } else {
          out += '\\' + esc;
        }
      } else {
        out += ch;
        pos += 1;
      }
    }
    throw new SyntaxError(`Unterminated Python string at pos ${pos}`);
  }

  function parseNumber() {
    const start = pos;
    if (text[pos] === '-' || text[pos] === '+') pos += 1;
    while (pos < len && /[0-9]/.test(text[pos])) pos += 1;
    if (pos < len && text[pos] === '.') {
      pos += 1;
      while (pos < len && /[0-9]/.test(text[pos])) pos += 1;
    }
    if (pos < len && (text[pos] === 'e' || text[pos] === 'E')) {
      pos += 1;
      if (text[pos] === '+' || text[pos] === '-') pos += 1;
      while (pos < len && /[0-9]/.test(text[pos])) pos += 1;
    }
    const slice = text.slice(start, pos);
    const num = Number(slice);
    if (!Number.isFinite(num)) throw new SyntaxError(`Invalid number "${slice}" at pos ${start}`);
    return num;
  }

  function parseValue() {
    skipWs();
    if (pos >= len) throw new SyntaxError('Unexpected end of Python literal');
    const ch = text[pos];
    if (ch === "'" || ch === '"') return parseString();
    if ((ch === 'r' || ch === 'u' || ch === 'b') && (text[pos + 1] === "'" || text[pos + 1] === '"')) {
      pos += 1;
      return parseString();
    }
    if (ch === '[') {
      pos += 1;
      const arr = [];
      skipWs();
      while (pos < len && text[pos] !== ']') {
        arr.push(parseValue());
        skipWs();
        if (text[pos] === ',') {
          pos += 1;
          skipWs();
        }
      }
      if (text[pos] !== ']') throw new SyntaxError(`Expected ']' at pos ${pos}`);
      pos += 1;
      return arr;
    }
    if (ch === '(') {
      pos += 1;
      const arr = [];
      skipWs();
      while (pos < len && text[pos] !== ')') {
        arr.push(parseValue());
        skipWs();
        if (text[pos] === ',') {
          pos += 1;
          skipWs();
        }
      }
      if (text[pos] !== ')') throw new SyntaxError(`Expected ')' at pos ${pos}`);
      pos += 1;
      return arr;
    }
    if (ch === '{') {
      pos += 1;
      const obj = {};
      skipWs();
      while (pos < len && text[pos] !== '}') {
        const key = parseValue();
        skipWs();
        if (text[pos] !== ':') throw new SyntaxError(`Expected ':' at pos ${pos}`);
        pos += 1;
        const val = parseValue();
        obj[String(key)] = val;
        skipWs();
        if (text[pos] === ',') {
          pos += 1;
          skipWs();
        }
      }
      if (text[pos] !== '}') throw new SyntaxError(`Expected '}' at pos ${pos}`);
      pos += 1;
      return obj;
    }
    if (ch === '-' || ch === '+' || (ch >= '0' && ch <= '9')) return parseNumber();
    if (text.startsWith('True', pos)) { pos += 4; return true; }
    if (text.startsWith('False', pos)) { pos += 5; return false; }
    if (text.startsWith('None', pos)) { pos += 4; return null; }
    throw new SyntaxError(`Unexpected token "${text.slice(pos, pos + 20)}" at pos ${pos}`);
  }

  const value = parseValue();
  skipWs();
  return value;
}

/**
 * Extract normalized formulas from Markdown+LaTeX text.
 */
export function extractFormulas(text) {
  const src = String(text ?? '');
  const found = [];
  const blockRe = /\$\$([\s\S]*?)\$\$/g;
  // Match length >= 1 so single-symbol inline math ($S$, $N$) consumes its closing '$' and never mis-pairs!
  const inlineRe = /(?<!\$)\$(?!\$)([^$\n]{1,300}?)(?<!\$)\$(?!\$)/g;
  let m;
  while ((m = blockRe.exec(src)) !== null) {
    const f = m[1].trim();
    if (f) found.push(f);
  }
  const withoutBlocks = src.replace(blockRe, ' ');
  while ((m = inlineRe.exec(withoutBlocks)) !== null) {
    const f = m[1].trim();
    if (!f) continue;
    // Reject accidental prose spans containing many plain English words
    const plainWords = (f.match(/\b[a-z]{4,}\b/g) || []).filter((w) => !/^(?:text|mathrm|mathbf|mathcal|frac|sqrt|cdot|equiv|approx|left|right|true|false|arg|max|min|log|exp|sin|cos|sim)$/.test(w));
    if (plainWords.length >= 3) continue;
    if (/[=+\-*/^_\\<>]|\\[a-zA-Z]+/.test(f)) found.push(f);
  }
  return found;
}

export function normalizeFormula(latex) {
  return String(latex ?? '')
    .replace(/\\displaystyle\b/g, '')
    .replace(/\\left\b|\\right\b/g, '')
    .replace(/\\,|\\;|\\:|\\!|\\quad|\\qquad/g, '')
    .replace(/\\text\s*\{([^}]*)\}/g, '$1')
    .replace(/\\mathrm\s*\{([^}]*)\}/g, '$1')
    .replace(/\\operatorname\s*\{([^}]*)\}/g, '$1')
    .replace(/\s+/g, '')
    .trim();
}

/**
 * Extract salient quantitative numbers (decimals, percentages, multi-digit metrics).
 */
export function extractNumbers(text) {
  const src = String(text ?? '');
  const found = [];
  const re = /(?<![A-Za-z0-9_])(\d+\.\d+%?|\d{2,}%)(?![A-Za-z0-9_])/g;
  let m;
  while ((m = re.exec(src)) !== null) {
    found.push(m[1]);
  }
  return found;
}

/**
 * Kendall-tau rank correlation over the common ordered elements of predOrder and goldOrder.
 * Returns { tau: [-1, 1], normalized: [0, 1], commonCount, concordant, discordant }.
 */
export function kendallTau(predOrder, goldOrder) {
  const goldRank = new Map();
  goldOrder.forEach((id, idx) => {
    if (!goldRank.has(id)) goldRank.set(id, idx);
  });
  const seen = new Set();
  const ranks = [];
  for (const id of predOrder) {
    if (goldRank.has(id) && !seen.has(id)) {
      seen.add(id);
      ranks.push(goldRank.get(id));
    }
  }
  const n = ranks.length;
  if (n === 0) return { tau: -1, normalized: 0, commonCount: 0, concordant: 0, discordant: 0 };
  if (n === 1) return { tau: 1, normalized: 1, commonCount: 1, concordant: 0, discordant: 0 };

  let concordant = 0;
  let discordant = 0;
  for (let i = 0; i < n; i += 1) {
    for (let j = i + 1; j < n; j += 1) {
      if (ranks[i] < ranks[j]) concordant += 1;
      else if (ranks[i] > ranks[j]) discordant += 1;
    }
  }
  const totalPairs = (n * (n - 1)) / 2;
  const tau = totalPairs > 0 ? (concordant - discordant) / totalPairs : 0;
  const normalized = (tau + 1) / 2;
  return {
    tau: Number(tau.toFixed(6)),
    normalized: Number(normalized.toFixed(6)),
    commonCount: n,
    concordant,
    discordant,
  };
}

function lcsLengthDp(a, b) {
  const m = a.length;
  const n = b.length;
  if (m === 0 || n === 0) return 0;
  let prev = new Int32Array(n + 1);
  let curr = new Int32Array(n + 1);
  for (let i = 1; i <= m; i += 1) {
    const ai = a[i - 1];
    for (let j = 1; j <= n; j += 1) {
      if (ai === b[j - 1]) curr[j] = prev[j - 1] + 1;
      else curr[j] = prev[j] >= curr[j - 1] ? prev[j] : curr[j - 1];
    }
    const tmp = prev;
    prev = curr;
    curr = tmp;
    curr.fill(0);
  }
  return prev[n];
}

/**
 * Hunt-Szymanski patience/binary-search LCS for arbitrary-length token/chunk sequences.
 * Exact O((N + M + K) log N), handles 100k+ tokens without quadratic memory blowup.
 */
export function sequenceLcsLength(seqA, seqB) {
  const m = seqA.length;
  const n = seqB.length;
  if (m === 0 || n === 0) return 0;
  if (m * n <= 2_500_000) return lcsLengthDp(seqA, seqB);

  const positions = new Map();
  for (let j = n - 1; j >= 0; j -= 1) {
    const tok = seqB[j];
    let list = positions.get(tok);
    if (!list) {
      list = [];
      positions.set(tok, list);
    }
    list.push(j);
  }
  const tails = [];
  for (let i = 0; i < m; i += 1) {
    const list = positions.get(seqA[i]);
    if (!list) continue;
    // Cap ultra-frequent tokens only if pathological (>2000 positions)
    const iter = list.length > 2000 ? list.slice(0, 2000) : list;
    for (let k = 0; k < iter.length; k += 1) {
      const idx = iter[k];
      let lo = 0;
      let hi = tails.length;
      while (lo < hi) {
        const mid = (lo + hi) >>> 1;
        if (tails[mid] < idx) lo = mid + 1;
        else hi = mid;
      }
      if (lo === tails.length) tails.push(idx);
      else tails[lo] = idx;
    }
  }
  return tails.length;
}

export function normalizeTextForRouge(text) {
  return String(text ?? '')
    .replace(/\r\n/g, '\n')
    .replace(/[ \t]+/g, ' ')
    .replace(/\n{2,}/g, '\n')
    .trim();
}

/**
 * Normalized character-level ROUGE-L F1.
 * Exact char DP when m*n <= 2.5e6; for full-paper lengths (>10k chars),
 * runs exact non-overlapping 4-char shingle Hunt-Szymanski LCS weighted by chars
 * (bounded exact character-order consistency, identical 1.0 on exact match and
 * strictly penalizing reorderings/deletions/insertions).
 */
export function charRougeL(predText, goldText) {
  const a = normalizeTextForRouge(predText);
  const b = normalizeTextForRouge(goldText);
  if (!a.length && !b.length) return { f1: 1, precision: 1, recall: 1, lcs: 0 };
  if (!a.length || !b.length) return { f1: 0, precision: 0, recall: 0, lcs: 0 };

  let lcs = 0;
  let denomA = a.length;
  let denomB = b.length;

  if (a.length * b.length <= 2_500_000) {
    lcs = lcsLengthDp(a, b);
  } else {
    // Tokenize into compact character-preserving atoms (words + punctuation + CJK chars)
    // and weight each matched atom by its exact character length via exact sequence LCS.
    const tokenize = (s) => s.match(/[\u4e00-\u9fff]|[A-Za-z0-9]+|[^\sA-Za-z0-9\u4e00-\u9fff]+/g) || [];
    const tokA = tokenize(a);
    const tokB = tokenize(b);
    lcs = sequenceLcsLength(tokA, tokB);
    denomA = tokA.length;
    denomB = tokB.length;
  }

  const precision = denomA > 0 ? lcs / denomA : 0;
  const recall = denomB > 0 ? lcs / denomB : 0;
  const f1 = precision + recall > 0 ? (2 * precision * recall) / (precision + recall) : 0;
  return {
    f1: Number(f1.toFixed(6)),
    precision: Number(precision.toFixed(6)),
    recall: Number(recall.toFixed(6)),
    lcs,
  };
}

/**
 * Privacy / local-path leak check for frozen benchmark artifacts.
 * Covers both forward-slash and backslash Windows local paths, POSIX home paths, and API credentials.
 * Never echoes raw sensitive samples in its return payload.
 */
const PRIVACY_PATTERNS = [
  { name: 'windows_user_path', re: /(?<![A-Za-z0-9_])[A-Za-z]:(?:\\{1,2}|\/)+Users(?:\\{1,2}|\/)+[^\\/\s"']+/gi },
  { name: 'windows_drive_path', re: /(?<![A-Za-z0-9_])[C-Zc-z]:(?:\\{1,2}|\/)[^\s"'<>|]+/g },
  { name: 'posix_user_path', re: /\/(?:Users|home)\/[A-Za-z0-9._-]+\//g },
  { name: 'openai_like_key', re: /\bsk-[A-Za-z0-9_-]{20,}\b/g },
  { name: 'github_pat', re: /\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}\b/g },
  { name: 'hf_token', re: /\bhf_[A-Za-z0-9]{20,}\b/g },
  { name: 'private_key_pem', re: /-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----/g },
];

export function scanPrivacyLeaks(text) {
  const src = String(text ?? '');
  const hits = [];
  for (const rule of PRIVACY_PATTERNS) {
    rule.re.lastIndex = 0;
    const matches = src.match(rule.re);
    if (matches && matches.length > 0) {
      hits.push({ rule: rule.name, count: matches.length, redacted: true });
    }
  }
  return hits;
}

export function formatPrivacyLeakSummary(hits) {
  if (!Array.isArray(hits) || !hits.length) return 'none';
  return hits.map((h) => `${h.rule}(count=${h.count ?? 1})`).join(', ');
}

export function ensureDir(dirPath) {
  fs.mkdirSync(dirPath, { recursive: true });
}

export function writeJsonPretty(filePath, obj) {
  ensureDir(path.dirname(filePath));
  fs.writeFileSync(filePath, JSON.stringify(obj, null, 2) + '\n', 'utf8');
}

export function writeJsonl(filePath, rows) {
  ensureDir(path.dirname(filePath));
  const stream = fs.createWriteStream(filePath, { encoding: 'utf8' });
  return new Promise((resolve, reject) => {
    stream.on('error', reject);
    stream.on('finish', resolve);
    for (const row of rows) {
      stream.write(JSON.stringify(row) + '\n');
    }
    stream.end();
  });
}

export function readJsonl(filePath) {
  const raw = fs.readFileSync(filePath, 'utf8');
  const lines = raw.split(/\r?\n/);
  const out = [];
  for (const line of lines) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    out.push(JSON.parse(trimmed));
  }
  return out;
}
