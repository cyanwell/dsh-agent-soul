// plugins/tieba-soul/lib/learner.mjs
// 贴吧语料学习与风格归档引擎：
// - 每个学习档案（profile）拥有完全独立的目录（corpus/latest/digest/stats/style.md/pending/ledger.json）
// - 关闭学习时绝不写入任何文件（由调用方和本模块双重守门）
// - style.md 写入前必须经过提案审批；已写入条目带确定性锚点，支持精确撤销与来源追踪

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';

const COST_PER_1K_TOKENS_CNY = 0.0005; // 速读摘要参考单价（元 / 千 token）
const PROPOSAL_ID_RE = /^prop-\d{8}-\d{6}-[0-9a-f]{6}$/;

function isValidProposalId(proposalId) {
  return PROPOSAL_ID_RE.test(String(proposalId || '').trim());
}

function resolvePendingFile(pendingDir, proposalId) {
  const id = String(proposalId || '').trim();
  if (!isValidProposalId(id)) return null;
  const base = path.resolve(pendingDir);
  const full = path.resolve(base, `${id}.json`);
  if (!full.startsWith(base + path.sep)) return null;
  return { id, file: full };
}

function escapeHtmlComments(str) {
  return String(str || '').replace(/<!--/g, '< !--').replace(/-->/g, '-- >');
}

function sanitizeProfileId(profileId) {
  const id = String(profileId || 'normal')
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9_-]/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 48);
  return id || 'normal';
}

export function profileDataDirOf(pluginDataDir, profileId) {
  return path.join(pluginDataDir, 'profiles', sanitizeProfileId(profileId));
}

function ensureProfileDirs(pluginDataDir, profileId) {
  const root = profileDataDirOf(pluginDataDir, profileId);
  const corpusDir = path.join(root, 'corpus');
  const pendingDir = path.join(root, 'pending');
  fs.mkdirSync(corpusDir, { recursive: true });
  fs.mkdirSync(pendingDir, { recursive: true });
  return { root, corpusDir, pendingDir };
}

function formatDateParts(date = new Date()) {
  const pad = (n) => String(n).padStart(2, '0');
  const day = `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
  const hm = `${pad(date.getHours())}${pad(date.getMinutes())}${pad(date.getSeconds())}`;
  const stamp = `${day} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
  return { day, hm, stamp };
}

function cleanText(raw) {
  return String(raw || '').replace(/\r\n/g, '\n').replace(/\s+/g, ' ').trim();
}

function extractPostRows(item) {
  const raw = item?.posts?.items || item?.posts?.posts || item?.posts?.data?.items || [];
  return Array.isArray(raw) ? raw : [];
}

function extractCommentRows(item) {
  const raw = item?.comments || [];
  return Array.isArray(raw) ? raw : [];
}

function estimateTokens(charCount) {
  return Math.max(0, Math.round(Number(charCount || 0) * 0.6));
}

function estimateCostCny(tokens) {
  return Number(((Number(tokens || 0) / 1000) * COST_PER_1K_TOKENS_CNY).toFixed(6));
}

