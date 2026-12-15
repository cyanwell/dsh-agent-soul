// src/memory/echo-conditions.mjs —— ECHO v3.1 条件级负路由引擎（notApplicableWhen / applicableWhen）
// ============================================================================
// 吸收灵枢（dsh-memory）灵感 ①：
//   一条记忆/规则写得再准，如果落在了「不适用场景」里，硬推出来只会把 AI 带偏。
//   本模块通过独立旁路表 mo_ledger_conditions 与正文内联条件抽取，在检索阶段自动做条件级负路由，
//   100% 遵守 mo_ledger 的 MO_APPEND_ONLY 触发器契约（零 UPDATE / 零 DELETE 原账本）。

const MAX_CONDITIONS_PER_FIELD = 32;

function nowIso() {
  return new Date().toISOString();
}

function unwrapDb(dbOrStore) {
  if (!dbOrStore) throw new TypeError('dbOrStore is required');
  if (typeof dbOrStore.prepare === 'function') return dbOrStore;
  if (dbOrStore.db && typeof dbOrStore.db.prepare === 'function') return dbOrStore.db;
  throw new TypeError('expected SQLite database handle or MetaStore instance');
}

function tableExists(db, tableName) {
  if (!db) return false;
  try {
    const row = db
      .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?")
      .get(tableName);
    return Boolean(row && row.name === tableName);
  } catch {
    return false;
  }
}

export function hasConditionsTable(dbOrStore) {
  return tableExists(unwrapDb(dbOrStore), 'mo_ledger_conditions');
}

export function ensureConditionsTable(dbOrStore) {
  const db = unwrapDb(dbOrStore);
  db.exec([
    'CREATE TABLE IF NOT EXISTS mo_ledger_conditions (',
    '  id INTEGER PRIMARY KEY AUTOINCREMENT,',
    '  mo_id INTEGER NOT NULL UNIQUE,',
    "  not_applicable_when TEXT NOT NULL DEFAULT '[]',",
    "  applicable_when TEXT NOT NULL DEFAULT '[]',",
    "  note TEXT DEFAULT '',",
    '  created_at TEXT NOT NULL,',
    '  updated_at TEXT NOT NULL',
    ');',
    'CREATE INDEX IF NOT EXISTS idx_mo_conditions_mo_id ON mo_ledger_conditions(mo_id);',
  ].join('\n'));
}

function normalizeConditionList(input) {
  if (input === null || input === undefined) return [];
  let rawList = [];
  if (Array.isArray(input)) {
    rawList = input;
  } else if (typeof input === 'string') {
    const trimmed = input.trim();
    if (!trimmed) return [];
    if (trimmed.startsWith('[')) {
      try {
        const parsed = JSON.parse(trimmed);
        if (Array.isArray(parsed)) rawList = parsed;
        else rawList = [trimmed];
      } catch {
        rawList = trimmed.split(/[、，,;；|/\n]+/);
      }
    } else {
      rawList = trimmed.split(/[、，,;；|/\n]+/);
    }
  } else {
    rawList = [String(input)];
  }

  const out = [];
  const seen = new Set();
  for (const item of rawList) {
    const clean = String(item == null ? '' : item)
      .replace(/^[\s\-*•·]+/, '')
      .replace(/[\s。；;，,]+$/, '')
      .trim();
    if (!clean || clean.length < 2) continue;
    const key = clean.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(clean.slice(0, 120));
    if (out.length >= MAX_CONDITIONS_PER_FIELD) break;
  }
  return out;
}

function parseJsonConditionArray(raw) {
  if (!raw) return [];
  if (Array.isArray(raw)) return normalizeConditionList(raw);
  try {
    const parsed = JSON.parse(String(raw));
    return Array.isArray(parsed) ? normalizeConditionList(parsed) : [];
  } catch {
    return [];
  }
}

/**
 * 写入或更新某条《墨》的条件级负路由规则（仅写旁路表 mo_ledger_conditions，零触碰 mo_ledger）。
 */
