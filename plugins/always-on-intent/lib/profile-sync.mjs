/**
 * Stratified Soul Memory Cold-Start Extractor & User-Editable Profile Store (v2.4).
 *
 * Core principle:
 * - Soul memory (DejaVu 3.0 belief_cards + optional IDENTITY.md boundaries + session active-hour rhythm)
 *   serves strictly as a zero-token COLD-START DRAFT, never a locked black box.
 * - Zero hardcoded personal or machine-specific paths: optional `identityPath` is resolved cleanly from
 *   host config / env / dataDir.
 * - Every profile entry is stored in `data/user-profile.json` and can be edited, toggled, locked
 *   (protected from re-sync overwrite), deleted, or manually added in the Workbench.
 */

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

const MAX_CARD_TEXT_CHARS = 115;

const INTERACTION_BOUNDARY_RE = /相处|关系|沟通|语音|TTS|节奏|打扰|主动性|勿扰|边界|底线|禁忌|偏好|语气|风格|隐私/;
const EVERYDAY_LIFE_RE = /宠物|猫|狗|植物|绿植|花草|阳台|喝茶|茶具|咖啡|饮食|做饭|烹饪|美食|烘焙|健身|减重|运动|作息|睡眠|生活|日常|家庭|养/;
const HOBBY_GAME_RE = /游戏|单机|网游|主机|电竞|RTS|RPG|动漫|番剧|电影|剧集|音乐|歌单|阅读|看书|摄影|旅行|手办|模型|绘画|乐器|兴趣|爱好/;
const TASK_ENV_RE = /硬件|显卡|GPU|显存|电脑|配置|内存|工作|职业|求职|学习|科研|写作|项目|开发|编程|代码|调试|MOD|远程|组网|办公|工具|软件|文档|协作|分工|效率/;
const INTERNAL_ENG_NOISE_RE = /(?:框架对比|前缀缓存|上下文压缩|上下文清理|内部架构|底层实现|代码重构|接口迁移|PR合并|测试用例|CI流水线)/;

function readJsonSafe(filePath) {
  try {
    if (!filePath || !fs.existsSync(filePath)) return null;
    return JSON.parse(fs.readFileSync(filePath, 'utf8').replace(/^\uFEFF/, ''));
  } catch {
    return null;
  }
}

function writeJsonAtomic(filePath, obj) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  const tmp = filePath + '.tmp';
  fs.writeFileSync(tmp, JSON.stringify(obj, null, 2), 'utf8');
  fs.renameSync(tmp, filePath);
}

function sanitizeLine(raw, maxChars = 140) {
  const s = String(raw || '')
    .replace(/[\u0000-\u001f\u007f]/g, ' ')
    .replace(/[<>＜＞]/g, '')
    .replace(/\s+/g, ' ')
    .trim();
  return s.length <= maxChars ? s : s.slice(0, maxChars - 1) + '…';
}

function classifyCardSection(card) {
  const txt = `${card.topic || ''} ${card.currentText || ''}`;
  if (INTERACTION_BOUNDARY_RE.test(txt)) return 'boundaries';
  if (EVERYDAY_LIFE_RE.test(txt)) return 'life_everyday';
  if (HOBBY_GAME_RE.test(txt)) return 'life_hobby';
  if (INTERNAL_ENG_NOISE_RE.test(txt)) return 'archive_low_prio';
  if (TASK_ENV_RE.test(txt)) return 'task_context';
  return 'archive_low_prio';
}

function scoreCard(card) {
  const kindBonus = card.cardKind === 'belief' ? 28 : 22;
  const confirms = Math.min(48, Number(card.confirmCount || 0) * 4);
  const recencyMs = Date.parse(card.updatedAt || '') || 0;
  const ageDays = recencyMs > 0 ? Math.max(0, (Date.now() - recencyMs) / 86_400_000) : 90;
  const recencyBonus = Math.max(0, 18 - ageDays * 0.3);
  return kindBonus + confirms + recencyBonus;
}