function analyzeUtterances(items) {
  const sentences = [];
  let floorTotal = 0;
  let commentTotal = 0;
  const forumCounts = new Map();

  for (const item of items) {
    const forum = String(item?.forum || '未知');
    forumCounts.set(forum, (forumCounts.get(forum) || 0) + 1);
    const title = cleanText(item?.thread?.title);
    if (title) sentences.push(title);

    const posts = extractPostRows(item);
    floorTotal += posts.length;
    for (const p of posts) {
      const t = cleanText(p?.text || p?.content);
      if (t) sentences.push(t);
    }

    const comments = extractCommentRows(item);
    commentTotal += comments.length;
    for (const c of comments) {
      const t = cleanText(c?.text || c?.content);
      if (t) sentences.push(t);
    }
  }

  const lengths = sentences.map((s) => s.length).sort((a, b) => a - b);
  const totalChars = lengths.reduce((a, b) => a + b, 0);
  const avgLen = lengths.length ? Number((totalChars / lengths.length).toFixed(1)) : 0;
  const medianLen = lengths.length ? lengths[Math.floor(lengths.length / 2)] : 0;
  const longCount = lengths.filter((n) => n > 100).length;
  const longRatio = lengths.length ? Number(((longCount / lengths.length) * 100).toFixed(1)) : 0;
  const qCount = sentences.filter((s) => /[?？吗嘛呢呀]$/.test(s)).length;
  const questionRatio = sentences.length ? Number(((qCount / sentences.length) * 100).toFixed(1)) : 0;

  // 最短整条发言（2~8 字黑话/接话候选）
  const shortMap = new Map();
  for (const s of sentences) {
    if (s.length >= 2 && s.length <= 8 && !/^https?:\/\//i.test(s)) {
      shortMap.set(s, (shortMap.get(s) || 0) + 1);
    }
  }
  const shortCandidates = [...shortMap.entries()]
    .sort((a, b) => b[1] - a[1] || a[0].length - b[0].length)
    .slice(0, 15)
    .map(([text, count]) => ({ text, count }));

  // 2~3 字高频中文词组
  const ngramMap = new Map();
  const stopRe = /[的了是在我你他她它们这就也都还很要会能有没不]/;
  for (const s of sentences) {
    const chunks = s.match(/[\u4e00-\u9fa5]{2,}/g) || [];
    for (const chunk of chunks) {
      for (const n of [2, 3]) {
        for (let i = 0; i <= chunk.length - n; i++) {
          const g = chunk.slice(i, i + n);
          if (stopRe.test(g[0]) && stopRe.test(g[g.length - 1])) continue;
          ngramMap.set(g, (ngramMap.get(g) || 0) + 1);
        }
      }
    }
  }
  const topTerms = [...ngramMap.entries()]
    .filter(([, c]) => c >= 2)
    .sort((a, b) => b[1] - a[1])
    .slice(0, 20)
    .map(([term, count]) => ({ term, count }));

  return {
    threadCount: items.length,
    floorCount: floorTotal,
    commentCount: commentTotal,
    utteranceCount: sentences.length,
    totalChars,
    avgLen,
    medianLen,
    longRatio,
    questionRatio,
    forums: [...forumCounts.entries()].map(([fname, count]) => ({ fname, count })),
    shortCandidates,
    topTerms,
  };
}

function buildFullMarkdown(profileId, profileName, stamp, items) {
  const lines = [`# 贴吧完整语料归档 · ${profileName} (${profileId}) · ${stamp}`, ''];
  items.forEach((item, idx) => {
    const t = item.thread || {};
    const tid = t.tid || '';
    const url = tid ? `https://tieba.baidu.com/p/${tid}` : '';
    const posts = extractPostRows(item);
    const comments = extractCommentRows(item);
    lines.push(`## ${idx + 1}. [${item.forum || '未知'}] ${cleanText(t.title) || '(无标题)'}`);
    lines.push(`${url} · 来源: ${item.source === 'random' ? '随机池' : '加权采样'} · 已读 ${posts.length} 层 / ${comments.length} 条楼中楼`);
    lines.push('');
    posts.forEach((p, i) => {
      const floor = p.floor ?? (i + 1);
      const author = cleanText(p.author || p.user_name || p.nick_name) || '匿名';
      const text = cleanText(p.text || p.content) || '(无文本)';
      lines.push(`${floor}楼 ${author}：${text}`);
    });
    if (comments.length > 0) {
      lines.push('');
      lines.push(`—— 楼中楼（${comments.length} 条）——`);
      for (const c of comments) {
        const author = cleanText(c.author || c.user_name || c.nick_name) || '匿名';
        const text = cleanText(c.text || c.content) || '(无文本)';
        lines.push(`- ${author}：${text}`);
      }
    }
    lines.push('');
  });
  return lines.join('\n');
}

