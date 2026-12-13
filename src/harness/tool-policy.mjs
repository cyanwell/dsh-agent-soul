// src/harness/tool-policy.mjs
// Tool side-effect classification (read | write | exec | network | destructive),
// monotonic permission intersection, fail-closed unknown tool handling, and
// concurrency safety eligibility checks.

export const TOOL_EFFECTS = Object.freeze({
  READ: 'read',
  WRITE: 'write',
  EXEC: 'exec',
  NETWORK: 'network',
  DESTRUCTIVE: 'destructive',
  UNKNOWN: 'unknown',
});

export const VALID_KNOWN_EFFECTS = Object.freeze([
  TOOL_EFFECTS.READ,
  TOOL_EFFECTS.WRITE,
  TOOL_EFFECTS.EXEC,
  TOOL_EFFECTS.NETWORK,
  TOOL_EFFECTS.DESTRUCTIVE,
]);

const KNOWN_EFFECT_SET = new Set(VALID_KNOWN_EFFECTS);

// Risk ordering from lowest to highest for summary comparisons.
const EFFECT_SEVERITY = Object.freeze({
  read: 1,
  write: 2,
  network: 3,
  exec: 4,
  destructive: 5,
  unknown: 6,
});

/**
 * Built-in baseline classifications for well-known engineering and soul tools.
 * Any tool absent from both explicit tool definitions and this map defaults
 * strictly to `unknown` (fail-closed).
 */
export const DEFAULT_TOOL_EFFECT_MAP = Object.freeze({
  // Pure read tools
  read_file: { effects: ['read'], concurrentSafe: true, replaySafe: true },
  view_file: { effects: ['read'], concurrentSafe: true, replaySafe: true },
  list_dir: { effects: ['read'], concurrentSafe: true, replaySafe: true },
  glob: { effects: ['read'], concurrentSafe: true, replaySafe: true },
  grep: { effects: ['read'], concurrentSafe: true, replaySafe: true },
  grep_search: { effects: ['read'], concurrentSafe: true, replaySafe: true },
  find_by_name: { effects: ['read'], concurrentSafe: true, replaySafe: true },
  tool_log_read: { effects: ['read'], concurrentSafe: true, replaySafe: true },
  git_status: { effects: ['read'], concurrentSafe: true, replaySafe: true },
  git_diff: { effects: ['read'], concurrentSafe: true, replaySafe: true },
  git_log: { effects: ['read'], concurrentSafe: true, replaySafe: true },
  git_inspect: { effects: ['read'], concurrentSafe: true, replaySafe: true },
  soul_echo_search: { effects: ['read'], concurrentSafe: true, replaySafe: true },
  soul_echo_graph: { effects: ['read'], concurrentSafe: true, replaySafe: true },
  soul_echo_open: { effects: ['read'], concurrentSafe: true, replaySafe: true },
  soul_recall: { effects: ['read'], concurrentSafe: true, replaySafe: true },
  soul_ptc_catalog: { effects: ['read'], concurrentSafe: true, replaySafe: true },

  // Workspace write tools
  write_file: { effects: ['write'], concurrentSafe: false, replaySafe: false },
  edit_file: { effects: ['write'], concurrentSafe: false, replaySafe: false },
  apply_patch: { effects: ['write'], concurrentSafe: false, replaySafe: false },
  patch_file: { effects: ['write'], concurrentSafe: false, replaySafe: false },
  create_file: { effects: ['write'], concurrentSafe: false, replaySafe: false },
  git_commit: { effects: ['write'], concurrentSafe: false, replaySafe: false },
  git_checkout: { effects: ['write'], concurrentSafe: false, replaySafe: false },
  git_merge: { effects: ['write'], concurrentSafe: false, replaySafe: false },

  // Local execution tools
  run_command: { effects: ['exec'], concurrentSafe: false, replaySafe: false },
  exec_command: { effects: ['exec'], concurrentSafe: false, replaySafe: false },
  shell: { effects: ['exec'], concurrentSafe: false, replaySafe: false },
  bash: { effects: ['exec'], concurrentSafe: false, replaySafe: false },
  powershell: { effects: ['exec'], concurrentSafe: false, replaySafe: false },
  soul_ptc_exec: { effects: ['exec'], concurrentSafe: false, replaySafe: false },

  // Network tools
  fetch_url: { effects: ['network'], concurrentSafe: false, replaySafe: false },
  http_request: { effects: ['network'], concurrentSafe: false, replaySafe: false },
  web_search: { effects: ['network'], concurrentSafe: true, replaySafe: true },
  git_fetch: { effects: ['network'], concurrentSafe: false, replaySafe: true },
  git_push: { effects: ['network', 'write'], concurrentSafe: false, replaySafe: false },

  // Destructive tools
  delete_file: { effects: ['destructive', 'write'], concurrentSafe: false, replaySafe: false },
  remove_dir: { effects: ['destructive', 'write'], concurrentSafe: false, replaySafe: false },
  git_reset_hard: { effects: ['destructive', 'write'], concurrentSafe: false, replaySafe: false },
  git_clean: { effects: ['destructive', 'write'], concurrentSafe: false, replaySafe: false },
  git_push_force: { effects: ['destructive', 'network'], concurrentSafe: false, replaySafe: false },
});