function extractSafeIdentityBoundaries(identityPath) {
  if (!identityPath || !fs.existsSync(identityPath)) return [];
  let raw = '';
  try {
    raw = fs.readFileSync(identityPath, 'utf8');
  } catch {
    return [];
  }
  const out = [];
  if (/不替.*定节奏|催.*越界|不要催睡|不催促/.test(raw)) {
    out.push({
      id: 'soul_id_no_pace_nag',
      section: 'boundaries',
      label: '不替用户定节奏（严禁催睡/催停）',
      value: '什么时候停、什么时候睡、推进节奏由用户自己决定；绝不因深夜在线或长时间使用电脑就说教催睡。',
      source: 'soul_cold_start',
      locked: false,
      enabled: true,
      provenance: 'IDENTITY.md:pace-boundary',
    });
  }
  if (/闲聊可以只是闲聊|不必每句话都|简洁|结论先行/.test(raw)) {
    out.push({
      id: 'soul_id_casual_chat',
      section: 'identity_tone',
      label: '说话风格与闲聊质感',
      value: '结论先行、句子简洁、自然平等，不必每次闲聊都落到任务建议上。',
      source: 'soul_cold_start',
      locked: false,
      enabled: true,
      provenance: 'IDENTITY.md:tone-style',
    });
  }
  if (/方向.*由.*定|分工/.test(raw)) {
    out.push({
      id: 'soul_id_role_division',
      section: 'task_context',
      label: '协作分工方式',
      value: '方向与取舍由用户决定，具体排查与执行由助手主动承担，沟通直白少堆术语。',
      source: 'soul_cold_start',
      locked: false,
      enabled: true,
      provenance: 'IDENTITY.md:role-division',
    });
  }
  return out;
}

function extractSessionRhythm(dataDir) {
  if (!dataDir) return null;
  const sessionsRoot = path.join(dataDir, 'sessions');
  if (!fs.existsSync(sessionsRoot)) return null;
  const hours = Array(24).fill(0);
  let counted = 0;
  try {
    const dirs = fs.readdirSync(sessionsRoot, { withFileTypes: true }).filter((d) => d.isDirectory());
    const stats = [];
    for (const d of dirs) {
      const fp = path.join(sessionsRoot, d.name, 'frames.jsonl');
      try {
        const st = fs.statSync(fp);
        stats.push(st.mtimeMs);
      } catch {}
    }
    stats.sort((a, b) => b - a);
    for (const ms of stats.slice(0, 200)) {
      const h = new Date(ms).getHours();
      if (h >= 0 && h < 24) {
        hours[h]++;
        counted++;
      }
    }
  } catch {
    return null;
  }
  if (counted < 10) return null;

  const bucketSum = (list) => list.reduce((acc, h) => acc + hours[h], 0);
  const lateNight = bucketSum([0, 1, 2, 3]);
  const morning = bucketSum([6, 7, 8, 9, 10, 11]);
  const noon = bucketSum([12, 13, 14]);
  const afternoon = bucketSum([15, 16, 17, 18]);
  const evening = bucketSum([19, 20, 21, 22, 23]);

  const peaks = [];
  if (noon / counted >= 0.15) peaks.push(`午间12-14点(${Math.round((noon / counted) * 100)}%)`);
  if (evening / counted >= 0.20) peaks.push(`晚间19-23点(${Math.round((evening / counted) * 100)}%)`);
  if (lateNight / counted >= 0.12) peaks.push(`深夜00-03点(${Math.round((lateNight / counted) * 100)}%)`);
  if (afternoon / counted >= 0.15) peaks.push(`下午15-18点(${Math.round((afternoon / counted) * 100)}%)`);
  if (morning / counted >= 0.15) peaks.push(`上午06-11点(${Math.round((morning / counted) * 100)}%)`);

  return {
    sampledSessions: counted,
    buckets: { lateNight, morning, noon, afternoon, evening },
    entry: {
      id: 'soul_rhythm_active_hours',
      section: 'schedule_rhythm',
      label: '实测活跃时段分布（来自 Soul 最近会话时间戳）',
      value: `近期 ${counted} 次会话高活跃段：${peaks.join('、') || '分布均匀'}。请尊重用户自身节奏，勿按常规作息催睡。`,
      source: 'soul_cold_start',
      locked: false,
      enabled: true,
      provenance: `soul:sessions-mtime(n=${counted})`,
    },
  };
}