function buildDigestMarkdown(profileId, profileName, stamp, items) {
  const lines = [`# 贴吧语料速读 · ${profileName} (${profileId}) · ${stamp}`, ''];
  items.forEach((item, idx) => {
    const t = item.thread || {};
    const tid = t.tid || '';
    const url = tid ? `https://tieba.baidu.com/p/${tid}` : '';
    const posts = extractPostRows(item);
    const comments = extractCommentRows(item);
    lines.push(`## ${idx + 1}. [${item.forum || '未知'}] ${cleanText(t.title) || '(无标题)'}`);
    lines.push(`${url} · 总 ${posts.length} 层 / ${comments.length} 条楼中楼`);
    for (const p of posts.slice(0, 8)) {
      const floor = p.floor ?? '';
      const author = cleanText(p.author || p.user_name || p.nick_name) || '匿名';
      const text = cleanText(p.text || p.content).slice(0, 180) || '(无文本)';
      lines.push(`${floor ? floor + '楼 ' : ''}${author}：${text}`);
    }
    if (comments.length > 0) {
      lines.push(`—— 楼中楼抽样 ${Math.min(8, comments.length)}/${comments.length} ——`);
      for (const c of comments.slice(0, 8)) {
        const author = cleanText(c.author || c.user_name || c.nick_name) || '匿名';
        const text = cleanText(c.text || c.content).slice(0, 120) || '(无文本)';
        lines.push(`- ${author}：${text}`);
      }
    }
    lines.push('');
  });
  return lines.join('\n');
}

function buildStatsMarkdown(profileId, profileName, day, items, stats) {
  const lines = [
    `# 说话特征 · ${profileName} (${profileId}) · ${day}`,
    '',
    `帖子 ${stats.threadCount} 条 · 楼层 ${stats.floorCount} · 楼中楼 ${stats.commentCount} · 总字数 ${stats.totalChars.toLocaleString('en-US')}`,
    '',
    '**这轮看了哪些吧**',
    ...items.map((it) => `- [${it.forum || '未知'}] ${cleanText(it?.thread?.title) || '(无标题)'} (tid: ${it?.thread?.tid || '—'})`),
    '',
    '**句子长度**',
    `平均 ${stats.avgLen} 字 · 中位 ${stats.medianLen} 字 · 超过 100 字的长文占 ${stats.longRatio}%`,
    `以问句/疑问语气结尾的占 ${stats.questionRatio}%`,
    '',
    '**最短整条发言（黑话/短接话候选）**',
    stats.shortCandidates.length
      ? stats.shortCandidates.map((x) => `${x.text}×${x.count}`).join('、')
      : '（本轮暂无显著短接话候选）',
    '',
    '**高频词（2~3 字）**',
    stats.topTerms.length
      ? stats.topTerms.map((x) => `${x.term}×${x.count}`).join('、')
      : '（本轮暂无高频重复词）',
    '',
    '> 读速读版与特征统计即可，细节可回查本档案的 latest.md。',
  ];
  return lines.join('\n');
}

function buildStyleObservationMarkdown(proposal) {
  const lines = [
    `### ${proposal.createdAt.slice(0, 16).replace('T', ' ')} · 批次 \`${proposal.proposalId}\``,
    '',
    `- **样本概况**：${proposal.stats.threadCount} 帖 / ${proposal.stats.floorCount} 楼层 / ${proposal.stats.commentCount} 楼中楼（句长中位 ${proposal.stats.medianLen} 字，问句占比 ${proposal.stats.questionRatio}%）`,
  ];
  if (proposal.stats.shortCandidates.length) {
    lines.push(
      `- **短接话/黑话样本**：${proposal.stats.shortCandidates.slice(0, 8).map((x) => `「${x.text}」×${x.count}`).join('、')}`,
    );
  }
  if (proposal.stats.topTerms.length) {
    lines.push(
      `- **高频表达**：${proposal.stats.topTerms.slice(0, 10).map((x) => `${x.term}×${x.count}`).join('、')}`,
    );
  }
  lines.push('- **来源追踪**：');
  for (const src of proposal.sources) {
    lines.push(`  - [${escapeHtmlComments(src.forum)}吧] ${escapeHtmlComments(src.title || '(无标题)')} — ${escapeHtmlComments(src.url || ('tid:' + src.tid))}`);
  }
  return escapeHtmlComments(lines.join('\n'));
}

function readLedger(root) {
  const file = path.join(root, 'ledger.json');
  try {
    const parsed = JSON.parse(fs.readFileSync(file, 'utf8'));
    if (parsed && Array.isArray(parsed.entries)) return parsed;
  } catch {}
  return {
    version: 1,
    totals: { runs: 0, fullTokens: 0, digestTokens: 0, estimatedCostCny: 0 },
    entries: [],
  };
}