export const DEFAULT_POLICY = Object.freeze({
  allowedEffects: Object.freeze(['read', 'write', 'exec', 'network']),
  requireApprovalEffects: Object.freeze(['destructive']),
  allowTools: null, // null means not restricted by an explicit allowlist
  denyTools: Object.freeze([]),
  allowUnknown: false,
  strictDenyUnknown: false, // false => require_approval (fail-closed); true => hard deny
  allowWrite: true,
  allowExec: true,
  allowNetwork: true,
  allowDestructive: false,
  maxConcurrency: 8,
});

function normalizeEffectList(raw) {
  if (!raw) return [];
  const arr = Array.isArray(raw) ? raw : [raw];
  const set = new Set();
  for (const item of arr) {
    if (typeof item !== 'string') continue;
    const norm = item.trim().toLowerCase();
    if (KNOWN_EFFECT_SET.has(norm)) set.add(norm);
  }
  return Array.from(set);
}

function highestEffect(effects) {
  if (!effects || effects.length === 0) return TOOL_EFFECTS.UNKNOWN;
  let best = effects[0];
  let bestScore = EFFECT_SEVERITY[best] || 0;
  for (let i = 1; i < effects.length; i += 1) {
    const sc = EFFECT_SEVERITY[effects[i]] || 0;
    if (sc > bestScore) {
      best = effects[i];
      bestScore = sc;
    }
  }
  return best;
}

/**
 * Classify a tool's side effects.
 * Precedence:
 *   1. toolDef.classify(args) if function
 *   2. toolDef.effects / toolDef.effect / toolDef.sideEffect
 *   3. customMap[toolName]
 *   4. DEFAULT_TOOL_EFFECT_MAP[toolName]
 *   5. fail-closed -> { effect: 'unknown', effects: ['unknown'], isUnknown: true, concurrentSafe: false, replaySafe: false }
 */