export function setLedgerCondition(
  dbOrStore,
  { moId, notApplicableWhen = [], applicableWhen = [], note = '' } = {},
) {
  const db = unwrapDb(dbOrStore);
  const idNum = Number(moId);
  if (!Number.isSafeInteger(idNum) || idNum < 1) {
    throw Object.assign(new TypeError('moId must be a positive integer'), { code: 'INVALID_INPUT' });
  }

  const notApp = normalizeConditionList(notApplicableWhen);
  const app = normalizeConditionList(applicableWhen);
  const cleanNote = note == null ? '' : String(note).trim().slice(0, 300);

  ensureConditionsTable(db);
  const ts = nowIso();
  const existing = db.prepare('SELECT id, created_at FROM mo_ledger_conditions WHERE mo_id = ?').get(idNum);

  db.prepare([
    'INSERT INTO mo_ledger_conditions (mo_id, not_applicable_when, applicable_when, note, created_at, updated_at)',
    'VALUES (?, ?, ?, ?, ?, ?)',
    'ON CONFLICT(mo_id) DO UPDATE SET',
    '  not_applicable_when = excluded.not_applicable_when,',
    '  applicable_when = excluded.applicable_when,',
    '  note = excluded.note,',
    '  updated_at = excluded.updated_at',
  ].join(' ')).run(
    idNum,
    JSON.stringify(notApp),
    JSON.stringify(app),
    cleanNote,
    existing ? String(existing.created_at) : ts,
    ts,
  );

  const saved = db.prepare('SELECT * FROM mo_ledger_conditions WHERE mo_id = ?').get(idNum);
  return {
    ok: true,
    condition: {
      id: Number(saved.id),
      moId: idNum,
      ptr: '墨:' + idNum,
      notApplicableWhen: parseJsonConditionArray(saved.not_applicable_when),
      applicableWhen: parseJsonConditionArray(saved.applicable_when),
      note: String(saved.note || ''),
      createdAt: String(saved.created_at),
      updatedAt: String(saved.updated_at),
    },
  };
}

/**
 * 只读列出所有已登记的条件级负路由规则（无表时优雅返回空数组）。
 */
export function listLedgerConditions(dbOrStore) {
  if (!dbOrStore) return [];
  const db = unwrapDb(dbOrStore);
  if (!tableExists(db, 'mo_ledger_conditions')) return [];
  try {
    const hasMo = tableExists(db, 'mo_ledger');
    const sql = hasMo
      ? 'SELECT c.id, c.mo_id, c.not_applicable_when, c.applicable_when, c.note, c.created_at, c.updated_at, m.text AS mo_text, m.type AS mo_type FROM mo_ledger_conditions c LEFT JOIN mo_ledger m ON m.row_id = c.mo_id ORDER BY c.updated_at DESC, c.id DESC'
      : 'SELECT id, mo_id, not_applicable_when, applicable_when, note, created_at, updated_at FROM mo_ledger_conditions ORDER BY updated_at DESC, id DESC';
    const rows = db.prepare(sql).all();
    return rows.map((r) => {
      const moText = r.mo_text ? String(r.mo_text).replace(/\s+/g, ' ').trim() : null;
      return {
        id: Number(r.id),
        moId: Number(r.mo_id),
        ptr: '墨:' + Number(r.mo_id),
        notApplicableWhen: parseJsonConditionArray(r.not_applicable_when),
        applicableWhen: parseJsonConditionArray(r.applicable_when),
        note: String(r.note || ''),
        createdAt: String(r.created_at),
        updatedAt: String(r.updated_at),
        ...(moText ? { moTextPreview: moText.length > 120 ? moText.slice(0, 120) + '…' : moText } : {}),
        ...(r.mo_type ? { moType: String(r.mo_type) } : {}),
      };
    });
  } catch {
    return [];
  }
}

/**
 * 毫秒级按 mo_id 加载条件映射 Map<number, { moId, notApplicableWhen, applicableWhen, note }>。
 * 只读库无表时优雅返回空 Map。
 */
export function getConditionsByMoId(dbOrStore) {
  const map = new Map();
  if (!dbOrStore) return map;
  const db = unwrapDb(dbOrStore);
  if (!tableExists(db, 'mo_ledger_conditions')) return map;
  try {
    const rows = db
      .prepare('SELECT mo_id, not_applicable_when, applicable_when, note FROM mo_ledger_conditions')
      .all();
    for (const r of rows) {
      const moId = Number(r.mo_id);
      if (!Number.isSafeInteger(moId) || moId < 1) continue;
      map.set(moId, {
        moId,
        notApplicableWhen: parseJsonConditionArray(r.not_applicable_when),
        applicableWhen: parseJsonConditionArray(r.applicable_when),
        note: String(r.note || ''),
      });
    }
  } catch { /* ignore */ }
  return map;
}

const INLINE_FAST_HINT_RE = /(?:适用|排除|除外|applicable)/i;
const INLINE_NOT_APPLICABLE_RE = /(?:不适用于|不适用条件|不适用场景|排除场景|排除条件|除外场景|not\s+applicable\s+(?:when|for|to))\s*[:：]\s*([^。\n；;]+)/gi;
const INLINE_APPLICABLE_RE = /(?:仅适用于|只适用于|适用条件|适用场景|only\s+applicable\s+(?:when|for|to))\s*[:：]\s*([^。\n；;]+)/gi;