function writeLedger(root, ledger) {
  fs.writeFileSync(path.join(root, 'ledger.json'), JSON.stringify(ledger, null, 2), 'utf8');
}

function readPendingProposals(pendingDir) {
  if (!fs.existsSync(pendingDir)) return [];
  const files = fs.readdirSync(pendingDir).filter((f) => f.endsWith('.json'));
  const list = [];
  for (const f of files) {
    try {
      const obj = JSON.parse(fs.readFileSync(path.join(pendingDir, f), 'utf8'));
      if (obj && obj.proposalId) list.push(obj);
    } catch {}
  }
  return list.sort((a, b) => String(b.createdAt || '').localeCompare(String(a.createdAt || '')));
}

/**
 * 执行一次语料学习归档（归档 corpus/latest/digest/stats 并生成待审批的 style.md 提案）。
 * 绝不直接改写 style.md；必须调用 approveStyleProposal 审批后才写入。
 */
export function recordLearningBatch({
  pluginDataDir,
  profileId,
  profileName,
  items = [],
  now = new Date(),
}) {
  const safeId = sanitizeProfileId(profileId);
  const displayName = String(profileName || safeId);
  const { root, corpusDir, pendingDir } = ensureProfileDirs(pluginDataDir, safeId);
  const { day, hm, stamp } = formatDateParts(now);
  const dayDir = path.join(corpusDir, day);
  fs.mkdirSync(dayDir, { recursive: true });

  const proposalId = `prop-${day.replace(/-/g, '')}-${hm}-${crypto.randomBytes(3).toString('hex')}`;
  const stats = analyzeUtterances(items);
  const fullMd = buildFullMarkdown(safeId, displayName, stamp, items);
  const digestMd = buildDigestMarkdown(safeId, displayName, stamp, items);
  const statsMd = buildStatsMarkdown(safeId, displayName, day, items, stats);

  const baseName = `${hm}-${proposalId.slice(-6)}`;
  const corpusFile = path.join(dayDir, `${baseName}.md`);
  const digestFile = path.join(dayDir, `${baseName}.digest.md`);
  const statsFile = path.join(dayDir, `${baseName}.stats.md`);

  fs.writeFileSync(corpusFile, fullMd, 'utf8');
  fs.writeFileSync(digestFile, digestMd, 'utf8');
  fs.writeFileSync(statsFile, statsMd, 'utf8');

  fs.writeFileSync(path.join(root, 'latest.md'), fullMd, 'utf8');
  fs.writeFileSync(path.join(root, 'latest.digest.md'), digestMd, 'utf8');
  fs.writeFileSync(path.join(root, 'latest.stats.md'), statsMd, 'utf8');

  const fullChars = fullMd.length;
  const digestChars = digestMd.length;
  const fullTokens = estimateTokens(fullChars);
  const digestTokens = estimateTokens(digestChars);
  const estimatedCostCny = estimateCostCny(digestTokens);
  const fullReadCostCny = estimateCostCny(fullTokens);

  const sources = items.map((it) => {
    const tid = String(it?.thread?.tid || '');
    return {
      forum: String(it?.forum || '未知'),
      source: it?.source === 'random' ? 'random' : 'weighted',
      tid,
      title: cleanText(it?.thread?.title).slice(0, 120),
      url: tid ? `https://tieba.baidu.com/p/${tid}` : '',
      floorsCount: extractPostRows(it).length,
      commentsCount: extractCommentRows(it).length,
    };
  });

  const cost = {
    fullChars,
    digestChars,
    fullTokens,
    digestTokens,
    estimatedCostCny,
    fullReadCostCny,
    savedTokens: Math.max(0, fullTokens - digestTokens),
  };

  const proposal = {
    proposalId,
    profileId: safeId,
    profileName: displayName,
    createdAt: now.toISOString(),
    status: 'pending',
    sources,
    stats,
    cost,
    files: {
      corpus: corpusFile,
      digest: digestFile,
      stats: statsFile,
      latest: path.join(root, 'latest.md'),
      latestDigest: path.join(root, 'latest.digest.md'),
      latestStats: path.join(root, 'latest.stats.md'),
    },
    previewMarkdown: '',
  };
  proposal.previewMarkdown = buildStyleObservationMarkdown(proposal);

  fs.writeFileSync(
    path.join(pendingDir, `${proposalId}.json`),
    JSON.stringify(proposal, null, 2),
    'utf8',
  );

  const ledger = readLedger(root);
  ledger.totals.runs = (ledger.totals.runs || 0) + 1;
  ledger.totals.fullTokens = (ledger.totals.fullTokens || 0) + fullTokens;
  ledger.totals.digestTokens = (ledger.totals.digestTokens || 0) + digestTokens;
  ledger.totals.estimatedCostCny = Number(
    ((ledger.totals.estimatedCostCny || 0) + estimatedCostCny).toFixed(6),
  );
  ledger.entries.unshift({
    proposalId,
    profileId: safeId,
    createdAt: proposal.createdAt,
    status: 'pending',
    sources,
    cost,
    files: { corpus: corpusFile, digest: digestFile, stats: statsFile },
    approvedAt: null,
    revokedAt: null,
  });
  ledger.entries = ledger.entries.slice(0, 200);
  writeLedger(root, ledger);

  return { proposal, ledgerTotals: ledger.totals };
}

