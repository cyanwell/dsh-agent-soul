// dag.mjs —— 轻量自研任务 DAG 引擎（Kahn 环检 + writeScope 路径前缀互斥锁 + 三级节点流转）。
// 零外部依赖，纯状态转换 + 冲突检测，确保并发执行工程师绝不同时改烂同一文件/目录。
import path from 'node:path';

export const NODE_STATUSES = Object.freeze([
  'pending',
  'ready',
  'waiting_lock',
  'running',
  'submitted',
  'verified',
  'blocked',
  'failed',
  'escalated',
  'canceled',
]);

const GLOBAL_SCOPE = '*';

export function hasScopeTraversal(p) {
  const raw = String(p || '').trim().replace(/\\/g, '/');
  if (!raw || raw === '*' || raw === '.' || raw === './' || raw === '/') return false;
  if (/^[a-zA-Z]:\//.test(raw) || raw.startsWith('/')) {
    const normAbs = path.posix.normalize(raw);
    return normAbs.includes('/../') || normAbs.endsWith('/..');
  }
  const norm = path.posix.normalize(raw);
  return norm === '..' || norm.startsWith('../');
}

export function normalizeScopePath(p) {
  const raw = String(p || '').trim().replace(/\\/g, '/').replace(/\/+/g, '/');
  if (!raw || raw === '.' || raw === './' || raw === '*' || raw === '/') return GLOBAL_SCOPE;
  const norm = path.posix.normalize(raw);
  if (!norm || norm === '.' || norm === '/' || norm === '*') return GLOBAL_SCOPE;
  const cleaned = norm.replace(/^\.\//, '').replace(/\/+$/, '');
  return cleaned ? cleaned.toLowerCase() : GLOBAL_SCOPE;
}

export function scopesOverlap(scopeA, scopeB) {
  const a = normalizeScopePath(scopeA);
  const b = normalizeScopePath(scopeB);
  if (a === GLOBAL_SCOPE || b === GLOBAL_SCOPE) return true;
  if (a === b) return true;
  if (a.startsWith(b + '/')) return true;
  if (b.startsWith(a + '/')) return true;
  return false;
}

export function nodeScopesConflict(scopesA, scopesB) {
  const listA = Array.isArray(scopesA) && scopesA.length ? scopesA : [GLOBAL_SCOPE];
  const listB = Array.isArray(scopesB) && scopesB.length ? scopesB : [GLOBAL_SCOPE];
  for (const a of listA) {
    for (const b of listB) {
      if (scopesOverlap(a, b)) return { conflict: true, a: normalizeScopePath(a), b: normalizeScopePath(b) };
    }
  }
  return { conflict: false };
}

/**
 * 校验并标准化任务 DAG（Kahn 算法环检 + 依赖存在性 + 责任委员存在性 + 并行写域冲突预检）。
 */
export function validateAndBuildDag({ dagId, committeeId, nodes, validMemberIds = null }) {
  if (!Array.isArray(nodes) || nodes.length === 0) {
    return { ok: false, code: 'EMPTY_DAG', message: 'DAG 至少需要 1 个任务节点' };
  }
  if (nodes.length > 64) {
    return { ok: false, code: 'DAG_TOO_LARGE', message: '单次 DAG 节点数上限 64' };
  }

  const normalized = [];
  const byId = new Map();
  const validMembers = validMemberIds ? new Set(validMemberIds) : null;

  for (let i = 0; i < nodes.length; i++) {
    const raw = nodes[i];
    if (!raw || typeof raw !== 'object') {
      return { ok: false, code: 'BAD_NODE', message: `节点 #${i} 必须是对象` };
    }
    const id = String(raw.id || '').trim();
    if (!id || !/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,47}$/.test(id)) {
      return { ok: false, code: 'BAD_NODE_ID', message: `节点 #${i} id 非法: ${JSON.stringify(raw.id)}` };
    }
    if (byId.has(id)) {
      return { ok: false, code: 'DUPLICATE_NODE_ID', message: `重复的节点 id: ${id}` };
    }
    const title = String(raw.title || id).trim().slice(0, 160);
    const ownerMember = String(raw.ownerMember || raw.owner_member || '').trim();
    if (!ownerMember) {
      return { ok: false, code: 'MISSING_OWNER_MEMBER', message: `节点 ${id} 必须指定责任委员 ownerMember` };
    }
    if (validMembers && !validMembers.has(ownerMember)) {
      return { ok: false, code: 'UNKNOWN_OWNER_MEMBER', message: `节点 ${id} 指定的责任委员不在委员会中: ${ownerMember}` };
    }
    const dependsOn = Array.isArray(raw.dependsOn || raw.depends_on)
      ? [...new Set((raw.dependsOn || raw.depends_on).map((d) => String(d || '').trim()).filter(Boolean))]
      : [];
    if (dependsOn.includes(id)) {
      return { ok: false, code: 'DAG_CYCLE_DETECTED', message: `节点 ${id} 不能依赖自己` };
    }
    const rawScope = raw.writeScope || raw.write_scope;
    const readOnly = Boolean(raw.readOnly || raw.read_only);
    const writeScope = readOnly
      ? []
      : (Array.isArray(rawScope) && rawScope.length
        ? rawScope.map((s) => String(s || '').trim()).filter(Boolean)
        : [GLOBAL_SCOPE]);
    for (const sc of writeScope) {
      if (hasScopeTraversal(sc)) {
        return {
          ok: false,
          code: 'INVALID_WRITE_SCOPE',
          message: `节点 ${id} 的 writeScope 含非法路径穿越 (..): ${sc}`,
        };
      }
    }

    const node = {
      id,
      title,
      description: String(raw.description || '').trim().slice(0, 2000),
      ownerMember,
      dependsOn,
      readOnly,
      writeScope,
      cwd: raw.cwd ? String(raw.cwd).trim() : null,
      skills: Array.isArray(raw.skills)
        ? raw.skills.slice(0, 12).map((x) => String(x || '').trim()).filter(Boolean)
        : [],
      engineerSpec: (raw.engineerSpec || raw.engineer_spec) && typeof (raw.engineerSpec || raw.engineer_spec) === 'object'
        ? { ...(raw.engineerSpec || raw.engineer_spec) }
        : null,
      supervision: (raw.supervision && typeof raw.supervision === 'object') ? { ...raw.supervision } : null,
      acceptanceCriteria: Array.isArray(raw.acceptanceCriteria || raw.acceptance_criteria)
        ? (raw.acceptanceCriteria || raw.acceptance_criteria).slice(0, 12).map((x) => String(x).slice(0, 240))
        : [],
      replanIf: Array.isArray(raw.replanIf || raw.replan_if)
        ? (raw.replanIf || raw.replan_if).slice(0, 10).map((x) => String(x).slice(0, 240))
        : [],
      maxRetries: Number.isInteger(raw.maxRetries) && raw.maxRetries >= 0 ? Math.min(raw.maxRetries, 5) : 2,
      status: 'pending',
      assignedEngineer: null,
      dispatchPath: null,
      handoffPath: null,
      engineerSessionId: null,
      attempts: 0,
      reworkCount: 0,
      artifacts: [],
      report: null,
      reviewNotes: null,
      escalationReason: null,
      updatedAt: new Date().toISOString(),
    };
    normalized.push(node);
    byId.set(id, node);
  }

  // 依赖存在性检查 + 构建入度表与邻接表
  const inDegree = new Map();
  const children = new Map();
  for (const n of normalized) {
    inDegree.set(n.id, 0);
    children.set(n.id, []);
  }
  for (const n of normalized) {
    for (const dep of n.dependsOn) {
      if (!byId.has(dep)) {
        return { ok: false, code: 'MISSING_DEPENDENCY', message: `节点 ${n.id} 依赖不存在的节点: ${dep}` };
      }
      children.get(dep).push(n.id);
      inDegree.set(n.id, inDegree.get(n.id) + 1);
    }
  }

  // Kahn 算法环检与拓扑排序
  const queue = [];
  for (const [id, deg] of inDegree.entries()) {
    if (deg === 0) queue.push(id);
  }
  const topoOrder = [];
  while (queue.length) {
    const cur = queue.shift();
    topoOrder.push(cur);
    for (const nxt of children.get(cur)) {
      const d = inDegree.get(nxt) - 1;
      inDegree.set(nxt, d);
      if (d === 0) queue.push(nxt);
    }
  }
  if (topoOrder.length !== normalized.length) {
    const cycleNodes = normalized.filter((n) => !topoOrder.includes(n.id)).map((n) => n.id);
    return {
      ok: false,
      code: 'DAG_CYCLE_DETECTED',
      message: `DAG 存在循环依赖，涉及节点: ${cycleNodes.join(', ')}`,
      cycleNodes,
    };
  }

  // 构造可达矩阵，用于检测“可并行”节点之间的写域重叠（给书记显式预警，运行时由写域锁串行保护）
  const ancestors = new Map();
  for (const id of topoOrder) {
    const set = new Set();
    const n = byId.get(id);
    for (const dep of n.dependsOn) {
      set.add(dep);
      for (const a of ancestors.get(dep)) set.add(a);
    }
    ancestors.set(id, set);
  }
  const writeScopeWarnings = [];
  for (let i = 0; i < normalized.length; i++) {
    for (let j = i + 1; j < normalized.length; j++) {
      const a = normalized[i];
      const b = normalized[j];
      if (a.readOnly || b.readOnly) continue;
      const ordered = ancestors.get(a.id).has(b.id) || ancestors.get(b.id).has(a.id);
      if (ordered) continue;
      const overlap = nodeScopesConflict(a.writeScope, b.writeScope);
      if (overlap.conflict) {
        writeScopeWarnings.push({
          nodes: [a.id, b.id],
          conflict: { a: overlap.a, b: overlap.b },
          note: '两个可并行节点写域存在重叠，运行时将自动通过 writeScope 互斥锁串行执行',
        });
      }
    }
  }

  // 初始化无依赖节点为 ready
  for (const n of normalized) {
    if (n.dependsOn.length === 0) n.status = 'ready';
  }

  const dag = {
    dagId: dagId || ('dag_' + Date.now().toString(36)),
    committeeId,
    createdAt: new Date().toISOString(),
    updatedAt: new Date().toISOString(),
    topoOrder,
    writeScopeWarnings,
    /** @type {Record<string, string[]>} nodeId -> held normalized scopes */
    activeLocks: {},
    nodes: normalized,
  };

  return { ok: true, dag };
}

