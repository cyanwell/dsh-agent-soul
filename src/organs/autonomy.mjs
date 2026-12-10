// 自主循环器官 —— 「人不在了，我自己动」
//
// ★ 这个器官是从老 heartbeat（2,887 行）搬过来的，但**改了形**：
//   老版是「单次检查 + 外部计划任务」，我们这里是常驻进程里的一条规则。
//
// ★★ 搬过来时保留下来的四条设计（都是踩过坑才有的）：
//   ① 【静默判据不靠自觉】老版的注释写着：
//      「为什么不用 state.lastUserActivityAt：那个字段要主导会话主动写，
//        而实际没人写 —— 依赖我记得，就等于没有。」
//      → 这里也**不要求谁记得写**，直接读现成的、别人已经在写的事实。
//   ② 【必须排除自己】本会话每轮都在写自己的会话文件，不排掉就永远算成「刚刚有人」。
//   ③ 【总开关是硬的】手动触发也不许绕过它。老版原话：
//      「否则面板上那个按钮就成了『绕过关掉自主』的后门。」
//   ④ 【错过就错过】关机就当睡觉，不补跑。老版叫 catchUpMissed，默认 false。
//
// ★★★ 2026-11-10 D 切片（把「自己动」改回它本来的形状）：
//   ① **目标只有一个**：config.autonomy.targetSession。**绝不新建一个叫 autonomy 的容器**；
//      旧字段 autonomy.session 不自动迁移。
//      ★ 2026-11-11 修正（开发者：「自主默认下发 lead，lead 会话 id 会随交接变化，所以默认动态匹配」）：
//      D 切片把「留空」读成了「不下发」，那是**把能力收窄**了。现在：
//        · 留空  → **动态跟随《墨》当前 lead**（判定复用 DSH 心跳，见 organs/lead-target.mjs）；
//        · 填写  → 固定覆盖，不请求心跳；
//        · 解析不出（心跳不可用 / 没主导 / 缺 id / 歧义）→ fail-closed，仍然不下发。
//   ② **活跃/静默只看宿主按 session 上报的 state 时间**（control 通道的 state 帧，
//      带 sessionId + 收到时刻）。拿不到就是 UNKNOWN —— UNKNOWN 不动。
//      **不再扫本机会话文件的 mtime**：那个数会被我们自己的写入污染，
//      而且它证明的是「v4 这边有人写过」，不是「宿主那个会话里有人在」。
//   ③ 本器官**不调用 loop.turn**、不往任何会话 append 帧 —— 自主日志只落 data/autonomy.json。
//      理由写在 index.mjs 的规则注释里（同一个 mtime 不许既当判据又被自己踩脏）。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { resolveTarget, TARGET_SOURCE } from './lead-target.mjs';

/** 阶段 */
export const PHASE = {
  DISABLED: 'disabled',       // 总开关关着
  UNKNOWN: 'unknown',         // 拿不到真值（没有 target / 宿主没上报 state）—— 不动
  IDLE: 'idle',               // 人还在 / 预算用尽 / 安静时段
  AUTONOMOUS: 'autonomous',   // 可以自己动
};

/**
 * 跨宿主安全红线默认强策略：
 *   禁止 soul 无人值守自动修改外部宿主源码/插件文件，禁止无人值守自动重启外部宿主进程；
 *   外部宿主异常时仅做只读诊断并生成结构化 patchProposal（requiresHumanApproval: true）。
 */
export const HOST_MUTATION_POLICY = 'read-only-proposal';
export const HOST_MUTATION_POLICIES = Object.freeze(['read-only-proposal', 'deny-all']);
export const FORBIDDEN_AUTONOMOUS_HOST_ACTIONS = Object.freeze([
  'modify-host-source',
  'modify-host-plugin',
  'write-host-file',
  'patch-host-code',
  'restart-host',
  'kill-host',
  'reload-host-process',
]);

const HOST_MUTATION_ACTION_RE = /(?:modify|write|edit|patch|delete|overwrite)[_-]?host|host[_-]?(?:source|code|plugin|file)[_-]?(?:write|edit|patch|modify)|(?:restart|reboot|kill|stop|reload)[_-]?host/i;
const VALID_RISK_LEVELS = new Set(['low', 'medium', 'high', 'critical']);

/**
 * 为外部宿主异常生成结构化只读修复提案（patchProposal）。
 * 硬不变量：requiresHumanApproval 恒为 true，autoApplied / autoRestarted 恒为 false。
 */
export function createHostPatchProposal(input = {}) {
  const o = input && typeof input === 'object' ? input : {};
  const risk = String(o.riskLevel || 'high').toLowerCase();
  const changes = Array.isArray(o.suggestedChanges)
    ? o.suggestedChanges.map((item) => (typeof item === 'string' ? { summary: item } : { ...(item || {}) }))
    : (o.suggestedChange ? [{ summary: String(o.suggestedChange) }] : []);
  const targetFiles = Array.isArray(o.targetFiles) ? o.targetFiles.map((f) => String(f)).filter(Boolean) : [];
  const now = Number.isFinite(o.now) ? o.now : Date.now();
  return Object.freeze({
    schema: 'agent-soul/host-patch-proposal/v1',
    policy: HOST_MUTATION_POLICY,
    mode: 'read-only',
    host: String(o.host || 'external-host'),
    hostId: o.hostId == null ? null : String(o.hostId),
    anomaly: String(o.anomaly || o.action || 'host-anomaly'),
    reason: String(o.reason || '检测到外部宿主异常，按跨宿主安全红线仅生成只读修复提案').slice(0, 400),
    suggestedChanges: changes,
    targetFiles,
    riskLevel: VALID_RISK_LEVELS.has(risk) ? risk : 'high',
    diagnostics: o.diagnostics && typeof o.diagnostics === 'object' ? { ...o.diagnostics } : null,
    requiresHumanApproval: true,
    autoApplied: false,
    autoRestarted: false,
    createdAt: new Date(now).toISOString(),
  });
}

/**
 * 跨宿主安全红线守卫：
 *   · 无人值守自动修改外部宿主源码/插件文件 → 一律硬拒，转为只读 patchProposal；
 *   · 无人值守自动重启外部宿主进程 → 一律硬拒，转为只读 patchProposal；
 *   · 默认强策略 HOST_MUTATION_POLICY = 'read-only-proposal' 下不因配置打开自动开关而放行。
 */
