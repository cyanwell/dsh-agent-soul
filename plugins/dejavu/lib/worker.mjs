/**
 * 既视感 3.0 异步提炼与两级孵化工人
 *
 * 纪律：
 *   1. 直接复用 AgentSoul v4 共享服务 llm（不管理独立 API Key）。
 *   2. 只读 meta.sqlite，只写既视感自身数据库（dejavu.db 或兼容复用的 echo-graph.db）。
 *   3. 只处理已静默 >= idleMinutes（默认 15 分钟）的完整对话段，天然满足「1 会话对 1 张卡最多计 1 笔账」。
 *   4. 游标 dejavu_word_rowid 记在 dejavu_state（兼容同步 gstate），首启不回扫存量历史。
 */

import fs from 'node:fs';
import { createHash } from 'node:crypto';
import { Worker } from 'node:worker_threads';
import { openSqlite } from './db.mjs';
import {
  ensureDejaVuSchema,
  getStateMark,
  setStateMark,
  upsertCard,
  appendHistory,
  appendEvent,
  listSeeds,
  insertSeed,
  deleteSeed,
  pruneExpiredSeeds,
  autoArchiveStaleStatusCards,
} from './store.mjs';
import {
  DEJAVU_DEFAULTS,
  isPollutedDialogueRow,
  cardEmbedText,
  dotVec,
  applyConflictTransition,
} from './engine.mjs';

const STATE_KEY_ROWID = 'dejavu_word_rowid';
const STATE_KEY_SEEDED = 'dejavu_word_seeded';
const COLD_START_SEED_WINDOW = 200;

const DB_MODULE_URL = new URL('./db.mjs', import.meta.url).href;
const META_QUERY_WORKER_CODE = [
  'import { parentPort, workerData } from "node:worker_threads";',
  'const { openSqlite } = await import(workerData.dbModuleUrl);',
  'let mDb = null;',
  'try {',
  '  mDb = openSqlite(workerData.metaPath, { mode: "readonly" });',
  '  const maxRowid = Number(mDb.prepare("SELECT MAX(rowid) AS m FROM echo_words").get()?.m) || 0;',
  '  let effectiveMark = Number(workerData.mark) || 0;',
  '  let coldStartInitialized = false;',
  '  if (effectiveMark === 0 && !workerData.seeded && maxRowid > 0) {',
  '    effectiveMark = Math.max(0, maxRowid - (Number(workerData.coldStartWindow) || 200));',
  '    coldStartInitialized = true;',
  '  }',
  '  let nsEntries = [];',
  '  let rows = [];',
  '  if (workerData.fetchRows && maxRowid > effectiveMark) {',
  '    try {',
  '      nsEntries = mDb.prepare("SELECT echo_source_id, namespace FROM echo_index_sources").all().map((s) => [s.echo_source_id, s.namespace || "log"]);',
  '    } catch {}',
  '    rows = mDb.prepare("SELECT rowid AS rid, echo_source_id AS sid, session, seq, t, role, text FROM echo_words WHERE rowid > ? AND content_class = \'dialogue\' ORDER BY rowid ASC LIMIT 600").all(effectiveMark);',
  '  }',
  '  parentPort.postMessage({ ok: true, maxRowid, effectiveMark, coldStartInitialized, nsEntries, rows });',
  '} catch (e) {',
  '  parentPort.postMessage({ ok: false, error: String((e && e.message) || e) });',
  '} finally {',
  '  if (mDb) { try { mDb.close(); } catch {} }',
  '}',
].join('\n');