export function classifyTool(toolName, args = {}, options = {}) {
  const name = typeof toolName === 'string' ? toolName.trim() : '';
  const toolDef = options.toolDef || null;
  const customMap = options.customMap || null;

  let resolved = null;
  if (toolDef) {
    if (typeof toolDef.classify === 'function') {
      resolved = toolDef.classify(args || {});
    } else if (toolDef.effects !== undefined || toolDef.effect !== undefined || toolDef.sideEffect !== undefined) {
      const raw = toolDef.effects ?? toolDef.effect ?? toolDef.sideEffect;
      resolved = {
        effects: normalizeEffectList(raw),
        concurrentSafe: toolDef.concurrentSafe,
        replaySafe: toolDef.replaySafe,
      };
    }
  }

  if (!resolved && customMap && name && Object.prototype.hasOwnProperty.call(customMap, name)) {
    const entry = customMap[name];
    resolved = typeof entry === 'function' ? entry(args || {}) : entry;
  }

  if (!resolved && name && Object.prototype.hasOwnProperty.call(DEFAULT_TOOL_EFFECT_MAP, name)) {
    resolved = DEFAULT_TOOL_EFFECT_MAP[name];
  }

  if (!resolved) {
    return {
      toolName: name,
      effect: TOOL_EFFECTS.UNKNOWN,
      effects: [TOOL_EFFECTS.UNKNOWN],
      isUnknown: true,
      hasSideEffect: true,
      requiresWriteLock: true,
      concurrentSafe: false,
      replaySafe: false,
    };
  }

  const effects = normalizeEffectList(resolved.effects ?? resolved.effect ?? resolved);
  if (effects.length === 0) {
    return {
      toolName: name,
      effect: TOOL_EFFECTS.UNKNOWN,
      effects: [TOOL_EFFECTS.UNKNOWN],
      isUnknown: true,
      hasSideEffect: true,
      requiresWriteLock: true,
      concurrentSafe: false,
      replaySafe: false,
    };
  }

  const isPureRead = effects.length === 1 && effects[0] === TOOL_EFFECTS.READ;
  const hasWrite = effects.includes(TOOL_EFFECTS.WRITE) || effects.includes(TOOL_EFFECTS.DESTRUCTIVE);
  const hasExec = effects.includes(TOOL_EFFECTS.EXEC);
  const concurrentSafe = isPureRead
    ? resolved.concurrentSafe !== false
    : (resolved.concurrentSafe === true && !hasWrite && !hasExec && !effects.includes(TOOL_EFFECTS.DESTRUCTIVE));
  const replaySafe = isPureRead
    ? resolved.replaySafe !== false
    : (resolved.replaySafe === true && !hasWrite && !hasExec && !effects.includes(TOOL_EFFECTS.DESTRUCTIVE));

  return {
    toolName: name,
    effect: highestEffect(effects),
    effects,
    isUnknown: false,
    hasSideEffect: !isPureRead,
    requiresWriteLock: hasWrite || hasExec,
    concurrentSafe,
    replaySafe,
  };
}

/**
 * Normalize a policy object against DEFAULT_POLICY.
 */
export function normalizePolicy(raw = {}) {
  const p = raw && typeof raw === 'object' ? raw : {};
  const allowedEffects = p.allowedEffects === undefined
    ? [...DEFAULT_POLICY.allowedEffects]
    : normalizeEffectList(p.allowedEffects);

  const requireApprovalEffects = p.requireApprovalEffects === undefined
    ? [...DEFAULT_POLICY.requireApprovalEffects]
    : normalizeEffectList(p.requireApprovalEffects);

  const allowWrite = p.allowWrite === undefined ? allowedEffects.includes(TOOL_EFFECTS.WRITE) : Boolean(p.allowWrite);
  const allowExec = p.allowExec === undefined ? allowedEffects.includes(TOOL_EFFECTS.EXEC) : Boolean(p.allowExec);
  const allowNetwork = p.allowNetwork === undefined ? allowedEffects.includes(TOOL_EFFECTS.NETWORK) : Boolean(p.allowNetwork);
  const allowDestructive = p.allowDestructive === undefined
    ? allowedEffects.includes(TOOL_EFFECTS.DESTRUCTIVE)
    : Boolean(p.allowDestructive);

  // Sync boolean flags back into allowedEffects so both representations never contradict.
  const effectiveAllowed = new Set(allowedEffects);
  if (!allowWrite) effectiveAllowed.delete(TOOL_EFFECTS.WRITE);
  if (!allowExec) effectiveAllowed.delete(TOOL_EFFECTS.EXEC);
  if (!allowNetwork) effectiveAllowed.delete(TOOL_EFFECTS.NETWORK);
  if (!allowDestructive) effectiveAllowed.delete(TOOL_EFFECTS.DESTRUCTIVE);

  const allowTools = p.allowTools == null
    ? null
    : Array.from(new Set(Array.from(p.allowTools).map((x) => String(x).trim()).filter(Boolean)));
  const denyTools = Array.from(
    new Set(Array.from(p.denyTools || []).map((x) => String(x).trim()).filter(Boolean)),
  );

  const maxConcurrency = Number.isFinite(p.maxConcurrency)
    ? Math.max(1, Math.floor(p.maxConcurrency))
    : DEFAULT_POLICY.maxConcurrency;

  return {
    allowedEffects: Array.from(effectiveAllowed),
    requireApprovalEffects,
    allowTools,
    denyTools,
    allowUnknown: p.allowUnknown === true,
    strictDenyUnknown: p.strictDenyUnknown === true,
    allowWrite: effectiveAllowed.has(TOOL_EFFECTS.WRITE),
    allowExec: effectiveAllowed.has(TOOL_EFFECTS.EXEC),
    allowNetwork: effectiveAllowed.has(TOOL_EFFECTS.NETWORK),
    allowDestructive: effectiveAllowed.has(TOOL_EFFECTS.DESTRUCTIVE),
    maxConcurrency,
  };
}