export function guardHostMutationAction(request = {}, opts = {}) {
  const req = request && typeof request === 'object' ? request : {};
  const policy = String((opts && opts.policy) || HOST_MUTATION_POLICY);
  const action = String(req.action || '').trim();
  const autonomous = req.autonomous !== false;
  const touchesHostCode = Boolean(
    req.mutatesHostSource === true
    || req.mutatesHostPlugin === true
    || FORBIDDEN_AUTONOMOUS_HOST_ACTIONS.includes(action)
    || HOST_MUTATION_ACTION_RE.test(action),
  );
  const restartsHost = Boolean(
    req.restartsHost === true
    || /(?:restart|reboot|kill|reload)[_-]?host/i.test(action),
  );

  if (!touchesHostCode && !restartsHost) {
    return {
      allowed: true,
      blocked: false,
      policy,
      code: 'OK',
      requiresHumanApproval: false,
      patchProposal: null,
    };
  }

  const approval = req.humanApproval && typeof req.humanApproval === 'object' ? req.humanApproval : null;
  const hasExplicitHumanApproval = Boolean(
    !autonomous
    && policy === 'human-approved-only'
    && approval
    && approval.approved === true
    && String(approval.approvalId || '').trim().length > 0
    && String(approval.approvedBy || '').trim().length > 0,
  );

  if (hasExplicitHumanApproval) {
    return {
      allowed: true,
      blocked: false,
      policy,
      code: 'HUMAN_APPROVED_EXTERNAL_EXECUTION',
      requiresHumanApproval: true,
      executedBySoul: false,
      approvalId: String(approval.approvalId).trim(),
      approvedBy: String(approval.approvedBy).trim(),
      patchProposal: createHostPatchProposal({
        host: req.host,
        hostId: req.hostId,
        anomaly: action || (restartsHost ? 'restart-host' : 'modify-host-source'),
        reason: req.reason || '已通过人类显式审批，交由外部人工/受控流水线执行',
        suggestedChanges: req.suggestedChanges,
        targetFiles: req.targetFiles,
        riskLevel: req.riskLevel || (restartsHost ? 'high' : 'critical'),
        diagnostics: req.diagnostics,
      }),
    };
  }

  const kindText = restartsHost ? '自动重启外部宿主进程' : '自动修改外部宿主源码/插件文件';
  const patchProposal = createHostPatchProposal({
    host: req.host,
    hostId: req.hostId,
    anomaly: action || (restartsHost ? 'restart-host' : 'modify-host-source'),
    reason: req.reason || ('已拦截无人值守' + kindText + '请求，改为只读提案等待人类审批'),
    suggestedChanges: req.suggestedChanges || [{ summary: '需由人类审阅诊断信息后手动在宿主侧应用变更或执行重启' }],
    targetFiles: req.targetFiles,
    riskLevel: req.riskLevel || 'high',
    diagnostics: req.diagnostics,
  });

  return {
    allowed: false,
    blocked: true,
    policy: HOST_MUTATION_POLICIES.includes(policy) ? policy : HOST_MUTATION_POLICY,
    code: 'HOST_MUTATION_FORBIDDEN',
    reason: '跨宿主安全红线（' + HOST_MUTATION_POLICY + '）：禁止 soul 无人值守' + kindText + '；已生成只读 patchProposal，须人类显式审批',
    requiresHumanApproval: true,
    patchProposal,
  };
}

export const DEFAULT_AUTONOMY = {
  enabled: false,                 // ★ 默认关着。要自己动，得明确打开
  hostMutationPolicy: HOST_MUTATION_POLICY, // 硬红线默认强策略：read-only-proposal
  allowAutonomousHostCodeEdit: false,       // 禁止无人值守自动改外部宿主源码/插件
  allowAutonomousHostRestart: false,        // 禁止无人值守自动重启外部宿主进程
  // ★ 2026-11-11：留空 = **动态跟随当前 lead**；显式填写 = 固定覆盖；解析不出 = 不下发。
  targetSession: null,
  // ★ 2026-11-10 D 切片删掉了「推不动就 v4 自己跑」的退路，于是 pushToHost=false 只有一个意思：
  //   **没有腿，就不动**（不是退回自跑）。2026-11-11 把它显式写进判定，别再让它当摆设。
  pushToHost: true,
  idleThresholdMinutes: 15,       // 宿主上报的「该会话最后一次活动」距今多久算「人不在」
  // ★★ 2026-11-11（开发者要求照 v3 补回）：**预热窗口**。
  //   v3 是「等 5 分钟不回应 → 开始倒计时 15 分钟」，也就是**总共 20 分钟**才开始自己动。
  //   v4 之前少了前 5 分钟那层，于是心跳比 v3 早 5 分钟 —— 那不是改进，是丢了一个设计。
  //   语义：静默分钟数 < idleThreshold 时是「他还在」；
  //         [idleThreshold, idleThreshold + warmup) 是「刚安静下来，先看着」；
  //         >= idleThreshold + warmup 才是「人真的不在，可以自己动」。
  warmupMinutes: 5,
  // ★★ 2026-11-11（开发者提示 + 查 bridge 源码后加的）：**让宿主自己挑投给谁**。
  //   bridge 第 82 行写着「followup 默认投给谁；空 = 自动挑一个 live root agent」——
  //   **谁是 lead 是宿主的知识，不是框架的知识。** v4 之前硬要先自己解析出 lead 才肯推，
  //   等于把宿主已经会做的事又做了一遍，而且做不好时（心跳超时）整条路断掉。
  //   打开它：解析不出 lead 也能推，由宿主挑；回执也改为采信宿主，不自己判 ambiguous。
  letHostPick: false,
  // ★ 2026-11-11（开发者定）：24 → 8。预算不是目标，是上限 —— 8 次已经够一天里零星叫醒几轮。
  maxRunsPerDay: 8,               // 一天最多自己动多少次（预算，不是目标）
  quietHours: null,               // [起, 止]，如 [2, 7]；null = 不设
  ignoreSessions: [],             // ★ 仅 idleMinutes() 人工诊断用；不再参与判定
  // ★ 失败退避：投递失败不是「再来一次」，是「隔一会儿再看」。
  //   60 秒一 tick 时若没有退避，三次失败就刚好 3 分钟 —— 那正是要消灭的「紧密重试」。
  retryBackoffSeconds: 120,
  retryBackoffMaxSeconds: 900,
};

