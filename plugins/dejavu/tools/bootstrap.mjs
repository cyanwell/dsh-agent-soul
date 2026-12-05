#!/usr/bin/env node
/**
 * tools/bootstrap.mjs —— 既视感 3.0 Day 0 冷启动工具（扫描干净主会话段 + 批量导入认识卡）
 *
 * 用法：
 *   1. 扫描有效主会话段：
 *      node tools/bootstrap.mjs --scan --db <meta.sqlite> --out <segments.json> [--links-dir <dir>]
 *   2. 将审核通过的认识卡 JSON 计算 CLS 向量并写入既视感库（同时初始化水位）：
 *      node tools/bootstrap.mjs --apply <cards.json> --db <meta.sqlite> --target <dejavu.db> [--model <bge-small-zh>]
 */

import fs from 'node:fs';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { openSqlite } from '../lib/db.mjs';
import {
  ensureDejaVuSchema,
  upsertCard,
  appendHistory,
  setStateMark,
} from '../lib/store.mjs';
import {
  isPollutedDialogueRow,
  countHan,
  cardEmbedText,
  createDejaVuEngine,
} from '../lib/engine.mjs';

function arg(name, dflt = '') {
  const i = process.argv.indexOf('--' + name);
  return i >= 0 && process.argv[i + 1] ? process.argv[i + 1] : dflt;
}
function hasFlag(name) {
  return process.argv.includes('--' + name);
}

export function scanCleanSegments(metaDbPath, { linksDir = '', extraNonHumanPrefixes = [] } = {}) {
  const mDb = openSqlite(metaDbPath, { mode: 'readonly' });
  try {
    const nsMap = new Map();
    try {
      for (const s of mDb.prepare('SELECT echo_source_id, namespace FROM echo_index_sources').all()) {
        nsMap.set(s.echo_source_id, s.namespace || 'log');
      }
    } catch {}
    const maxRowid = Number(mDb.prepare('SELECT MAX(rowid) AS m FROM echo_words').get()?.m) || 0;
    const rows = mDb.prepare(`
      SELECT rowid AS rid, echo_source_id AS sid, session, seq, t, role, text
      FROM echo_words
      WHERE content_class = 'dialogue'
      ORDER BY t ASC, seq ASC
    `).all();

    const seen = new Set();
    const clean = [];
    for (const r of rows) {
      if (isPollutedDialogueRow(r, extraNonHumanPrefixes)) continue;
      const k = String(r.t || '').slice(0, 19) + '|' + r.role + '|' + String(r.text || '').slice(0, 60);
      if (seen.has(k)) continue;
      seen.add(k);
      clean.push({ ...r, ns: nsMap.get(r.sid) || 'log' });
    }

    const segs = [];
    let cur = null;
    for (const r of clean) {
      const tMs = Date.parse(r.t) || 0;
      if (!cur || cur.session !== r.session || (tMs - cur.lastMs) > 2.5 * 3600_000) {
        cur = { session: r.session, ns: r.ns, startT: r.t, endT: r.t, lastMs: tMs, turns: [] };
        segs.push(cur);
      }
      cur.endT = r.t;
      cur.lastMs = tMs;
      cur.turns.push({
        seq: r.seq,
        t: r.t,
        role: r.role,
        ptr: `${r.ns}:${r.session}#seq=${r.seq}`,
        text: String(r.text || '').replace(/\s+/g, ' ').trim(),
      });
    }

    const substantive = segs
      .map((s) => {
        const uTurns = s.turns.filter((x) => x.role === 'user');
        const userHan = uTurns.reduce((acc, x) => acc + countHan(x.text), 0);
        const firstU = uTurns[0]?.text || '';
        const isTaskOrder = /^(你的任务：|任务单 |【任务|请审计|执行单)/.test(firstU);
        return { ...s, userTurns: uTurns.length, userHan, isTaskOrder };
      })
      .filter((s) => s.userTurns >= 1 && s.userHan >= 30 && !s.isTaskOrder)
      .map((s, idx) => {
        const uTurns = s.turns.filter((x) => x.role === 'user');
        const excerpt = uTurns.slice(0, 4).map((x) => x.text.slice(0, 180)).join(' | ').slice(0, 520);
        return {
          segId: 'seg#' + String(idx + 1).padStart(3, '0'),
          session: s.session,
          startT: s.startT,
          endT: s.endT,
          userTurns: s.userTurns,
          totalTurns: s.turns.length,
          anchorPtr: uTurns[0].ptr,
          excerpt,
        };
      });

    const evergreenHints = [];
    if (linksDir && fs.existsSync(linksDir)) {
      const disposableRe = /阶段[1-8]|phase|任务\d|排错|报错|失败|EBUSY|丢失|读数为0|upgrade|安装|迁移|修复|清理|验证|草稿|调试|测试|评估|审计|观察清单|端口|路径|命名|框架/i;
      const seenStem = new Set();
      for (const f of fs.readdirSync(linksDir).filter((x) => x.endsWith('.json'))) {
        try {
          const o = JSON.parse(fs.readFileSync(path.join(linksDir, f), 'utf8'));
          const nm = String(o.name || '').trim();
          if (!nm || nm.startsWith('避坑链-') || disposableRe.test(nm)) continue;
          const stem = nm.replace(/^(项目链|学习链|存储链)-/, '');
          if (seenStem.has(stem)) continue;
          seenStem.add(stem);
          evergreenHints.push({ name: nm, stem });
        } catch {}
      }
    }

    return { maxRowid, totalSegments: substantive.length, segments: substantive, evergreenHints };
  } finally {
    try { mDb.close(); } catch {}
  }
}

