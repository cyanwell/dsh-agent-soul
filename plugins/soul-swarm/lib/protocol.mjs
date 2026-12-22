// protocol.mjs —— Swarm v2 深度融合协议：workspaceMode 契约、独占文件域冲突检查、红队 Verifier 只读守门闭环与标准编排模板。
import path from 'node:path';

export const WORKSPACE_MODES = Object.freeze(['inherit', 'share', 'branch']);
export const READONLY_ROLES = Object.freeze(['verifier', 'monitor', 'auditor', 'observer']);

export function normalizeWorkspaceMode(raw, { strict = false, fallback = 'inherit' } = {}) {
  if (raw === undefined || raw === null || String(raw).trim() === '') {
    return { ok: true, mode: fallback };
  }
  const s = String(raw).trim().toLowerCase();
  if (s === 'shared') return { ok: true, mode: 'share' };
  if (WORKSPACE_MODES.includes(s)) return { ok: true, mode: s };
  if (strict) {
    return {
      ok: false,
      code: 'BAD_WORKSPACE_MODE',
      message: `workspaceMode 必须为 ${WORKSPACE_MODES.join(' | ')}，收到: ${raw}`,
    };
  }
  return { ok: true, mode: fallback };
}

export function isReadOnlyRole(role, explicitReadOnly = undefined) {
  const r = String(role || '').trim().toLowerCase();
  if (r === 'verifier' || r === 'monitor') return true;
  if (explicitReadOnly === true) return true;
  if (explicitReadOnly === false) return false;
  return r === 'observer';
}