/**
 * 扫自己库里的会话文件，算「距上次有人说话多久」。
 *
 * ★ 2026-11-10 D 切片之后：**这个函数不再参与「该不该自己动」的判定**。
 *   保留它只为一件事：人工诊断（tools/autonomy-selftest.mjs 与排障）时能看到
 *   「本机这些会话文件最后一次被写是什么时候」。若拿它当判据，就等于让 v4 自己的
 *   写入把自主时间永远推后 —— 这是本轮要修的死循环。
 *
 * ★ 用 mtime 而不是「最后一条 user 帧的 t」，是因为：
 *   读 mtime 是一次 stat（1000 个会话 123ms），读最后一帧要读文件（6 秒）。
 */
export function idleMinutes(store, opts) {
  const o = opts || {};
  const ignore = o.ignoreSessions || [];
  const now = o.now || Date.now();

  let newest = 0;
  let newestId = '';
  let total = 0;
  let skipped = 0;

  // ★ 不要 fresh（2026-11-07）：fresh 会重读 1006 个会话首行 = 2.16 秒，
  //   而自主循环每 60 秒 tick 一次 —— 那等于每次 tick 白烧 2 秒。
  for (const meta of store.list()) {
    total++;
    const hit = ignore.some(frag => frag && meta.id.includes(frag));
    if (hit) { skipped++; continue; }
    const f = path.join(store.dir(meta.id), 'frames.jsonl');
    let st;
    try { st = fs.statSync(f); } catch { continue; }
    if (st.mtimeMs > newest) { newest = st.mtimeMs; newestId = meta.id; }
  }

  if (!newest) return { ok: false, minutes: null, why: '扫不到任何会话文件', total, skipped };
  return {
    ok: true,
    minutes: Math.max(0, Math.round((now - newest) / 60000)),
    lastActivityAt: new Date(newest).toISOString(),
    lastSessionId: newestId,
    scanned: total,
    skipped,
  };
}

/**
 * 现在该处于什么阶段。纯函数，不碰磁盘，好测。
 *
 * ★ 判定顺序不能变：
 *   总开关 → 推不推宿主 → 这一次的目标是谁 → 有没有宿主真值 → 人还在吗 → 预算还有吗 → 安静时段吗 → 可以动
 *
 * ★★ 为什么「目标」排在「真值」前面：没有目标时连问宿主都没意义 ——
 *   我们不知道该问哪个会话，也**绝不替谁挑一个**（旧行为是新建 autonomy 容器，已删）。
 * ★★ 为什么「真值」排在「人还在吗」前面：拿不到就是 UNKNOWN，不许把「不知道」
 *   当成「他离开了」—— 那会让一次收不到 state 变成一次自己动。
 *
 * ★★★ 2026-11-11：目标**不再只看 config 里那一格**。传入的 target（由 Autonomy.check 解析好）
 *   可以是「跟随当前 lead」的结果 —— 但**一次判定只认一个 id**：
 *   这个函数的 targetSession 就是那一个，投递/活动/回执全都用它，函数内部不再重新解析。
 */
export function decidePhase({ now, state, config, hostActivity, target }) {
  const cfg = { ...DEFAULT_AUTONOMY, ...(config || {}) };
  const st = state || {};

  // ① 总开关 —— 硬的
  if (!cfg.enabled) return { phase: PHASE.DISABLED, reason: '总开关关闭' };

  // ①-b ★ pushToHost=false：没有推宿主这条腿，也**没有自跑退路**（D 切片已删 loop.turn）→ 不动。
  //   它不是总开关（enabled 确实开着），所以报 idle 而不是 disabled ——
  //   面板上「开着但没腿」和「关着」必须能分开看。
  if (cfg.pushToHost === false) {
    return { phase: PHASE.IDLE, reason: 'autonomy.pushToHost=false（不推宿主，也没有自跑退路）—— 不动' };
  }

  // ② 目标 —— 显式填写 = 固定覆盖；留空 = 跟随当前 lead（解析结果由调用方传进来）
  const tgt = (target && typeof target === 'object')
    ? target
    : resolveTarget({ config: cfg, dynamic: null, nowMs: now });
  if (tgt.ok !== true && !cfg.letHostPick) {
    return {
      phase: PHASE.UNKNOWN,
      reason: String(tgt.why || '没有 targetSession，也解析不到当前 lead')
        + ' —— fail-closed，不下发；绝不新建 autonomy 容器',
      targetSession: null,
      target: tgt,
      targetSource: tgt.source || TARGET_SOURCE.NONE,
    };
  }
  // ★ letHostPick 时允许没有 targetSession —— 由宿主挑投给谁（bridge 会自动挑 live root）。
  const targetSession = tgt.ok === true ? String(tgt.sessionId).trim() : '';

  // ③ 宿主真值 —— 拿不到就不动
  const ha = hostActivity;
  if (!ha || ha.ok !== true || !Number.isFinite(ha.minutes)) {
    return {
      phase: PHASE.UNKNOWN,
      reason: '拿不到宿主按 session 上报的活跃时间（UNKNOWN，不动）'
        + (ha && ha.why ? '：' + ha.why : ''),
      targetSession,
      target: tgt,
      targetSource: tgt.source,
      hostActivity: ha || null,
    };
  }

  // ④ 人还在吗 —— ★ 2026-11-11 加了预热窗口（照 v3 补回）
  const warm = Math.max(0, Number(cfg.warmupMinutes) || 0);
  const needMinutes = Number(cfg.idleThresholdMinutes) + warm;
  if (ha.minutes < needMinutes) {
    const warming = ha.minutes >= cfg.idleThresholdMinutes;
    return {
      phase: PHASE.IDLE,
      reason: warming
        ? '预热中：已静默 ' + Math.round(ha.minutes) + ' 分钟，还要再等 '
          + Math.max(0, Math.ceil(needMinutes - ha.minutes)) + ' 分钟（阈值 ' + cfg.idleThresholdMinutes
          + ' + 预热 ' + warm + '）'
        : '他 ' + Math.round(ha.minutes) + ' 分钟前还在（宿主上报）· 静息中',
      targetSession,
      target: tgt,
      targetSource: tgt.source,
      hostActivity: ha,
    };
  }

  // ⑤ 今日预算
  const today = new Date(now).toISOString().slice(0, 10);
  const used = st.runsTodayDate === today ? (st.runsToday || 0) : 0;
  if (used >= cfg.maxRunsPerDay) {
    return {
      phase: PHASE.IDLE,
      reason: '今日已自己动 ' + used + ' 次，预算用尽',
      targetSession,
      target: tgt,
      targetSource: tgt.source,
      hostActivity: ha,
    };
  }

  // ⑥ 安静时段
  if (Array.isArray(cfg.quietHours) && cfg.quietHours.length === 2) {
    const h = new Date(now).getHours();
    const [s, e] = cfg.quietHours;
    const inQuiet = s < e ? (h >= s && h < e) : (h >= s || h < e);
    if (inQuiet) {
      return {
        phase: PHASE.IDLE,
        reason: '安静时段 ' + s + '-' + e + ' 点',
        targetSession,
        target: tgt,
        targetSource: tgt.source,
        hostActivity: ha,
      };
    }
  }

  return {
    phase: PHASE.AUTONOMOUS,
    reason: '他已经 ' + Math.round(ha.minutes) + ' 分钟没在该会话说话（阈值 ' + cfg.idleThresholdMinutes + ' 分钟）',
    idleMinutes: Math.round(ha.minutes),
    targetSession,
    target: tgt,
    targetSource: tgt.source,
    hostActivity: ha,
    runsToday: used,
  };
}