export function getDagNode(dag, nodeId) {
  if (!dag || !Array.isArray(dag.nodes)) return null;
  return dag.nodes.find((n) => n.id === String(nodeId || '').trim()) || null;
}

/**
 * 刷新节点就绪态：所有依赖都已 verified 的 pending 节点变为 ready；
 * 若处于 waiting_lock 但当前写域锁已释放，也恢复为 ready。
 */
export function refreshDagReadiness(dag) {
  if (!dag || !Array.isArray(dag.nodes)) return [];
  const byId = new Map(dag.nodes.map((n) => [n.id, n]));
  const newlyReady = [];

  for (const n of dag.nodes) {
    if (n.status === 'pending') {
      const allDepsDone = n.dependsOn.every((depId) => byId.get(depId)?.status === 'verified');
      if (allDepsDone) {
        n.status = 'ready';
        n.updatedAt = new Date().toISOString();
        newlyReady.push(n);
      }
    } else if (n.status === 'waiting_lock') {
      const check = checkWriteLockConflict(dag, n);
      if (!check.conflict) {
        n.status = 'ready';
        n.updatedAt = new Date().toISOString();
        newlyReady.push(n);
      }
    }
  }
  if (newlyReady.length) dag.updatedAt = new Date().toISOString();
  return newlyReady;
}