/**
 * Monotonic permission intersection: childPolicy can ONLY narrow parentPolicy,
 * never widen effects, allowlists, unknown-tool permission, or concurrency.
 */
export function intersectPermissions(parentRaw, childRaw) {
  const parent = normalizePolicy(parentRaw);
  const child = normalizePolicy(childRaw);

  const childAllowedSet = new Set(child.allowedEffects);
  const allowedEffects = parent.allowedEffects.filter((eff) => childAllowedSet.has(eff));

  const requireApprovalEffects = Array.from(
    new Set([...parent.requireApprovalEffects, ...child.requireApprovalEffects]),
  );

  let allowTools = null;
  if (parent.allowTools !== null && child.allowTools !== null) {
    const childAllowSet = new Set(child.allowTools);
    allowTools = parent.allowTools.filter((t) => childAllowSet.has(t));
  } else if (parent.allowTools !== null) {
    allowTools = [...parent.allowTools];
  } else if (child.allowTools !== null) {
    allowTools = [...child.allowTools];
  }

  const denyTools = Array.from(new Set([...parent.denyTools, ...child.denyTools]));

  return normalizePolicy({
    allowedEffects,
    requireApprovalEffects,
    allowTools,
    denyTools,
    allowUnknown: parent.allowUnknown && child.allowUnknown,
    strictDenyUnknown: parent.strictDenyUnknown || child.strictDenyUnknown,
    allowWrite: parent.allowWrite && child.allowWrite,
    allowExec: parent.allowExec && child.allowExec,
    allowNetwork: parent.allowNetwork && child.allowNetwork,
    allowDestructive: parent.allowDestructive && child.allowDestructive,
    maxConcurrency: Math.min(parent.maxConcurrency, child.maxConcurrency),
  });
}

/**
 * Evaluate whether a tool call may proceed under the given policy.
 * Unknown tools are ALWAYS fail-closed (never silently allowed).
 */