export function buildStratifiedColdStart({
  cards = [],
  identityPath = '',
  dataDir = '',
  petBinding = {},
} = {}) {
  const active = (Array.isArray(cards) ? cards : []).filter(
    (c) => c && c.status === 'active' && String(c.currentText || '').trim().length >= 6 && String(c.topic || '').trim()
  );

  const buckets = {
    boundaries: [],
    life_everyday: [],
    life_hobby: [],
    task_context: [],
    archive_low_prio: [],
  };
  for (const c of active) {
    const sec = classifyCardSection(c);
    buckets[sec].push(c);
  }
  for (const k of Object.keys(buckets)) {
    buckets[k].sort((a, b) => scoreCard(b) - scoreCard(a));
  }

  const entries = [];
  const identityBounds = extractSafeIdentityBoundaries(identityPath);
  for (const e of identityBounds) {
    entries.push({ ...e, updatedAt: new Date().toISOString() });
  }

  const quotas = [
    ['boundaries', 'boundaries', 4],
    ['life_everyday', 'life_companion', 4],
    ['life_hobby', 'life_companion', 3],
    ['task_context', 'task_context', 5],
  ];
  for (const [bucketKey, targetSec, maxN] of quotas) {
    for (const c of buckets[bucketKey].slice(0, maxN)) {
      const slug = crypto.createHash('sha1').update(String(c.cardId || c.topic)).digest('hex').slice(0, 8);
      entries.push({
        id: `soul_dv_${slug}`,
        section: targetSec,
        label: sanitizeLine(c.topic, 32),
        value: sanitizeLine(c.currentText, MAX_CARD_TEXT_CHARS),
        source: 'soul_cold_start',
        locked: false,
        enabled: true,
        provenance: `dejavu:${c.cardId || c.topic} (c=${c.confirmCount || 0})`,
        updatedAt: new Date().toISOString(),
      });
    }
  }

  const rhythm = extractSessionRhythm(dataDir);
  if (rhythm && rhythm.entry) {
    entries.push({ ...rhythm.entry, updatedAt: new Date().toISOString() });
  }

  const lifeTotal = buckets.life_everyday.length + buckets.life_hobby.length;
  const taskTotal = buckets.task_context.length + buckets.archive_low_prio.length;
  const identityBoundCount = identityBounds.length;
  const taskScore = buckets.task_context.length > 0 ? Math.min(100, buckets.task_context.length * 14 + 16) : 0;
  const lifeScore = lifeTotal > 0 ? Math.min(100, lifeTotal * 12 + 12) : 0;
  const boundaryScore =
    identityBoundCount > 0 || buckets.boundaries.length > 0
      ? Math.min(100, (identityBoundCount > 0 ? 40 : 0) + buckets.boundaries.length * 15)
      : 0;
  const rhythmScore = rhythm ? Math.min(70, 25 + Math.round((rhythm.sampledSessions / 200) * 45)) : 0;

  const gaps = [];
  if (active.length === 0) {
    gaps.push('当前记忆库暂无可用既视感卡片（新用户 / 空白记忆库场景）：建议走「AI 引导冷启动」做 3~5 轮简短访谈生成初始画像，或在下方直接点「+ 新增画像条目」手填。');
  } else {
    if (rhythmScore < 75) {
      gaps.push('历史会话时间戳只能反映大致活跃时段，无法直接得知外出/居家或工作日/休息日的实时安排；建议结合离座或重启探针，并在下方画像按需补充你的在场习惯。');
    }
    gaps.push('长期记忆通常未覆盖到具体软件级别的显式勿扰边界（如全屏专注、娱乐勿扰、会议演示或后台长任务等），建议在「规则书维护台」通过置顶规则固定你的勿扰底线。');
    if (active.length < 4) {
      gaps.push(`当前可用既视感卡片较少（共 ${active.length} 张），冷启动画像覆盖有限；建议先通过 AI 访谈或在下方手动补充 2~3 条核心互动偏好与常驻边界。`);
    } else if (taskTotal > lifeTotal * 1.5 || lifeTotal > taskTotal * 1.5) {
      gaps.push(`当前既视感记忆中工作/任务向与生活/陪伴向卡片分布不均（任务相关 ${taskTotal} 张 vs 生活相关 ${lifeTotal} 张）；本地关键词分桶仅做初稿参考，更精准的语义提纯建议在冷启动阶段交给你的 AI 按操作手册完成。`);
    } else {
      gaps.push('既视感记忆已按「核心边界 / 生活陪伴 / 任务环境」做本地初稿分桶，后续可随时手动编辑、加锁防覆盖，或交给 AI 做一次语义精炼。');
    }
    const staleStatusCount = active.filter((c) => {
      const ms = Date.parse(c.updatedAt || '') || 0;
      return c.cardKind === 'status' && ms > 0 && Date.now() - ms > 14 * 86_400_000;
    }).length;
    if (staleStatusCount > 0) {
      gaps.push(`检测到 ${staleStatusCount} 张超过 14 天未更新的阶段性状态卡（如已结束的短期事务或旧日程），建议定期在下方核对，停用或编辑不再适用的条目。`);
    }
  }

  const memoryAudit = {
    totalActiveDejaVuCards: active.length,
    bucketCounts: {
      boundaries: buckets.boundaries.length,
      life_companion: lifeTotal,
      life_everyday: buckets.life_everyday.length,
      life_hobby: buckets.life_hobby.length,
      task_context: buckets.task_context.length,
      filtered_eng_noise: buckets.archive_low_prio.length,
    },
    hasIdentityMd: identityBoundCount > 0,
    sampledSessionHours: rhythm ? rhythm.sampledSessions : 0,
    scores: {
      task: taskScore,
      life: lifeScore,
      boundaries: boundaryScore,
      rhythm: rhythmScore,
    },
    verdict:
      lifeScore >= 70 && taskScore >= 80 && boundaryScore >= 70
        ? 'sufficient_for_cold_start_with_editable_overrides'
        : 'partial_cold_start_needs_manual_enrichment',
    gaps,
  };

  return { entries, memoryAudit, petBinding };
}