/**
 * 进入自主时间时，给目标会话的那段话。
 *
 * ★ 这段文本本身就是设计 —— 它决定了「自主」会不会变成「表演」。
 *   三条都在里面：说清为什么、不许汇报自己在自主、要求落盘。
 */
export function autonomousPrompt(phase, opts) {
  const o = opts || {};
  const th = o.threshold || DEFAULT_AUTONOMY.idleThresholdMinutes;
  const lines = [
    `【自主】静默 ${phase.idleMinutes} 分钟，阈值 ${th} 分钟。`,
    '',
    `他在 ${phase.idleMinutes} 分钟前说过话，之后没有动作。这是你自己进入的自主时间。`,
    '',
    '不必汇报「我在自主」，直接做事。做完把结论落盘，别停在半路。',
  ];
  return lines.join('\n');
}

/**
 * 自主循环 —— 一条规则 + 一份状态。
 *
 * ★ 状态写在哪：跟自己的库在一起（data/autonomy.json），不进 DSH 的任何目录，
 *   **也不进任何会话的 frames.jsonl**（那会污染静默判据，见文件头）。
 *
 * ★ 它**不决定要不要动**这件事之外的任何事：投递给谁、投没投到，都由
 *   organs/autonomy-host.mjs 用控制通道的回执回答。本类只给「该动了」与「预算」。
 */
export class Autonomy {
  constructor(store, config, stateFile) {
    this.store = store;
    const raw = { ...(config || {}) };
    // ★ 旧字段不迁移：它曾经是「自主落在哪个会话」，语义是「没有就新建」。
    //   现在目标是 targetSession（留空 = 跟随当前 lead，2026-11-11）。把旧值原样搬过来会**悄悄**
    //   把自主**钉死**在一个旧容器上（那是固定覆盖，不是跟随）—— 那不是迁移，那是替人做决定。
    this.legacySession = raw.session == null ? '' : String(raw.session).trim();
    delete raw.session;
    this.config = {
      ...DEFAULT_AUTONOMY,
      ...raw,
      // 跨宿主安全红线：默认强策略不允许被配置弱化为无人值守改写/重启外部宿主
      hostMutationPolicy: HOST_MUTATION_POLICIES.includes(raw.hostMutationPolicy) ? raw.hostMutationPolicy : HOST_MUTATION_POLICY,
      allowAutonomousHostCodeEdit: false,
      allowAutonomousHostRestart: false,
    };
    // ★★ 2026-11-10（三项死读数修复之三）：记下**这份配置与状态是什么时刻读进来的**。
    //   没有这两个时间戳，就没法区分「旧快照」与「真冲突」。
    this.configAtMs = Date.now();
    this.stateFile = stateFile;
    this.state = this.#load();
    this.stateAtMs = Date.now();
    // ★ 活跃真值的提供者：由 index.mjs 挂上（它拿得到 control hub），
    //   测试可以直接传第二参覆盖。没挂 = 拿不到 = UNKNOWN（不动）。
    //   ★ 2026-11-11：它现在拿到的第二参是**这一次 tick 解析好的目标**（{ok, sessionId, source}）——
    //     活跃真值必须按**同一个 id** 去问宿主，否则「用 A 判断静默、投给 B」。
    this.hostActivityProvider = null;
    // ★ 动态目标的提供者：由 index.mjs 挂上（它拿得到心跳解析器）。
    //   没挂 = 留空就解析不出 = UNKNOWN（不动）—— 绝不自作主张挑一个。
    this.leadTargetProvider = null;
    // 解析结果有效期（null = 用 lead-target 的默认值）
    this.leadTargetTtlMs = null;
    // 空闲检查定时器句柄（仅在 enabled=true 且启动时活跃，reconfigure 时动态启停，防止重复定时器泄漏）
    this._idleTimer = null;
    this._idleCheckFn = null;
    this._idleCheckIntervalMs = 60 * 1000;
  }

  /** 启动或重建空闲检查定时器（防重复定时器泄漏）。 */
  startIdleTimer(checkFn = null, intervalMs = null) {
    if (typeof checkFn === 'function') this._idleCheckFn = checkFn;
    if (Number.isFinite(Number(intervalMs)) && Number(intervalMs) >= 1000) {
      this._idleCheckIntervalMs = Math.floor(Number(intervalMs));
    }
    this.stopIdleTimer();
    if (!this.config.enabled) return false;
    const fn = typeof this._idleCheckFn === 'function'
      ? this._idleCheckFn
      : () => { try { this.check(); } catch {} };
    const timer = setInterval(fn, this._idleCheckIntervalMs);
    if (timer && typeof timer.unref === 'function') timer.unref();
    this._idleTimer = timer;
    return true;
  }

  /** 停止空闲检查定时器并释放句柄。 */
  stopIdleTimer() {
    if (this._idleTimer) {
      try { clearInterval(this._idleTimer); } catch {}
      this._idleTimer = null;
    }
  }

  /** 当前空闲检查定时器是否处于运行态。 */
  isIdleTimerRunning() {
    return Boolean(this._idleTimer);
  }