export function evaluateToolPolicy(toolName, args = {}, policyRaw = DEFAULT_POLICY, options = {}) {
  const policy = normalizePolicy(policyRaw);
  const classification = classifyTool(toolName, args, options);
  const approvedTools = options.approvedTools instanceof Set
    ? options.approvedTools
    : new Set(Array.isArray(options.approvedTools) ? options.approvedTools : []);
  const hasExplicitApproval = options.approved === true || approvedTools.has(classification.toolName);

  if (!classification.toolName) {
    return {
      ...classification,
      allowed: false,
      decision: 'deny',
      code: 'POLICY_INVALID_TOOL_NAME',
      reason: 'tool name is empty or invalid',
    };
  }

  // 1. Explicit denylist always wins.
  if (policy.denyTools.includes(classification.toolName)) {
    return {
      ...classification,
      allowed: false,
      decision: 'deny',
      code: 'POLICY_TOOL_DENIED',
      reason: `tool "${classification.toolName}" is explicitly denied by policy`,
    };
  }

  // 2. Explicit allowlist restriction.
  if (policy.allowTools !== null && !policy.allowTools.includes(classification.toolName)) {
    return {
      ...classification,
      allowed: false,
      decision: 'deny',
      code: 'POLICY_NOT_IN_ALLOWLIST',
      reason: `tool "${classification.toolName}" is not in policy allowTools`,
    };
  }

  // 3. Unknown tools: strictly fail-closed.
  if (classification.isUnknown) {
    if (policy.strictDenyUnknown) {
      return {
        ...classification,
        allowed: false,
        decision: 'deny',
        code: 'POLICY_UNKNOWN_TOOL_DENIED',
        reason: `unknown tool "${classification.toolName}" denied by fail-closed policy`,
      };
    }
    if (!policy.allowUnknown && !hasExplicitApproval) {
      return {
        ...classification,
        allowed: false,
        decision: 'require_approval',
        code: 'POLICY_UNKNOWN_TOOL_APPROVAL_REQUIRED',
        reason: `unknown tool "${classification.toolName}" requires explicit approval (fail-closed)`,
      };
    }
    // Even with allowUnknown: true, unknown tools remain non-concurrent and non-replay-safe.
    return {
      ...classification,
      allowed: true,
      decision: 'allow',
      code: 'POLICY_ALLOWED',
      reason: 'unknown tool explicitly permitted',
    };
  }

  // 4. Check approval requirement vs allowed effects.
  const allowedSet = new Set(policy.allowedEffects);
  const approvalSet = new Set(policy.requireApprovalEffects);

  for (const eff of classification.effects) {
    if (approvalSet.has(eff) && !hasExplicitApproval) {
      // If destructive is both disallowed and in requireApprovalEffects, signal approval required
      // only if policy permits approval-gated execution; otherwise hard deny.
      if (!allowedSet.has(eff) && eff !== TOOL_EFFECTS.DESTRUCTIVE) {
        return {
          ...classification,
          allowed: false,
          decision: 'deny',
          code: 'POLICY_EFFECT_DENIED',
          reason: `tool "${classification.toolName}" effect "${eff}" is not permitted by policy`,
        };
      }
      return {
        ...classification,
        allowed: false,
        decision: 'require_approval',
        code: 'POLICY_APPROVAL_REQUIRED',
        reason: `tool "${classification.toolName}" effect "${eff}" requires explicit approval`,
      };
    }
    if (!allowedSet.has(eff)) {
      if (eff === TOOL_EFFECTS.DESTRUCTIVE && hasExplicitApproval) continue;
      return {
        ...classification,
        allowed: false,
        decision: 'deny',
        code: 'POLICY_EFFECT_DENIED',
        reason: `tool "${classification.toolName}" effect "${eff}" is not permitted by policy`,
      };
    }
  }

  return {
    ...classification,
    allowed: true,
    decision: 'allow',
    code: 'POLICY_ALLOWED',
    reason: 'permitted by policy',
  };
}

/**
 * Determine if a single tool call is eligible to run concurrently with other read-only calls.
 */
export function isConcurrencyEligible(toolName, args = {}, options = {}) {
  const cls = classifyTool(toolName, args, options);
  return !cls.isUnknown && cls.concurrentSafe === true;
}

/**
 * Partition an ordered list of tool calls into execution waves:
 * - Consecutive concurrency-eligible read calls are grouped into a parallel wave
 *   (bounded by maxConcurrency).
 * - Any write / exec / network / destructive / unknown call runs in its own serial wave.
 * Preserves original call indices so results can always be projected in call order.
 */
export function partitionToolBatch(toolCalls, options = {}) {
  const maxConcurrency = Number.isFinite(options.maxConcurrency)
    ? Math.max(1, Math.floor(options.maxConcurrency))
    : DEFAULT_POLICY.maxConcurrency;
  const resolveDef = typeof options.getToolDef === 'function' ? options.getToolDef : () => null;
  const customMap = options.customMap || null;

  const waves = [];
  let currentParallel = [];

  const flushParallel = () => {
    if (currentParallel.length === 0) return;
    for (let i = 0; i < currentParallel.length; i += maxConcurrency) {
      waves.push({
        mode: 'parallel',
        items: currentParallel.slice(i, i + maxConcurrency),
      });
    }
    currentParallel = [];
  };

  for (let index = 0; index < (toolCalls || []).length; index += 1) {
    const call = toolCalls[index];
    const toolDef = resolveDef(call.name);
    const cls = classifyTool(call.name, call.args, { toolDef, customMap });
    const item = { index, call, classification: cls };
    if (!cls.isUnknown && cls.concurrentSafe) {
      currentParallel.push(item);
    } else {
      flushParallel();
      waves.push({ mode: 'serial', items: [item] });
    }
  }
  flushParallel();
  return waves;
}