/**
 * 审批通过待写提案，按确定性锚点追加写入该档案专属的 style.md。
 */
export function approveStyleProposal({ pluginDataDir, profileId, proposalId, learningEnabled = true }) {
  if (!learningEnabled) {
    return { ok: false, code: 'LEARNING_DISABLED', error: '语料学习开关已关闭，禁止审批写入 style.md' };
  }
  const safeId = sanitizeProfileId(profileId);
  const root = profileDataDirOf(pluginDataDir, safeId);
  const pendingDir = path.join(root, 'pending');
  const resolved = resolvePendingFile(pendingDir, proposalId);
  if (!resolved) {
    return { ok: false, code: 'INVALID_PROPOSAL_ID', error: '提案 ID 格式无效' };
  }
  if (!fs.existsSync(resolved.file)) {
    return { ok: false, code: 'PROPOSAL_NOT_FOUND', error: '未找到对应的待审批提案' };
  }
  ensureProfileDirs(pluginDataDir, safeId);
  const proposal = JSON.parse(fs.readFileSync(resolved.file, 'utf8'));
  const stylePath = path.join(root, 'style.md');
  if (!fs.existsSync(stylePath)) {
    const header = [
      `# 贴吧说话观察（档案：${escapeHtmlComments(proposal.profileName || safeId)}）`,
      '',
      '> 本文件仅归属当前学习档案，与其他档案完全隔离。每条写入均经人工审批并保留来源追踪，支持一键撤销。',
      '',
    ].join('\n');
    fs.writeFileSync(stylePath, header, 'utf8');
  }

  const tidList = (proposal.sources || []).map((s) => s.tid).filter(Boolean).join(',');
  const approvedAt = new Date().toISOString();
  const block = [
    '',
    `<!-- tieba-entry:start id="${resolved.id}" at="${approvedAt}" sources="${escapeHtmlComments(tidList)}" -->`,
    escapeHtmlComments(proposal.previewMarkdown || buildStyleObservationMarkdown(proposal)),
    `<!-- tieba-entry:end id="${resolved.id}" -->`,
    '',
  ].join('\n');

  fs.appendFileSync(stylePath, block, 'utf8');
  try { fs.unlinkSync(resolved.file); } catch {}

  const ledger = readLedger(root);
  const entry = ledger.entries.find((e) => e.proposalId === resolved.id);
  if (entry) {
    entry.status = 'approved';
    entry.approvedAt = approvedAt;
  } else {
    ledger.entries.unshift({
      proposalId: resolved.id,
      profileId: safeId,
      createdAt: proposal.createdAt,
      status: 'approved',
      sources: proposal.sources || [],
      cost: proposal.cost || null,
      approvedAt,
      revokedAt: null,
    });
  }
  writeLedger(root, ledger);

  return {
    ok: true,
    proposalId: resolved.id,
    profileId: safeId,
    stylePath,
    approvedAt,
    proposal,
  };
}

/**
 * 拒绝待审批提案（不写入 style.md）。
 */