function queryMetaInWorker(metaPath, { mark = 0, seeded = 0, coldStartWindow = COLD_START_SEED_WINDOW, fetchRows = true } = {}) {
  return new Promise((resolve, reject) => {
    let w;
    try {
      w = new Worker(META_QUERY_WORKER_CODE, {
        eval: true,
        workerData: {
          dbModuleUrl: DB_MODULE_URL,
          metaPath,
          mark,
          seeded,
          coldStartWindow,
          fetchRows: Boolean(fetchRows),
        },
      });
    } catch (e) {
      reject(e);
      return;
    }
    w.unref?.();
    let settled = false;
    const finish = (err, val) => {
      if (settled) return;
      settled = true;
      if (err) reject(err);
      else resolve(val);
    };
    w.on('message', (msg) => {
      if (msg && msg.ok) finish(null, msg);
      else finish(new Error((msg && msg.error) || 'dejavu meta worker failed'));
    });
    w.on('error', (e) => finish(e));
    w.on('exit', (code) => {
      if (!settled) finish(new Error('dejavu meta worker exited with code ' + code));
    });
  });
}

function stripJson(raw) {
  const s = String(raw || '').trim();
  const fenced = /^[`]{3}[a-zA-Z]*\s*([\s\S]*?)[`]{3}$/.exec(s);
  const body = fenced ? fenced[1].trim() : s;
  const a = body.indexOf('{');
  const b = body.lastIndexOf('}');
  if (a < 0 || b <= a) return null;
  try {
    const obj = JSON.parse(body.slice(a, b + 1));
    return obj && typeof obj === 'object' ? obj : null;
  } catch {
    return null;
  }
}

async function callBuiltInLlm(llm, system, user) {
  const messages = [
    { role: 'system', content: system },
    { role: 'user', content: user },
  ];
  const r = await llm.chat(messages, [], null);
  const text = typeof r === 'string' ? r : String((r && (r.content || r.text)) || '');
  return { raw: text, parsed: stripJson(text) };
}

function buildEpisodeSnippet(turns, { userLabel = '用户', assistantLabel = '助手' } = {}) {
  const picked = [];
  let uCount = 0;
  for (let i = 0; i < turns.length && picked.length < 6; i++) {
    const tr = turns[i];
    const clean = String(tr.text || '').replace(/\s+/g, ' ').trim();
    if (!clean) continue;
    if (tr.role === 'user') {
      uCount++;
      picked.push({ ...tr, text: clean.slice(0, 360) });
    } else if (picked.length > 0 && picked[picked.length - 1].role === 'user') {
      picked.push({ ...tr, text: clean.slice(0, 220) });
    }
    if (uCount >= 3 && picked.length >= 5) break;
  }
  return {
    picked,
    text: picked.map((p) => `[${p.role === 'user' ? userLabel : assistantLabel} ${String(p.t || '').slice(5, 16)}] ${p.text}`).join('\n'),
  };
}

const COMPARE_SYS = [
  '你是既视感后台轻量记忆比对器。只输出严格 JSON，不要 markdown 围栏，不要解释。',
  '规则：',
  '1. 先看每张候选卡的 scope（记什么、不记什么）。若对话只是顺口带过、纯报错/重启排查、评测别人项目、或超出 scope，in_scope=false，relation="none"。',
  '2. relation：reinforce（同向印证或顺势推进）/ drift（轻度动摇、犹豫、反转苗头）/ contradict（明确相反、推翻旧结论、状态根本反转）。',
  '3. hardness：casual（吐槽、假设、问句、单次故障、转述别人）/ stated（明确表态、阶段观察）/ committed（已发生客观事实或明确拍板落地）。',
  '4. 若 in_scope=true，candidate 用 ≤60 字写截止本场后的最新现状/结论（只写现状，不写历史流水）；若无变化或 in_scope=false，candidate 留空。',
  '输出格式：',
  '{"card_id":"选中的卡ID或空串","in_scope":true/false,"relation":"none|reinforce|drift|contradict","hardness":"casual|stated|committed","candidate":"<=60字","reason":"<=30字"}',
].join('\n');