  /**
   * 原子热更新自主配置（总开关、静默阈值、预热期、每日预算、安静时段、目标会话等），
   * 并根据 enabled 状态动态启动或停止空闲检查定时器（绝不产生重复定时器泄漏）。
   * 兼容直接传入 autonomy 配置段或完整 config（含 config.autonomy）。
   */
  reconfigure(nextCfg = {}) {
    const src = (nextCfg && typeof nextCfg === 'object' && nextCfg.autonomy && typeof nextCfg.autonomy === 'object' && !Array.isArray(nextCfg.autonomy))
      ? nextCfg.autonomy
      : (nextCfg && typeof nextCfg === 'object' ? nextCfg : {});
    const raw = { ...src };
    if (raw.session != null && String(raw.session).trim()) {
      this.legacySession = String(raw.session).trim();
    }
    delete raw.session;

    const merged = {
      ...DEFAULT_AUTONOMY,
      ...(this.config || {}),
      ...raw,
      // 跨宿主安全红线始终锁定，不允许热更新弱化
      hostMutationPolicy: HOST_MUTATION_POLICIES.includes(raw.hostMutationPolicy)
        ? raw.hostMutationPolicy
        : (HOST_MUTATION_POLICIES.includes(this.config?.hostMutationPolicy) ? this.config.hostMutationPolicy : HOST_MUTATION_POLICY),
      allowAutonomousHostCodeEdit: false,
      allowAutonomousHostRestart: false,
    };

    if (merged.idleThresholdMinutes != null) {
      const n = Number(merged.idleThresholdMinutes);
      merged.idleThresholdMinutes = Number.isFinite(n) && n >= 1 ? Math.floor(n) : DEFAULT_AUTONOMY.idleThresholdMinutes;
    }
    if (merged.warmupMinutes != null) {
      const n = Number(merged.warmupMinutes);
      merged.warmupMinutes = Number.isFinite(n) && n >= 0 ? Math.floor(n) : DEFAULT_AUTONOMY.warmupMinutes;
    }
    if (merged.maxRunsPerDay != null) {
      const n = Number(merged.maxRunsPerDay);
      merged.maxRunsPerDay = Number.isFinite(n) && n >= 0 ? Math.floor(n) : DEFAULT_AUTONOMY.maxRunsPerDay;
    }
    if (merged.quietHours !== null && merged.quietHours !== undefined) {
      if (Array.isArray(merged.quietHours) && merged.quietHours.length === 2
        && Number.isFinite(Number(merged.quietHours[0])) && Number.isFinite(Number(merged.quietHours[1]))) {
        merged.quietHours = [Math.floor(Number(merged.quietHours[0])), Math.floor(Number(merged.quietHours[1]))];
      } else {
        merged.quietHours = null;
      }
    } else {
      merged.quietHours = null;
    }
    merged.enabled = Boolean(merged.enabled);

    const nextIntervalMs = Number.isFinite(Number(raw.checkIntervalMs)) && Number(raw.checkIntervalMs) >= 1000
      ? Math.floor(Number(raw.checkIntervalMs))
      : this._idleCheckIntervalMs;
    const intervalChanged = nextIntervalMs !== this._idleCheckIntervalMs;
    this._idleCheckIntervalMs = nextIntervalMs;

    this.config = merged;
    this.configAtMs = Date.now();

    if (this.config.enabled) {
      if (!this._idleTimer || intervalChanged) {
        this.startIdleTimer(this._idleCheckFn, this._idleCheckIntervalMs);
      }
    } else {
      this.stopIdleTimer();
    }

    return {
      ok: true,
      enabled: this.config.enabled,
      timerRunning: Boolean(this._idleTimer),
      config: { ...this.config },
    };
  }

  /** 释放自主器官持有的定时器资源。 */
  dispose() {
    this.stopIdleTimer();
  }

  #load() {
    try { return JSON.parse(fs.readFileSync(this.stateFile, 'utf8')); }
    catch { return { runsToday: 0, runsTodayDate: null, lastAutonomousAt: null }; }
  }

  #save() {
    try {
      fs.mkdirSync(path.dirname(this.stateFile), { recursive: true });
      fs.writeFileSync(this.stateFile, JSON.stringify(this.state, null, 1), 'utf8');
    } catch { /* 写不了就算了，下次重来 */ }
  }

  /** 宿主上报的活跃真值（没有提供者 / 提供者抛 = 拿不到）。 */
  #activity(now, tgt) {
    if (typeof this.hostActivityProvider !== 'function') return null;
    try { return this.hostActivityProvider(now, tgt || null); } catch { return null; }
  }

  /**
   * 这一次判定的目标（显式填写 → 固定覆盖；留空 → 跟随当前 lead）。
   *
   * ★ 只解析**一次**：check() 把结果同时交给 decidePhase 与 hostActivityProvider，
   *   于是「用哪个会话判静默」「投给谁」「回执要等于谁」是同一个 id ——
   *   而不是三处各自去读一次配置/心跳（那会长出一处旧一处新）。
   */
  #target(now) {
    const fixed = String(this.config.targetSession == null ? '' : this.config.targetSession).trim();
    if (fixed) return resolveTarget({ config: this.config, dynamic: null, nowMs: now });
    let dynamic = null;
    if (typeof this.leadTargetProvider === 'function') {
      try { dynamic = this.leadTargetProvider(now); }
      catch { dynamic = { ok: false, why: '解析当前 lead 时抛了异常（fail-closed）' }; }
    }
    return resolveTarget({
      config: this.config, dynamic, nowMs: now,
      ttlMs: Number.isFinite(this.leadTargetTtlMs) ? this.leadTargetTtlMs : undefined,
    });
  }

  /**
   * 现在该不该自己动。
   * @param {number} [now]
   * @param {object|null} [hostActivity] 显式注入（测试用）；不传才问 provider。
   *   语义见 decidePhase ③：拿不到 = UNKNOWN = 不动。
   * @param {object} [target] 显式注入目标（测试用）；不传就按 config/心跳解析。
   */
  check(now, hostActivity, target) {
    const t = now || Date.now();
    // ★★ 顺序要紧：先定目标，再拿目标去问活跃真值 —— 同一个 id。
    const tgt = target !== undefined ? target : this.#target(t);
    const ha = hostActivity !== undefined ? hostActivity : this.#activity(t, tgt);
    const phase = decidePhase({
      now: t,
      state: this.state,
      config: this.config,
      hostActivity: ha,
      target: tgt,
    });
    return { ...phase, hostActivity: ha, target: tgt };
  }

  /** 记一次「我动了」—— 预算 +1，时间戳更新。★ 只有**投递成功**才许调它。 */
  recordRun(now) {
    const t = now || Date.now();
    const today = new Date(t).toISOString().slice(0, 10);
    if (this.state.runsTodayDate !== today) { this.state.runsTodayDate = today; this.state.runsToday = 0; }
    this.state.runsToday++;
    this.state.lastAutonomousAt = new Date(t).toISOString();
    this.#save();
    return this.state;
  }

  /**
   * 记一次**投递尝试**的结果（成功或失败都记）。
   *
   * ★ 为什么要它：自主的真相不在「v4 判出该动了」，而在「宿主回执说投到了」。
   *   失败也要留痕 —— 否则下次看到 runsToday 没涨，没人知道是因为没人叫还是因为叫不动。
   * ★ 落点是 autonomy.json，**不写任何会话**（写会话 = 污染 target 镜像的 mtime）。
   */
  recordAttempt(rec) {
    const r = rec || {};
    const t = Number.isFinite(r.at) ? r.at : Date.now();
    this.state.lastAttempt = {
      at: new Date(t).toISOString(),
      outcome: String(r.outcome || 'unknown'),   // delivered / failed
      stage: String(r.stage || '').slice(0, 60),
      reason: String(r.reason || '').slice(0, 300),
      host: r.host == null ? null : String(r.host).slice(0, 80),
      target: r.target == null ? null : String(r.target).slice(0, 120),
      // ★ 2026-11-11：这一次的目标是「人填的」还是「跟随 lead」—— 交接能不能被查出来，靠的就是它。
      source: r.source == null ? null : String(r.source).slice(0, 40),
      kind: r.kind == null ? null : String(r.kind).slice(0, 40),
      key: r.key == null ? null : String(r.key).slice(0, 120),
    };
    this.#save();
    return this.state.lastAttempt;
  }

  /** 跨宿主安全红线检查（默认 read-only-proposal，无人值守改宿主源码/重启一律拦截为只读提案） */
  guardHostAction(request) {
    return guardHostMutationAction(request, { policy: this.config.hostMutationPolicy });
  }

  /** 外部宿主异常时仅做只读诊断并生成结构化 patchProposal */
  proposeHostPatch(info) {
    return createHostPatchProposal(info);
  }

  /** 手动触发 —— ★ 仍然看总开关，这是老版立的规矩 */
  manual(now) {
    if (!this.config.enabled) return { ok: false, reason: '总开关关闭，手动也不许绕过' };
    return { ok: true, reason: '手动触发', phase: PHASE.AUTONOMOUS };
  }

  /** 按需获取与本自主器官同目录的持久化意图队列（purpose-queue.json）。 */
  getPurposeQueue(opts = {}) {
    if (!this._purposeQueue) {
      const dir = this.stateFile ? path.dirname(this.stateFile) : null;
      this._purposeQueue = new PurposeQueue({ dataDir: dir, ...opts });
    }
    return this._purposeQueue;
  }
}