export async function applyCards({ cardsFile, metaDbPath, targetDbPath, modelDir = '', embedder = null }) {
  const payload = JSON.parse(fs.readFileSync(cardsFile, 'utf8'));
  const cards = Array.isArray(payload) ? payload : (Array.isArray(payload.cards) ? payload.cards : []);
  if (!cards.length) throw new Error('cards array is empty');

  const engine = createDejaVuEngine({ dbPath: targetDbPath, modelDir, embedder });
  const texts = cards.map((c) => cardEmbedText(c));
  const vecs = await engine.embedCls(texts, false);

  let maxRowid = 0;
  if (metaDbPath && fs.existsSync(metaDbPath)) {
    const mDb = openSqlite(metaDbPath, { mode: 'readonly' });
    try {
      maxRowid = Number(mDb.prepare('SELECT MAX(rowid) AS m FROM echo_words').get()?.m) || 0;
    } finally {
      try { mDb.close(); } catch {}
    }
  }

  const gDb = openSqlite(targetDbPath, { mode: 'readwrite' });
  try {
    ensureDejaVuSchema(gDb);
    gDb.exec('BEGIN');
    let written = 0;
    for (let i = 0; i < cards.length; i++) {
      const c = cards[i];
      const cardId = String(c.cardId || c.card_id || ('bc:' + createHash('sha1').update(String(c.topic)).digest('hex').slice(0, 10))).trim();
      upsertCard(gDb, {
        cardId,
        topic: c.topic,
        scope: c.scope,
        cardKind: c.cardKind || c.card_kind || 'status',
        status: c.status || 'active',
        currentText: c.currentText || c.current_text,
        updatedAt: c.updatedAt || c.updated_at || new Date().toISOString(),
        confirmCount: Number(c.confirmCount ?? c.confirm_count ?? 2) || 2,
        conflictScore: Number(c.conflictScore ?? c.conflict_score ?? 0) || 0,
        lastConflictAt: c.lastConflictAt || null,
        pendingText: c.pendingText || '',
        pendingPtr: c.pendingPtr || '',
        evidencePtrs: c.evidencePtrs || c.evidence_ptrs || [],
        lastSessionId: c.lastSessionId || '',
        vec: vecs[i],
      });
      if (Array.isArray(c.history)) {
        for (const h of c.history) {
          appendHistory(gDb, {
            cardId,
            text: h.text,
            validFrom: h.validFrom || '',
            validUntil: h.validUntil || c.updatedAt || new Date().toISOString(),
            reason: h.reason || 'bootstrap_replay',
            triggerPtr: h.triggerPtr || '',
          });
        }
      }
      written++;
    }
    if (maxRowid > 0) setStateMark(gDb, 'dejavu_word_rowid', maxRowid);
    gDb.exec('COMMIT');
    return { ok: true, targetDbPath, written, watermarkRowid: maxRowid, device: engine.status().device };
  } catch (e) {
    try { gDb.exec('ROLLBACK'); } catch {}
    throw e;
  } finally {
    try { gDb.close(); } catch {}
  }
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === path.resolve(new URL(import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, '$1'));
if (isMain) {
  const metaDbPath = arg('db', process.env.SOUL_META_DB || '');
  const targetDbPath = arg('target', arg('graph', process.env.DEJAVU_DB || path.resolve(process.cwd(), 'data', 'dejavu.db')));
  const modelDir = arg('model', process.env.ECHO_BGE_MODEL_DIR || '');

  if (hasFlag('scan')) {
    if (!metaDbPath || !fs.existsSync(metaDbPath)) {
      console.error('用法：node tools/bootstrap.mjs --scan --db <meta.sqlite> [--out <segments.json>]');
      process.exit(2);
    }
    const out = arg('out', '');
    const linksDir = arg('links-dir', '');
    const r = scanCleanSegments(metaDbPath, { linksDir });
    if (out) {
      fs.mkdirSync(path.dirname(path.resolve(out)), { recursive: true });
      fs.writeFileSync(out, JSON.stringify(r, null, 2), 'utf8');
    }
    console.log(JSON.stringify({
      ok: true,
      maxRowid: r.maxRowid,
      totalSegments: r.totalSegments,
      evergreenHintCount: r.evergreenHints.length,
      out: out || null,
    }, null, 2));
  } else if (hasFlag('apply')) {
    const file = arg('apply', '');
    if (!file || !fs.existsSync(file)) {
      console.error('用法：node tools/bootstrap.mjs --apply <cards.json> --target <dejavu.db> [--db <meta.sqlite>] [--model <bge-small-zh>]');
      process.exit(2);
    }
    const res = await applyCards({ cardsFile: file, metaDbPath, targetDbPath, modelDir });
    console.log(JSON.stringify(res, null, 2));
  } else {
    console.log('用法：\n  node tools/bootstrap.mjs --scan --db <meta.sqlite> [--out <segments.json>]\n  node tools/bootstrap.mjs --apply <cards.json> --target <dejavu.db> [--db <meta.sqlite>] [--model <bge-small-zh>]');
  }
}