function splitInlinePhraseList(rawChunk) {
  return String(rawChunk || '')
    .replace(/[)）\]】]+$/, '')
    .split(/(?:[、，,/|]+|\s+(?:或|以及|and|or)\s+|(?<=[\u4e00-\u9fff])(?:或|以及)(?=[\u4e00-\u9fff]))/i)
    .map((s) => s.trim())
    .filter((s) => s.length >= 2);
}

/**
 * 从《墨》或对话正文中自动提取内联条件声明：
 *   - 不适用于: ... / 不适用条件: ... / 排除场景: ...
 *   - 仅适用于: ... / 只适用于: ...
 */
export function extractInlineNegativeConditions(text) {
  const src = String(text || '');
  if (!src || !INLINE_FAST_HINT_RE.test(src)) {
    return { notApplicableWhen: [], applicableWhen: [] };
  }

  const neg = [];
  const pos = [];

  INLINE_NOT_APPLICABLE_RE.lastIndex = 0;
  let m;
  while ((m = INLINE_NOT_APPLICABLE_RE.exec(src)) !== null) {
    neg.push(...splitInlinePhraseList(m[1]));
  }

  INLINE_APPLICABLE_RE.lastIndex = 0;
  while ((m = INLINE_APPLICABLE_RE.exec(src)) !== null) {
    pos.push(...splitInlinePhraseList(m[1]));
  }

  return {
    notApplicableWhen: normalizeConditionList(neg),
    applicableWhen: normalizeConditionList(pos),
  };
}

// 常见互斥环境/平台/模式组（用于 applicableWhen 白名单互斥负路由）
const MUTUAL_EXCLUSION_GROUPS = Object.freeze([
  Object.freeze([
    { label: 'windows', aliases: ['windows', 'win32', 'win10', 'win11', 'powershell'] },
    { label: 'macos', aliases: ['macos', 'darwin', 'osx', 'mac os'] },
    { label: 'linux', aliases: ['linux', 'ubuntu', 'debian', 'centos', 'alpine'] },
  ]),
  Object.freeze([
    { label: 'production', aliases: ['生产环境', '线上环境', '生产库', 'production', 'prod'] },
    { label: 'development', aliases: ['开发环境', '本地开发', '本地调试', 'development', 'dev'] },
    { label: 'test', aliases: ['测试环境', '单测', 'staging', 'sandbox', '沙箱'] },
  ]),
  Object.freeze([
    { label: 'desktop', aliases: ['桌面端', '客户端', 'desktop', 'tauri', 'electron'] },
    { label: 'mobile', aliases: ['移动端', '手机端', 'mobile', 'ios', 'android'] },
    { label: 'web', aliases: ['网页端', '浏览器端', 'web端', 'browser'] },
  ]),
  Object.freeze([
    { label: 'sqlite', aliases: ['sqlite', 'sqlite3'] },
    { label: 'postgres', aliases: ['postgres', 'postgresql', 'pg'] },
    { label: 'mysql', aliases: ['mysql', 'mariadb'] },
    { label: 'redis', aliases: ['redis'] },
  ]),
  Object.freeze([
    { label: 'readonly', aliases: ['只读模式', '只读部署', 'readonly', 'read-only'] },
    { label: 'readwrite', aliases: ['读写模式', '写入模式', 'readwrite', 'read-write'] },
  ]),
]);

const CONDITION_STOP_ZH_RE = /(?:环境下|场景下|模式下|情况下|平台下|版本下|时候|场景|环境|模式|平台|条件|阶段|仅限|只有|用于|使用|启用|开启|的|在|与|和|及)+/g;

function extractConditionTokens(phrase) {
  const s = String(phrase || '').trim();
  const tokens = [];
  const seen = new Set();
  for (const m of s.matchAll(/[A-Za-z0-9_.-]{2,}/g)) {
    const low = m[0].toLowerCase();
    if (!seen.has(low)) {
      seen.add(low);
      tokens.push(low);
    }
  }
  const zhOnly = s
    .replace(/[A-Za-z0-9_.-]+/g, ' ')
    .replace(/[^\p{L}\p{N}\s]+/gu, ' ')
    .replace(CONDITION_STOP_ZH_RE, ' ');
  for (const seg of zhOnly.split(/\s+/)) {
    const clean = seg.trim();
    if (clean.length >= 2 && !seen.has(clean)) {
      seen.add(clean);
      tokens.push(clean);
    }
  }
  return tokens;
}