// ============================================================================
// Persistent Purpose Queue (crash-safe atomic JSON queue for multi-step intents)
// ============================================================================

export const PURPOSE_STATUSES = Object.freeze([
  'pending',
  'claimed',
  'deferred',
  'completed',
  'expired',
  'cancelled',
]);

const DEFAULT_PURPOSE_FILENAME = 'purpose-queue.json';
const DEFAULT_PURPOSE_LEASE_MS = 5 * 60 * 1000;
const DEFAULT_PURPOSE_MAX_ITEMS = 500;

function writeJsonFileAtomicSync(filePath, data) {
  const dir = path.dirname(filePath);
  fs.mkdirSync(dir, { recursive: true });
  const content = JSON.stringify(data, null, 2) + '\n';
  const tmpPath = filePath + '.tmp-' + process.pid + '-' + crypto.randomBytes(4).toString('hex');
  let fd = null;
  try {
    fd = fs.openSync(tmpPath, 'wx');
    fs.writeFileSync(fd, content, 'utf8');
    try { fs.fsyncSync(fd); } catch {}
    fs.closeSync(fd);
    fd = null;
    try {
      fs.renameSync(tmpPath, filePath);
    } catch (renameErr) {
      // Windows antivirus / transient handle fallback: overwrite cleanly then remove tmp
      fs.writeFileSync(filePath, content, 'utf8');
      try { fs.unlinkSync(tmpPath); } catch {}
      if (!fs.existsSync(filePath)) throw renameErr;
    }
  } catch (err) {
    if (fd !== null) {
      try { fs.closeSync(fd); } catch {}
    }
    try { if (fs.existsSync(tmpPath)) fs.unlinkSync(tmpPath); } catch {}
    throw err;
  }
}

function normalizePurposeSteps(steps) {
  if (!Array.isArray(steps)) return [];
  return steps.map((s, idx) => {
    if (typeof s === 'string') {
      return { id: 'step_' + (idx + 1), text: s.trim(), done: false, completedAt: null };
    }
    const obj = s && typeof s === 'object' ? s : {};
    return {
      id: String(obj.id || ('step_' + (idx + 1))),
      text: String(obj.text || obj.title || '').trim(),
      done: obj.done === true,
      completedAt: obj.completedAt ?? null,
    };
  }).filter((s) => s.text.length > 0);
}

function clonePurposeItem(item) {
  if (!item) return null;
  return {
    ...item,
    steps: Array.isArray(item.steps) ? item.steps.map((s) => ({ ...s })) : [],
    payload: item.payload && typeof item.payload === 'object' ? JSON.parse(JSON.stringify(item.payload)) : item.payload,
  };
}

function comparePurposeOrder(a, b) {
  if (b.priority !== a.priority) return b.priority - a.priority;
  if (a.createdAt !== b.createdAt) return a.createdAt - b.createdAt;
  return a.id < b.id ? -1 : (a.id > b.id ? 1 : 0);
}

/**
 * Crash-safe persistent queue for multi-step autonomous intents (`purpose-queue.json`).
 * Supports priority ordering, `notBefore` scheduling, `expiresAt` expiration,
 * claim leases (auto-reclaimed after crash), multi-step completion, and defer/list APIs.
 */
export class PurposeQueue {
  constructor(opts = {}) {
    const o = opts && typeof opts === 'object' ? opts : {};
    if (o.filePath) {
      this.filePath = path.resolve(String(o.filePath));
    } else if (o.dataDir) {
      this.filePath = path.join(path.resolve(String(o.dataDir)), String(o.filename || DEFAULT_PURPOSE_FILENAME));
    } else {
      throw new TypeError('PurposeQueue requires dataDir or filePath');
    }
    this._now = typeof o.now === 'function' ? o.now : () => Date.now();
    this._maxItems = Number.isFinite(Number(o.maxItems)) ? Math.max(10, Math.floor(Number(o.maxItems))) : DEFAULT_PURPOSE_MAX_ITEMS;
    this._items = [];
    this.reload();
  }

