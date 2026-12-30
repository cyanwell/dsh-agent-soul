// plugins/tieba-soul/lib/memory-sync.mjs
// 贴吧已审批语料风格 → Soul / AuraBot 记忆层受控同步器：
// - 仅允许 styleTarget === 'normal' 的档案同步，严格隔离孙吧（sun-only）等特定档案
// - 每条同步均绑定确定性 ID（tieba-style-<proposalId>）与 HTML 注释锚点，支持一键精确撤回
// - 原子写盘，绝不破坏 aurabot/memories.json 中已有的其他记忆条目

import fs from 'node:fs';
import path from 'node:path';

const PROPOSAL_ID_RE = /^prop-\d{8}-\d{6}-[0-9a-f]{6}$/;

function writeAtomicUtf8(filePath, content) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  const tmp = `${filePath}.tmp.${process.pid}.${Date.now()}`;
  fs.writeFileSync(tmp, content, 'utf8');
  fs.renameSync(tmp, filePath);
}

function escapeHtmlComments(str) {
  return String(str || '').replace(/<!--/g, '< !--').replace(/-->/g, '-- >');
}

function buildCompactMemoryText(proposal) {
  const stats = proposal?.stats || {};
  const parts = [`[贴吧观察·${proposal.profileName || proposal.profileId}]`];
  if (Array.isArray(stats.shortCandidates) && stats.shortCandidates.length) {
    parts.push('常见短表达：' + stats.shortCandidates.slice(0, 6).map((x) => `「${x.text}」`).join('、'));
  }
  if (Array.isArray(stats.topTerms) && stats.topTerms.length) {
    parts.push('高频词：' + stats.topTerms.slice(0, 8).map((x) => x.term).join('、'));
  }
  const forums = [...new Set((proposal?.sources || []).map((s) => s.forum).filter(Boolean))];
  if (forums.length) {
    parts.push(`来源贴吧：${forums.join('、')}（共 ${stats.threadCount || (proposal?.sources || []).length} 帖）`);
  }
  return parts.join('；').slice(0, 600);
}

/**
 * 将已审批的贴吧风格提案同步到 Soul 风格参考与 AuraBot 记忆库。
 */
export function syncApprovedProposalToMemory({ dataDir, proposal, styleTarget }) {
  const id = String(proposal?.proposalId || '').trim();
  if (!PROPOSAL_ID_RE.test(id)) {
    return { ok: false, synced: false, code: 'INVALID_PROPOSAL_ID', reason: '提案 ID 格式无效' };
  }
  if (String(styleTarget || '') !== 'normal') {
    return {
      ok: true,
      synced: false,
      reason: 'PROFILE_ISOLATED_FROM_MEMORY',
      message: '非 normal 档案（如孙吧独立档案）严格隔离，不会同步到 Soul/AuraBot 记忆',
    };
  }
  if (!dataDir) {
    return { ok: false, synced: false, code: 'NO_DATA_DIR', reason: '未提供 Soul dataDir' };
  }

  const memId = `tieba-style-${id}`;
  const syncedAt = new Date().toISOString();
  const compactText = buildCompactMemoryText(proposal);

  // 1. 同步至 <dataDir>/aurabot/memories.json（无损保留原有全部记忆）
  const aurabotMemPath = path.join(dataDir, 'aurabot', 'memories.json');
  let memDoc = { items: [] };
  let wasArray = false;
  if (fs.existsSync(aurabotMemPath)) {
    try {
      const parsed = JSON.parse(fs.readFileSync(aurabotMemPath, 'utf8'));
      if (Array.isArray(parsed)) {
        wasArray = true;
        memDoc = { items: parsed };
      } else if (parsed && typeof parsed === 'object') {
        memDoc = { ...parsed, items: Array.isArray(parsed.items) ? parsed.items : [] };
      }
    } catch {
      memDoc = { items: [] };
    }
  }
  const filtered = memDoc.items.filter((x) => x && x.id !== memId);
  filtered.unshift({
    id: memId,
    text: compactText,
    tags: ['tieba-style', `profile:${proposal.profileId || 'normal'}`],
    about: '',
    aboutName: '',
    chatId: 'global',
    importance: 0.65,
    at: Date.now(),
    sourceProposalId: id,
  });
  const nextJson = wasArray
    ? JSON.stringify(filtered, null, 2) + '\n'
    : JSON.stringify({ ...memDoc, items: filtered, updatedAt: syncedAt }, null, 2) + '\n';
  writeAtomicUtf8(aurabotMemPath, nextJson);

  // 2. 同步至 <dataDir>/persona/tieba-style-memory.md（带确定性撤销锚点）
  const personaStylePath = path.join(dataDir, 'persona', 'tieba-style-memory.md');
  let currentMd = '';
  if (fs.existsSync(personaStylePath)) {
    currentMd = fs.readFileSync(personaStylePath, 'utf8');
  } else {
    currentMd = [
      '# 贴吧说话风格参考（已审批同步）',
      '',
      '> 本文件仅同步普通档案（`styleTarget=normal`）中经人工审批的说话风格观察，严禁混入隔离档案；撤销审批时自动同步移除。',
      '',
    ].join('\n');
  }
  const escapedId = id.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const existingRe = new RegExp(
    `\\r?\\n?<!-- tieba-entry:start id="${escapedId}"[^>]*-->[\\s\\S]*?<!-- tieba-entry:end id="${escapedId}" -->\\r?\\n?`,
    'g',
  );
  const cleanedMd = currentMd.replace(existingRe, '\n').replace(/\n{3,}/g, '\n\n').trimEnd();
  const block = [
    '',
    `<!-- tieba-entry:start id="${id}" at="${syncedAt}" -->`,
    escapeHtmlComments(proposal.previewMarkdown || compactText),
    `<!-- tieba-entry:end id="${id}" -->`,
    '',
  ].join('\n');
  writeAtomicUtf8(personaStylePath, cleanedMd + '\n' + block);

  return {
    ok: true,
    synced: true,
    memoryId: memId,
    aurabotMemPath,
    personaStylePath,
    syncedAt,
  };
}