const SEED_SYS = [
  '你是长期话题筛查器。判断一段对话是否包含值得长期跨会话记住的独立主题（如长期兴趣、核心项目、生活习惯、重要架构决策）。',
  '纯排错报错、一次性临时命令、寒暄杂聊、短确认句一律 worth_seed=false。',
  '只输出严格 JSON，不要围栏：',
  '{"worth_seed":true/false,"seed_topic":"<=14字主题名","note":"<=40字当日核心要点"}',
].join('\n');

const INCUBATE_SYS = [
  '你将两场跨会话的相关对话合成为一张简洁的长期认识卡。只输出严格 JSON，不要围栏：',
  '{"same_topic":true/false,"topic":"<=14字主题名","scope":"<=50字明确记录边界（记什么、不记什么）","card_kind":"status|belief","current_text":"<=65字截止最新一场的现状或判断"}',
].join('\n');

export function createDejaVuWorker(options = {}) {
  const metaPath = String(options.metaPath || '');
  const dbPath = String(options.dbPath || options.graphPath || '');
  const engine = options.engine || null;
  const llm = options.llm || null;
  const userLabel = String(options.userLabel || '用户').trim() || '用户';
  const assistantLabel = String(options.assistantLabel || '助手').trim() || '助手';
  const extraNonHumanPrefixes = Array.isArray(options.extraNonHumanPrefixes) ? options.extraNonHumanPrefixes : [];
  const log = typeof options.log === 'function' ? options.log : () => {};
  const idleMinutes = Number(options.idleMinutes) > 0 ? Number(options.idleMinutes) : 15;
  const intervalSec = Number(options.intervalSec) > 0 ? Number(options.intervalSec) : 300;
  const firstDelayMs = Number(options.firstDelayMs) >= 0 ? Number(options.firstDelayMs) : 60_000;
  const maxEpisodesPerTick = Number(options.maxEpisodesPerTick) > 0 ? Number(options.maxEpisodesPerTick) : 5;
  const cfg = Object.assign({}, DEJAVU_DEFAULTS, options.config || {});
  const scheduler = options.scheduler || globalThis;

  let firstTimer = null;
  let timer = null;
  let running = false;
  let stopped = false;
  const rejectedSeedPairs = new Set();

  function seedPairKey(a, b) {
    return a < b ? `${a}|${b}` : `${b}|${a}`;
  }

  function seedsCanPair(sidA, timeA, sidB, timeB) {
    if (sidA !== sidB) return true;
    const ta = Date.parse(timeA || '');
    const tb = Date.parse(timeB || '');
    const minGap = Number(cfg.sameSessionIncubateMinGapMs) || (4 * 3600 * 1000);
    return Number.isFinite(ta) && Number.isFinite(tb) && Math.abs(ta - tb) >= minGap;
  }

  async function incubateExistingSeeds(gDb, maxPairs = 2) {
    if (!llmAvailable()) return 0;
    let incubated = 0;
    for (let step = 0; step < maxPairs; step++) {
      const seeds = listSeeds(gDb, true).filter((s) => s && s.vec);
      if (seeds.length < 2) break;
      let bestPair = null;
      let bestSim = 0;
      for (let i = 0; i < seeds.length; i++) {
        for (let j = i + 1; j < seeds.length; j++) {
          const a = seeds[i];
          const b = seeds[j];
          if (!seedsCanPair(a.sessionId, a.createdAt, b.sessionId, b.createdAt)) continue;
          const pKey = seedPairKey(a.seedId, b.seedId);
          if (rejectedSeedPairs.has(pKey)) continue;
          const sim = dotVec(a.vec, b.vec);
          if (sim > bestSim) {
            bestSim = sim;
            bestPair = [a, b, pKey];
          }
        }
      }
      if (!bestPair || bestSim < cfg.seedMatchCos) break;
      const [s1, s2, pKey] = bestPair;
      const [older, newer] = String(s1.createdAt || '') <= String(s2.createdAt || '') ? [s1, s2] : [s2, s1];
      const incPrompt = [
        `【早期线索（${String(older.createdAt || '').slice(0, 10)}）】主题：${older.seedTopic}｜要点：${older.note}`,
        `【近期线索（${String(newer.createdAt || '').slice(0, 10)}）】主题：${newer.seedTopic}｜要点：${newer.note}`,
      ].join('\n\n');
      let inc = null;
      try {
        ({ parsed: inc } = await callBuiltInLlm(llm, INCUBATE_SYS, incPrompt));
      } catch (e) {
        stats.llmErrors += 1;
        log(`[dejavu-worker] 存量种子孵化 LLM 异常: ${e?.message || e}`);
        break;
      }
      if (inc && inc.same_topic === true && inc.topic && inc.current_text) {
        const cardId = 'bc:' + createHash('sha1').update(String(inc.topic)).digest('hex').slice(0, 10);
        const newCard = {
          cardId,
          topic: String(inc.topic).trim().slice(0, 24),
          scope: String(inc.scope || `仅记录「${inc.topic}」核心现状与结论`).trim().slice(0, 120),
          cardKind: inc.card_kind === 'belief' ? 'belief' : 'status',
          status: 'active',
          currentText: String(inc.current_text).trim().slice(0, 80),
          updatedAt: newer.createdAt || new Date().toISOString(),
          confirmCount: 2,
          conflictScore: 0,
          evidencePtrs: [newer.triggerPtr, older.triggerPtr].filter(Boolean),
          lastSessionId: newer.sessionId,
        };
        const [cardVec] = await engine.embedCls([cardEmbedText(newCard)], false);
        gDb.exec('BEGIN');
        try {
          upsertCard(gDb, { ...newCard, vec: cardVec });
          deleteSeed(gDb, older.seedId);
          deleteSeed(gDb, newer.seedId);
          appendEvent(gDb, {
            at: new Date().toISOString(),
            sessionId: newer.sessionId,
            cardId,
            rawRelation: 'incubate',
            effRelation: 'incubate',
            hardness: 'stated',
            deltaScore: 0,
            scoreAfter: 0,
            threshold: 0,
            action: 'incubate_backlog_seeds',
            candidate: newCard.currentText,
            triggerPtr: newer.triggerPtr || older.triggerPtr || '',
          });
          gDb.exec('COMMIT');
        } catch (e) {
          try { gDb.exec('ROLLBACK'); } catch {}
          throw e;
        }
        stats.seedsIncubated += 1;
        incubated += 1;
      } else {
        rejectedSeedPairs.add(pKey);
      }
    }
    return incubated;
  }

  const stats = {
    rounds: 0,
    episodesProcessed: 0,
    cardsUpdated: 0,
    cardsFlipped: 0,
    seedsAdded: 0,
    seedsIncubated: 0,
    archivedStale: 0,
    llmErrors: 0,
    lastRunAt: null,
    lastCode: null,
    lastError: null,
    lastMs: null,
    watermarkRowid: 0,
  };

  function llmAvailable() {
    if (!llm || typeof llm.chat !== 'function') return false;
    if (typeof llm.ready === 'function' && !llm.ready()) return false;
    return true;
  }

  async function processEpisode(gDb, ep) {
    const { picked, text: snippet } = buildEpisodeSnippet(ep.turns, { userLabel, assistantLabel });
    if (!picked.length || !snippet) return { action: 'empty' };
    const userOnly = picked.filter((x) => x.role === 'user').map((x) => x.text).join('。').slice(0, 420);
    if (!userOnly) return { action: 'no_user' };

    const anchorPtr = picked[0].ptr;
    const top3 = await engine.topCardsFor(userOnly, 3);
    const bestSim = top3[0]?.score || 0;

    // 路径 A：命中已有活跃认识卡候选 → 内置小模型填空 → G7 冲突状态机
    if (top3.length > 0 && bestSim >= cfg.seedRouteMinSim) {
      const cardsBlock = top3.map(({ card, score }) => (
        `- card_id: ${card.cardId} (sim=${score.toFixed(2)}, kind=${card.cardKind})\n` +
        `  topic: ${card.topic}\n` +
        `  scope: ${card.scope}\n` +
        `  current: ${card.currentText} (updated: ${String(card.updatedAt || '').slice(0, 10)})`
      )).join('\n');

      const userPrompt = `【候选认识卡】\n${cardsBlock}\n\n【新对话段（${ep.endT.slice(0, 16)}，session=${ep.session}）】\n${snippet}`;
      const { parsed } = await callBuiltInLlm(llm, COMPARE_SYS, userPrompt);
      if (!parsed) {
        stats.llmErrors += 1;
        return { action: 'llm_parse_fail' };
      }

      if (parsed.in_scope === true && parsed.card_id) {
        const hit = top3.find((x) => x.card.cardId === parsed.card_id);
        if (hit) {
          const card = hit.card;
          const cand = String(parsed.candidate || '').trim();
          let curCos = 1.0;
          let pendCos = 1.0;
          if (cand) {
            const toEmbed = [cand, card.currentText];
            if (card.pendingText) toEmbed.push(card.pendingText);
            const vecs = await engine.embedCls(toEmbed, false);
            curCos = dotVec(vecs[0], vecs[1]);
            if (card.pendingText && vecs[2]) pendCos = dotVec(vecs[0], vecs[2]);
          }
          const tr = applyConflictTransition(card, parsed, {
            nowIso: ep.endT,
            sessionId: ep.session,
            triggerPtr: anchorPtr,
            curCos,
            pendCos,
            cfg,
          });

          if (tr.changed) {
            let newVec = card.vec;
            if (tr.nextCard.currentText !== card.currentText) {
              const [v] = await engine.embedCls([cardEmbedText(tr.nextCard)], false);
              newVec = v;
            }
            gDb.exec('BEGIN');
            try {
              if (tr.historyRecord) appendHistory(gDb, tr.historyRecord);
              upsertCard(gDb, { ...tr.nextCard, vec: newVec });
              appendEvent(gDb, {
                at: new Date().toISOString(),
                sessionId: ep.session,
                cardId: card.cardId,
                rawRelation: tr.rawRelation,
                effRelation: tr.effRelation,
                hardness: tr.hardness,
                deltaScore: tr.deltaScore,
                scoreAfter: tr.nextCard.conflictScore,
                threshold: tr.threshold,
                action: tr.action,
                candidate: cand,
                triggerPtr: anchorPtr,
              });
              gDb.exec('COMMIT');
            } catch (e) {
              try { gDb.exec('ROLLBACK'); } catch {}
              throw e;
            }
            stats.cardsUpdated += 1;
            if (tr.action === 'flip') stats.cardsFlipped += 1;
          }
          return { action: tr.action, cardId: card.cardId };
        }
      }
    }

    // 路径 B：未命中已有认识卡 scope → topic_seeds 两级孵化池
    const { parsed: seedParsed } = await callBuiltInLlm(
      llm,
      SEED_SYS,
      `【对话段（${ep.endT.slice(0, 16)}）】\n${snippet}`
    );
    if (!seedParsed || seedParsed.worth_seed !== true || !seedParsed.seed_topic || !seedParsed.note) {
      return { action: 'seed_skip' };
    }
    const seedTopic = String(seedParsed.seed_topic).trim().slice(0, 24);
    const seedNote = String(seedParsed.note).trim().slice(0, 60);
    const [seedVec] = await engine.embedCls([`${seedTopic}：${seedNote}`], false);

    const existingSeeds = listSeeds(gDb, true);
    let matchedSeed = null;
    let bestSeedSim = 0;
    for (const s of existingSeeds) {
      if (!s.vec || !seedsCanPair(s.sessionId, s.createdAt, ep.session, ep.endT)) continue;
      const sim = dotVec(seedVec, s.vec);
      if (sim > bestSeedSim) { bestSeedSim = sim; matchedSeed = s; }
    }

    if (matchedSeed && bestSeedSim >= cfg.seedMatchCos) {
      const incPrompt = [
        `【早期线索（${matchedSeed.createdAt.slice(0, 10)}）】主题：${matchedSeed.seedTopic}｜要点：${matchedSeed.note}`,
        `【最新对话（${ep.endT.slice(0, 10)}）】主题：${seedTopic}｜要点：${seedNote}\n${snippet.slice(0, 600)}`,
      ].join('\n\n');
      const { parsed: inc } = await callBuiltInLlm(llm, INCUBATE_SYS, incPrompt);
      if (inc && inc.same_topic === true && inc.topic && inc.current_text) {
        const cardId = 'bc:' + createHash('sha1').update(String(inc.topic)).digest('hex').slice(0, 10);
        const newCard = {
          cardId,
          topic: String(inc.topic).trim().slice(0, 24),
          scope: String(inc.scope || `仅记录「${inc.topic}」核心现状与结论`).trim().slice(0, 120),
          cardKind: inc.card_kind === 'belief' ? 'belief' : 'status',
          status: 'active',
          currentText: String(inc.current_text).trim().slice(0, 80),
          updatedAt: ep.endT,
          confirmCount: 2,
          conflictScore: 0,
          evidencePtrs: [anchorPtr, matchedSeed.triggerPtr].filter(Boolean),
          lastSessionId: ep.session,
        };
        const [cardVec] = await engine.embedCls([cardEmbedText(newCard)], false);
        gDb.exec('BEGIN');
        try {
          upsertCard(gDb, { ...newCard, vec: cardVec });
          deleteSeed(gDb, matchedSeed.seedId);
          appendEvent(gDb, {
            at: new Date().toISOString(),
            sessionId: ep.session,
            cardId,
            rawRelation: 'incubate',
            effRelation: 'incubate',
            hardness: 'stated',
            deltaScore: 0,
            scoreAfter: 0,
            threshold: 0,
            action: 'incubate_new_card',
            candidate: newCard.currentText,
            triggerPtr: anchorPtr,
          });
          gDb.exec('COMMIT');
        } catch (e) {
          try { gDb.exec('ROLLBACK'); } catch {}
          throw e;
        }
        stats.seedsIncubated += 1;
        return { action: 'incubate_new_card', cardId, topic: newCard.topic };
      }
    }

    const seedId = 'sd:' + createHash('sha1').update(ep.session + ':' + seedTopic).digest('hex').slice(0, 12);
    insertSeed(gDb, {
      seedId,
      seedTopic,
      note: seedNote,
      sessionId: ep.session,
      createdAt: ep.endT,
      triggerPtr: anchorPtr,
      vec: seedVec,
    });
    stats.seedsAdded += 1;
    return { action: 'seed_added', seedTopic };
  }

  async function runOnce(why = 'timer') {
    if (stopped) return { skipped: 'stopped' };
    if (running) return { skipped: 'busy' };
    if (!metaPath || !dbPath || !engine) return { skipped: 'unconfigured' };
    if (!fs.existsSync(metaPath)) return { skipped: 'meta_db_missing' };

    running = true;
    const t0 = Date.now();
    stats.rounds += 1;

    try {
      const gDb = openSqlite(dbPath, { mode: 'readwrite' });
      try {
        ensureDejaVuSchema(gDb);
        pruneExpiredSeeds(gDb, Date.now(), cfg.seedExpireDays);
        const archived = autoArchiveStaleStatusCards(gDb, Date.now(), cfg.staleArchiveDays);
        if (archived > 0) {
          stats.archivedStale += archived;
          engine.reload(true);
        }

        let mark = getStateMark(gDb, STATE_KEY_ROWID);
        const seeded = getStateMark(gDb, STATE_KEY_SEEDED);
        const llmReadyNow = llmAvailable();
        const metaRes = await queryMetaInWorker(metaPath, {
          mark,
          seeded,
          coldStartWindow: COLD_START_SEED_WINDOW,
          fetchRows: llmReadyNow,
        });
        const maxRowid = Number(metaRes.maxRowid) || 0;
        if (mark === 0 && !seeded && maxRowid > 0) {
          // 首轮冷启动种子窗口：回溯最近 200 条对话而非直接置 maxRowid 跳过全部历史
          const seedMark = Math.max(0, maxRowid - COLD_START_SEED_WINDOW);
          setStateMark(gDb, STATE_KEY_ROWID, seedMark);
          setStateMark(gDb, STATE_KEY_SEEDED, 1);
          mark = seedMark;
          stats.watermarkRowid = seedMark;
          if (!llmReadyNow) {
            stats.lastRunAt = new Date().toISOString();
            stats.lastCode = 'WATERMARK_INITIALIZED';
            stats.lastMs = Date.now() - t0;
            return { ok: true, code: 'WATERMARK_INITIALIZED', watermarkRowid: seedMark, seedWindow: maxRowid - seedMark, ms: stats.lastMs };
          }
        }
        stats.watermarkRowid = mark;

        if (maxRowid <= mark) {
          const backlogInc = await incubateExistingSeeds(gDb, 2);
          if (backlogInc > 0) engine.reload(true);
          stats.lastRunAt = new Date().toISOString();
          stats.lastCode = backlogInc > 0 ? 'INCUBATED_BACKLOG' : 'NO_NEW_WORDS';
          stats.lastMs = Date.now() - t0;
          return { ok: true, code: stats.lastCode, incubated: backlogInc, watermarkRowid: mark, ms: stats.lastMs };
        }

        if (!llmReadyNow) {
          stats.lastRunAt = new Date().toISOString();
          stats.lastCode = 'LLM_UNAVAILABLE';
          stats.lastMs = Date.now() - t0;
          return { ok: false, code: 'LLM_UNAVAILABLE', reason: 'AgentSoul 内置 LlmClient 未就绪，游标未推进', ms: stats.lastMs };
        }

        const nsMap = new Map(Array.isArray(metaRes.nsEntries) ? metaRes.nsEntries : []);
        const rows = Array.isArray(metaRes.rows) ? metaRes.rows : [];

        if (!rows.length) {
          setStateMark(gDb, STATE_KEY_ROWID, maxRowid);
          stats.watermarkRowid = maxRowid;
          stats.lastCode = 'NO_DIALOGUE_ROWS';
          stats.lastMs = Date.now() - t0;
          return { ok: true, code: 'NO_DIALOGUE_ROWS', watermarkRowid: maxRowid, ms: stats.lastMs };
        }

        const bySess = new Map();
        for (const r of rows) {
          if (isPollutedDialogueRow(r, extraNonHumanPrefixes)) continue;
          const tMs = Date.parse(r.t) || 0;
          const ns = nsMap.get(r.sid) || 'log';
          const list = bySess.get(r.session) || [];
          let cur = list[list.length - 1];
          if (!cur || (tMs - cur.lastMs) > 2 * 3600_000) {
            cur = { session: r.session, startT: r.t, endT: r.t, lastMs: tMs, maxRid: r.rid, turns: [] };
            list.push(cur);
            bySess.set(r.session, list);
          }
          cur.endT = r.t;
          cur.lastMs = Math.max(cur.lastMs, tMs);
          cur.maxRid = Math.max(cur.maxRid, r.rid);
          cur.turns.push({ seq: r.seq, t: r.t, role: r.role, text: r.text, ptr: `${ns}:${r.session}#seq=${r.seq}` });
        }

        const nowMs = Date.now();
        const idleMs = idleMinutes * 60_000;
        const readyEps = [];
        let blockedMinRid = Infinity;
        for (const list of bySess.values()) {
          for (const ep of list) {
            if (!ep.turns.some((x) => x.role === 'user')) continue;
            if (nowMs - ep.lastMs >= idleMs) {
              readyEps.push(ep);
            } else {
              blockedMinRid = Math.min(blockedMinRid, ep.maxRid);
            }
          }
        }

        readyEps.sort((a, b) => a.maxRid - b.maxRid);
        const batch = readyEps.slice(0, maxEpisodesPerTick);
        const outcomes = [];
        let newMark = mark;

        for (const ep of batch) {
          try {
            const out = await processEpisode(gDb, ep);
            outcomes.push({ session: ep.session, ...out });
            stats.episodesProcessed += 1;
            if (ep.maxRid < blockedMinRid) newMark = Math.max(newMark, ep.maxRid);
          } catch (e) {
            stats.llmErrors += 1;
            log('[dejavu-worker] 处理会话异常：' + String(e?.message || e).slice(0, 140));
          }
        }

        if (readyEps.length <= maxEpisodesPerTick && blockedMinRid === Infinity) {
          newMark = Math.max(newMark, rows[rows.length - 1].rid);
        }
        if (newMark > mark) {
          setStateMark(gDb, STATE_KEY_ROWID, newMark);
          stats.watermarkRowid = newMark;
        }
        const backlogInc = outcomes.length === 0 ? await incubateExistingSeeds(gDb, 2) : 0;
        if (outcomes.length > 0 || backlogInc > 0) engine.reload(true);

        stats.lastRunAt = new Date().toISOString();
        stats.lastCode = outcomes.length ? 'PROCESSED' : (backlogInc > 0 ? 'INCUBATED_BACKLOG' : 'WAITING_IDLE');
        stats.lastError = null;
        stats.lastMs = Date.now() - t0;
        if (outcomes.length || backlogInc) log(`[dejavu-worker] (${why}) 处理 ${outcomes.length} 场 · 存量孵化 ${backlogInc} 张 · 水位 ${newMark} · ${stats.lastMs}ms`);
        return { ok: true, code: stats.lastCode, processed: outcomes.length, incubated: backlogInc, outcomes, watermarkRowid: newMark, ms: stats.lastMs };
      } finally {
        try { gDb.close(); } catch {}
      }
    } catch (e) {
      stats.lastRunAt = new Date().toISOString();
      stats.lastCode = 'ERROR';
      stats.lastError = String(e?.message || e).slice(0, 200);
      stats.lastMs = Date.now() - t0;
      log('[dejavu-worker] 异常：' + stats.lastError);
      return { ok: false, code: 'ERROR', error: stats.lastError, ms: stats.lastMs };
    } finally {
      running = false;
    }
  }

  function start() {
    if (timer || stopped) return { started: false, reason: timer ? 'already' : 'stopped' };
    firstTimer = scheduler.setTimeout(() => {
      firstTimer = null;
      runOnce('first').catch(() => {});
    }, firstDelayMs);
    if (firstTimer && typeof firstTimer.unref === 'function') firstTimer.unref();
    timer = scheduler.setInterval(() => {
      runOnce('timer').catch(() => {});
    }, intervalSec * 1000);
    if (timer && typeof timer.unref === 'function') timer.unref();
    return { started: true, intervalSec, idleMinutes };
  }

  function stop() {
    stopped = true;
    if (firstTimer) {
      try { scheduler.clearTimeout(firstTimer); } catch {}
      firstTimer = null;
    }
    if (timer) {
      try { scheduler.clearInterval(timer); } catch {}
      timer = null;
    }
    return { stopped: true };
  }

  function view() {
    return {
      enabled: Boolean(timer),
      running,
      llmReady: llmAvailable(),
      intervalSec,
      idleMinutes,
      stats: { ...stats },
    };
  }

  return { start, stop, runOnce, view };
}
