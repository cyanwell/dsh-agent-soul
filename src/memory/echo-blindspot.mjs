// src/memory/echo-blindspot.mjs —— ECHO v3.1 独立元认知盲区地图（self_check）
// ============================================================================
// 吸收灵枢（dsh-memory）灵感 ②：
//   「知道自己不知道」比「硬凑三条似是而非的记忆」更有价值。
//   当 CRAG 触发 abstain 弃权时，自动登记并累加盲区主题；
//   后续再次问及同一盲区主题时，通过 selfCheck(query) 给出克制的诚实盲区提示，防止 AI 凭空编造；
//   一旦未来通过高置信度召回（或人工处理）补齐记忆，自动解盲（status = 'resolved'）。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { stripPromptWrappers } from '../db/echo-injection-guard.mjs';

const SCHEMA_VERSION = 1;
const DEFAULT_MAX_TOPICS = 200;
const MAX_SAMPLES_PER_TOPIC = 3;
const MAX_SAMPLE_CHARS = 96;

const ZH_QUESTION_STOP_RE = /(?:请问|帮我|麻烦|查一下|查下|找一下|找下|看看|告诉我|说一下|讲一下|解释一下|什么是|是什么|为什么|怎么样|怎么办|怎么处理|怎么解决|怎么配置|怎么用|如何处理|如何解决|如何配置|如何|怎么|什么|哪儿|哪里|哪个|哪些|是否|能不能|可不可以|可以吗|有没有|一下|已经|就是|还是|或者|以及|因为|所以|如果|但是|而且|并且|关于|针对|现在|目前|当前|最近|[的了吗呢吧啊哦嘛呀么？?！!。，,；;：:、""''`~()（）[\]【】{}<>])/g;

const EN_QUESTION_STOP = new Set([
  'the', 'a', 'an', 'is', 'are', 'was', 'were', 'be', 'been', 'being',
  'to', 'of', 'in', 'on', 'at', 'for', 'with', 'by', 'from', 'about',
  'as', 'into', 'how', 'what', 'which', 'who', 'when', 'where', 'why',
  'this', 'that', 'these', 'those', 'it', 'its', 'and', 'or', 'if', 'then',
  'can', 'could', 'would', 'should', 'do', 'does', 'did', 'please', 'tell', 'me',
]);

function nowIso() {
  return new Date().toISOString();
}

function sanitizeSample(text) {
  const clean = String(text || '')
    .replace(/\s+/g, ' ')
    .replace(/[A-Za-z]:\\[^\s"',;)]+/g, '<path>')
    .replace(/\/(?:Users|home)\/[^\s"',;)]+/g, '<path>')
    .replace(/[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/g, '<email>')
    .replace(/\b\d{7,15}\b/g, '<id>')
    .trim();
  return clean.length > MAX_SAMPLE_CHARS ? clean.slice(0, MAX_SAMPLE_CHARS) + '…' : clean;
}

function atomicWriteJsonSync(filePath, payload) {
  const resolved = path.resolve(String(filePath));
  fs.mkdirSync(path.dirname(resolved), { recursive: true });
  const tmpPath = `${resolved}.tmp-${process.pid}-${crypto.randomBytes(4).toString('hex')}`;
  const serialized = JSON.stringify(payload, null, 2) + '\n';
  try {
    fs.writeFileSync(tmpPath, serialized, 'utf8');
    fs.renameSync(tmpPath, resolved);
  } catch (err) {
    try {
      if (fs.existsSync(tmpPath)) fs.unlinkSync(tmpPath);
    } catch { /* ignore */ }
    throw err;
  }
}

/**
 * 清洗疑问词、虚词与包装壳，提取稳定的盲区主题键（最多 64 字符）。
 */
export function normalizeBlindspotTopic(query) {
  const stripped = stripPromptWrappers(String(query || ''), { forQuery: true }) || String(query || '');
  const cleaned = stripped
    .replace(ZH_QUESTION_STOP_RE, ' ')
    .replace(/\s+/g, ' ')
    .trim();

  const parts = [];
  const seen = new Set();
  for (const rawTok of cleaned.split(/\s+/)) {
    const tok = rawTok.trim();
    if (!tok) continue;
    const low = tok.toLowerCase();
    if (/^[a-z0-9_.-]+$/i.test(tok)) {
      if (low.length < 2 || EN_QUESTION_STOP.has(low)) continue;
      if (!seen.has(low)) {
        seen.add(low);
        parts.push(low);
      }
    } else if (tok.length >= 2) {
      if (!seen.has(low)) {
        seen.add(low);
        parts.push(low);
      }
    }
  }

  let topic = parts.join(' ').trim();
  if (!topic) {
    topic = stripped
      .replace(/[^\p{L}\p{N}\s_.-]+/gu, ' ')
      .replace(/\s+/g, ' ')
      .trim()
      .toLowerCase();
  }
  return topic.slice(0, 64).trim();
}

function topicTokens(topic) {
  const s = String(topic || '').trim().toLowerCase();
  const set = new Set();
  if (!s) return set;
  for (const part of s.split(/\s+/)) {
    if (part.length >= 2) set.add(part);
    if (/[\u4e00-\u9fff]/.test(part) && part.length >= 3) {
      const chars = Array.from(part);
      for (let i = 0; i + 1 < chars.length; i += 1) {
        set.add(chars[i] + chars[i + 1]);
      }
    }
  }
  return set;
}

function topicSimilarity(a, b) {
  if (!a || !b) return 0;
  if (a === b) return 1;
  if (a.includes(b) || b.includes(a)) {
    const ratio = Math.min(a.length, b.length) / Math.max(a.length, b.length);
    if (ratio >= 0.65) return ratio;
  }
  const sa = topicTokens(a);
  const sb = topicTokens(b);
  if (sa.size === 0 || sb.size === 0) return 0;
  let inter = 0;
  for (const t of sa) {
    if (sb.has(t)) inter += 1;
  }
  return inter / Math.min(sa.size, sb.size);
}

function cloneEntry(entry) {
  return {
    topic: entry.topic,
    status: entry.status,
    abstainCount: entry.abstainCount,
    lastReason: entry.lastReason || '',
    lastConfidence: entry.lastConfidence ?? 0,
    firstSeenAt: entry.firstSeenAt,
    lastAbstainAt: entry.lastAbstainAt,
    resolvedAt: entry.resolvedAt || null,
    resolvedByPtr: entry.resolvedByPtr || null,
    updatedAt: entry.updatedAt,
    samples: Array.isArray(entry.samples) ? entry.samples.slice() : [],
  };
}

/**
 * 创建独立元认知盲区地图存储实例。
 *
 * @param {object} [options]
 * @param {string|null} [options.dataDir=null] 数据目录（落盘至 dataDir/echo-blindspots.json；为空时纯内存模式）
 * @param {string|null} [options.filePath=null] 可选直接指定持久化 JSON 路径
 * @param {number} [options.maxTopics=200] 主题数量上限
 */
export function createBlindspotStore(options = {}) {
  const maxTopics = Math.max(10, Math.min(1000, Math.trunc(Number(options.maxTopics) || DEFAULT_MAX_TOPICS)));
  const filePath = options.filePath
    ? path.resolve(String(options.filePath))
    : (options.dataDir ? path.join(path.resolve(String(options.dataDir)), 'echo-blindspots.json') : null);

  /** @type {Map<string, object>} */
  const entries = new Map();

  function loadFromDisk() {
    if (!filePath || !fs.existsSync(filePath)) return;
    try {
      const raw = fs.readFileSync(filePath, 'utf8');
      const parsed = JSON.parse(raw);
      const list = Array.isArray(parsed?.items) ? parsed.items : (Array.isArray(parsed) ? parsed : []);
      for (const it of list) {
        if (!it || typeof it.topic !== 'string' || !it.topic.trim()) continue;
        const topic = it.topic.trim().slice(0, 64);
        entries.set(topic, {
          topic,
          status: it.status === 'resolved' ? 'resolved' : 'open',
          abstainCount: Math.max(1, Math.trunc(Number(it.abstainCount) || 1)),
          lastReason: String(it.lastReason || '').slice(0, 160),
          lastConfidence: Number.isFinite(Number(it.lastConfidence)) ? Number(it.lastConfidence) : 0,
          firstSeenAt: it.firstSeenAt || nowIso(),
          lastAbstainAt: it.lastAbstainAt || nowIso(),
          resolvedAt: it.resolvedAt || null,
          resolvedByPtr: it.resolvedByPtr || null,
          updatedAt: it.updatedAt || it.lastAbstainAt || nowIso(),
          samples: Array.isArray(it.samples) ? it.samples.slice(0, MAX_SAMPLES_PER_TOPIC).map(sanitizeSample) : [],
        });
      }
    } catch { /* 磁盘文件损坏时安全忽略，保持空内存表 */ }
  }

  function persistToDisk() {
    if (!filePath) return;
    try {
      const items = Array.from(entries.values()).map(cloneEntry);
      atomicWriteJsonSync(filePath, {
        schemaVersion: SCHEMA_VERSION,
        updatedAt: nowIso(),
        items,
      });
    } catch { /* 持久化失败不阻断检索主链 */ }
  }

  function evictIfNeeded() {
    if (entries.size <= maxTopics) return;
    const sorted = Array.from(entries.values()).sort((a, b) => {
      // 优先淘汰已解决的最旧条目，其次按最旧 updatedAt 淘汰
      if (a.status !== b.status) return a.status === 'resolved' ? -1 : 1;
      return String(a.updatedAt || '').localeCompare(String(b.updatedAt || ''));
    });
    const toRemove = sorted.length - maxTopics;
    for (let i = 0; i < toRemove; i += 1) {
      entries.delete(sorted[i].topic);
    }
  }

  function findMatchingEntry(topic, { openOnly = false } = {}) {
    if (!topic) return null;
    const exact = entries.get(topic);
    if (exact && (!openOnly || exact.status === 'open')) return exact;
    let best = null;
    let bestSim = 0;
    for (const entry of entries.values()) {
      if (openOnly && entry.status !== 'open') continue;
      const sim = topicSimilarity(topic, entry.topic);
      if (sim >= 0.72 && sim > bestSim) {
        bestSim = sim;
        best = entry;
      }
    }
    return best;
  }

  loadFromDisk();

  function recordAbstain({ query = '', reason = '', sessionId = null, confidence = 0 } = {}) {
    const topic = normalizeBlindspotTopic(query);
    if (!topic || topic.length < 2) return null;

    const ts = nowIso();
    const safeSample = sanitizeSample(query);
    const existing = entries.get(topic) || findMatchingEntry(topic, { openOnly: false });

    if (existing) {
      existing.abstainCount += 1;
      existing.status = 'open';
      existing.lastReason = String(reason || '').slice(0, 160);
      existing.lastConfidence = Number.isFinite(Number(confidence)) ? Number(confidence) : 0;
      existing.lastAbstainAt = ts;
      existing.updatedAt = ts;
      existing.resolvedAt = null;
      existing.resolvedByPtr = null;
      if (safeSample) {
        const nextSamples = [safeSample, ...existing.samples.filter((s) => s !== safeSample)];
        existing.samples = nextSamples.slice(0, MAX_SAMPLES_PER_TOPIC);
      }
      persistToDisk();
      return cloneEntry(existing);
    }

    const entry = {
      topic,
      status: 'open',
      abstainCount: 1,
      lastReason: String(reason || '').slice(0, 160),
      lastConfidence: Number.isFinite(Number(confidence)) ? Number(confidence) : 0,
      firstSeenAt: ts,
      lastAbstainAt: ts,
      resolvedAt: null,
      resolvedByPtr: null,
      updatedAt: ts,
      samples: safeSample ? [safeSample] : [],
      ...(sessionId ? { lastSessionPrefix: String(sessionId).slice(0, 24) } : {}),
    };
    entries.set(topic, entry);
    evictIfNeeded();
    persistToDisk();
    return cloneEntry(entry);
  }

  function markResolvedByRecall({ query = '', topPtr = null, confidence = 0 } = {}) {
    const topic = normalizeBlindspotTopic(query);
    if (!topic || topic.length < 2) {
      return { resolved: false, topic: topic || '', record: null };
    }
    const conf = Number(confidence) || 0;
    if (conf < 0.50) {
      return { resolved: false, topic, record: null };
    }
    const match = findMatchingEntry(topic, { openOnly: true });
    if (!match) {
      return { resolved: false, topic, record: null };
    }
    const ts = nowIso();
    match.status = 'resolved';
    match.resolvedAt = ts;
    match.resolvedByPtr = topPtr ? String(topPtr) : null;
    match.lastConfidence = conf;
    match.updatedAt = ts;
    persistToDisk();
    return { resolved: true, topic: match.topic, record: cloneEntry(match) };
  }

  function selfCheck(query) {
    const topic = normalizeBlindspotTopic(query);
    if (!topic || topic.length < 2) {
      return { hitBlindspot: false, topic: topic || '', abstainCount: 0, advisory: null };
    }
    const match = findMatchingEntry(topic, { openOnly: true });
    if (!match) {
      return { hitBlindspot: false, topic, abstainCount: 0, advisory: null };
    }
    const advisory = `关于「${match.topic}」此前已记录 ${match.abstainCount} 次记忆弃权（暂无确凿记忆证据），请坦诚说明未知或先核实，切勿编造。`;
    return {
      hitBlindspot: true,
      topic: match.topic,
      abstainCount: match.abstainCount,
      advisory,
    };
  }

  function getBlindspotOverview(limit = 50) {
    const cap = Math.max(1, Math.min(maxTopics, Math.trunc(Number(limit) || 50)));
    let openCount = 0;
    let resolvedCount = 0;
    const all = [];
    for (const entry of entries.values()) {
      if (entry.status === 'resolved') resolvedCount += 1;
      else openCount += 1;
      all.push(cloneEntry(entry));
    }
    all.sort((a, b) => {
      if (a.status !== b.status) return a.status === 'open' ? -1 : 1;
      if (b.abstainCount !== a.abstainCount) return b.abstainCount - a.abstainCount;
      return String(b.updatedAt || '').localeCompare(String(a.updatedAt || ''));
    });
    return {
      openCount,
      resolvedCount,
      totalCount: all.length,
      items: all.slice(0, cap),
    };
  }

  function resolveBlindspot(topicInput) {
    const raw = String(topicInput || '').trim();
    if (!raw) {
      return { ok: false, resolved: false, topic: '', record: null };
    }
    const norm = normalizeBlindspotTopic(raw);
    const target = entries.get(raw)
      || (norm ? entries.get(norm) : null)
      || (norm ? findMatchingEntry(norm, { openOnly: false }) : null);
    if (!target) {
      return { ok: true, resolved: false, topic: raw, record: null };
    }
    const ts = nowIso();
    target.status = 'resolved';
    target.resolvedAt = ts;
    target.updatedAt = ts;
    persistToDisk();
    return {
      ok: true,
      resolved: true,
      topic: target.topic,
      record: cloneEntry(target),
    };
  }

  return {
    filePath,
    recordAbstain,
    markResolvedByRecall,
    selfCheck,
    getBlindspotOverview,
    resolveBlindspot,
  };
}

export default {
  normalizeBlindspotTopic,
  createBlindspotStore,
};