/**
 * 读锁记录的写域集合：兼容 v0.3 旧格式（activeLocks[nodeId] = ["src/a/"...]）与
 * v0.4 新格式（activeLocks[nodeId] = { nodeId, scope, normalizedScope, ownerMember, leasedAt }）。
 */
export function lockScopesOf(entry) {
  if (Array.isArray(entry)) return entry.map((s) => String(s));
  if (entry && typeof entry === 'object') {
    if (Array.isArray(entry.normalizedScope)) return entry.normalizedScope.map((s) => String(s));
    if (Array.isArray(entry.scopes)) return entry.scopes.map((s) => String(s));
    if (Array.isArray(entry.scope)) return entry.scope.map(normalizeScopePath);
  }
  return [];
}

/** 锁记录的租赁时间（旧格式没有，返回 null，绝不猜测）。 */
export function lockLeasedAt(entry) {
  if (entry && typeof entry === 'object' && !Array.isArray(entry)) {
    const raw = entry.leasedAt;
    if (!raw) return null;
    const ts = new Date(raw).getTime();
    return Number.isFinite(ts) ? ts : null;
  }
  return null;
}

/** 锁是否覆盖写域通配（'*' = 整个工作区）。 */
export function lockIsWildcard(entry) {
  return lockScopesOf(entry).includes(GLOBAL_SCOPE);
}

