// src/powertools/pricing.mjs —— Powertools 价格表：校验、持久化与花费计算
//
// ★ 不编造价格：仓库里没有可核实的官方价格数据（2026-12 核过 src/、docs/、native/），
//   所以默认价格表是**空表**，由界面提示用户按服务商官网填写。
//   没有定价的请求 costUsd 一律为 null —— 「不知道」和「$0」是两回事。
//
// ★ 单价单位：每百万 token 多少美元。
// ★ mode = 'discount' 时逐字段取 discount 价，缺的字段回退到 standard（接口约定）。
// ★ 缓存读取 / 缓存写入单价留空时按输入单价计 —— 服务商不区分缓存计价时就是这个口径；
//   输入或输出单价缺任意一个 = 该模型未定价。

import fs from 'node:fs';
import path from 'node:path';

export const PRICE_FIELDS = Object.freeze(['input', 'cacheRead', 'cacheWrite', 'output']);
export const PRICE_MODES = Object.freeze(['standard', 'discount']);
export const MAX_PRICE_USD = 10000;
export const MAX_MODELS = 200;
const MAX_TAGS = 8;
const MAX_NOTES = 10;

const EMPTY_HINT = '价格表默认留空：仓库里没有可核实的官方价格。请按服务商官网填写每百万 token 的美元单价，未定价模型的花费显示为「—」。';
/** GET 响应附带的只读字段：POST 时原样带回就忽略（不报「不认识的字段」）。 */
const READ_ONLY_FIELDS = new Set(['source', 'updatedAt', 'seenModels']);

/** 默认价格表：空表（不编造价格）。 */
export function defaultPricing() {
  return { currency: 'USD', mode: 'standard', models: [], notes: [] };
}

class PricingError extends Error {
  constructor(message, field) {
    super(message);
    this.field = field || null;
  }
}

function cleanText(v, max) {
  return String(v == null ? '' : v).replace(/[\u0000-\u001f\u007f]/g, ' ').trim().slice(0, max);
}

function validPrice(v, field) {
  if (v === null || v === undefined || v === '') return null;
  const n = typeof v === 'number' ? v : Number(String(v).trim());
  if (!Number.isFinite(n) || n < 0 || n > MAX_PRICE_USD) {
    throw new PricingError(field + ' 必须是 0–' + MAX_PRICE_USD + ' 之间的数字或留空（每百万 token 美元单价）', field);
  }
  return Math.round(n * 1e6) / 1e6;
}

function validRates(obj, field, { allowNull }) {
  if (obj === null || obj === undefined) {
    if (allowNull) return null;
    obj = {};
  }
  if (typeof obj !== 'object' || Array.isArray(obj)) throw new PricingError(field + ' 必须是对象', field);
  const out = {};
  for (const k of PRICE_FIELDS) out[k] = validPrice(obj[k], field + '.' + k);
  if (allowNull && PRICE_FIELDS.every((k) => out[k] === null)) return null;
  return out;
}

function validUrl(v, field) {
  const s = cleanText(v, 300);
  if (!s) return '';
  let u;
  try { u = new URL(s); } catch { throw new PricingError(field + ' 不是合法网址', field); }
  if (u.protocol !== 'https:' && u.protocol !== 'http:') throw new PricingError(field + ' 只接受 http/https 网址', field);
  return u.toString();
}

function validDate(v, field) {
  const s = cleanText(v, 20);
  if (!s) return '';
  if (!/^\d{4}-\d{2}-\d{2}$/.test(s) || !Number.isFinite(Date.parse(s + 'T00:00:00'))) {
    throw new PricingError(field + ' 必须是 YYYY-MM-DD 日期或留空', field);
  }
  return s;
}

function validRow(raw, i) {
  const field = 'models[' + i + ']';
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) throw new PricingError(field + ' 必须是对象', field);
  const model = cleanText(raw.model, 120);
  if (!model) throw new PricingError(field + '.model 不能为空', field + '.model');
  let tags = raw.thinkingTags == null ? [] : raw.thinkingTags;
  if (!Array.isArray(tags)) throw new PricingError(field + '.thinkingTags 必须是数组', field + '.thinkingTags');
  tags = [...new Set(tags.map((t) => cleanText(t, 16)).filter(Boolean))].slice(0, MAX_TAGS);
  return {
    group: cleanText(raw.group, 60),
    model,
    thinkingTags: tags,
    standard: validRates(raw.standard, field + '.standard', { allowNull: false }),
    discount: validRates(raw.discount, field + '.discount', { allowNull: true }),
    discountUntil: validDate(raw.discountUntil, field + '.discountUntil'),
    url: validUrl(raw.url, field + '.url'),
    note: cleanText(raw.note, 200),
  };
}