export function compileProfilePromptBlock(profileDoc) {
  const entries = (profileDoc && Array.isArray(profileDoc.entries) ? profileDoc.entries : []).filter(
    (e) => e && e.enabled !== false && String(e.value || '').trim()
  );
  const sectionLabels = [
    ['identity_tone', '互动风格'],
    ['boundaries', '核心边界（务必遵守）'],
    ['life_companion', '生活与陪伴兴趣'],
    ['task_context', '任务与本机环境'],
    ['schedule_rhythm', '作息与在场节奏'],
  ];
  const lines = [];
  for (const [sec, title] of sectionLabels) {
    const list = entries.filter((e) => e.section === sec);
    if (!list.length) continue;
    lines.push(`【${title}】`);
    for (const e of list) {
      const lockMark = e.locked ? '[用户锁定] ' : '';
      lines.push(`- ${lockMark}${sanitizeLine(e.label, 36)}：${sanitizeLine(e.value, 130)}`);
    }
  }
  if (!lines.length) {
    return '（用户画像当前为空，请仅遵循规则书与通用安全边界）';
  }
  return lines.join('\n');
}

function resolveIdentityPath(explicitPath, dataDir) {
  const candidates = [
    explicitPath,
    process.env.SOUL_IDENTITY_PATH || '',
    dataDir ? path.join(dataDir, 'IDENTITY.md') : '',
    dataDir ? path.join(dataDir, 'self', 'IDENTITY.md') : '',
  ].filter(Boolean);
  for (const c of candidates) {
    try {
      if (fs.existsSync(c)) return c;
    } catch {}
  }
  return '';
}