/**
 * 从 Soul 风格参考与 AuraBot 记忆库中精确撤回指定批次。
 */
export function revokeProposalFromMemory({ dataDir, proposalId }) {
  const id = String(proposalId || '').trim();
  if (!PROPOSAL_ID_RE.test(id) || !dataDir) {
    return { ok: true, removedFromAurabot: false, removedFromPersona: false };
  }
  const memId = `tieba-style-${id}`;
  let removedFromAurabot = false;
  let removedFromPersona = false;

  // 1. 从 aurabot/memories.json 精确移除
  const aurabotMemPath = path.join(dataDir, 'aurabot', 'memories.json');
  if (fs.existsSync(aurabotMemPath)) {
    try {
      const parsed = JSON.parse(fs.readFileSync(aurabotMemPath, 'utf8'));
      const isArr = Array.isArray(parsed);
      const items = isArr ? parsed : (Array.isArray(parsed?.items) ? parsed.items : []);
      const next = items.filter((x) => !(x && (x.id === memId || x.sourceProposalId === id)));
      if (next.length !== items.length) {
        removedFromAurabot = true;
        const out = isArr
          ? JSON.stringify(next, null, 2) + '\n'
          : JSON.stringify({ ...parsed, items: next, updatedAt: new Date().toISOString() }, null, 2) + '\n';
        writeAtomicUtf8(aurabotMemPath, out);
      }
    } catch {}
  }

  // 2. 从 persona/tieba-style-memory.md 精确移除
  const personaStylePath = path.join(dataDir, 'persona', 'tieba-style-memory.md');
  if (fs.existsSync(personaStylePath)) {
    try {
      const original = fs.readFileSync(personaStylePath, 'utf8');
      const escapedId = id.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      const blockRe = new RegExp(
        `\\r?\\n?<!-- tieba-entry:start id="${escapedId}"[^>]*-->[\\s\\S]*?<!-- tieba-entry:end id="${escapedId}" -->\\r?\\n?`,
        'g',
      );
      if (blockRe.test(original)) {
        removedFromPersona = true;
        const updated = original.replace(blockRe, '\n').replace(/\n{3,}/g, '\n\n');
        writeAtomicUtf8(personaStylePath, updated);
      }
    } catch {}
  }

  return { ok: true, removedFromAurabot, removedFromPersona };
}