export function normalizeOwnershipPattern(raw) {
  let s = String(raw || '').trim().replace(/\\/g, '/');
  if (!s) return null;
  s = s.replace(/^\.\//, '').replace(/\/+/g, '/');
  if (!s || s === '.' || s.startsWith('/') || /^[a-zA-Z]:\//.test(s)) return null;
  const parts = s.split('/');
  if (parts.some((p) => p === '..')) return null;
  return s.replace(/\/+$/, '');
}

function hasGlobChars(str) {
  return str.includes('*') || str.includes('?');
}

function collapseStars(seg) {
  return seg.replace(/\*{2,}/g, '*');
}

/**
 * 线性时间单段通配符匹配（仅支持 `*` 与 `?`，零正则回溯 / 防 ReDoS）。
 */
function matchSegment(rawPat, text) {
  const pat = collapseStars(rawPat);
  let pi = 0;
  let ti = 0;
  let starIdx = -1;
  let matchIdx = 0;
  while (ti < text.length) {
    if (pi < pat.length && (pat[pi] === '?' || pat[pi] === text[ti])) {
      pi += 1;
      ti += 1;
    } else if (pi < pat.length && pat[pi] === '*') {
      starIdx = pi;
      matchIdx = ti;
      pi += 1;
    } else if (starIdx !== -1) {
      pi = starIdx + 1;
      matchIdx += 1;
      ti = matchIdx;
    } else {
      return false;
    }
  }
  while (pi < pat.length && pat[pi] === '*') pi += 1;
  return pi === pat.length;
}

/**
 * 精确判定两个单段通配模式是否存在公共匹配字符串（O(|A|*|B|) 记忆化 DP，零 ReDoS）。
 */
function segmentPatternsOverlap(rawA, rawB) {
  const a = collapseStars(rawA);
  const b = collapseStars(rawB);
  const n = a.length;
  const m = b.length;
  const memo = new Int8Array((n + 1) * (m + 1)); // 0=unvisited, 1=true, -1=false

  function dp(i, j) {
    const idx = i * (m + 1) + j;
    if (memo[idx] !== 0) return memo[idx] === 1;
    let res = false;
    if (i === n && j === m) {
      res = true;
    } else if (i < n && a[i] === '*') {
      res = dp(i + 1, j) || (j < m && dp(i, j + 1));
    } else if (j < m && b[j] === '*') {
      res = dp(i, j + 1) || (i < n && dp(i + 1, j));
    } else if (i < n && j < m && (a[i] === '?' || b[j] === '?' || a[i] === b[j])) {
      res = dp(i + 1, j + 1);
    }
    memo[idx] = res ? 1 : -1;
    return res;
  }

  return dp(0, 0);
}

/**
 * 多段路径与 glob 模式匹配（`**` 跨任意 0+ 层目录，单段支持 `*`/`?`；O(|P|*|T|) 记忆化 DP）。
 */
function matchPathSegments(patSegs, targetSegs) {
  const n = patSegs.length;
  const m = targetSegs.length;
  const memo = new Int8Array((n + 1) * (m + 1));

  function dp(i, j) {
    const idx = i * (m + 1) + j;
    if (memo[idx] !== 0) return memo[idx] === 1;
    let res = false;
    if (i === n && j === m) {
      res = true;
    } else if (i < n && patSegs[i] === '**') {
      res = dp(i + 1, j) || (j < m && dp(i, j + 1));
    } else if (i < n && j < m && matchSegment(patSegs[i], targetSegs[j])) {
      res = dp(i + 1, j + 1);
    }
    memo[idx] = res ? 1 : -1;
    return res;
  }

  return dp(0, 0);
}

function toOwnershipSegments(normPattern) {
  const segs = normPattern.split('/');
  // 无通配符的路径声明既代表精确文件也代表目录前缀（例如 `src/team` 覆盖 `src/team/**`），
  // 追加 `**`（匹配 0+ 段）即可统一表达目录前缀与精确路径语义，且不影响同级不同文件（a.mjs vs b.mjs）。
  return hasGlobChars(normPattern) ? segs : [...segs, '**'];
}

export function patternsOverlap(rawA, rawB) {
  const a = normalizeOwnershipPattern(rawA);
  const b = normalizeOwnershipPattern(rawB);
  if (!a || !b) return false;
  if (a === b) return true;

  const segsA = toOwnershipSegments(a);
  const segsB = toOwnershipSegments(b);
  const n = segsA.length;
  const m = segsB.length;
  const memo = new Int8Array((n + 1) * (m + 1));

  function dp(i, j) {
    const idx = i * (m + 1) + j;
    if (memo[idx] !== 0) return memo[idx] === 1;
    let res = false;
    if (i === n && j === m) {
      res = true;
    } else if (i < n && segsA[i] === '**') {
      res = dp(i + 1, j) || (j < m && dp(i, j + 1));
    } else if (j < m && segsB[j] === '**') {
      res = dp(i, j + 1) || (i < n && dp(i + 1, j));
    } else if (i < n && j < m && segmentPatternsOverlap(segsA[i], segsB[j])) {
      res = dp(i + 1, j + 1);
    }
    memo[idx] = res ? 1 : -1;
    return res;
  }

  return dp(0, 0);
}

export function pathMatchesOwnership(targetPath, patterns = []) {
  const norm = normalizeOwnershipPattern(targetPath);
  if (!norm) return false;
  if (!Array.isArray(patterns) || patterns.length === 0) return true;
  const targetSegs = norm.split('/');
  for (const raw of patterns) {
    const p = normalizeOwnershipPattern(raw);
    if (!p) continue;
    if (p === norm) return true;
    const patSegs = toOwnershipSegments(p);
    if (matchPathSegments(patSegs, targetSegs)) return true;
  }
  return false;
}

export function validateFileOwnershipList(rawList) {
  if (rawList === undefined || rawList === null) return { ok: true, patterns: [] };
  if (!Array.isArray(rawList)) {
    return { ok: false, code: 'BAD_FILE_OWNERSHIP', message: 'fileOwnership 必须是路径字符串数组' };
  }
  const patterns = [];
  const invalid = [];
  for (const item of rawList) {
    const norm = normalizeOwnershipPattern(item);
    if (!norm) invalid.push(String(item));
    else if (!patterns.includes(norm)) patterns.push(norm);
  }
  if (invalid.length) {
    return {
      ok: false,
      code: 'INVALID_FILE_OWNERSHIP',
      invalid,
      message: `fileOwnership 包含非法或越界路径: ${invalid.join(', ')}`,
    };
  }
  return { ok: true, patterns };
}

export function checkFileOwnershipConflicts(existingMembers, candidateName, candidatePatterns = []) {
  const conflicts = [];
  if (!Array.isArray(candidatePatterns) || candidatePatterns.length === 0) {
    return { ok: true, conflicts };
  }
  const cand = String(candidateName || '').trim();
  for (const m of (Array.isArray(existingMembers) ? existingMembers : [])) {
    if (!m || m.killed || m.name === cand) continue;
    const owned = Array.isArray(m.fileOwnership) ? m.fileOwnership : [];
    if (owned.length === 0) continue;
    for (const cp of candidatePatterns) {
      for (const mp of owned) {
        if (patternsOverlap(cp, mp)) {
          conflicts.push({
            member: m.name,
            existingPattern: mp,
            candidatePattern: cp,
          });
        }
      }
    }
  }
  if (conflicts.length > 0) {
    return {
      ok: false,
      code: 'FILE_OWNERSHIP_CONFLICT',
      conflicts,
      message: `文件域与活跃成员冲突: ${conflicts.map((c) => `${c.candidatePattern} <-> ${c.member}(${c.existingPattern})`).join('; ')}`,
    };
  }
  return { ok: true, conflicts: [] };
}

export function assertMemberWriteAllowed(member, targetPath) {
  if (!member) {
    return { ok: false, code: 'MEMBER_NOT_FOUND', message: '成员不存在' };
  }
  if (member.killed) {
    return { ok: false, code: 'MEMBER_KILLED', message: `成员 ${member.name} 已终止` };
  }
  const ro = isReadOnlyRole(member.role, member.readOnly);
  if (ro) {
    return {
      ok: false,
      code: 'VERIFIER_READONLY_VIOLATION',
      role: member.role,
      member: member.name,
      targetPath: String(targetPath || ''),
      message: `成员 @${member.name} (role=${member.role}) 为只读守门角色，严禁修改文件: ${targetPath}`,
    };
  }
  const norm = normalizeOwnershipPattern(targetPath);
  if (!norm) {
    return {
      ok: false,
      code: 'INVALID_WRITE_PATH',
      message: `非法目标路径: ${targetPath}`,
    };
  }
  const owned = Array.isArray(member.fileOwnership) ? member.fileOwnership : [];
  if (owned.length > 0 && !pathMatchesOwnership(norm, owned)) {
    return {
      ok: false,
      code: 'FILE_OWNERSHIP_VIOLATION',
      member: member.name,
      targetPath: norm,
      fileOwnership: owned,
      message: `成员 @${member.name} 无权修改独占域外文件 ${norm}（允许域: ${owned.join(', ')}）`,
    };
  }
  return { ok: true, member: member.name, targetPath: norm };
}

export const SWARM_TEMPLATES = Object.freeze({
  'author-verifier': Object.freeze({
    id: 'author-verifier',
    name: '红队守门编队（Author + Verifier + Stall Monitor）',
    description: '标准双轨红队守门闭环：作者声明独占 fileOwnership 与 workspaceMode，发 [done] 自动触发只读 Verifier 审计，看门狗静默超时发 @coordinator [stall]。',
    protocol: Object.freeze({
      enforceFileOwnership: true,
      autoTriggerVerifier: true,
      verifierReadOnly: true,
      stallWatchdog: true,
    }),
    roles: Object.freeze([
      { role: 'coordinator', readOnly: false, workspaceMode: 'inherit', mentionsOnly: true, channel: 'main' },
      { role: 'author', readOnly: false, workspaceMode: 'share', mentionsOnly: true, channel: 'main' },
      { role: 'verifier', readOnly: true, workspaceMode: 'inherit', mentionsOnly: true, channel: 'main' },
      { role: 'monitor', readOnly: true, workspaceMode: 'inherit', mentionsOnly: true, channel: 'main' },
    ]),
  }),
  'parallel-feature': Object.freeze({
    id: 'parallel-feature',
    name: '多路并行切片编队（Parallel Shards + QA Gate）',
    description: '多个 Author 按不重叠 fileOwnership 在独立工作区并行开发，分频道隔离讨论，完成后统一经只读 Verifier 交叉验证。',
    protocol: Object.freeze({
      enforceFileOwnership: true,
      autoTriggerVerifier: true,
      verifierReadOnly: true,
      stallWatchdog: true,
    }),
    roles: Object.freeze([
      { role: 'coordinator', readOnly: false, workspaceMode: 'inherit', mentionsOnly: true, channel: 'main' },
      { role: 'author', readOnly: false, workspaceMode: 'branch', mentionsOnly: true, channel: 'dev' },
      { role: 'verifier', readOnly: true, workspaceMode: 'inherit', mentionsOnly: true, channel: 'qa' },
      { role: 'monitor', readOnly: true, workspaceMode: 'inherit', mentionsOnly: true, channel: 'main' },
    ]),
  }),
  'research-review': Object.freeze({
    id: 'research-review',
    name: '只读调研与审查编队（Investigators + Verifier）',
    description: '全员只读共享工作区并行调研与审计，零写冲突，统一在 main 频道汇总结论。',
    protocol: Object.freeze({
      enforceFileOwnership: false,
      autoTriggerVerifier: true,
      verifierReadOnly: true,
      stallWatchdog: true,
    }),
    roles: Object.freeze([
      { role: 'coordinator', readOnly: false, workspaceMode: 'inherit', mentionsOnly: true, channel: 'main' },
      { role: 'investigator', readOnly: true, workspaceMode: 'inherit', mentionsOnly: true, channel: 'research' },
      { role: 'verifier', readOnly: true, workspaceMode: 'inherit', mentionsOnly: true, channel: 'main' },
    ]),
  }),
});

export function getSwarmTemplate(templateId) {
  const key = String(templateId || '').trim().toLowerCase();
  return SWARM_TEMPLATES[key] || null;
}

export function listSwarmTemplates() {
  return Object.values(SWARM_TEMPLATES).map((t) => structuredClone(t));
}

export function buildVerifierPromptPrefix({ memberName, swarmId }) {
  return `[Swarm ${swarmId} | @${memberName} · 只读红队 Verifier 约束] 你是只读审计员（readOnly=true），严禁修改/写入任何业务文件；你的职责是实跑验证、审查缺陷并通过 @author 退回整改或向 @coordinator 报告 [done] 放行。`;
}

export function resolveSafeRelativePath(baseDir, filePath) {
  const absBase = path.resolve(baseDir);
  const absTarget = path.resolve(absBase, String(filePath || ''));
  const rel = path.relative(absBase, absTarget);
  if (!rel || rel.startsWith('..') || path.isAbsolute(rel)) return null;
  return normalizeOwnershipPattern(rel);
}