  #nowMs(override) {
    return Number.isFinite(Number(override)) ? Math.floor(Number(override)) : this._now();
  }

  #save() {
    if (this._items.length > this._maxItems) {
      // Prune oldest terminal items first to keep disk file bounded without losing active intents.
      const active = this._items.filter((x) => x.status === 'pending' || x.status === 'claimed' || x.status === 'deferred');
      const terminal = this._items
        .filter((x) => x.status === 'completed' || x.status === 'expired' || x.status === 'cancelled')
        .sort((a, b) => (b.updatedAt || 0) - (a.updatedAt || 0));
      const room = Math.max(0, this._maxItems - active.length);
      this._items = [...active, ...terminal.slice(0, room)];
    }
    writeJsonFileAtomicSync(this.filePath, {
      schema: 'agent-soul/purpose-queue/v1',
      updatedAt: new Date(this.#nowMs()).toISOString(),
      items: this._items,
    });
  }

  /** Reload queue state from disk (crash recovery / cross-restart verification). */
  reload() {
    if (!fs.existsSync(this.filePath)) {
      this._items = [];
      return this.list({ includeTerminal: true });
    }
    const raw = fs.readFileSync(this.filePath, 'utf8').replace(/^\uFEFF/, '');
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object' || !Array.isArray(parsed.items)) {
      throw new Error('PurposeQueue file is malformed: missing items array');
    }
    this._items = parsed.items.filter((x) => x && typeof x === 'object' && typeof x.id === 'string').map(clonePurposeItem);
    return this.list({ includeTerminal: true });
  }

  #reconcileTimeState(t) {
    let dirty = false;
    for (const item of this._items) {
      if (item.status === 'completed' || item.status === 'cancelled' || item.status === 'expired') continue;
      if (Number.isFinite(item.expiresAt) && t >= item.expiresAt) {
        item.status = 'expired';
        item.claimedBy = null;
        item.leaseUntil = null;
        item.updatedAt = t;
        dirty = true;
        continue;
      }
      if (item.status === 'claimed' && Number.isFinite(item.leaseUntil) && t >= item.leaseUntil) {
        item.status = 'pending';
        item.claimedBy = null;
        item.claimedAt = null;
        item.leaseUntil = null;
        item.updatedAt = t;
        dirty = true;
      }
    }
    if (dirty) this.#save();
    return dirty;
  }

  /** Pure in-memory time-state projection (read-only: never mutates state or writes disk). */
  #projectItem(item, t) {
    const copy = clonePurposeItem(item);
    if (!copy) return null;
    if (copy.status === 'completed' || copy.status === 'cancelled' || copy.status === 'expired') {
      return copy;
    }
    if (Number.isFinite(copy.expiresAt) && t >= copy.expiresAt) {
      copy.status = 'expired';
      copy.claimedBy = null;
      copy.leaseUntil = null;
      return copy;
    }
    if (copy.status === 'claimed' && Number.isFinite(copy.leaseUntil) && t >= copy.leaseUntil) {
      copy.status = 'pending';
      copy.claimedBy = null;
      copy.claimedAt = null;
      copy.leaseUntil = null;
      return copy;
    }
    return copy;
  }

  /** Enqueue a new autonomous intent and persist atomically to disk. */
  enqueue(spec = {}) {
    const s = spec && typeof spec === 'object' ? spec : {};
    const title = String(s.title || s.goal || '').trim();
    if (!title) throw new TypeError('PurposeQueue.enqueue requires a non-empty title');
    const t = this.#nowMs(s.now);
    this.#reconcileTimeState(t);

    const dedupeKey = s.dedupeKey != null && String(s.dedupeKey).trim() !== '' ? String(s.dedupeKey).trim() : null;
    if (dedupeKey) {
      const existing = this._items.find(
        (x) => x.dedupeKey === dedupeKey && (x.status === 'pending' || x.status === 'claimed' || x.status === 'deferred'),
      );
      if (existing) return clonePurposeItem(existing);
    }

    const id = s.id ? String(s.id).trim() : ('purp_' + t + '_' + crypto.randomBytes(4).toString('hex'));
    if (this._items.some((x) => x.id === id)) {
      throw new Error('PurposeQueue item id already exists: ' + id);
    }

    const priority = Number.isFinite(Number(s.priority))
      ? Math.max(0, Math.min(1000, Math.floor(Number(s.priority))))
      : 50;
    const notBefore = Number.isFinite(Number(s.notBefore)) ? Math.floor(Number(s.notBefore)) : null;
    const expiresAt = Number.isFinite(Number(s.expiresAt)) ? Math.floor(Number(s.expiresAt)) : null;
    const maxAttempts = Number.isFinite(Number(s.maxAttempts)) ? Math.max(1, Math.floor(Number(s.maxAttempts))) : 5;
    const steps = normalizePurposeSteps(s.steps);

    const item = {
      id,
      title: title.slice(0, 300),
      kind: String(s.kind || 'task').trim().slice(0, 64) || 'task',
      dedupeKey,
      priority,
      status: (expiresAt !== null && t >= expiresAt) ? 'expired' : 'pending',
      steps,
      currentStep: 0,
      payload: s.payload === undefined ? null : JSON.parse(JSON.stringify(s.payload)),
      notBefore,
      expiresAt,
      attempts: 0,
      maxAttempts,
      claimedBy: null,
      claimedAt: null,
      leaseUntil: null,
      createdAt: t,
      updatedAt: t,
      completedAt: null,
      result: null,
      lastError: null,
    };

    this._items.push(item);
    this.#save();
    return clonePurposeItem(item);
  }

  /** Claim the highest-priority ready intent respecting `notBefore` and `expiresAt`. */
  claim(opts = {}) {
    const o = opts && typeof opts === 'object' ? opts : {};
    const t = this.#nowMs(o.now);
    const workerId = String(o.workerId || 'autonomy').trim() || 'autonomy';
    const leaseMs = Number.isFinite(Number(o.leaseMs)) ? Math.max(1000, Math.floor(Number(o.leaseMs))) : DEFAULT_PURPOSE_LEASE_MS;
    const kindFilter = o.kind != null ? String(o.kind).trim() : null;

    this.#reconcileTimeState(t);

    const eligible = this._items.filter((item) => {
      if (item.status !== 'pending' && item.status !== 'deferred') return false;
      if (kindFilter && item.kind !== kindFilter) return false;
      if (Number.isFinite(item.notBefore) && t < item.notBefore) return false;
      if (Number.isFinite(item.expiresAt) && t >= item.expiresAt) return false;
      if (item.attempts >= item.maxAttempts) return false;
      return true;
    }).sort(comparePurposeOrder);

    if (eligible.length === 0) return null;

    const chosen = eligible[0];
    chosen.status = 'claimed';
    chosen.claimedBy = workerId;
    chosen.claimedAt = t;
    chosen.leaseUntil = t + leaseMs;
    chosen.attempts += 1;
    chosen.updatedAt = t;
    this.#save();
    return clonePurposeItem(chosen);
  }

  /** Complete an intent (or advance a single step when `opts.advanceStep: true` on multi-step items). */
  complete(id, result = null, opts = {}) {
    const key = String(id || '').trim();
    const item = this._items.find((x) => x.id === key);
    if (!item) return null;
    const o = opts && typeof opts === 'object' ? opts : {};
    const t = this.#nowMs(o.now);

    if (o.advanceStep === true && Array.isArray(item.steps) && item.steps.length > 0) {
      const idx = Number.isFinite(Number(o.stepIndex)) ? Math.floor(Number(o.stepIndex)) : item.currentStep;
      if (idx >= 0 && idx < item.steps.length) {
        item.steps[idx].done = true;
        item.steps[idx].completedAt = t;
      }
      const nextUndone = item.steps.findIndex((s) => !s.done);
      if (nextUndone >= 0) {
        item.currentStep = nextUndone;
        item.attempts = 0; // Reset per-step attempt budget so >maxAttempts multi-step tasks never stall
        item.status = Number.isFinite(Number(o.nextNotBefore)) ? 'deferred' : 'pending';
        if (Number.isFinite(Number(o.nextNotBefore))) item.notBefore = Math.floor(Number(o.nextNotBefore));
        item.claimedBy = null;
        item.claimedAt = null;
        item.leaseUntil = null;
        item.result = result === undefined ? item.result : result;
        item.updatedAt = t;
        this.#save();
        return clonePurposeItem(item);
      }
      item.currentStep = item.steps.length;
    } else if (Array.isArray(item.steps) && item.steps.length > 0) {
      for (const s of item.steps) {
        if (!s.done) {
          s.done = true;
          s.completedAt = t;
        }
      }
      item.currentStep = item.steps.length;
    }

    item.status = 'completed';
    item.completedAt = t;
    item.claimedBy = null;
    item.leaseUntil = null;
    item.result = result === undefined ? null : result;
    item.lastError = null;
    item.updatedAt = t;
    this.#save();
    return clonePurposeItem(item);
  }

  /** Defer an intent to a later `notBefore` (or `now + delayMs`) and persist atomically. */
  defer(id, opts = {}) {
    const key = String(id || '').trim();
    const item = this._items.find((x) => x.id === key);
    if (!item) return null;
    const o = opts && typeof opts === 'object' ? opts : {};
    const t = this.#nowMs(o.now);
    const delayMs = Number.isFinite(Number(o.delayMs)) ? Math.max(0, Math.floor(Number(o.delayMs))) : 60_000;
    const nextNotBefore = Number.isFinite(Number(o.notBefore)) ? Math.floor(Number(o.notBefore)) : (t + delayMs);

    item.status = (Number.isFinite(item.expiresAt) && t >= item.expiresAt) ? 'expired' : 'deferred';
    item.notBefore = nextNotBefore;
    if (Number.isFinite(Number(o.priority))) {
      item.priority = Math.max(0, Math.min(1000, Math.floor(Number(o.priority))));
    }
    item.claimedBy = null;
    item.claimedAt = null;
    item.leaseUntil = null;
    if (o.reason != null) item.lastError = String(o.reason).slice(0, 300);
    item.updatedAt = t;
    this.#save();
    return clonePurposeItem(item);
  }

  /** Cancel an intent and persist atomically. */
  cancel(id, reason = null, opts = {}) {
    const key = String(id || '').trim();
    const item = this._items.find((x) => x.id === key);
    if (!item) return null;
    const o = opts && typeof opts === 'object' ? opts : {};
    const t = this.#nowMs(o.now);
    item.status = 'cancelled';
    item.claimedBy = null;
    item.leaseUntil = null;
    if (reason != null) item.lastError = String(reason).slice(0, 300);
    item.updatedAt = t;
    this.#save();
    return clonePurposeItem(item);
  }

  /** Get a single item by id. */
  get(id) {
    const key = String(id || '').trim();
    const item = this._items.find((x) => x.id === key);
    return clonePurposeItem(item);
  }

  /** List intents sorted by priority DESC, createdAt ASC (pure read-only projection, zero disk writes). */
  list(opts = {}) {
    const o = opts && typeof opts === 'object' ? opts : {};
    const t = this.#nowMs(o.now);

    const statusFilter = o.status != null ? (Array.isArray(o.status) ? new Set(o.status.map(String)) : new Set([String(o.status)])) : null;
    const kindFilter = o.kind != null ? String(o.kind).trim() : null;
    const includeTerminal = o.includeTerminal === true || o.includeExpired === true || statusFilter !== null;

    return this._items
      .map((item) => this.#projectItem(item, t))
      .filter((item) => {
        if (statusFilter && !statusFilter.has(item.status)) return false;
        if (!includeTerminal && (item.status === 'completed' || item.status === 'expired' || item.status === 'cancelled')) {
          return false;
        }
        if (kindFilter && item.kind !== kindFilter) return false;
        return true;
      })
      .sort(comparePurposeOrder);
  }

  /** Return per-status summary counts (pure read-only projection, zero disk writes). */
  stats(now) {
    const t = this.#nowMs(now);
    const counts = { total: this._items.length, pending: 0, claimed: 0, deferred: 0, completed: 0, expired: 0, cancelled: 0 };
    for (const rawItem of this._items) {
      const item = this.#projectItem(rawItem, t);
      if (item.status in counts) counts[item.status] += 1;
    }
    return counts;
  }
}

export function createPurposeQueue(opts = {}) {
  return new PurposeQueue(opts);
}