/** 锁持有者（新旧格式都兼容，取不到返回 null）。 */
export function lockOwnerOf(entry) {
  if (entry && typeof entry === 'object' && !Array.isArray(entry)) return entry.ownerMember || null;
  return null;
}

export function checkWriteLockConflict(dag, node) {
  if (node.readOnly) return { conflict: false };
  const locks = dag.activeLocks || {};
  for (const [holderId, holderEntry] of Object.entries(locks)) {
    if (holderId === node.id) continue;
    const ov = nodeScopesConflict(node.writeScope, lockScopesOf(holderEntry));
    if (ov.conflict) {
      return { conflict: true, holderNodeId: holderId, holderOwner: lockOwnerOf(holderEntry), a: ov.a, b: ov.b };
    }
  }
  return { conflict: false };
}

export function acquireWriteLock(dag, node) {
  if (node.readOnly) return { ok: true, readOnly: true };
  const chk = checkWriteLockConflict(dag, node);
  if (chk.conflict) {
    node.status = 'waiting_lock';
    node.updatedAt = new Date().toISOString();
    dag.updatedAt = node.updatedAt;
    return {
      ok: false,
      code: 'WRITE_SCOPE_LOCKED',
      message: `节点 ${node.id} 写域 (${chk.a}) 与运行中节点 ${chk.holderNodeId} (${chk.b}) 冲突，已置为 waiting_lock`,
      holderNodeId: chk.holderNodeId,
    };
  }
  if (!dag.activeLocks) dag.activeLocks = {};
  // v0.4 锁记录：写域 + 归属 + 租赁时间（供看板判定 stale 与孤儿锁回收），同时保留旧格式兼容读取。
  const leasedAt = new Date().toISOString();
  const lock = {
    nodeId: node.id,
    scope: node.writeScope.map((s) => String(s)),
    normalizedScope: node.writeScope.map(normalizeScopePath),
    ownerMember: node.ownerMember ? String(node.ownerMember) : null,
    leasedAt,
  };
  dag.activeLocks[node.id] = lock;
  dag.updatedAt = leasedAt;
  return { ok: true, scopes: lock.normalizedScope, lock };
}

export function releaseWriteLock(dag, nodeId) {
  if (!dag || !dag.activeLocks) return false;
  if (Object.prototype.hasOwnProperty.call(dag.activeLocks, nodeId)) {
    delete dag.activeLocks[nodeId];
    dag.updatedAt = new Date().toISOString();
    return true;
  }
  return false;
}

export function summarizeDag(dag) {
  if (!dag || !Array.isArray(dag.nodes)) return null;
  const counts = {};
  for (const s of NODE_STATUSES) counts[s] = 0;
  for (const n of dag.nodes) {
    counts[n.status] = (counts[n.status] || 0) + 1;
  }
  const total = dag.nodes.length;
  const allVerified = total > 0 && counts.verified === total;
  const hasEscalated = counts.escalated > 0;
  return {
    dagId: dag.dagId,
    total,
    counts,
    allVerified,
    hasEscalated,
    activeLocks: dag.activeLocks || {},
    writeScopeWarnings: dag.writeScopeWarnings || [],
  };
}