/**
 * 校验并合并一次 POST：可以是整张表，也可以是部分更新（如 { mode: 'discount' }）。
 * @returns {{ ok: true, table } | { ok: false, error, field }}
 */
export function applyPricingPatch(current, body) {
  try {
    if (!body || typeof body !== 'object' || Array.isArray(body)) throw new PricingError('请求体必须是 JSON 对象');
    const base = normalizeStored(current);
    const next = { ...base, models: base.models.slice(), notes: base.notes.slice() };
    const known = new Set(['currency', 'mode', 'models', 'notes']);
    // ★ GET 响应里的只读字段原样回传时忽略：原生端按「保留未知字段」把整张表回写，
    //   不能因为它带回了 source / updatedAt / seenModels 就整表 400
    const keys = Object.keys(body).filter((k) => !READ_ONLY_FIELDS.has(k));
    const unknown = keys.filter((k) => !known.has(k));
    if (unknown.length) throw new PricingError('不认识的字段：' + unknown.slice(0, 5).join(', '), unknown[0]);
    if (!keys.length) throw new PricingError('请求体为空：至少给出 mode、models 或 notes 之一');
    if (body.currency !== undefined) {
      if (String(body.currency).toUpperCase() !== 'USD') throw new PricingError('currency 目前只支持 USD', 'currency');
      next.currency = 'USD';
    }
    if (body.mode !== undefined) {
      if (!PRICE_MODES.includes(body.mode)) throw new PricingError('mode 只能是 standard 或 discount', 'mode');
      next.mode = body.mode;
    }
    if (body.models !== undefined) {
      if (!Array.isArray(body.models)) throw new PricingError('models 必须是数组', 'models');
      if (body.models.length > MAX_MODELS) throw new PricingError('models 最多 ' + MAX_MODELS + ' 行', 'models');
      const rows = body.models.map(validRow);
      const seen = new Set();
      for (let i = 0; i < rows.length; i++) {
        const key = rows[i].model.toLowerCase();
        if (seen.has(key)) throw new PricingError('模型重复：' + rows[i].model, 'models[' + i + '].model');
        seen.add(key);
      }
      next.models = rows;
    }
    if (body.notes !== undefined) {
      if (!Array.isArray(body.notes)) throw new PricingError('notes 必须是字符串数组', 'notes');
      // 「价格表默认留空」是读的时候追加的系统提示，回写时不当成用户备注存下来
      next.notes = body.notes.map((n) => cleanText(n, 200)).filter((n) => n && n !== EMPTY_HINT).slice(0, MAX_NOTES);
    }
    return { ok: true, table: next };
  } catch (e) {
    if (e instanceof PricingError) return { ok: false, error: e.message, field: e.field };
    return { ok: false, error: String((e && e.message) || e).slice(0, 200), field: null };
  }
}

/** 把磁盘上读到的东西规整成表；坏行直接丢弃（文件被手改坏时不让整页挂掉）。 */
export function normalizeStored(raw) {
  const out = defaultPricing();
  if (!raw || typeof raw !== 'object') return out;
  if (PRICE_MODES.includes(raw.mode)) out.mode = raw.mode;
  if (Array.isArray(raw.models)) {
    const seen = new Set();
    raw.models.slice(0, MAX_MODELS).forEach((r, i) => {
      try {
        const row = validRow(r, i);
        const key = row.model.toLowerCase();
        if (seen.has(key)) return;
        seen.add(key);
        out.models.push(row);
      } catch { /* 坏行跳过 */ }
    });
  }
  if (Array.isArray(raw.notes)) out.notes = raw.notes.map((n) => cleanText(n, 200)).filter(Boolean).slice(0, MAX_NOTES);
  return out;
}