export function rejectStyleProposal({ pluginDataDir, profileId, proposalId }) {
  const safeId = sanitizeProfileId(profileId);
  const root = profileDataDirOf(pluginDataDir, safeId);
  const pendingDir = path.join(root, 'pending');
  const resolved = resolvePendingFile(pendingDir, proposalId);
  if (!resolved) {
    return { ok: false, code: 'INVALID_PROPOSAL_ID', error: '提案 ID 格式无效' };
  }
  if (!fs.existsSync(resolved.file)) {
    return { ok: false, code: 'PROPOSAL_NOT_FOUND', error: '未找到对应的待审批提案' };
  }
  try { fs.unlinkSync(resolved.file); } catch {}

  const ledger = readLedger(root);
  const entry = ledger.entries.find((e) => e.proposalId === resolved.id);
  if (entry) {
    entry.status = 'rejected';
    entry.revokedAt = new Date().toISOString();
  }
  writeLedger(root, ledger);

  return { ok: true, proposalId: resolved.id, profileId: safeId, status: 'rejected' };
}

/**
 * 撤销已写入 style.md 的指定批次条目，并保留来源追踪审计记录。
 */
export function revokeStyleEntry({ pluginDataDir, profileId, proposalId }) {
  const safeId = sanitizeProfileId(profileId);
  const id = String(proposalId || '').trim();
  if (!isValidProposalId(id)) {
    return { ok: false, code: 'INVALID_PROPOSAL_ID', error: '提案 ID 格式无效' };
  }
  const root = profileDataDirOf(pluginDataDir, safeId);
  const stylePath = path.join(root, 'style.md');
  if (!fs.existsSync(stylePath)) {
    return { ok: false, code: 'STYLE_FILE_NOT_FOUND', error: '当前档案尚未生成 style.md' };
  }
  const escapedId = id.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const blockRe = new RegExp(
    `\\r?\\n?<!-- tieba-entry:start id="${escapedId}"[^>]*-->[\\s\\S]*?<!-- tieba-entry:end id="${escapedId}" -->\\r?\\n?`,
    'g',
  );
  const original = fs.readFileSync(stylePath, 'utf8');
  if (!blockRe.test(original)) {
    return { ok: false, code: 'ENTRY_NOT_FOUND', error: '在 style.md 中未找到该批次条目，可能已撤销' };
  }
  const updated = original.replace(blockRe, '\n').replace(/\n{3,}/g, '\n\n');
  fs.writeFileSync(stylePath, updated, 'utf8');

  const revokedAt = new Date().toISOString();
  const ledger = readLedger(root);
  const entry = ledger.entries.find((e) => e.proposalId === id);
  if (entry) {
    entry.status = 'revoked';
    entry.revokedAt = revokedAt;
  }
  writeLedger(root, ledger);

  return { ok: true, proposalId: id, profileId: safeId, stylePath, revokedAt };
}

/**
 * 读取指定学习档案的只读学习视图（待审批提案、style.md 预览、最新摘要/统计、成本与来源账本）。
 */
export function getProfileLearningOverview({ pluginDataDir, profileId }) {
  const safeId = sanitizeProfileId(profileId);
  const root = profileDataDirOf(pluginDataDir, safeId);
  const pendingDir = path.join(root, 'pending');
  const stylePath = path.join(root, 'style.md');
  const latestDigestPath = path.join(root, 'latest.digest.md');
  const latestStatsPath = path.join(root, 'latest.stats.md');

  const readPreview = (filePath, maxLen = 6000) => {
    try {
      if (!fs.existsSync(filePath)) return '';
      const text = fs.readFileSync(filePath, 'utf8');
      return text.length > maxLen ? text.slice(-maxLen) : text;
    } catch {
      return '';
    }
  };

  const ledger = readLedger(root);
  const pending = readPendingProposals(pendingDir);

  return {
    profileId: safeId,
    profileDir: root,
    hasStyleMd: fs.existsSync(stylePath),
    stylePath,
    stylePreview: readPreview(stylePath, 8000),
    latestDigestPreview: readPreview(latestDigestPath, 4000),
    latestStatsPreview: readPreview(latestStatsPath, 3000),
    pendingProposals: pending,
    ledgerEntries: ledger.entries.slice(0, 50),
    totals: ledger.totals,
  };
}