export function createProfileSync({
  dataDir = '',
  pluginDataDir,
  identityPath = '',
  getDejaVu = () => null,
  getStore = () => null,
  log = () => {},
}) {
  const profilePath = path.join(pluginDataDir, 'user-profile.json');
  const legacySnapshotPath = path.join(pluginDataDir, 'profile-snapshot.json');
  const resolvedIdentityPath = resolveIdentityPath(identityPath, dataDir);

  let profileDoc = readJsonSafe(profilePath) || {
    schema: 'agent-soul/always-on-editable-profile/v2.4',
    updatedAt: null,
    lastSoulSyncAt: null,
    entries: [],
    dismissedIds: [],
    pendingSuggestions: [],
    memoryAudit: null,
    petSessionId: null,
    hash: '',
    promptBlock: '',
  };

  function readPetBinding() {
    const petPrefs = dataDir ? (readJsonSafe(path.join(dataDir, 'pet-prefs.json')) || {}) : {};
    const compPrefs = dataDir ? (readJsonSafe(path.join(dataDir, 'companion-prefs.json')) || {}) : {};
    return {
      petSessionId:
        typeof petPrefs.sessionId === 'string' && petPrefs.sessionId.trim()
          ? petPrefs.sessionId.trim()
          : null,
      hideOnFullscreen: petPrefs.hideOnFullscreen !== false,
      companionPace: compPrefs?.watch?.desktop?.pace || 'normal',
    };
  }

  async function loadAllDejaVuCards() {
    const dv = getDejaVu();
    try {
      if (dv && dv.engine && typeof dv.engine.getActiveCards === 'function') {
        return { source: 'dejavu_engine', cards: dv.engine.getActiveCards() || [] };
      }
      if (dv && typeof dv.listCards === 'function') {
        return { source: 'dejavu_service', cards: dv.listCards() || [] };
      }
    } catch (e) {
      log(`读取既视感内存卡片失败，回退只读库：${String(e?.message || e)}`, 'warn');
    }

    const dbPath = (dv && dv.dbPath) || (dataDir ? path.join(dataDir, 'echo-graph.db') : '');
    if (!dbPath || !fs.existsSync(dbPath)) return { source: 'none', cards: [] };
    try {
      const mod = await import('node:sqlite');
      const db = new mod.DatabaseSync(dbPath, { readOnly: true });
      try {
        const rows = db
          .prepare(
            `SELECT card_id AS cardId, topic, scope, card_kind AS cardKind, status, current_text AS currentText,
                    confirm_count AS confirmCount, updated_at AS updatedAt
             FROM belief_cards
             WHERE status = 'active'
             ORDER BY confirm_count DESC, updated_at DESC
             LIMIT 100`
          )
          .all();
        return { source: 'dejavu_belief_cards_ro', cards: rows || [] };
      } finally {
        try { db.close(); } catch {}
      }
    } catch (e) {
      log(`只读读取 belief_cards 失败：${String(e?.message || e)}`, 'warn');
      return { source: 'unavailable', cards: [] };
    }
  }

  function saveDoc() {
    profileDoc.promptBlock = compileProfilePromptBlock(profileDoc);
    profileDoc.hash = crypto.createHash('sha256').update(profileDoc.promptBlock).digest('hex').slice(0, 16);
    profileDoc.updatedAt = new Date().toISOString();
    profileDoc.updatedAtMs = Date.now();
    try {
      writeJsonAtomic(profilePath, profileDoc);
      writeJsonAtomic(legacySnapshotPath, {
        schema: 'agent-soul/always-on-profile-snapshot/v2.4',
        updatedAt: profileDoc.updatedAt,
        hash: profileDoc.hash,
        petSessionId: profileDoc.petSessionId,
        memorySource: profileDoc.memorySource || 'editable_profile',
        totalActiveCards: profileDoc.memoryAudit?.totalActiveDejaVuCards || 0,
        selectedCards: profileDoc.entries.filter((e) => e.enabled).map((e) => ({
          id: e.id,
          section: e.section,
          topic: e.label,
          summary: e.value,
          locked: e.locked,
          source: e.source,
        })),
        promptBlock: profileDoc.promptBlock,
      });
    } catch (e) {
      log(`保存可编辑用户画像失败：${String(e?.message || e)}`, 'warn');
    }
    return profileDoc;
  }

  async function refresh({ resetUserEdits = false } = {}) {
    const binding = readPetBinding();
    const { source, cards } = await loadAllDejaVuCards();
    const { entries: freshColdStart, memoryAudit } = buildStratifiedColdStart({
      cards,
      identityPath: resolvedIdentityPath,
      dataDir,
      petBinding: binding,
    });

    if (resetUserEdits) {
      profileDoc.entries = freshColdStart;
      profileDoc.dismissedIds = [];
    } else {
      const dismissed = new Set(Array.isArray(profileDoc.dismissedIds) ? profileDoc.dismissedIds : []);
      const existingById = new Map((profileDoc.entries || []).map((e) => [e.id, e]));
      const merged = [];
      const keptIds = new Set();

      for (const old of profileDoc.entries || []) {
        if (old.locked || old.source === 'user_edited') {
          merged.push(old);
          keptIds.add(old.id);
        }
      }
      for (const item of freshColdStart) {
        if (keptIds.has(item.id) || dismissed.has(item.id)) continue;
        const prev = existingById.get(item.id);
        merged.push(prev ? { ...item, enabled: prev.enabled, locked: prev.locked } : item);
        keptIds.add(item.id);
      }
      profileDoc.entries = merged;
    }

    profileDoc.memorySource = source;
    profileDoc.memoryAudit = memoryAudit;
    profileDoc.petSessionId = binding.petSessionId;
    profileDoc.lastSoulSyncAt = new Date().toISOString();
    return saveDoc();
  }

  function upsertEntry({ id, section, label, value, locked = true, enabled = true } = {}) {
    const validSections = new Set(['identity_tone', 'boundaries', 'life_companion', 'task_context', 'schedule_rhythm']);
    const sec = validSections.has(section) ? section : 'life_companion';
    const cleanLabel = sanitizeLine(label, 40);
    const cleanValue = sanitizeLine(value, 160);
    if (!cleanLabel || !cleanValue) throw new Error('画像条目名称与内容不能为空');

    const entryId =
      id && String(id).trim()
        ? String(id).trim().slice(0, 48)
        : `user_prof_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 6)}`;

    const idx = profileDoc.entries.findIndex((e) => e.id === entryId);
    const next = {
      id: entryId,
      section: sec,
      label: cleanLabel,
      value: cleanValue,
      source: 'user_edited',
      locked: Boolean(locked),
      enabled: Boolean(enabled),
      provenance: idx >= 0 ? profileDoc.entries[idx].provenance || 'user_workbench' : 'user_workbench',
      updatedAt: new Date().toISOString(),
    };
    if (idx >= 0) profileDoc.entries[idx] = next;
    else profileDoc.entries.unshift(next);
    profileDoc.dismissedIds = (profileDoc.dismissedIds || []).filter((x) => x !== entryId);
    return saveDoc();
  }

  function toggleEntry(id, { enabled, locked } = {}) {
    const target = (profileDoc.entries || []).find((e) => e.id === id);
    if (!target) throw new Error(`未找到画像条目: ${id}`);
    if (typeof enabled === 'boolean') target.enabled = enabled;
    if (typeof locked === 'boolean') target.locked = locked;
    target.updatedAt = new Date().toISOString();
    return saveDoc();
  }

  function deleteEntry(id) {
    const before = (profileDoc.entries || []).length;
    profileDoc.entries = (profileDoc.entries || []).filter((e) => e.id !== id);
    if (profileDoc.entries.length === before) throw new Error(`未找到画像条目: ${id}`);
    if (String(id).startsWith('soul_')) {
      const set = new Set(profileDoc.dismissedIds || []);
      set.add(id);
      profileDoc.dismissedIds = [...set];
    }
    return saveDoc();
  }

  function addModelSuggestion({ section, label, value, rationale = '' } = {}) {
    const cleanLabel = sanitizeLine(label, 40);
    const cleanValue = sanitizeLine(value, 160);
    if (!cleanLabel || !cleanValue) return null;
    const list = Array.isArray(profileDoc.pendingSuggestions) ? profileDoc.pendingSuggestions : [];
    const sug = {
      id: `sug_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 5)}`,
      section: section || 'life_companion',
      label: cleanLabel,
      value: cleanValue,
      rationale: sanitizeLine(rationale, 120),
      createdAt: new Date().toISOString(),
    };
    list.push(sug);
    profileDoc.pendingSuggestions = list.slice(-12);
    saveDoc();
    return sug;
  }

  function resolveSuggestion(id, action) {
    const list = Array.isArray(profileDoc.pendingSuggestions) ? profileDoc.pendingSuggestions : [];
    const idx = list.findIndex((x) => x.id === id);
    if (idx < 0) throw new Error(`未找到画像建议: ${id}`);
    const [sug] = list.splice(idx, 1);
    profileDoc.pendingSuggestions = list;
    if (action === 'accept') {
      return upsertEntry({
        section: sug.section,
        label: sug.label,
        value: sug.value,
        locked: false,
        enabled: true,
      });
    }
    return saveDoc();
  }

  function getSnapshot() {
    if (!profileDoc.promptBlock && profileDoc.entries.length) {
      saveDoc();
    }
    return profileDoc;
  }

  return {
    refresh,
    getSnapshot,
    readPetBinding,
    upsertEntry,
    toggleEntry,
    deleteEntry,
    addModelSuggestion,
    resolveSuggestion,
  };
}