/** 某模型在当前口径下生效的单价；未定价返回 null。 */
export function resolveRates(table, model) {
  if (!table || !Array.isArray(table.models) || !model) return null;
  const key = String(model).trim().toLowerCase();
  const row = table.models.find((r) => r && String(r.model).toLowerCase() === key);
  if (!row || !row.standard) return null;
  const useDiscount = table.mode === 'discount' && row.discount;
  const pick = (k) => {
    if (useDiscount && row.discount[k] != null) return row.discount[k];
    return row.standard[k];
  };
  const input = pick('input');
  const output = pick('output');
  if (input == null || output == null) return null;
  const cacheRead = pick('cacheRead');
  const cacheWrite = pick('cacheWrite');
  return {
    input,
    output,
    cacheRead: cacheRead == null ? input : cacheRead,
    cacheWrite: cacheWrite == null ? input : cacheWrite,
    discounted: Boolean(useDiscount),
  };
}

/**
 * 按 token 数算花费（美元）。
 *   input 是「含缓存」的有效输入（与 LlmClient 的 usage.inputTokens 同口径），
 *   未命中缓存的部分 = input − cacheRead − cacheWrite。
 */
export function costOfTokens(rates, { input, output, cacheRead, cacheWrite }) {
  if (!rates) return null;
  const inp = Number(input) || 0;
  const out = Number(output) || 0;
  const cr = Number(cacheRead) || 0;
  const cw = Number(cacheWrite) || 0;
  const uncached = Math.max(0, inp - cr - cw);
  const usd = (uncached * rates.input + cr * rates.cacheRead + cw * rates.cacheWrite + out * rates.output) / 1e6;
  return Math.round(usd * 1e6) / 1e6;
}

/** 一条请求记录的花费；没有用量或没有定价时为 null。 */
export function costOfRecord(rec, table) {
  if (!rec) return null;
  if (rec.inputTokens == null && rec.outputTokens == null) return null;
  const rates = resolveRates(table, rec.model);
  if (!rates) return null;
  return costOfTokens(rates, {
    input: rec.inputTokens,
    output: rec.outputTokens,
    cacheRead: rec.cacheReadTokens,
    cacheWrite: rec.cacheWriteTokens,
  });
}

/** 价格表文件：dataDir/powertools/pricing.json。没有文件时给默认空表，**不**在读的时候写盘。 */
export function createPricingStore({ dataDir = null, log = () => {} } = {}) {
  const file = dataDir ? path.join(dataDir, 'powertools', 'pricing.json') : null;
  let cache = null;
  let source = 'default';
  let updatedAt = null;

  function load() {
    if (cache) return cache;
    cache = defaultPricing();
    source = 'default';
    if (file) {
      try {
        const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
        cache = normalizeStored(raw);
        source = 'file';
        updatedAt = Number.isFinite(raw && raw.updatedAt) ? raw.updatedAt : null;
      } catch (e) {
        if (e && e.code !== 'ENOENT') log('价格表读不出来，按空表处理：' + String(e.message || e).slice(0, 120));
      }
    }
    return cache;
  }

  /** 读：返回表 + 只读的提示（notes 里追加的系统提示不落盘）。 */
  function view() {
    const t = load();
    const notes = t.notes.slice();
    if (!t.models.length) notes.push(EMPTY_HINT);
    return {
      currency: t.currency,
      mode: t.mode,
      models: t.models.map((r) => ({ ...r, thinkingTags: r.thinkingTags.slice(), standard: { ...r.standard }, discount: r.discount ? { ...r.discount } : null })),
      notes,
      source,
      updatedAt,
    };
  }

  function update(body) {
    const r = applyPricingPatch(load(), body);
    if (!r.ok) return r;
    const now = Date.now();
    if (file) {
      try {
        fs.mkdirSync(path.dirname(file), { recursive: true });
        const tmp = file + '.tmp';
        fs.writeFileSync(tmp, JSON.stringify({ ...r.table, updatedAt: now }, null, 2), 'utf8');
        fs.renameSync(tmp, file);
      } catch (e) {
        return { ok: false, error: '价格表落盘失败：' + String((e && e.message) || e).slice(0, 160), field: null, status: 500 };
      }
    }
    cache = r.table;
    source = file ? 'file' : 'memory';
    updatedAt = now;
    return { ok: true, table: view() };
  }

  return { file, get: load, view, update };
}