function matchesConditionPhrase(haystackRaw, haystackLow, phrase) {
  const p = String(phrase || '').trim();
  if (!p) return false;
  const pLow = p.toLowerCase();
  if (haystackLow.includes(pLow)) return true;

  const tokens = extractConditionTokens(p);
  if (tokens.length === 0) return false;
  if (tokens.length === 1) {
    // 单核心词（长度 >= 2）去壳后命中（例如规则写"Windows环境"、问句写"Windows"）
    return tokens[0].length >= 2 && haystackLow.includes(tokens[0]);
  }
  return tokens.every((tk) => haystackLow.includes(tk));
}

function serializeContext(context) {
  if (!context) return '';
  if (typeof context === 'string') return context;
  if (Array.isArray(context)) return context.map(serializeContext).filter(Boolean).join(' ');
  if (typeof context === 'object') {
    return Object.values(context).map(serializeContext).filter(Boolean).join(' ');
  }
  return String(context);
}

function detectMutexLabels(textLow) {
  const hits = [];
  for (let gIdx = 0; gIdx < MUTUAL_EXCLUSION_GROUPS.length; gIdx += 1) {
    const group = MUTUAL_EXCLUSION_GROUPS[gIdx];
    for (const item of group) {
      if (item.aliases.some((alias) => {
        if (/^[a-z0-9_-]+$/i.test(alias)) {
          const re = new RegExp(`(?:^|[^a-z0-9_])${alias.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}(?:$|[^a-z0-9_])`, 'i');
          return re.test(textLow);
        }
        return textLow.includes(alias);
      })) {
        hits.push({ groupIndex: gIdx, label: item.label });
      }
    }
  }
  return hits;
}

/**
 * 评估一条规则在当前 query + context 下是否命中负路由条件。
 *
 * @param {string} query
 * @param {string|object|Array} context
 * @param {{ notApplicableWhen?: string[], applicableWhen?: string[] }} conditionRec
 * @returns {{ excluded: boolean, matchedRule: string | null, reason: string | null }}
 */
export function evaluateNegativeCondition(query, context, conditionRec) {
  if (!conditionRec || typeof conditionRec !== 'object') {
    return { excluded: false, matchedRule: null, reason: null };
  }
  const notApp = normalizeConditionList(conditionRec.notApplicableWhen);
  const app = normalizeConditionList(conditionRec.applicableWhen);
  if (notApp.length === 0 && app.length === 0) {
    return { excluded: false, matchedRule: null, reason: null };
  }

  const haystackRaw = [String(query || ''), serializeContext(context)].filter(Boolean).join(' ').trim();
  if (!haystackRaw) {
    return { excluded: false, matchedRule: null, reason: null };
  }
  const haystackLow = haystackRaw.toLowerCase();

  // 1. 黑名单：命中 notApplicableWhen 任一条件即刻负路由排除
  for (const rule of notApp) {
    if (matchesConditionPhrase(haystackRaw, haystackLow, rule)) {
      return {
        excluded: true,
        matchedRule: rule,
        reason: 'not_applicable_when',
      };
    }
  }

  // 2. 白名单互斥：若定义了 applicableWhen，且当前查询显式落在同维度互斥场景且未命中白名单，则负路由排除
  if (app.length > 0) {
    const directlyMatchesAllowed = app.some((rule) => matchesConditionPhrase(haystackRaw, haystackLow, rule));
    if (!directlyMatchesAllowed) {
      const allowedMutex = detectMutexLabels(app.join(' ').toLowerCase());
      if (allowedMutex.length > 0) {
        const queryMutex = detectMutexLabels(haystackLow);
        for (const qm of queryMutex) {
          const sameGroupAllowed = allowedMutex.filter((am) => am.groupIndex === qm.groupIndex);
          if (sameGroupAllowed.length > 0 && !sameGroupAllowed.some((am) => am.label === qm.label)) {
            return {
              excluded: true,
              matchedRule: `only_applicable_when:${app.join('|')} (conflict:${qm.label})`,
              reason: 'outside_applicable_when',
            };
          }
        }
      }
    }
  }

  return { excluded: false, matchedRule: null, reason: null };
}

export default {
  hasConditionsTable,
  ensureConditionsTable,
  setLedgerCondition,
  listLedgerConditions,
  getConditionsByMoId,
  extractInlineNegativeConditions,
  evaluateNegativeCondition,
};
