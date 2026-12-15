// 界面层唯一依赖的引擎接口（和安卓的 EngineXxx 适配层、iOS 的 EngineApi.swift 同一个思路）。
// 真引擎在 LiveEngine.ets（接 @agentsoul/soulcore 的 ArkTS 绑定），假引擎在 FakeEngine.ets（预览、没接上引擎时的演示模式）。
// 这里的类型都是 App 自己的，界面文件一律不 import 绑定。

/**
 * 引擎错误，已经翻成给人看的一句话（翻译在 LiveEngine 里，同安卓 EngineVm.describe）。
 * code 是引擎给的错误码（如 MODEL_NO_VISION、TURN_FINISHING、NOT_FOUND），界面按它分支；
 * field 是参数错误时点名的字段（如 `done.text`、`images`），设置页可以据此标红那一项。
 */
export class EngineError extends Error {
  code: string;
  field: string;

  constructor(message: string, code?: string, field?: string) {
    super(message);
    this.name = 'EngineError';
    this.code = code ?? '';
    this.field = field ?? '';
  }
}

/** 把任意错误翻成一句话：引擎错误直接用它的话，其余加「出错了：」。 */
export function describeError(e: Error): string {
  if (e instanceof EngineError) {
    return e.message;
  }
  return `出错了：${e.message}`;
}

/** 对话模型能不能用（对应 LlmReadiness）。 */
export interface Readiness {
  ready: boolean;
  provider: string;
  model: string;
  /** 选定的思考挡位（off / low / medium / high / max）；没选（不发思考参数）是 undefined。 */
  reasoningEffort?: string;
  reason?: string;
}

export interface AppStatus {
  onboardingDone: boolean;
  ledgerName: string;
  ledgerRows: number;
  llm: Readiness;
}

export interface OnboardingDefaults {
  assistantName: string;
  userCall: string;
}

export enum KeyStatus {
  Missing = 1,
  Stored = 2,
  NeedsReentry = 3,
  NotNeeded = 4
}

/** 供应商（对应 ProviderView）。 */
export interface ProviderItem {
  id: string;
  name: string;
  /** 协议名：openai / anthropic / gemini（三种手机端都实现了），别的是手机端还没实现的。 */
  proto: string;
  /** 手机端实现了这个协议（openai / anthropic / gemini 都是 true）。 */
  protocolSupported: boolean;
  baseUrl: string;
  defaultModel: string;
  models: string[];
  keyStatus: KeyStatus;
  active: boolean;
  custom: boolean;
}

/**
 * 自定义供应商表单。protocol 是 openai / anthropic / gemini，不填按 openai。
 * apiKey 只在提交这一下带上，不留存。
 */
export interface ProviderDraft {
  id: string;
  name: string;
  /** openai / anthropic / gemini；不填按 openai。 */
  protocol?: string;
  baseUrl: string;
  model: string;
  apiKey?: string;
}

/** 手机端实现了的三种协议（同 soul-llm profile.rs）。 */
export const PROVIDER_PROTOCOLS: string[] = ['openai', 'anthropic', 'gemini'];

/** 协议的显示名：openai → OpenAI 兼容，anthropic → Anthropic，gemini → Gemini；别的原样返回。 */
export function protocolLabel(proto: string): string {
  const p = proto.trim().toLowerCase();
  if (p === 'openai') {
    return 'OpenAI 兼容';
  }
  if (p === 'anthropic') {
    return 'Anthropic';
  }
  if (p === 'gemini') {
    return 'Gemini';
  }
  return proto;
}

/** 思考挡位的显示名：off / low / medium / high / max → 关 / 低 / 中 / 高 / 最高；别的原样返回。 */
export function reasoningEffortLabel(effort: string): string {
  if (effort === 'off') {
    return '关';
  }
  if (effort === 'low') {
    return '低';
  }
  if (effort === 'medium') {
    return '中';
  }
  if (effort === 'high') {
    return '高';
  }
  if (effort === 'max') {
    return '最高';
  }
  return effort;
}

export interface ProviderCheckResult {
  model: string;
  replyPreview: string;
  latencyMs: number;
}

export interface ProbeOutcome {
  ok: boolean;
  models: string[];
  error?: string;
  hint?: string;
}

// —— 模型能力与上下文水位（契约 §1.10、§1.11） ——

/** 上下文窗口从哪来（对应 WindowSource）。 */
export enum WindowSourceKind {
  User = 1,
  Upstream = 2,
  Preset = 3,
  Default = 4
}

/** 一个模型生效后的能力和预算（对应 ModelProfileView）。 */
export interface ModelProfileInfo {
  provider: string;
  model: string;
  /** 显示名：取自预设，没有就是模型名。 */
  name: string;
  contextWindow: number;
  windowSource: WindowSourceKind;
  /** 请求里实际发的 max_tokens。 */
  maxOutputTokens: number;
  /** 预设给的输出上限（滑块上界）；不知道是 undefined。 */
  maxOutputLimit?: number;
  /** 能不能收图片：false 时附件入口要置灰（不能只靠捕获 MODEL_NO_VISION）。 */
  supportsVision: boolean;
  supportsReasoning: boolean;
  /** 支持的思考挡位（low / medium / high / max 的子集，保持引擎给的顺序）；不支持思考时为空。 */
  reasoningEfforts: string[];
  /** 默认挡位（off / low / medium / high / max）；不支持思考时是 off。 */
  defaultReasoningEffort: string;
  disableThinkingCompat: boolean;
  /** 每一步实际可用的上下文预算。 */
  budgetTokens: number;
  /** 用户给这个模型写过覆写。 */
  hasOverride: boolean;
}

/**
 * 选模型时给的挡位列表：先「off（关）」，再接模型支持的挡位（去重、保持顺序）。
 * 不支持思考返回空列表：界面不显示挡位，selectModel 传 null。
 */
export function effortChoices(p: ModelProfileInfo): string[] {
  if (!p.supportsReasoning) {
    return [];
  }
  const out: string[] = ['off'];
  for (const e of p.reasoningEfforts) {
    if (e !== 'off' && !out.includes(e)) {
      out.push(e);
    }
  }
  return out;
}

/** 肺活量水位档（对应 ContextLevel）。 */
export enum ContextLevelKind {
  Ok = 1,
  Warn = 2,
  Alert = 3,
  Emergency = 4
}

/**
 * 上一轮请求的上下文统计（FFI 17 ContextStats 里界面要用的部分）：六槽 token、缓存、前缀缓存断开的原因。
 * 三段式肺活量（U-01）和六槽透视（U-23）用；拿不到的项是 undefined。
 */
export interface ContextSlotsInfo {
  persona?: number;
  manual?: number;
  index?: number;
  tools?: number;
  body?: number;
  tail?: number;
  cacheHitRatio?: number;
  cacheReadTokens?: number;
  cacheWriteTokens?: number;
  /** model-switch / tools-changed / compact / …；undefined 表示没断开。 */
  breakReason?: string;
  /** FFI 19（§1.19 C）：前缀缓存锁死到第几条消息；步级遮蔽；行为监督。 */
  prefixCacheBoundary?: number;
  stepMaskedResults?: number;
  stepMaskSavedTokens?: number;
  watchdog?: WatchdogInfo;
}

/** 还没有统计时的占位（六槽都没有数）。 */
export const EMPTY_SLOTS: ContextSlotsInfo = {};

/** 固定前缀：人格 + 手册 + 索引 + 工具（能吃到前缀缓存的部分）。 */
export function slotsPrefix(s: ContextSlotsInfo): number {
  return (s.persona ?? 0) + (s.manual ?? 0) + (s.index ?? 0) + (s.tools ?? 0);
}

/** 六槽里至少有一项有数。 */
export function slotsTotal(s: ContextSlotsInfo): number {
  return slotsPrefix(s) + (s.body ?? 0) + (s.tail ?? 0);
}

// —— FFI 21（契约 §1.21）：可逆自净（A）、情绪状态（B）。C（审批原因）是 ApprovalPrompt.reason ——

/** 各类条数（对应 HygieneCounts）。 */
export interface HygieneTally {
  injection: number;
  secondhandTranscript: number;
  duplicateLedger: number;
  /** 手动隔离的（手机独有）。 */
  manual: number;
}

/** 扫描样例（对应 HygieneSample）。 */
export interface HygieneSampleItem {
  pointer: string;
  /** injection / secondhand_transcript / duplicate_ledger。 */
  kind: string;
  /** 中文说明，原样显示。 */
  reason: string;
  /** 已脱敏，≤ 120 字。 */
  preview: string;
}

/** 一页扫描（对应 HygieneScan）。 */
export interface HygieneScanInfo {
  scannedUnits: number;
  findings: HygieneTally;
  quarantined: HygieneTally;
  samples: HygieneSampleItem[];
  /** 没有表示扫完了。 */
  nextCursor?: string;
}

/** 已隔离的一条（对应 HygieneEntry）。 */
export interface HygieneEntryItem {
  pointer: string;
  /** 另有 manual。 */
  kind: string;
  reason: string;
  quarantinedAt: string;
}

/** 当前情绪（对应 EmotionStateView），读的时候按时间衰减过。 */
export interface EmotionInfo {
  /** -1..1 */
  valence: number;
  /** 0..1 */
  arousal: number;
  intensity: number;
  /** neutral / happy / tease / warm / think / curious / shock / shy / pout / sleepy */
  dominant: string;
  /** 中文，比如「温柔关切」。 */
  dominantLabel: string;
  preset: string;
}

/** 气质预设（对应 EmotionPresetInfo），文字由内核给。 */
export interface EmotionPresetItem {
  /** balanced / lively / gentle / tsundere / calm */
  code: string;
  label: string;
  description: string;
  current: boolean;
}

/** 扫描出来的三类合计（手动隔离不在扫描结果里）。 */
export function hygieneScanned(c: HygieneTally): number {
  return c.injection + c.secondhandTranscript + c.duplicateLedger;
}

// —— FFI 20（契约 §1.20）：聚焦态置顶（A）、盲区（B）、编译清单（D） ——

export interface FocusGoalItem {
  /** 恒为 goal，原样传回 focusUnpin。 */
  pinId: string;
  text: string;
  /** auto / manual。 */
  source: string;
  pinned: boolean;
}

export interface FocusConstraintItem {
  pinId: string;
  text: string;
  /** hard_constraint / high_surprise / manual。 */
  source: string;
  reference?: string;
  pinned: boolean;
}

export interface FocusFileItem {
  /** file:<path>。 */
  pinId: string;
  path: string;
  /** read / write。 */
  op: string;
  pinned: boolean;
  touchedAt: number;
}

export interface FocusStepItem {
  title: string;
  /** pending / running / done。 */
  status: string;
  completed: number;
  total: number;
}

export interface FocusNoteItem {
  pinId: string;
  text: string;
}

/** 聚焦态（对应 FocusStateView）。 */
export interface FocusInfo {
  goal?: FocusGoalItem;
  constraints: FocusConstraintItem[];
  activeFiles: FocusFileItem[];
  currentStep?: FocusStepItem;
  notes: FocusNoteItem[];
  updatedAt?: string;
  renderTokens: number;
  truncated: boolean;
}

/** 置顶的种类（对应 FocusPinKind）。 */
export enum FocusPinWhat {
  Goal = 1,
  Constraint = 2,
  File = 3,
  Note = 4
}

/** 置顶一项（对应 FocusPinInput）。 */
export interface FocusPinRequest {
  kind: FocusPinWhat;
  id?: string;
  text?: string;
  path?: string;
}

/** 一个盲区话题（对应 BlindspotView）。 */
export interface BlindspotItem {
  topic: string;
  /** open / resolved。 */
  status: string;
  abstainCount: number;
  /** 内核给的中文句子，原样显示。 */
  lastReason: string;
  firstSeenAt: string;
  lastAbstainAt: string;
  resolvedAt?: string;
  resolvedByPtr?: string;
  samples: string[];
}

/** 盲区总览（对应 BlindspotOverview）。 */
export interface BlindspotSummary {
  openCount: number;
  resolvedCount: number;
  totalCount: number;
  items: BlindspotItem[];
}

/** 一步的编译清单（对应 CompileManifestView），零正文。 */
export interface CompileStep {
  manifestId: string;
  step: number;
  anchorSeq?: number;
  at: string;
  model: string;
  staticCore: number;
  focusState: number;
  compiledMemory: number;
  hotDialog: number;
  currentInput: number;
  total: number;
  budget: number;
  prefixStable: boolean;
  prefixMatchRatio: number;
  breakReason?: string;
  cacheReadTokens: number;
  cacheWriteTokens: number;
  trimmedRounds: number;
  trimmedMaterials: number;
  stepMaskedResults: number;
  stepMaskSavedTokens: number;
}

// —— FFI 19（契约 §1.19）：检查点时间旅行（A）、检索白盒归因（B）、行为监督体征（C） ——

/** 最近一个回合的行为监督（对应 WatchdogVitals）。 */
export interface WatchdogInfo {
  enabled: boolean;
  nudgeCount: number;
  maxNudges: number;
  noProgressSteps: number;
  /** error_loop / no_progress。 */
  lastSignal?: string;
  lastSummary?: string;
}

/** 时间轴上的一个检查点（对应 CheckpointInfo）。 */
export interface CheckpointItem {
  /** cp_… 是书签；compact:<seq> 是换气压出来的；base 是会话开头。 */
  checkpointId: string;
  seq: number;
  /** ISO 8601（本地时区）；会话开头为空串。 */
  createdAt: string;
  /** bookmark / safety / compaction / base。 */
  kind: string;
  /** manual / pre-rewind-safety / watermark … */
  reason: string;
  /** 最多 180 字，已脱敏。 */
  label: string;
  frameCount: number;
  estimatedTokens: number;
  /** 当前活跃视图所在分支上最近的检查点（整条时间轴恰好一个）。 */
  current: boolean;
}

/** 对比里一条新增内容的预览（对应 DiffPreview）。 */
export interface CheckpointPreviewItem {
  seq: number;
  kind: string;
  preview: string;
}

/** 帧类型和次数。 */
export interface KindCount {
  kind: string;
  count: number;
}

/** 两个检查点的对比（对应 CheckpointDiff）。toId = current 是和当前比。 */
export interface CheckpointCompareInfo {
  fromId: string;
  toId: string;
  fromFrames: number;
  fromTokens: number;
  toFrames: number;
  toTokens: number;
  deltaFrames: number;
  deltaTokens: number;
  addedKinds: KindCount[];
  removedKinds: KindCount[];
  /** 最多 20 条，每条最多 160 字，已脱敏。 */
  addedPreviews: CheckpointPreviewItem[];
}

/** 回溯第一步（对应 RewindPreview）：令牌 120 秒有效、只能用一次。 */
export interface RewindTicketInfo {
  checkpointId: string;
  targetSeq: number;
  hiddenFrames: number;
  hiddenTokens: number;
  confirmToken: string;
  expiresInSec: number;
}

/** 回溯第二步（对应 RewindResult）。撤销 = 对 safetyCheckpointId 再回溯一次。 */
export interface RewindOutcomeInfo {
  safetyCheckpointId: string;
  activeFrameCount: number;
}

/** 回溯控制帧的说明（对应 RewindMark）。 */
export interface RewindNoteInfo {
  targetCheckpointId: string;
  label: string;
  hiddenFrames: number;
  safetyCheckpointId: string;
}

/** 一条命中的白盒归因（对应 EchoExplain）。最终分 = lexicalScore + temporalBoost。 */
export interface EchoWhyInfo {
  /** phrase（整串命中）/ terms（按词命中）。 */
  matchKind: string;
  matchedTerms: number;
  totalTerms: number;
  /** 内核切出来、命中了的词；高亮和「命中 / 没中」都用它。 */
  matchedTermList: string[];
  lexicalScore: number;
  temporalBoost: number;
  /** in_window / outside_window / no_time；undefined = 查询没有时间意图。 */
  temporalReason?: string;
  rank: number;
  /** 这一版恒为 [ngram]，加上时间加分时多一个 temporal。 */
  channels: string[];
}

/** 查询里解析出的时间窗（对应 EchoTemporal）。 */
export interface EchoWindowInfo {
  startMs?: number;
  endMs?: number;
  direction?: string;
  phrases: string[];
}

/** 会话的上下文水位（对应 ContextVitals）。按当前选中的模型算。 */
export interface ContextVitalsInfo {
  sessionId: string;
  provider: string;
  model: string;
  estimatedTokens: number;
  windowTokens: number;
  windowSource: WindowSourceKind;
  budgetTokens: number;
  /** estimatedTokens / windowTokens，上限 1.5。 */
  usageRatio: number;
  level: ContextLevelKind;
  watermarkWarn: number;
  watermarkAlert: number;
  watermarkEmergency: number;
  frameCount: number;
  /** 最近一个压缩检查点的 seq；没有是 undefined。 */
  lastCheckpointSeq?: number;
  calibrated: boolean;
  /** 到了 Alert 档：「换气」按钮可以点亮（低于 Alert 也允许手动换气，只是建议置灰）。 */
  canCompact: boolean;
}

/** 一次手动换气（检查点压缩）的结果（对应 CompactReport）。 */
export interface CompactResult {
  /** 真的写了检查点。 */
  compacted: boolean;
  /** 写了：触发原因（manual-lung-huanqi / manual-compact …）；没写：跳过原因（below-min-frames / no-safe-cut-point）。 */
  reason: string;
  summarySeq?: number;
  coveredFromSeq?: number;
  coveredToSeq?: number;
  tailStartSeq?: number;
  compactedFrames: number;
  keptTailFrames: number;
  beforeTokens: number;
  afterTokens: number;
  savedTokens: number;
  /** 模型填写被采用了（useModel = true 时才可能）。 */
  usedModel: boolean;
  /** 想用模型但退回了规则版的原因（timeout / invalid-json / llm-unavailable …）。 */
  degradeReason?: string;
}

// —— 步数上限与换气设置（FFI 17，契约 §1.17 B） ——

/** 步数到顶后「继续执行」默认给的步数（同电脑端「继续执行（+80 步）」，也是 continueTurn 不填时的默认）。 */
export const CONTINUE_STEPS: number = 80;
/** 本轮步数填 0 = 不封顶（同设置里 maxSteps = 0、电脑端「∞ 无限」），内核仍有 500 步的安全上限。 */
export const UNLIMITED_STEPS: number = 0;
/** 步数上限的安全上限：maxSteps 取 0..500，超了引擎报 Invalid(field = maxSteps)。 */
export const MAX_STEPS_CAP: number = 500;

/** 查一个本轮步数上限（0..500 的整数）；没问题返回空串，否则返回给人看的一句话。 */
export function checkMaxSteps(n: number): string {
  if (!Number.isInteger(n) || n < 0 || n > MAX_STEPS_CAP) {
    return `步数上限要是 0 到 ${MAX_STEPS_CAP} 的整数（0 表示不封顶），收到 ${n}`;
  }
  return '';
}

/**
 * 换气设置（对应 HuanqiSettings，契约 §1.12、§1.17 B；整份读、整份存，下一个回合生效）。
 * 括号里是默认值和取值范围；超出范围 setHuanqiSettings 抛 EngineError(code = INVALID_INPUT, field = 字段名)，一项都不改。
 */
export interface HuanqiConfig {
  /** 回合内到水位自动压缩（true）。 */
  autoCompact: boolean;
  /** 水位线（0.45 / 0.60 / 0.80；0.10..1.50，后一条至少比前一条大 0.05）。 */
  watermarkWarn: number;
  watermarkAlert: number;
  watermarkEmergency: number;
  /** 自动压缩的触发水位（0.72；0.30..0.98）。 */
  compactWatermark: number;
  /** 压缩比例（0.5；0.20..0.85）。 */
  compactRatio: number;
  /** 压缩后保留的尾部帧数（12；2..60）。 */
  keepTailFrames: number;
  /** 每步上下文的 token 上限（40000；0 = 只按模型窗口算，否则 2000..1000000）。 */
  contextMaxTokens: number;
  /** 回合折叠（true）。 */
  turnFold: boolean;
  /** 过程熔断（true）。 */
  processGuard: boolean;
  /** 单回合步数上限（120；0..500，0 = 不封顶但安全上限 500）。FFI 17。 */
  maxSteps: number;
  /** 同参重复几次提醒（4；2..50），再多 2 次熔断。FFI 17。 */
  loopRepeatLimit: number;
  /** 只读工具同批并发（true）。FFI 17。 */
  parallelReadOnly: boolean;
  /** 每步预算的窗口比例（0.80；0.40..0.95）。FFI 17。 */
  budgetRatio: number;
  /** 回合内自动压缩时让模型提炼检查点（true）。FFI 17。 */
  checkpointModelFill: boolean;
  /** 检查点保留陪伴 / 情绪事件（true；这些事件会随对话发给模型服务）。FFI 17。 */
  checkpointKeepRelational: boolean;
  /** 换气停滞检测（true）。FFI 17。 */
  stallDetect: boolean;
  /** 连续停滞几次中断回合（3；1..50）。FFI 17。 */
  stallThreshold: number;
  /** 推理复述上一步的包含度阈值（0.85；0.50..0.99）。FFI 17。 */
  containmentMin: number;
  /** 主动想起（true）。FFI 17。 */
  recallEnabled: boolean;
  /** 最好的一条分数够这个才放进包尾（0.60；0.34..1.0）。FFI 17。 */
  recallMinScore: number;
  /** 话题连续停留几轮才放（2；1..10）。FFI 17。 */
  recallDwellTurns: number;
  /** 同一条放过以后几轮内不再放（4；0..50）。FFI 17。 */
  recallCooldownTurns: number;
  /** 行为监督（true）：反复出错或没有进展时提醒模型换做法；阈值用内核默认。FFI 19（§1.19 C）。 */
  watchdogEnabled: boolean;
}

/** 默认的换气设置（同内核 LoopConfig::default）。 */
export function defaultHuanqiConfig(): HuanqiConfig {
  const c: HuanqiConfig = {
    autoCompact: true,
    watermarkWarn: 0.45,
    watermarkAlert: 0.6,
    watermarkEmergency: 0.8,
    compactWatermark: 0.72,
    compactRatio: 0.5,
    keepTailFrames: 12,
    contextMaxTokens: 40000,
    turnFold: true,
    processGuard: true,
    maxSteps: 120,
    loopRepeatLimit: 4,
    parallelReadOnly: true,
    budgetRatio: 0.8,
    checkpointModelFill: true,
    checkpointKeepRelational: true,
    stallDetect: true,
    stallThreshold: 3,
    containmentMin: 0.85,
    recallEnabled: true,
    recallMinScore: 0.6,
    recallDwellTurns: 2,
    recallCooldownTurns: 4,
    watchdogEnabled: true
  };
  return c;
}

/** 拷一份换气设置（设置页编辑前先拷一份；ArkTS 不让用对象展开）。 */
export function copyHuanqiConfig(s: HuanqiConfig): HuanqiConfig {
  const c: HuanqiConfig = {
    autoCompact: s.autoCompact,
    watermarkWarn: s.watermarkWarn,
    watermarkAlert: s.watermarkAlert,
    watermarkEmergency: s.watermarkEmergency,
    compactWatermark: s.compactWatermark,
    compactRatio: s.compactRatio,
    keepTailFrames: s.keepTailFrames,
    contextMaxTokens: s.contextMaxTokens,
    turnFold: s.turnFold,
    processGuard: s.processGuard,
    maxSteps: s.maxSteps,
    loopRepeatLimit: s.loopRepeatLimit,
    parallelReadOnly: s.parallelReadOnly,
    budgetRatio: s.budgetRatio,
    checkpointModelFill: s.checkpointModelFill,
    checkpointKeepRelational: s.checkpointKeepRelational,
    stallDetect: s.stallDetect,
    stallThreshold: s.stallThreshold,
    containmentMin: s.containmentMin,
    recallEnabled: s.recallEnabled,
    recallMinScore: s.recallMinScore,
    recallDwellTurns: s.recallDwellTurns,
    recallCooldownTurns: s.recallCooldownTurns,
    watchdogEnabled: s.watchdogEnabled
  };
  return c;
}

function rangeError(field: string, v: number, lo: number, hi: number): EngineError {
  return new EngineError(`${field} 要在 ${lo} 到 ${hi} 之间（收到 ${v}）`, 'INVALID_INPUT', field);
}

function checkRange(field: string, v: number, lo: number, hi: number): void {
  if (!Number.isFinite(v) || v < lo || v > hi) {
    throw rangeError(field, v, lo, hi);
  }
}

function checkInt(field: string, v: number, lo: number, hi: number): void {
  if (!Number.isInteger(v) || v < lo || v > hi) {
    throw rangeError(field, v, lo, hi);
  }
}

/**
 * 按内核的规则逐项校验换气设置（同 soul-ffi harness.rs validate_settings）；不合规抛 EngineError(INVALID_INPUT, field)。
 * 两个引擎在保存前都先过一遍（整数字段在绑定里是 u32 / u64，负数、小数到了引擎会被悄悄截断，所以先挡在这里）。
 */
export function validateHuanqiConfig(s: HuanqiConfig): void {
  checkRange('watermarkWarn', s.watermarkWarn, 0.1, 1.5);
  checkRange('watermarkAlert', s.watermarkAlert, 0.1, 1.5);
  checkRange('watermarkEmergency', s.watermarkEmergency, 0.1, 1.5);
  if (s.watermarkAlert < s.watermarkWarn + 0.05 - 1e-9) {
    throw new EngineError('watermarkAlert 要比 watermarkWarn 至少大 0.05', 'INVALID_INPUT', 'watermarkAlert');
  }
  if (s.watermarkEmergency < s.watermarkAlert + 0.05 - 1e-9) {
    throw new EngineError('watermarkEmergency 要比 watermarkAlert 至少大 0.05', 'INVALID_INPUT', 'watermarkEmergency');
  }
  checkRange('compactWatermark', s.compactWatermark, 0.3, 0.98);
  checkRange('compactRatio', s.compactRatio, 0.2, 0.85);
  checkInt('keepTailFrames', s.keepTailFrames, 2, 60);
  if (!Number.isInteger(s.contextMaxTokens) || (s.contextMaxTokens !== 0 &&
    (s.contextMaxTokens < 2000 || s.contextMaxTokens > 1000000))) {
    throw new EngineError(`contextMaxTokens 要么是 0（只按模型窗口算），要么在 2000 到 1000000 之间（收到 ${s.contextMaxTokens}）`,
      'INVALID_INPUT', 'contextMaxTokens');
  }
  checkInt('maxSteps', s.maxSteps, 0, MAX_STEPS_CAP);
  checkInt('loopRepeatLimit', s.loopRepeatLimit, 2, 50);
  checkRange('budgetRatio', s.budgetRatio, 0.4, 0.95);
  checkInt('stallThreshold', s.stallThreshold, 1, 50);
  checkRange('containmentMin', s.containmentMin, 0.5, 0.99);
  checkRange('recallMinScore', s.recallMinScore, 0.34, 1.0);
  checkInt('recallDwellTurns', s.recallDwellTurns, 1, 10);
  checkInt('recallCooldownTurns', s.recallCooldownTurns, 0, 50);
}

// —— 图片（G06） ——

/** 每次最多几张图、单张和合计上限（同 soul-core session/images.rs）。 */
export const MAX_IMAGES: number = 6;
export const MAX_IMAGE_BYTES: number = 4 * 1024 * 1024;
export const MAX_IMAGES_TOTAL_BYTES: number = 12 * 1024 * 1024;

/** 当前模型不收图（引擎报 MODEL_NO_VISION）时给人看的话（同安卓 ChatViewModel.describe）。 */
export const MODEL_NO_VISION_TEXT: string =
  '当前模型没开图片识别，图片没有发出去。到模型设置里打开「图片识别」，换一个能看图的模型，或者去掉图片再发。';

/** 一张图：媒体类型 + 原始字节。发消息时带的图、历史帧里取回的原图都用它。 */
export interface ImageBytes {
  /** image/png、image/jpeg、image/gif、image/webp；发图时可以留空串，按文件头认。 */
  mediaType: string;
  bytes: Uint8Array;
}

/** 从 ArrayBuffer（比如读文件、解码出来的）包一张图。mediaType 不知道就给空串。 */
export function imageFromBuffer(buf: ArrayBuffer, mediaType: string): ImageBytes {
  const img: ImageBytes = { mediaType: mediaType, bytes: new Uint8Array(buf) };
  return img;
}

/** 按文件头认图片类型：png / jpeg / gif / webp；认不出返回空串。 */
export function sniffImageType(b: Uint8Array): string {
  if (b.length >= 8 && b[0] === 0x89 && b[1] === 0x50 && b[2] === 0x4E && b[3] === 0x47 &&
    b[4] === 0x0D && b[5] === 0x0A && b[6] === 0x1A && b[7] === 0x0A) {
    return 'image/png';
  }
  if (b.length >= 3 && b[0] === 0xFF && b[1] === 0xD8 && b[2] === 0xFF) {
    return 'image/jpeg';
  }
  if (b.length >= 6 && b[0] === 0x47 && b[1] === 0x49 && b[2] === 0x46 && b[3] === 0x38 &&
    (b[4] === 0x37 || b[4] === 0x39) && b[5] === 0x61) {
    return 'image/gif';
  }
  if (b.length >= 12 && b[0] === 0x52 && b[1] === 0x49 && b[2] === 0x46 && b[3] === 0x46 &&
    b[8] === 0x57 && b[9] === 0x45 && b[10] === 0x42 && b[11] === 0x50) {
    return 'image/webp';
  }
  return '';
}

/** 发给引擎的媒体类型：声明的转小写（image/jpg 当 image/jpeg）；没声明就按文件头认。 */
export function imageMediaType(img: ImageBytes): string {
  const d = img.mediaType.trim().toLowerCase();
  if (d === 'image/jpg') {
    return 'image/jpeg';
  }
  if (d.length > 0) {
    return d;
  }
  return sniffImageType(img.bytes);
}

function megabytes(n: number): string {
  return (n / (1024 * 1024)).toFixed(1);
}

/**
 * 发图前在适配层先查一遍（规则同引擎：最多 6 张、单张 4MB、合计 12MB、只收 png / jpeg / gif / webp）。
 * 没问题返回空串，否则返回给人看的一句话。startTurn 也会查，查不过抛 EngineError(code = INVALID_IMAGE, field = images)。
 */
export function checkImages(images: ImageBytes[]): string {
  if (images.length > MAX_IMAGES) {
    return `每次最多 ${MAX_IMAGES} 张图，这次有 ${images.length} 张`;
  }
  let total = 0;
  for (let i = 0; i < images.length; i++) {
    const img = images[i];
    const n = img.bytes.length;
    if (n === 0) {
      return `第 ${i + 1} 张图是空的`;
    }
    if (n > MAX_IMAGE_BYTES) {
      return `第 ${i + 1} 张图有 ${megabytes(n)}MB，超过单张 4MB 的上限`;
    }
    total += n;
    if (total > MAX_IMAGES_TOTAL_BYTES) {
      return `这几张图加起来超过 12MB（到第 ${i + 1} 张已经 ${megabytes(total)}MB）`;
    }
    const real = sniffImageType(img.bytes);
    if (real.length === 0) {
      return `第 ${i + 1} 张不是 png / jpeg / gif / webp（看文件头）`;
    }
    const declared = imageMediaType(img);
    if (declared !== real) {
      return `第 ${i + 1} 张声明是 ${declared}，文件头是 ${real}`;
    }
  }
  return '';
}

// —— 检索与门牌（FFI 17，契约 §1.17 A） ——

/** 检索面（对应 EchoSurface）。 */
export enum EchoSurfaceKind {
  /** 会话帧，门牌 `v4log:<会话>#seq=<n>`。 */
  Sessions = 1,
  /** 账本，门牌 `墨:<行>`。 */
  Ledger = 2,
  /** 书房（soul/ 下的 .md），门牌 `file:soul/<路径>:<行>`。 */
  Docs = 3
}

/** 多个词怎么算命中（对应 SearchMode）。 */
export enum SearchModeKind {
  /** 整串命中，或者每个词都命中（默认）。 */
  All = 1,
  /** 部分命中（命中词的比例 ≥ 0.34）也算。 */
  Any = 2
}

/** 一次检索默认取几条、最多几条（同内核）。 */
export const ECHO_DEFAULT_LIMIT: number = 50;
export const ECHO_MAX_LIMIT: number = 200;
/** echoOpen 前后文最多各取几帧 / 几行。 */
export const ECHO_MAX_CONTEXT: number = 20;

/**
 * 检索条件（对应 EchoQuery）。不填的项按契约的默认值：surfaces 全部、mode All、limit 50、fresh true（适配层显式传给引擎）。
 */
export interface EchoQueryInput {
  /** 查询串（大小写不敏感），去掉首尾空白后不能为空，否则抛 EngineError(field = query)。 */
  query: string;
  /** 只搜这些面；不填或空表示全部。给了 sessionId 时只搜那一个会话，这一项不起作用。 */
  surfaces?: EchoSurfaceKind[];
  /** 只搜这个会话（活动区、归档区都行）；不存在抛 EngineError(code = NOT_FOUND)。 */
  sessionId?: string;
  mode?: SearchModeKind;
  /**
   * 时间范围：RFC 3339（带偏移或 Z），或纯日期 YYYY-MM-DD（since 取当天本地 0 点，until 取次日 0 点、不含）。
   * 解析不了抛 EngineError(field = since / until)。书房没有时间，不受过滤。
   */
  since?: string;
  until?: string;
  /** 只要这些帧类型或账本类型（user、assistant、fact …）；不填或空表示全部。 */
  kinds?: string[];
  /** 1..200，默认 50。 */
  limit?: number;
  /** 也查还没进索引的最新几帧，默认 true。 */
  fresh?: boolean;
  /** 每条命中带上白盒归因（FFI 19 §1.19 B），默认 false。 */
  explain?: boolean;
  /** 也查注入面（续接、继续执行、自主唤醒、系统注入块），FFI 20 §1.20 C，默认 false。 */
  includeInjected?: boolean;
  /** 也查二手转录（跨会话群聊、私聊的合帧转录），默认 false。 */
  includeTranscripts?: boolean;
}

/** 一条检索命中（对应 EchoHit）。 */
export interface EchoHitItem {
  /** 门牌原文（交给 echoOpen）。 */
  ptr: string;
  surface: EchoSurfaceKind;
  /** 会话帧命中才有。 */
  sessionId?: string;
  sessionTitle?: string;
  seq?: number;
  /** 账本命中才有。 */
  row?: number;
  /** 帧类型、账本类型；书房是 doc。 */
  kind: string;
  /** 本地时区 ISO（毫秒、带偏移）；书房是 undefined。 */
  t?: string;
  /** 命中处前后截出来的片段，不超过 300 字。 */
  snippet: string;
  score: number;
  /** 会话在归档区。 */
  archived: boolean;
  /** 记忆同步进来的账本行：「来自 <电脑名>」。 */
  origin?: string;
  /** 白盒归因（FFI 19，查询带 explain 时才有）。 */
  explain?: EchoWhyInfo;
  /** 内容面（FFI 20）：dialogue / injection / secondhand_transcript；假引擎不填。 */
  contentClass?: string;
}

/** 检索结果（对应 EchoResult），分数降序、时间升序。 */
export interface EchoResultInfo {
  hits: EchoHitItem[];
  /** 索引里的检索单元总数。 */
  indexedUnits: number;
  /** 索引最后一次提交的时间；还没建过索引是 undefined。 */
  indexUpdatedAt?: string;
  /** 查询里解析出的时间窗（FFI 19）。 */
  temporal?: EchoWindowInfo;
  /** CRAG 裁决（correct / ambiguous / incorrect）和原因；这一版内核恒为 undefined。 */
  verdict?: string;
  verdictReason?: string;
}

/** 门牌打开的是什么（对应 EchoOpenKind）。 */
export enum EchoTargetKind {
  /** 会话帧（v4log:）。 */
  Frames = 1,
  /** 账本行（墨:）。 */
  Ledger = 2,
  /** 书房文件（file:）。 */
  File = 3
}

/** 打开门牌取回的一段：一帧、一行账本或一行文件（对应 EchoSegment）。 */
export interface EchoSegmentItem {
  /** 这一段自己的门牌。 */
  ptr: string;
  /** 给人看的标签，如「#12 · user」「墨:34 · fact · <时间>」「第 34 行」。 */
  label: string;
  text: string;
  /** 是门牌本身指的那一段（不是前后文）。 */
  focus: boolean;
}

/** 打开一个门牌的结果（对应 EchoOpened）。 */
export interface EchoOpenedInfo {
  /** 规范化后的门牌。 */
  ptr: string;
  kind: EchoTargetKind;
  /** 会话 id、账本行号或文件相对路径。 */
  source: string;
  /** 会话在归档区。 */
  archived: boolean;
  segments: EchoSegmentItem[];
  /** 有段落被截断（单段 12000 字、前后文 1500 字、合计 40000 字），或范围超过 50 帧被截短。 */
  truncated: boolean;
}

// 门牌给人看的说法（`墨:12` → 「<账本名> 第 12 行」）用 common/Logic.ets 的 displayRef；交给引擎的永远是门牌原文。

// —— 会话级模型（FFI 17，契约 §1.17 B） ——

/**
 * 一个会话单独用的模型（对应 ModelSelection，FFI 17 会话级模型）。reasoningEffort：off / low / medium / high / max；
 * 不填表示不发思考参数。
 */
export interface ModelChoice {
  provider: string;
  model: string;
  reasoningEffort?: string;
}

/** 会话（对应 SessionSummary）。 */
export interface SessionItem {
  id: string;
  title?: string;
  updatedAt: number;
  frames: number;
  archived: boolean;
  activeTurn?: string;
  /** 这个会话单独用的模型（FFI 17 setSessionModel）；undefined = 跟随全局。 */
  model?: ModelChoice;
}

/** 会话里的一帧（对应 FrameView）。 */
export interface FrameItem {
  seq: number;
  kind: string;
  subKind?: string;
  t: number;
  text: string;
  toolName?: string;
  steer: boolean;
  /** 这一帧带了几张图（0 = 没有）；原图按需用 frameImage(sessionId, seq, 0..images-1) 取。 */
  images: number;
  /** assistant 帧里存的思考内容（FFI 17）；没有是 undefined。最多 16000 字，超出截断并以「…」结尾。 */
  reasoning?: string;
  /** 被回溯跳过了（FFI 19 §1.19 A）：照常显示、画灰。 */
  rewoundAway?: boolean;
  /** kind = rewind 的回溯控制帧才有：对话里画分隔线。 */
  rewind?: RewindNoteInfo;
}

/** 一页帧，按 seq 升序。hasMore：这一页前面还有更早的帧（用最前一帧的 seq 调 framesBefore 往前翻）。 */
export interface FrameBatch {
  frames: FrameItem[];
  hasMore: boolean;
}

/** 账本一行（对应 LedgerEntryView）。 */
export interface LedgerRow {
  rowId: number;
  t: string;
  entryType: string;
  text: string;
  ledgerRef?: string;
  byUser: boolean;
  imported: boolean;
  origin?: string;
  legacyLine?: number;
}

export interface LedgerBatch {
  rows: LedgerRow[];
  /** 整本账本的行数（带筛选时也不变）。 */
  total: number;
  name: string;
  /** 最后一条之后还有没有（符合筛选的）行（FFI 17 起总会给）。 */
  hasMore?: boolean;
}

/**
 * 账本翻页的筛选（FFI 17 LedgerQuery.entryType / keyword）。空串或不填 = 不筛。
 * 筛选时 afterRow 仍是账本行号（不是筛选结果里的偏移），limit 按符合条件的行数算。
 */
export interface LedgerFilter {
  /** 只要这一种类型（fact / promise / …）。 */
  entryType?: string;
  /** 关键字：不分大小写，匹配正文、感受、引用和写入者。 */
  keyword?: string;
}

/** 账本里某一种类型有几行。 */
export interface TypeCountInfo {
  entryType: string;
  count: number;
}

/**
 * 账本统计和未结事项（对应 LedgerStats）。「未结」照电脑端砚台：每一条 promise、shelved 都算（账本只追加）。
 */
export interface LedgerStatsInfo {
  total: number;
  /** 本机写的行。 */
  local: number;
  /** 导入的行（方舟导入、记忆同步）。 */
  imported: number;
  /** 八种类型都列出，没有的记 0。 */
  byType: TypeCountInfo[];
  /** 第一行、最后一行的时间（ISO）；空账本是 undefined。 */
  firstT?: string;
  lastT?: string;
  openPromises: number;
  openShelved: number;
  /** 放了 7 天以上还没结的 promise 和 shelved。 */
  staleOpen: number;
  /** 当前主导（lead）在第几行；没有是 undefined。 */
  currentLeadRow?: number;
}

/**
 * 界面上写一条账本（G08，对应 LedgerDraft）。从界面写的算用户本人的操作，promise 的人签由引擎置位；
 * 账本闸门（MO_NO_LEAD、PROMISE_HUMAN_REQUIRED …）由引擎判，报 EngineError（code 就是闸门代码）。
 */
export interface LedgerDraftInput {
  /** 条目类型（fact / promise / … 同安卓「写一条」的下拉）。 */
  entryType: string;
  text: string;
  /** 引用门牌原文，如 `墨:12`；界面可以显示成「<账本名> 第 12 行」，交给引擎的永远是门牌原文。 */
  ledgerRef?: string;
  feel?: string;
  /** 用哪个会话的身份写（会话 id，引擎换成这个会话头里的写入者 UUID）。 */
  sessionId: string;
  audience?: string;
  scene?: string;
}

export interface AboutInfo {
  coreVersion: string;
  ffiApiVersion: number;
  gitRev: string;
  /** live：接着真引擎；fake：演示用的假引擎。 */
  engineKind: string;
}

// —— 收件箱（G10） ——

export enum InboxState {
  Pending = 1,
  Seen = 2,
  Replied = 3,
  Blocked = 4
}

/** 收件箱一条（对应 InboxItem）。 */
export interface InboxEntry {
  id: string;
  /** 时间（本地时区 ISO 文本）。 */
  at: string;
  tier: string;
  title: string;
  facts: string;
  why: string;
  status: InboxState;
  auditDeadline?: string;
  overdue: boolean;
  /** 宪章判定：pass / ask / unchecked / block；没有是 undefined。 */
  charter?: string;
}

// —— 导出方舟（G14） ——

/** 导出时扫到的一处密钥（只给位置和类型，不给原文）。 */
export interface SecretHit {
  location: string;
  kind: string;
}

/**
 * 导出结果（对应 ExportReport）。
 * - blocked 非空：扫到了密钥，导出被中止，一个字节都没写，path 是空串；界面只列出位置。
 * - 否则 path 是缓存目录里的导出包：界面用 DocumentViewPicker 让用户选位置存出去，存完（或取消）删掉这个缓存文件。
 */
export interface ExportResult {
  path: string;
  files: number;
  bytes: number;
  excluded: string[];
  blocked: SecretHit[];
  /** 包里 manifest.json 的 sha256（小写十六进制，FFI 17）；被拦下时是空串。 */
  manifestSha256?: string;
}

/** 导出包标签最多几个字（同内核 EXPORT_LABEL_MAX_CHARS），不能有换行等控制字符。 */
export const EXPORT_LABEL_MAX_CHARS: number = 80;

/**
 * 待还原的文件复制到哪（相对 context.cacheDir；契约 §1.17 E 约定 `<cacheDir>/agentsoul/ark-import/`，保留原扩展名）。
 * 内核不限定目录、也不删这个文件，由界面用完自己删。
 */
export const ARK_IMPORT_SUBDIR: string = 'agentsoul/ark-import';

/** 待还原文件的种类（对应 BundleKind，按内容认、不看扩展名）。 */
export enum BundleType {
  /** 本 App 导出的包（tar）。还原后要重启引擎（restartRequired）。 */
  MobileExport = 1,
  /** 电脑端方舟里的 mo-ledger.jsonl：当场并进账本，不用重启。 */
  DesktopLedgerJsonl = 2,
  Unknown = 3
}

/** 只读检查一个待还原文件的结果（对应 ArkVerifyReport）。 */
export interface ArkVerifyInfo {
  kind: BundleType;
  /** 能不能还原：认得出、没有问题、没扫到密钥、清单（有的话）对得上。 */
  ok: boolean;
  /** 导出包清单里的标签。 */
  label?: string;
  /** 导出包清单里的导出时间（RFC 3339）。 */
  createdAt?: string;
  /** 导出包：数据文件数（不含清单）；方舟 jsonl：1。 */
  files: number;
  bytes: number;
  /** 导出包：账本行数；方舟 jsonl：能导入的行数。 */
  ledgerRows: number;
  /** 导出包里的会话数（含归档）。 */
  sessions: number;
  /** 清单逐个文件核对的结果；没有清单（老包、方舟 jsonl）是 undefined。 */
  manifestOk?: boolean;
  problems: string[];
  /** 扫到的疑似密钥（只有位置和种类）；非空就不准还原。 */
  blocked: SecretHit[];
}

/** 还原（或演练）的结果（对应 ArkRestoreReport）。 */
export interface ArkRestoreInfo {
  kind: BundleType;
  dryRun: boolean;
  /** 方舟 jsonl：并进账本的行数（演练时是「会导入多少」；导过的文件为 0）。导出包恒为 0。 */
  importedRows: number;
  /** 方舟 jsonl：导入器跳过的行。 */
  skippedRows: number;
  /** 导出包：解到暂存区的文件数（演练时是「会还原多少」）。 */
  restoredFiles: number;
  /** 导出包暂存好了：要调 EngineHolder.restartEngine() 关掉引擎再打开才换上。 */
  restartRequired: boolean;
  /** 换上时原来的数据挪去的目录（数据根旁边的 `<数据根>.before-restore-<时间>`）。 */
  backupPath?: string;
  /** 校验没过的原因；非空表示什么都没写。 */
  problems: string[];
}

// —— 心跳与平台（O-02） ——

/** 心跳的触发方式（对应 HeartbeatTrigger）。界面只用 Manual；ColdStart / Foreground 由 EntryAbility 发。 */
export enum HeartbeatKind {
  ColdStart = 1,
  Foreground = 2,
  Periodic = 3,
  AutonomyPeriodic = 4,
  Manual = 5
}

/** 体检 / 心跳步骤的状态（对应 CheckStatus）。Pending 表示跳过，不等于通过。 */
export enum StepLevel {
  Ok = 1,
  Warn = 2,
  Error = 3,
  Pending = 4,
  Info = 5
}

export interface HeartbeatStep {
  step: string;
  status: StepLevel;
  ms: number;
  note: string;
}

/** 自主（S8）这次的结果。phase：disabled / unknown / idle / autonomous（UNKNOWN 和 IDLE 要分开显示）。 */
export interface AutonomyResult {
  acted: boolean;
  reason: string;
  phase: string;
  /** 目标会话确实收到了这次 followup。 */
  delivered: boolean;
}

/** 体检的深浅（对应 DoctorMode）。 */
export enum DoctorModeKind {
  Fast = 1,
  Deep = 2
}

/** 体检各状态的条数（对应 CheckCounts）。 */
export interface CheckCountsInfo {
  ok: number;
  warn: number;
  error: number;
  pending: number;
  info: number;
}

/** 体检的一项（对应 CheckItem）。status 是 Pending 表示跳过，不等于通过。 */
export interface CheckItemInfo {
  id: string;
  label: string;
  status: StepLevel;
  detail: string;
  evidence: string[];
  /** 只有深检才跑的项。 */
  deep: boolean;
}

/** 一次体检报告（对应 DoctorReport）。 */
export interface DoctorReportInfo {
  /** 体检时间（ISO）。 */
  at: string;
  mode: DoctorModeKind;
  overall: StepLevel;
  counts: CheckCountsInfo;
  ms: number;
  checks: CheckItemInfo[];
}

/** 一项检查的诊断：说了什么 / 意味着什么 / 在哪 / 怎么修（对应 Diagnosis）。 */
export interface DiagnosisInfo {
  checkId: string;
  says: string;
  means: string;
  locations: string[];
  fix: string;
  lookAt: string;
}

/** 会话诊断的候选类型（对应 DiagKind）。 */
export enum DiagType {
  /** 绕圈：同一个工具调用连续失败 ≥ 3 次，中间没换办法。 */
  Spin = 1,
  /** 空转：连续 ≥ 4 条几乎没有内容的助手输出。 */
  Empty = 2,
  /** 重复：同一大段文字（≥ 400 字）出现 ≥ 3 次。 */
  Repeat = 3,
  /** 重影：同一个 seq 被写了多次（存储层的疤）。 */
  Dup = 4
}

/** 一条会话诊断候选（「值得看一眼的段落」，不是判决；对应 DiagFinding）。 */
export interface DiagFindingInfo {
  sessionId: string;
  kind: DiagType;
  fromSeq: number;
  toSeq: number;
  /** 范围门牌 `v4log:<会话>#seq=<起>-<止>`，用 echoOpen 打开。 */
  ptr: string;
  /** 为什么可疑（一句话）。 */
  summary: string;
  /** 影响大小（排序用，等于 count）。 */
  score: number;
  /** 涉及几次：绕圈 / 空转 / 重复的条数，重影多写的帧数。 */
  count: number;
  /** 样本：绕圈是调用指纹，重复是文本指纹；别的类型是 undefined。 */
  sample?: string;
  /** 只有 Dup 有：最近 30 分钟内还在发生；别的类型是 undefined。 */
  alive?: boolean;
}

/** 六层之一的健康状况（对应 LayerStatus）。health 取自这个引擎最近一次体检，没体检过是 Pending。 */
export interface LayerStatusInfo {
  /** echo / vital / capability / archive / ops / event。 */
  id: string;
  name: string;
  health: StepLevel;
  summary: string;
  /** 对应的体检项 id。 */
  checks: string[];
  /** 唯一权威源（数据根下的路径模式）；能力层为空。 */
  authority: string[];
}

/** 安静时段（对应 QuietHours）：0–23 点，start > end 表示跨午夜。 */
export interface QuietHoursInfo {
  start: number;
  end: number;
}

/** 自主设置（对应 AutonomySettings，整份读、整份存）。默认关闭。 */
export interface AutonomyConfig {
  enabled: boolean;
  /** 人静默多少分钟后才主动找（引擎夹到 1..1440）。 */
  idleThresholdMinutes: number;
  /** 回到 App 后多少分钟内不主动找（引擎夹到 0..1440）。 */
  warmupMinutes: number;
  /** 每天最多主动几次（引擎夹到 1..96）。 */
  maxRunsPerDay: number;
  quietHours?: QuietHoursInfo;
  /** 主动找时发到哪个会话；不填由引擎挑最近的。 */
  targetSession?: string;
}

/**
 * 现在会不会主动找你、为什么（对应 AutonomyStatus）。decision 是判定码：READY、DISABLED、NO_CHANNEL、NO_TARGET、
 * NO_ACTIVITY、USER_PRESENT、WARMUP、BUDGET_EXHAUSTED、QUIET_HOURS、BACKOFF、READ_ONLY、TARGET_BUSY；
 * 不认识的码照原样显示 reason。
 */
export interface AutonomyStatusInfo {
  enabled: boolean;
  decision: string;
  reason: string;
  runsToday: number;
  dailyBudget: number;
  lastAttemptAt?: string;
  lastSuccessAt?: string;
  targetSession?: string;
}

/** 一次心跳的结果（对应 HeartbeatOutcome）。 */
export interface HeartbeatResult {
  runId?: string;
  ran: boolean;
  /** 没跑的原因（去抖、已经在跑 …）。 */
  skipped?: string;
  resumed: boolean;
  steps: HeartbeatStep[];
  autonomy?: AutonomyResult;
}

/** 周期任务的排期（对应 HeartbeatPolicy）。 */
export interface HeartbeatSchedule {
  periodicMinutes: number;
  flexMinutes: number;
  autonomyEnabled: boolean;
  autonomyPeriodicMinutes: number;
}

/** App 层探测到的平台事实（对应 PlatformStatus），引擎自己看不到。 */
export interface PlatformReport {
  notificationsGranted: boolean;
  /** 鸿蒙上指「后台回合能拿到系统时间」（短时任务 / 长时任务）。 */
  foregroundServiceOk: boolean;
  periodicScheduled: boolean;
}

// —— 提示音与语音播报（V-13，契约 §1.7a） ——

/** 提示的种类（对应 NotifyKind）。 */
export enum NoticeKind {
  /** 需要你操作（ask_user、审批、回合停在半路）。 */
  Attention = 1,
  /** 任务完成。 */
  Done = 2
}

/** 怎么响（对应 SoundMode）。 */
export enum SoundModeKind {
  /** 默认提示音。 */
  Chime = 1,
  /** 把「播报文字」念出来。 */
  Tts = 2
}

/** 语音引擎（对应 TtsEngine）。Local 是系统语音，由 App 自己合成；其余调 notifySynthesize 拿音频。 */
export enum TtsEngineKind {
  Local = 1,
  Breezeblue = 2,
  Api = 3
}

/** 在线语音接口的协议模板（对应 TtsApiProvider）。 */
export enum TtsApiKind {
  Openai = 1,
  Fish = 2,
  Cosyvoice = 3,
  Gptsovits = 4,
  Doubao = 5
}

/** 在线语音的音频格式（对应 TtsAudioFormat）。 */
export enum AudioFormatKind {
  Wav = 1,
  Mp3 = 2,
  Auto = 3
}

/** 「需要操作」或「任务完成」这一类提示的设置（对应 NotifyEventSettings）。 */
export interface NotifyEventConfig {
  enabled: boolean;
  /** 回合至少跑了这么多秒才提示（0..86400）。ask_user / 审批不看这一项，一律立即提示。 */
  minTurnSec: number;
  mode: SoundModeKind;
  /** mode = Tts 时念的文字（≤500 字，这时不能空）。 */
  text: string;
}

/** 系统语音（对应 LocalTtsSettings）。 */
export interface LocalTtsConfig {
  /** 系统语音名；空串 = 系统默认。 */
  voice: string;
  /** 语速 -10..10（0 = 正常）。 */
  rate: number;
  /** 音量 0..100。 */
  volume: number;
}

/** BreezeBlue（ElevenLabs 兼容，对应 BreezeBlueSettings）。 */
export interface BreezeBlueConfig {
  baseUrl: string;
  voiceId: string;
  voiceIdEn: string;
  voiceIdJa: string;
  /** 0..1。 */
  stability: number;
  /** 0..1。 */
  similarityBoost: number;
  cleanMarkdown: boolean;
}

/** 在线 / 自建语音接口（对应 ApiTtsSettings）。 */
export interface ApiTtsConfig {
  provider: TtsApiKind;
  baseUrl: string;
  model: string;
  voice: string;
  format: AudioFormatKind;
}

export interface TtsConfig {
  engine: TtsEngineKind;
  local: LocalTtsConfig;
  breezeblue: BreezeBlueConfig;
  api: ApiTtsConfig;
}

/**
 * 提示音设置（对应 NotifySettings，整份读、整份存）。默认值同电脑端：音量 70、冷却 3 秒、
 * 需要操作 ≥3 秒、完成 ≥5 秒、默认提示音、引擎 Local。
 */
export interface NotifyConfig {
  /** 总开关。 */
  enabled: boolean;
  /** 提示音量 0..100。 */
  volume: number;
  /** 同一类提示在这么多秒内只响一次（0..3600）。 */
  cooldownSec: number;
  attention: NotifyEventConfig;
  done: NotifyEventConfig;
  /** 自主回合做完也提示（默认关）。 */
  includeAutonomy: boolean;
  tts: TtsConfig;
}

/** 语音接口的一键模板（对应 TtsApiPreset）。 */
export interface TtsPreset {
  provider: TtsApiKind;
  name: string;
  baseUrl: string;
  model: string;
  voice: string;
  format: AudioFormatKind;
  note: string;
}

/** 语音密钥的状态（对应 NotifyStatus）。NeedsReentry：存过但解不开，要提示「需要重新输入」而不是「没有密钥」。 */
export interface NotifyKeyState {
  apiHasKey: boolean;
  breezeblueHasKey: boolean;
  apiKeyNeedsReentry: boolean;
  breezeblueKeyNeedsReentry: boolean;
  presets: TtsPreset[];
}

/**
 * 一条要播放的提示（对应 NotifyCue）。speak 为空就放默认提示音（notifyChimeWav(kind)）；
 * 有文字就按 engine 念：Local 由 App 用系统语音念，其余调 notifySynthesize 拿音频。合成失败一律退回默认提示音。
 */
export interface NotifyCueView {
  kind: NoticeKind;
  /** 通知标题（≤60 字）。 */
  title: string;
  /** 通知正文（≤160 字）。 */
  text: string;
  speak?: string;
  engine: TtsEngineKind;
  /** 0..100。 */
  volume: number;
  test: boolean;
}

/** 默认的提示音设置（同引擎的 NotifySettings::default）。 */
export function defaultNotifyConfig(): NotifyConfig {
  const c: NotifyConfig = {
    enabled: true,
    volume: 70,
    cooldownSec: 3,
    attention: { enabled: true, minTurnSec: 3, mode: SoundModeKind.Chime, text: '需要你来处理一下' },
    done: { enabled: true, minTurnSec: 5, mode: SoundModeKind.Chime, text: '任务完成了' },
    includeAutonomy: false,
    tts: {
      engine: TtsEngineKind.Local,
      local: { voice: '', rate: 0, volume: 100 },
      breezeblue: {
        baseUrl: 'https://api.breeze.blue/v1',
        voiceId: '',
        voiceIdEn: '',
        voiceIdJa: '',
        stability: 0.5,
        similarityBoost: 0.78,
        cleanMarkdown: true
      },
      api: { provider: TtsApiKind.Openai, baseUrl: '', model: 'tts-1', voice: 'alloy', format: AudioFormatKind.Wav }
    }
  };
  return c;
}

/** 深拷贝一份提示音设置（ArkTS 不让用对象展开；设置页编辑前先拷一份）。 */
export function copyNotifyConfig(s: NotifyConfig): NotifyConfig {
  const c: NotifyConfig = {
    enabled: s.enabled,
    volume: s.volume,
    cooldownSec: s.cooldownSec,
    attention: { enabled: s.attention.enabled, minTurnSec: s.attention.minTurnSec, mode: s.attention.mode, text: s.attention.text },
    done: { enabled: s.done.enabled, minTurnSec: s.done.minTurnSec, mode: s.done.mode, text: s.done.text },
    includeAutonomy: s.includeAutonomy,
    tts: {
      engine: s.tts.engine,
      local: { voice: s.tts.local.voice, rate: s.tts.local.rate, volume: s.tts.local.volume },
      breezeblue: {
        baseUrl: s.tts.breezeblue.baseUrl,
        voiceId: s.tts.breezeblue.voiceId,
        voiceIdEn: s.tts.breezeblue.voiceIdEn,
        voiceIdJa: s.tts.breezeblue.voiceIdJa,
        stability: s.tts.breezeblue.stability,
        similarityBoost: s.tts.breezeblue.similarityBoost,
        cleanMarkdown: s.tts.breezeblue.cleanMarkdown
      },
      api: {
        provider: s.tts.api.provider,
        baseUrl: s.tts.api.baseUrl,
        model: s.tts.api.model,
        voice: s.tts.api.voice,
        format: s.tts.api.format
      }
    }
  };
  return c;
}

// —— 回合 ——

export enum PhaseKind {
  Queued = 1,
  Requesting = 2,
  Streaming = 3,
  RunningTool = 4,
  WaitingUser = 5,
  WaitingApproval = 6,
  Finishing = 7
}

/** 回合进行到哪了（对应 TurnState）。step / tool 只在相应阶段有意义。 */
export interface TurnPhase {
  kind: PhaseKind;
  step: number;
  tool: string;
}

export enum ToolRunStatus {
  Running = 1,
  Ok = 2,
  Failed = 3,
  Denied = 4,
  Done = 5
}

/** 一次工具调用在界面上的样子。进行中的回合按 id（callId）合并；历史帧里拿不到成败时是 Done。 */
export interface ToolRun {
  id: string;
  name: string;
  args: string;
  result?: string;
  status: ToolRunStatus;
  durationMs?: number;
  level?: string;
  /** 并发批次号（FFI 17）：同一批并发执行的只读工具共用一个非零批次号；0 或 undefined = 单独执行。 */
  batch?: number;
}

/** 灵魂发起的提问（ask_user）。 */
export interface AskPrompt {
  id: string;
  question: string;
  options: string[];
  allowFreeText: boolean;
}

/** 需要用户批准的工具调用。 */
export interface ApprovalPrompt {
  id: string;
  tool: string;
  level: string;
  argsPreview: string;
  expiresInSec: number;
  /** 为什么要批准（FFI 21 §1.21 C）：内核按风险说一句中文；旧内核没有。 */
  reason?: string;
}

export enum EndKind {
  Completed = 1,
  Cancelled = 2,
  Failed = 3,
  Interrupted = 4,
  Unconfirmed = 5,
  StepLimit = 6,
  LoopFused = 7
}

/** 用量（对应 UsageView）。 */
export interface UsageInfo {
  promptTokens: number;
  completionTokens: number;
  cachedTokens: number;
  reasoningTokens: number;
  calls: number;
  /** 缓存写入（FFI 17）。 */
  cacheWriteTokens?: number;
  /** 缓存未命中（FFI 17）。 */
  cacheMissTokens?: number;
}

/** 回合怎么结束的（对应 TurnOutcome）。detail 只在 Failed 时有内容；steps / usage 只有回合流里的 Finished 带。 */
export interface TurnEnd {
  kind: EndKind;
  detail: string;
  steps?: number;
  usage?: UsageInfo;
}

export enum UpdateKind {
  Phase = 1,
  Text = 2,
  Reasoning = 3,
  Tool = 4,
  Ask = 5,
  Approval = 6,
  Finished = 7,
  /** 用量变了（回合进行中可以借这个时机重取一次 contextVitals，契约 §1.10「刷新时机」）。 */
  Usage = 8,
  /**
   * 主动想起（FFI 17）：灵魂把一条旧记忆放进了包尾，字段在 recall。每个用户回合最多一次、只在第 1 步、在 Finished 之前；
   * 自主回合不推。线索不落帧：回合结束重读历史后引擎里就没有了，界面要自己留着（按会话 + turnId 去重，
   * 接回回合时可能补发同一条）。点 recall.ptr 用 echoOpen 打开。
   */
  MemoryRecall = 9
}

/** 主动想起放进包尾的一条旧记忆（对应 MemoryRecall）。 */
export interface MemoryRecallInfo {
  /** 门牌：`v4log:<会话>#seq=<n>`、`墨:<行>`、`file:soul/<路径>:<行>`。交给 echoOpen 的永远是原文。 */
  ptr: string;
  /** 命中处前后截出来，不超过 200 字。 */
  snippet: string;
  score: number;
  surface: EchoSurfaceKind;
  /** 记忆同步进来的账本行：「来自 <电脑名>」。 */
  origin?: string;
  /** 命中会话帧时：那个会话的 id 和标题。 */
  sessionId?: string;
  sessionTitle?: string;
  /** 那一条的时间（本地时区 RFC 3339）；书房条目是 undefined。 */
  t?: string;
}

/** 进行中回合推给界面的一条更新：按 kind 取对应的字段。 */
export interface TurnUpdate {
  kind: UpdateKind;
  phase?: TurnPhase;
  text?: string;
  tool?: ToolRun;
  ask?: AskPrompt;
  approval?: ApprovalPrompt;
  end?: TurnEnd;
  usage?: UsageInfo;
  /** kind = MemoryRecall 时有。 */
  recall?: MemoryRecallInfo;
}

/** 回合更新的接收方。ArkTS 只有一个 JS 线程：引擎实现保证在这个线程上按顺序调用。 */
export interface TurnSink {
  onUpdate: (u: TurnUpdate) => void;
}

export enum AskReplyKind {
  Choice = 1,
  Text = 2,
  Dismissed = 3
}

export interface AskReply {
  kind: AskReplyKind;
  index: number;
  text: string;
}

/**
 * 控制一个进行中的回合。回合结束（收到 Finished）或 detach 之后，steer / answer / approve 抛
 * EngineError(code = TURN_GONE)，cancel 什么都不做。
 */
export interface TurnControl {
  turnId: string;
  sessionId: string;
  cancel(): void;
  /**
   * 回合进行中再发消息是插话，不是开新回合。回合在收尾时引擎拒收，抛 EngineError(code = TURN_FINISHING)：
   * 这条没进去，要把原文还回输入框（或者等回合结束后当新消息发）。
   */
  steer(text: string): void;
  answer(askId: string, reply: AskReply): void;
  approve(requestId: string, allow: boolean): void;
  /**
   * 不再接收这个回合的更新，回合照常跑（页面销毁、切走会话时用；同安卓「只 close 句柄，不取消回合」）。
   * 之后要接回用 attachTurn(turnId)。回合结束的 turnEnded 照样由 EngineBus 发。
   */
  detach(): void;
}

// —— 回合来源、接回、中断续跑（G01、G05） ——

/** 回合是谁发起的（对应 TurnOrigin）。 */
export enum TurnOriginKind {
  User = 1,
  Resume = 2,
  Autonomy = 3
}

/** 一个正在跑的回合（对应 TurnBrief）。 */
export interface ActiveTurn {
  turnId: string;
  sessionId: string;
  origin: TurnOriginKind;
  /** 开始时间（ISO 文本）。 */
  startedAt: string;
}

/** 待处理中断的种类（对应 InterruptKind）。 */
export enum PendingTurnKind {
  /** 回合被中断（进程被杀之类）。 */
  Interrupted = 1,
  /** 请求发出后结果不明：要明确告诉用户「请求已发出、结果不明」。 */
  Unconfirmed = 2
}

/** 一个待处理的「续跑 / 放弃」（对应 InterruptedTurn）。永不自动重发，只有用户选了才动。 */
export interface PendingTurn {
  sessionId: string;
  /** 帧里不记回合 id，这里是 `<会话>#<seq>`。 */
  turnId: string;
  kind: PendingTurnKind;
  lastSeq: number;
  /** 毫秒时间戳。 */
  at: number;
  detail: string;
}

export enum ResolveAction {
  /** 续跑。 */
  Resume = 1,
  /** 放弃。 */
  Abandon = 2
}

// —— 引擎事件（EngineBus 发给界面的东西，G02 / G13） ——

/** 只读级别。None 只用在 AppStorage 里（BUS_READ_ONLY_LEVEL_KEY = 0）。 */
export enum ReadOnlyKind {
  None = 0,
  /** 只拒绝写账本（存储不足、账本校验失败）。 */
  LedgerOnly = 1,
  /** 整体只读（拿不到单写锁）：什么都写不进去。 */
  Whole = 2
}

/** 只读告警（对应 ReadOnlyState）。此时写操作会报 EngineError（只读）。 */
export interface ReadOnlyInfo {
  level: ReadOnlyKind;
  code: string;
  reason: string;
}

/** 需要用户处理的事的种类（对应 AttentionKind）。 */
export enum AttentionType {
  /** 灵魂在等你回答（ask_user）。 */
  Ask = 1,
  /** 有一个操作要你批准。 */
  Approval = 2,
  /** 收件箱有条目审核超时。 */
  InboxOverdue = 3
}

/**
 * 需要用户处理的事（EngineBus.onAttention）：回合里出现 ask_user / 审批时发一次（回合在后台也发，G13 发通知用它）；
 * 接回回合时引擎补发的挂起提问不会再发一次。
 */
export interface AttentionEvent {
  kind: AttentionType;
  /** 属于哪个会话；收件箱超时这类不属于回合的是空串。 */
  sessionId: string;
  turnId: string;
  /** 引擎给的标题（如「灵魂在等你回答」）。 */
  title: string;
  /** 预览文字：提问原文，或「工具（等级）：参数预览」。 */
  preview: string;
}

/**
 * 回合结束（EngineBus.onTurnEnded）：任何回合（用户发的、续跑、自主）结束都恰好发一次。
 * 提示音 / 通知 / 横幅用它；对话页自己的回合流照常收 Finished，不用参与。
 */
export interface TurnEndedEvent {
  /** 拿不到时是空串（极少见：开始那条引擎事件丢了，回合也没有人在跟）。 */
  sessionId: string;
  turnId: string;
  outcome: EndKind;
  /** Failed 时的原因；别的结束方式是空串。 */
  detail: string;
  origin: TurnOriginKind;
  /** 从开始到结束的毫秒数（App 自己计时；接回的回合按引擎给的开始时间算）。 */
  durationMs: number;
  /** 秒数（四舍五入）。 */
  durationSec: number;
  /** 步数；只从引擎事件知道结束时是 0。 */
  steps: number;
}

// —— 用量与价格（FFI 17，契约 §1.17 D） ——

/** 汇总按什么分组（对应 UsageGroup）。 */
export enum UsageGroupKind {
  /** key、label 都是 YYYY-MM-DD，从早到晚。 */
  Day = 1,
  /** key 是 `<供应商 id>/<模型>`（按第一个 / 拆），label 是模型名。 */
  Model = 2,
  /** key 是供应商 id，label 是显示名。 */
  Provider = 3,
  /** key 是会话 id，label 是标题（没有就是 id 前 8 位）。 */
  Session = 4,
  /** key 是 user / resume / autonomy，label 是「对话 / 续跑 / 自主」。 */
  Origin = 5
}

/** 汇总的范围（对应 UsageRange）。since / until 是本地日期 YYYY-MM-DD，闭区间；不填表示不限。 */
export interface UsageRangeInput {
  since?: string;
  until?: string;
  groupBy: UsageGroupKind;
}

/** 一组请求的合计（对应 UsageTotals）。 */
export interface UsageTotalsInfo {
  requests: number;
  /** 失败的请求数（含半路取消）。 */
  failures: number;
  /** 含缓存的有效输入。 */
  promptTokens: number;
  completionTokens: number;
  /** 缓存命中。 */
  cachedTokens: number;
  cacheWriteTokens: number;
  reasoningTokens: number;
  /** 花费：有价目的请求的合计。混了币种、或有用量的请求全都没有价目时是 undefined；一条有用量的都没有为 0。 */
  cost?: number;
}

/** 汇总里的一组（对应 UsageRow）。 */
export interface UsageRowInfo {
  key: string;
  label: string;
  totals: UsageTotalsInfo;
}

/** 用量汇总（对应 UsageOverview）。 */
export interface UsageOverviewInfo {
  totals: UsageTotalsInfo;
  /** 按天的从早到晚；其余按请求数从多到少。 */
  rows: UsageRowInfo[];
  /** 有价请求都是同一币种时给出（CNY / USD）；混了币种或没有价目时是 undefined。 */
  currency?: string;
  /** 有用量但没有价目的请求数。 */
  unpricedRequests: number;
}

/** 最近请求明细的查询条件（对应 RequestQuery）。不填：limit 100（≤500）、不限会话、不只看失败的。 */
export interface RequestQueryInput {
  limit?: number;
  sessionId?: string;
  failedOnly?: boolean;
  /** 只要严格早于这个时刻的：翻页时传上一页最后一条的 t。 */
  before?: string;
}

/** 一次模型请求（对应 RequestEvent），按时间倒序给。不记提示词和回复正文。 */
export interface RequestEventInfo {
  /** RFC 3339，精确到毫秒（本地时区带偏移）。 */
  t: string;
  sessionId: string;
  /** 不属于任何回合的请求（手动换气的模型填写）是空串。 */
  turnId: string;
  origin: TurnOriginKind;
  provider: string;
  model: string;
  promptTokens: number;
  completionTokens: number;
  cachedTokens: number;
  cacheWriteTokens: number;
  reasoningTokens: number;
  latencyMs: number;
  ok: boolean;
  /** 失败时的错误码：HTTP_429、UNCONFIRMED、CANCELLED …… */
  errorCode?: string;
  /** 按当前价目算的花费（这条价目的币种）；没有价目或没有用量时是 undefined。 */
  cost?: number;
}

/** 价目从哪来（对应 PriceSource）。 */
export enum PriceSourceKind {
  /** 内置价目（目前是空表，同电脑端 pricing.mjs，不编造价格）。 */
  Preset = 1,
  /** 用户自定义（优先于内置）。 */
  User = 2
}

/** 一条价目，单价都是每百万 token（对应 ModelPrice）。 */
export interface ModelPriceInfo {
  provider: string;
  /** 末尾可以带 * 表示前缀匹配。 */
  model: string;
  /** CNY / USD。 */
  currency: string;
  inputPerM: number;
  outputPerM: number;
  /** 缓存命中的单价；不填按 inputPerM。 */
  cachedInputPerM?: number;
  /** 缓存写入的单价；不填按 inputPerM。 */
  cacheWritePerM?: number;
  /** setPricing 时忽略（一律当用户自定义）。 */
  source: PriceSourceKind;
}

/** 今天、本月的花费（对应 SpendSummary）。 */
export interface SpendSummaryInfo {
  today: UsageTotalsInfo;
  /** 本月 1 号到今天。 */
  month: UsageTotalsInfo;
  /** 本月有价请求都是同一币种时给出；否则是 undefined。 */
  currency?: string;
}

// —— 引擎生命周期（FFI 17，契约 §1.17 H） ——

/** 关掉再打开一次引擎的结果（EngineApi.reopen）。 */
export interface ReopenInfo {
  /** 新引擎打开时换根的说明（BootstrapReport.restoreNote）：换好了、接着换完了、暂缓、失败已退回；没有待换的是 undefined。 */
  restoreNote?: string;
  /** 关的时候在跑、被取消的回合数（用户回合和自主回合都算）。 */
  cancelledTurns: number;
  /** 有任务在时限内没收尾、被强行放下：没写完的那一步下次打开会出现在待续跑里。 */
  forced: boolean;
}

// —— 远程灵魂（FFI 18，契约 §1.18）：App 作 ACP 客户端连电脑上的 soul，手机只当界面 ——
// 类型名都避开绑定里的 Remote*（RemoteInfo、RemoteStatus……），界面文件只认这里的。

/** 鉴权（§1.18 A 的 RemoteAuth）：凭证只放在 WebSocket 升级请求的这个头里，不含凭证本身。 */
export interface RemoteAuthInput {
  /** 头名，默认 Authorization。 */
  header: string;
  /** 放在凭证前面的前缀，默认「Bearer 」（末尾空格是有意的）。 */
  prefix: string;
  /** device-token / acp-token / none（none 只给 debug 构建）。 */
  source: string;
}

/** 对方在 agentCapabilities._meta["dev.agentsoul/ext"] 里声明的自家扩展。 */
export interface RemoteExtInfo {
  version: number;
  methods: string[];
  notifications: string[];
}

/** 握手结果（RemoteInfo）。 */
export interface RemoteHello {
  agentName: string;
  agentTitle?: string;
  agentVersion: string;
  protocolVersion: number;
  loadSession: boolean;
  listSessions: boolean;
  resume: boolean;
  images: boolean;
  /** 为空：第三方 agent 或旧版电脑端。 */
  ext?: RemoteExtInfo;
}

/** 连接状态（RemoteState，同绑定从 1 起）。 */
export enum RemoteLinkState {
  Disconnected = 1,
  Connecting = 2,
  Connected = 3,
  Reconnecting = 4,
  /** 切到后台断开了，回前台会自动重连。 */
  Paused = 5
}

/** 保护等级（RemoteProtection）：界面常驻显示。 */
export enum RemoteProtectionKind {
  /** ws：只限局域网，明文。 */
  Plaintext = 1,
  /** wss，公共证书。 */
  PublicCa = 2,
  /** wss，已钉证书。 */
  Pinned = 3
}

/** 当前连接状态（RemoteStatus）。 */
export interface RemoteLinkStatus {
  state: RemoteLinkState;
  /** 最近一次成功连上的地址。 */
  url?: string;
  plaintext: boolean;
  protection?: RemoteProtectionKind;
  agentName?: string;
  agentVersion?: string;
  lastOkAt?: string;
  /** 最近一次断开或失败的原因（§1.18 G 的码），连上后清空。 */
  errorCode?: string;
  errorDetail?: string;
  /** Reconnecting 时下一次重试还要等多少毫秒。 */
  retryInMs?: number;
  /** 「当前会话」：重连后引擎恢复的就是它。 */
  currentSessionId?: string;
}

/** 电脑上的一个会话（RemoteSessionInfo）。 */
export interface RemoteSessionItem {
  sessionId: string;
  cwd: string;
  title?: string;
  /** 电脑端给的 ISO 8601 原文。 */
  updatedAt?: string;
}

/** 会话列表的一页（RemoteSessionPage）。 */
export interface RemoteSessionBatch {
  items: RemoteSessionItem[];
  nextCursor?: string;
}

/** remoteLoad 的结果（RemoteLoadResult）。 */
export interface RemoteLoadInfo {
  /** 这次发过 onReset。 */
  reset: boolean;
  /** 这次回放触到的时间线项数。 */
  items: number;
}

/** 时间线项的种类（RemoteItemKind，同绑定从 1 起）。 */
export enum RemoteItemType {
  User = 1,
  Agent = 2,
  Thought = 3,
  Tool = 4
}

/** 时间线的一项（RemoteItem）。界面按 key upsert。 */
export interface RemoteTimelineEntry {
  /** 在一个会话里唯一，界面不要解析。 */
  key: string;
  kind: RemoteItemType;
  text: string;
  /** 电脑端会话里的帧号（实时到达的没有）。 */
  seq?: number;
  attachments: number;
  pointers: string[];
  toolTitle?: string;
  toolKind?: string;
  /** pending / in_progress / completed / failed。 */
  toolStatus?: string;
}

/** 计划的一条（RemotePlanEntry）。 */
export interface RemotePlanStep {
  content: string;
  priority: string;
  status: string;
}

/** 上下文用量（RemoteUsage）。 */
export interface RemoteUsageInfo {
  used: number;
  size: number;
  costAmount?: number;
  costCurrency?: string;
}

/** 配置项的一个可选值（RemoteChoice）。 */
export interface RemoteChoiceInfo {
  value: string;
  name: string;
  description?: string;
  group?: string;
}

/** 一个配置项（RemoteConfigOption）。kind 取 select / boolean。 */
export interface RemoteOptionInfo {
  id: string;
  name: string;
  description?: string;
  category?: string;
  kind: string;
  current: string;
  choices: RemoteChoiceInfo[];
}

/** 会话的配置项（RemoteConfig）。 */
export interface RemoteConfigInfo {
  options: RemoteOptionInfo[];
  modelOptionId?: string;
  thoughtLevelOptionId?: string;
  /** 电脑端会话的当前模式（只显示）。 */
  mode?: string;
}

/** 审批卡（RemotePermission）。 */
export interface RemotePermissionInfo {
  /** 原样带回，不要解析。 */
  requestKey: string;
  title: string;
  toolKind?: string;
  toolKey?: string;
  /** L1 / L2 / L3；第三方 agent 不给。 */
  level?: string;
  canAllow: boolean;
  canReject: boolean;
}

/** 提问卡（RemoteElicitation）。mode 取 form / url。 */
export interface RemoteElicitationInfo {
  requestKey: string;
  message: string;
  mode: string;
  schemaJson?: string;
  url?: string;
  toolKey?: string;
}

/** 回调里的错误（ErrorView）。 */
export interface RemoteErrorInfo {
  code: string;
  detail: string;
}

/** 这台手机发起的回合收尾（RemoteTurnEnd）。 */
export interface RemoteTurnEndInfo {
  sessionId: string;
  requestId: string;
  stopReason?: string;
  error?: RemoteErrorInfo;
  /** 请求已经发出，但连接断了或超时：结果不明，不要自动重发。 */
  unconfirmed: boolean;
}

/** 答提问（ElicitationAction）。 */
export enum ElicitReply {
  Accept = 1,
  Decline = 2,
  Cancel = 3
}

/**
 * 远程事件的监听者：和 RemoteObserver 的 11 个回调（RemoteEvent 的 11 个变体）一一对应。
 * 真引擎在拉取循环里（JS 线程上）调；回调里不要阻塞。
 */
export interface RemoteListener {
  onRemoteConnection(status: RemoteLinkStatus): void;
  onRemoteItem(sessionId: string, item: RemoteTimelineEntry, inserted: boolean): void;
  onRemoteReset(sessionId: string): void;
  onRemotePlan(sessionId: string, entries: RemotePlanStep[]): void;
  onRemoteUsage(sessionId: string, usage: RemoteUsageInfo): void;
  onRemoteConfig(sessionId: string, config: RemoteConfigInfo): void;
  onRemotePermission(sessionId: string, request: RemotePermissionInfo): void;
  onRemoteElicitation(sessionId: string | null, request: RemoteElicitationInfo): void;
  onRemoteWithdrawn(sessionId: string | null, requestKey: string): void;
  onRemoteTurnEnded(end: RemoteTurnEndInfo): void;
  onRemoteExt(method: string, paramsJson: string): void;
}

/** 远程方法抛的错误属于哪一类（SoulError 的变体）。界面据此翻人话（RemoteSoulStore.remoteErrorText）。 */
export enum RemoteFailKind {
  Invalid = 1,
  Gate = 2,
  NotConfigured = 3,
  Busy = 4,
  ReadOnly = 5,
  NotFound = 6,
  /** 请求没发出去就失败了（连不上）。 */
  NetworkBeforeSend = 7,
  /** 请求发出后断线或超时：结果不明。 */
  NetworkAfterSend = 8,
  Http = 9,
  Tls = 10,
  Cancelled = 11,
  Other = 12
}

/**
 * 远程方法（remote*）抛的错误：在 EngineError 之外带上异常类别和原始字段，
 * 界面按 §1.18 G 的码翻成人话。message 仍是一句通用说明。
 */
export class RemoteError extends EngineError {
  kind: RemoteFailKind;
  detail: string;
  /** Http 的状态码；别的类别为 0。 */
  status: number;
  /** NotFound 的对象；别的类别为空串。 */
  what: string;

  constructor(message: string, kind: RemoteFailKind, code: string, field: string, detail: string, status: number,
    what: string) {
    super(message, code, field);
    this.name = 'RemoteError';
    this.kind = kind;
    this.detail = detail;
    this.status = status;
    this.what = what;
  }
}

/** 演示模式（假引擎）连远程灵魂时的说明。 */
export const FAKE_REMOTE_TEXT: string = '演示模式不支持远程灵魂';

/** 界面用到的全部引擎能力。 */
export interface EngineApi {
  /** live 或 fake。 */
  kind: string;

  status(): Promise<AppStatus>;
  onboardingDefaults(): Promise<OnboardingDefaults>;
  completeOnboarding(assistantName: string, userCall: string, ledgerName: string): Promise<void>;

  // —— 供应商与模型（C07、契约 §1.3、§1.10） ——

  providers(): Promise<ProviderItem[]>;
  /** 保存自定义供应商；draft.protocol 是 openai / anthropic / gemini（不填按 openai）。 */
  saveProvider(draft: ProviderDraft): Promise<ProviderItem>;
  removeProvider(id: string): Promise<void>;
  setApiKey(provider: string, key: string): Promise<void>;
  clearApiKey(provider: string): Promise<void>;
  testProvider(id: string): Promise<ProviderCheckResult>;
  probeModels(provider: ProviderItem): Promise<ProbeOutcome>;
  /**
   * 选定供应商和模型。reasoningEffort：off / low / medium / high / max；
   * 不传或传 null 表示不发思考参数（模型不支持思考时就这样传）。
   */
  selectModel(provider: string, model: string, reasoningEffort?: string | null): Promise<Readiness>;
  /** 某个模型生效后的能力和预算。供应商不存在、模型名为空或不合规时抛。 */
  modelProfile(provider: string, model: string): Promise<ModelProfileInfo>;

  // —— 会话 ——

  listSessions(): Promise<SessionItem[]>;
  createSession(): Promise<SessionItem>;
  deleteSession(id: string): Promise<void>;
  /** 最近的 limit 帧（按 seq 升序）；hasMore 表示前面还有更早的。 */
  frames(sessionId: string, limit: number): Promise<FrameBatch>;
  /** 加载更早（G04）：beforeSeq 之前（不含）的最后 limit 帧，按 seq 升序；hasMore 表示再往前还有。 */
  framesBefore(sessionId: string, beforeSeq: number, limit: number): Promise<FrameBatch>;
  /** 取历史帧里的第 index 张原图（0 起，FrameItem.images 是张数）。 */
  frameImage(sessionId: string, seq: number, index: number): Promise<ImageBytes>;

  // —— 回合 ——

  /**
   * 开一个回合；更新经 sink 推给界面，最后一条是 Finished。
   * images：可以带图（最多 6 张、单张 4MB、合计 12MB，先在适配层查，查不过抛 EngineError(code = INVALID_IMAGE)）；
   * 当前模型不收图时抛 EngineError(code = MODEL_NO_VISION)，回合不会开始。
   * maxSteps（FFI 17）：本回合的步数上限，0 = 不封顶（安全上限 500），不传 = 用换气设置里的 maxSteps；
   * 不是 0..500 的整数抛 EngineError(code = INVALID_INPUT, field = maxSteps)。
   * 步数用完时回合以 EndKind.StepLimit 结束：界面给「继续执行」，调 continueTurn。
   */
  startTurn(sessionId: string, text: string, sink: TurnSink, images?: ImageBytes[], maxSteps?: number): Promise<TurnControl>;
  /**
   * 步数到顶后「继续执行」（FFI 17）：引擎在会话末尾落一条用户帧「请继续完成上一轮没做完的工作。」再开一个用户回合，
   * 界面不用另加消息。形态同 resolveInterrupted 的续跑：返回的控制和 startTurn 一样能跟踪（更新推给 sink、
   * EngineBus 照常发 turnStarted / turnEnded）；回合在接上之前就跑完了（极少见）返回 null，刷新帧就能看到结果。
   * maxSteps 不传 = 80（CONTINUE_STEPS），0 = 不封顶；规则同 startTurn。
   * 会话里有回合在跑抛 EngineError(code = TURN_ACTIVE)；会话不存在 NOT_FOUND；整体只读抛只读错误。
   */
  continueTurn(sessionId: string, sink: TurnSink, maxSteps?: number): Promise<TurnControl | null>;
  /** 正在跑的回合（含自主回合）。 */
  activeTurns(): Promise<ActiveTurn[]>;
  /**
   * 接回一个正在跑的回合（G05：页面重建、切回会话、从通知点回来）。引擎先补发当前阶段和挂起的提问 / 审批，
   * 再接着推后面的更新；之前已经推过的文字不会重放（要的话先刷一次 frames）。
   * 回合已经结束返回 null（这时帧里已经有结果）。同一个回合接回第二次，前一个 TurnControl 就不再收更新。
   */
  attachTurn(turnId: string, sink: TurnSink): Promise<TurnControl | null>;
  /** 按回合 id 停止（通知上的「停止」、手里没有 TurnControl 时用）。幂等；回合不存在抛 EngineError(code = NOT_FOUND)。 */
  cancelTurn(turnId: string): Promise<void>;
  /** 待处理的中断（G01 横幅）。 */
  pendingResolutions(): Promise<PendingTurn[]>;
  /**
   * 用户选「续跑」或「放弃」。Resume 返回续跑回合的控制（形态同 startTurn，更新推给 sink）；
   * Abandon 返回 null。续跑的回合在接上之前就已经跑完（极少见）也返回 null，这时刷新帧就能看到结果。
   */
  resolveInterrupted(sessionId: string, action: ResolveAction, sink: TurnSink): Promise<TurnControl | null>;

  // —— 换气（G07，契约 §1.10、§1.11） ——

  /** 会话的上下文水位。刷新时机：回合结束后、选模型后、切换会话时、回合中收到 Usage 更新时；不要轮询。 */
  contextVitals(sessionId: string): Promise<ContextVitalsInfo>;
  /** 上一轮请求的上下文统计（六槽、缓存）；拿不到时是 null，不抛。 */
  contextStats(sessionId: string): Promise<ContextSlotsInfo | null>;
  /** 手动换气。useModel = false 是纯规则版（毫秒级）；true 用当前模型填写（最长约 25 秒，失败退回规则版）。 */
  compactSession(sessionId: string, useModel: boolean): Promise<CompactResult>;
  /** 当前换气设置（FFI 11 起；FFI 17 多了步数、停滞检测、主动想起等字段）。 */
  huanqiSettings(): Promise<HuanqiConfig>;
  /**
   * 整份保存换气设置，下一个回合生效；返回保存后的值。
   * 有一项不合规抛 EngineError(code = INVALID_INPUT, field = 字段名，如 maxSteps / recallMinScore)，一项都不改。
   */
  setHuanqiSettings(settings: HuanqiConfig): Promise<HuanqiConfig>;

  // —— 检查点时间旅行（FFI 19，§1.19 A） ——
  // 书签、回溯都只追加控制帧，原话不删。有回合在跑或正在换气抛 EngineError(code = TURN_ACTIVE)；只读时打书签、回溯被拒。

  /** 时间轴，按时间升序。 */
  checkpoints(sessionId: string): Promise<CheckpointItem[]>;
  /** 在当前活跃头打一个书签；label 不填不带说明。 */
  createCheckpoint(sessionId: string, label?: string): Promise<CheckpointItem>;
  /** 对比两个检查点；toId = 'current' 是和当前比。 */
  checkpointDiff(sessionId: string, fromId: string, toId: string): Promise<CheckpointCompareInfo>;
  /** 回溯第一步：会跳过多少帧，拿确认令牌。 */
  rewindPreview(sessionId: string, checkpointId: string): Promise<RewindTicketInfo>;
  /** 回溯第二步。令牌作废抛 EngineError(code = REWIND_STALE 或 REWIND_TOKEN_INVALID)，要重新预览。 */
  rewindToCheckpoint(sessionId: string, checkpointId: string, confirmToken: string): Promise<RewindOutcomeInfo>;

  // —— FFI 20（§1.20）：聚焦态置顶、盲区、编译清单、远程定时同步 ——

  /** 聚焦态；没有 focus.json 给空的。 */
  focusState(sessionId: string): Promise<FocusInfo>;
  /** 置顶一项，从下一步起生效。便签满了 FOCUS_PIN_LIMIT，置顶合计超 600 token FOCUS_PIN_BUDGET。 */
  focusPin(sessionId: string, request: FocusPinRequest): Promise<FocusInfo>;
  /** 取消置顶（便签是删除）；pinId 原样用条目给的。 */
  focusUnpin(sessionId: string, pinId: string): Promise<FocusInfo>;
  /** 盲区总览（limit 1..200）。 */
  blindspots(limit: number): Promise<BlindspotSummary | null>;
  /** 人工解盲；sourcePtr 记进 resolvedByPtr。找不到返回 null。 */
  resolveBlindspot(topic: string, sourcePtr?: string): Promise<BlindspotItem | null>;
  /** 编译清单，最新的在前。 */
  compileManifests(sessionId: string, limit: number): Promise<CompileStep[]>;
  /** 远程定时同步间隔（秒，0 = 关）。 */
  remoteSyncInterval(): Promise<number>;
  /** 设定时同步间隔：0 或 10..3600，其余报 field = secs。 */
  setRemoteSyncInterval(secs: number): Promise<void>;

  // —— FFI 21（§1.21）：可逆自净、情绪状态 ——

  /** 只读扫描一页；引擎关着或出错给 null。 */
  hygieneScan(limit: number): Promise<HygieneScanInfo | null>;
  /** 把扫出来的记进隔离（零删除、可恢复），返回这次实际新隔离的条数。 */
  hygienePurify(limit: number): Promise<number>;
  /** 已隔离的条目，新的在前；出错给空的。 */
  hygieneQuarantined(limit: number): Promise<HygieneEntryItem[]>;
  /** 手动隔离（检索结果的「别再用这条」）；只收会话帧和账本的门牌，返回新隔离的条数。 */
  hygieneQuarantine(pointers: string[]): Promise<number>;
  /** 恢复：all = true 时忽略 pointers 全部恢复。返回恢复的条数。 */
  hygieneRestore(pointers: string[], all: boolean): Promise<number>;
  /** 当前情绪；出错给 null。 */
  emotionState(): Promise<EmotionInfo | null>;
  /** 五档气质预设；出错给空的。 */
  emotionPresets(): Promise<EmotionPresetItem[]>;
  /** 换气质预设，下一轮提示词就跟着变。 */
  setEmotionPreset(code: string): Promise<void>;
  // —— 会话级模型（FFI 17） ——

  /**
   * 这个会话单独用的供应商、模型、思考挡位；传 null 恢复跟随全局。下一步生效（回合中途换也行），
   * 这个会话的回合（含自主回合）都用它，窗口和看图门禁也按它算。
   * 供应商没 key（而且不是免 key 的）抛 EngineError(code = PROVIDER_UNCONFIGURED)；挡位不合法抛 INVALID_INPUT；
   * 会话不存在抛 NOT_FOUND。
   */
  setSessionModel(sessionId: string, choice: ModelChoice | null): Promise<void>;
  /** 这个会话单独设的模型；null = 跟随全局。会话不存在抛 NOT_FOUND。 */
  sessionModel(sessionId: string): Promise<ModelChoice | null>;

  // —— 检索与门牌（FFI 17） ——

  /** 查会话、账本、书房三个面。参数不对抛 EngineError(field = query / since / until)；会话不存在抛 NOT_FOUND。 */
  echoSearch(query: EchoQueryInput): Promise<EchoResultInfo>;
  /** 会话正文全文检索：等于 echoSearch({ query, surfaces: [Sessions], mode: All, limit, fresh: true })。limit 1..200。 */
  searchSessions(query: string, limit: number): Promise<EchoResultInfo>;
  /**
   * 打开一个门牌，取回原文和前后各 context 帧 / 行（0..20）。门牌支持 `v4log:<会话>#seq=<n>`、`v4log:<会话>#seq=<a>-<b>`
   * （最多 50 帧）、`墨:<行>`、`file:soul/<路径>:<行>`。格式不对或指向书房以外抛 EngineError(code = PTR_INVALID, field = ptr)；
   * 不存在抛 NOT_FOUND。删除的会话打不开。
   */
  echoOpen(pointer: string, context: number): Promise<EchoOpenedInfo>;

  // —— 账本 ——

  /**
   * 账本翻页：afterRow 之后（不含）的最多 limit 行，按行号升序。filter（FFI 17）按类型 / 关键字筛：
   * 这时 afterRow 仍是账本行号，limit 按符合条件的行数算，total 仍是整本账本的行数，hasMore 表示后面还有没有符合条件的行。
   */
  ledgerPage(afterRow: number, limit: number, filter?: LedgerFilter): Promise<LedgerBatch>;
  /** 写一条（G08）。返回写好的那一行。 */
  ledgerAppend(draft: LedgerDraftInput): Promise<LedgerRow>;
  /** 账本统计和未结事项（FFI 17）。 */
  ledgerStats(): Promise<LedgerStatsInfo>;

  // —— 收件箱（G10） ——

  /** includeDone = false 只列待处理（含被拦下的）；true 连已读、已回复的一起列。 */
  inbox(includeDone: boolean): Promise<InboxEntry[]>;
  /** 标成已读。 */
  inboxAck(id: string): Promise<void>;
  /** 回复一条；id 传 null 是不针对哪一条、直接给灵魂留言。text 不能空。 */
  inboxReply(id: string | null, text: string): Promise<void>;

  // —— 导出与还原（G14、FFI 17 §1.17 E） ——

  /**
   * 导出方舟包。见 ExportResult：blocked 非空时没有文件；否则界面把 path 存出去后删掉缓存。
   * label（FFI 17）：可选标签，和每个文件的 sha256 一起写进包里的 manifest.json；不超过 80 字、不能有换行，
   * 否则抛 EngineError(code = INVALID_INPUT, field = label)。空串 = 不带标签。
   */
  exportBundle(label?: string): Promise<ExportResult>;
  /**
   * 只读检查一个待还原的文件（复制进 `<cacheDir>/ARK_IMPORT_SUBDIR/` 的那份），一个字节都不写。
   * 文件不存在抛 NOT_FOUND；路径空或是目录抛 INVALID_INPUT(field = path)。
   */
  arkVerify(path: string): Promise<ArkVerifyInfo>;
  /**
   * 还原（dryRun = true 是演练：只校验、只统计，一个字节都不写）。校验没过时 problems 非空、什么都没写。
   * - 方舟 jsonl：当场并进账本，不用重启；
   * - 手机导出包：解到暂存区，restartRequired = true，界面接着调 EngineHolder.restartEngine()（新引擎打开时才换上）。
   * 整体只读时（非演练）抛只读错误。文件由界面用完自己删。
   */
  arkRestore(path: string, dryRun: boolean): Promise<ArkRestoreInfo>;

  // —— 用量与价格（FFI 17 §1.17 D） ——

  /** 按天 / 模型 / 供应商 / 会话 / 发起方汇总。日期格式不对抛 EngineError(field = since / until)。 */
  usageOverview(range: UsageRangeInput): Promise<UsageOverviewInfo>;
  /** 最近的请求明细，按时间倒序。 */
  requestEvents(query: RequestQueryInput): Promise<RequestEventInfo[]>;
  /** 内置价目加用户自定义（用户的优先）。内置目前是空表：界面要引导用户从用过的模型添加，不编造价格。 */
  pricing(): Promise<ModelPriceInfo[]>;
  /**
   * 整表替换用户自定义的价目（内置的删不掉，只能覆盖）。不合规抛 EngineError(code = INVALID_INPUT,
   * field = `prices[<下标>].<字段>`，下标从 0 开始，如 `prices[2].inputPerM`)。
   */
  setPricing(prices: ModelPriceInfo[]): Promise<void>;
  /** 今天、本月的花费（不抛）。 */
  spendSummary(): Promise<SpendSummaryInfo>;

  // —— 体检（G09） ——

  /**
   * 体检（快检 / 深检）。结果同时记进 EngineBus（lastDoctorReport() / onDoctorReport / AppStorage busDoctorAt）。
   * Pending 表示跳过，不等于通过。不抛（引擎打不开时除外）。
   */
  runDoctor(mode: DoctorModeKind): Promise<DoctorReportInfo>;
  /** 诊断：先跑一遍快检，再把指定的检查项（传空列表 = 全部不正常的项）翻成「说了什么 / 意味着什么 / 在哪 / 怎么修」。 */
  diagnose(checkIds: string[]): Promise<DiagnosisInfo[]>;
  /**
   * 回看会话，找绕圈、空转、重复、重影（只读）。sessionId 为 null 取最近更新的会话；给了就先按完整 id、再按唯一片段找，
   * 找不到抛 NOT_FOUND。kind 为 null = 全部类型。limit 夹在 1..100，结果按影响大小排。
   */
  sessionDiagnose(sessionId: string | null, kind: DiagType | null, limit: number): Promise<DiagFindingInfo[]>;
  /** 六层的健康状况，取自这个引擎最近一次 runDoctor；没体检过都是 Pending。 */
  layersStatus(): Promise<LayerStatusInfo[]>;

  // —— 自主（G11） ——

  /** 自主设置（默认关闭）。 */
  autonomySettings(): Promise<AutonomyConfig>;
  /**
   * 整份保存自主设置。安静时段的小时不在 0–23 抛 EngineError(code = INVALID_QUIET_HOURS, field = quietHours)；
   * targetSession 不存在抛 NOT_FOUND。改完界面要调 common/platform/HeartbeatTimer 的 startHeartbeatTimer() 重排定时
   * （同安卓「改完要调 WorkScheduler.schedule」）。
   */
  setAutonomy(settings: AutonomyConfig): Promise<void>;
  /** 现在会不会主动找你、为什么（不看 App 在不在前台）。 */
  autonomyStatus(): Promise<AutonomyStatusInfo>;

  // —— 心跳与平台（O-02） ——

  /** 心跳。界面只用 Manual；deadlineMs 是最多给它多少毫秒（不传不限）。去抖由引擎判。 */
  heartbeat(trigger: HeartbeatKind, deadlineMs?: number): Promise<HeartbeatResult>;
  heartbeatPolicy(): Promise<HeartbeatSchedule>;
  /** 前后台切换（EntryAbility 调；界面不用调）。 */
  setAppVisible(visible: boolean): void;
  /** 报平台事实（通知权限、后台保活、周期任务）。在启动和权限变化后调。 */
  reportPlatform(status: PlatformReport): void;

  // —— 提示音与语音播报（V-13） ——

  notifySettings(): Promise<NotifyConfig>;
  /** 整份保存；有一项不合规抛 EngineError（field 是点分字段名，如 `done.text`），一项都不改。返回规整后的值。 */
  setNotifySettings(settings: NotifyConfig): Promise<NotifyConfig>;
  notifyStatus(): Promise<NotifyKeyState>;
  /** 语音密钥进密钥柜，不回显明文；Local 抛错。 */
  setTtsKey(engine: TtsEngineKind, key: string): Promise<void>;
  clearTtsKey(engine: TtsEngineKind): Promise<void>;
  /** 设置页「测试」：不受总开关和冷却约束。拿到后由播放端放。 */
  notifyTest(kind: NoticeKind): Promise<NotifyCueView>;
  /** 默认提示音（WAV 字节，引擎现算）。 */
  notifyChimeWav(kind: NoticeKind): Promise<Uint8Array>;
  /** 用当前的在线语音引擎合成一句（WAV / MP3 / OGG / FLAC 字节）；引擎是 Local 时抛错（Local 由 App 自己念）。 */
  notifySynthesize(text: string): Promise<Uint8Array>;
  /** 回合结束该不该响（开关、时长、冷却、去重都由引擎判）；不该响返回 null。只由播放端在 onTurnEnded 里调。 */
  notifyTurnEnded(e: TurnEndedEvent): Promise<NotifyCueView | null>;
  /** 需要用户操作时该不该响；不该响返回 null。只由播放端在 onAttention 里调。 */
  notifyAttention(e: AttentionEvent): Promise<NotifyCueView | null>;

  // —— 引擎事件（G02 / G13，见 EngineBus.ets） ——

  /** 开始把引擎事件送进 EngineBus。由 EngineHolder 在装上引擎时调，界面不要调。 */
  startEvents(): void;
  /** 停止事件循环（App 退出时由 EngineHolder.shutdownEngine 调）。 */
  stopEvents(): void;
  /** 按同步方法重取一次总线状态（只读、未读、待续跑、在跑的回合）写进 AppStorage。回到前台时 EntryAbility 调。 */
  refreshEvents(): Promise<void>;

  // —— 引擎生命周期（FFI 17 §1.17 H；只由 EngineHolder 调，界面不要调） ——

  /**
   * 关掉引擎、用同一套配置再打开（方舟导回手机导出包之后要靠它换根）。调之前 EngineHolder 已经 stopEvents()，
   * 成功后由 EngineHolder 重新 startEvents()。在跑的回合一律被取消（各自的 sink 收到 Finished(Cancelled)）。
   * 真引擎的 shutdown 是同步的，会卡住 JS 线程最多 timeoutMs。
   * 打不开时抛 EngineError（引擎留在关闭状态：之后会抛错的调用一律是 code = ENGINE_CLOSED），可以再调一次重试。
   * 引擎对象本身不换（同一个 EngineApi 实例换掉里面的原生引擎），手里拿着 getEngine() 结果的地方不用重取。
   */
  reopen(timeoutMs: number): Promise<ReopenInfo>;
  /** 最近一次打开引擎（冷启动或 reopen）时的换根说明；没有是 null。 */
  lastRestoreNote(): string | null;

  // —— 远程灵魂（FFI 18，契约 §1.18；界面只经 view/remote/RemoteSoulStore 调） ——
  // 抛的错误一律是 RemoteError（演示模式是普通 EngineError）。远程模式不写手机的账本和会话（§1.18 H）。

  /**
   * 连上电脑上的 soul 并握手（§1.18 A）。url 写 ws://局域网IP:端口/api/acp/ws 或 wss://主机名/api/acp/ws；
   * pin 是 wss 时可选的证书钉（ws 时必须为 null）。已连着或正在连的先断开旧的。成功后引擎负责断线重连，
   * 状态和时间线经 onRemoteEvent 登记的监听者送到。
   */
  remoteConnect(url: string, pin: string | null, auth: RemoteAuthInput): Promise<RemoteHello>;
  /** 断开并停掉自动重连。幂等，不抛。 */
  remoteDisconnect(): void;
  /** 当前连接状态，不联网。 */
  remoteStatus(): RemoteLinkStatus;
  /** 存 ACP 专用凭证（auth.source = acp-token 用）；传 null 清掉。整体只读时抛。 */
  remoteSetToken(token: string | null): void;
  /** 忘掉引擎记下的远程地址（link.json 里的地址、pin、auth）。连着的先断开。幂等，不抛。 */
  remoteForget(): void;
  /** 电脑上的会话（session/list）；cursor 为 null 取第一页。 */
  remoteSessions(cursor: string | null): Promise<RemoteSessionBatch>;
  /** 开新会话，它成为「当前会话」。cwd 为 null 用电脑端给的默认目录，没有时抛 REMOTE_CWD_REQUIRED。 */
  remoteNewSession(cwd: string | null): Promise<RemoteSessionItem>;
  /** 载入历史，它成为「当前会话」。回放先经监听者到达，全部到齐后才返回。afterSeq 为 null 时整份重放（先 onReset）。 */
  remoteLoad(sessionId: string, afterSeq: number | null): Promise<RemoteLoadInfo>;
  /** 发一轮（只发文字），发出即返回；过程和结果走监听者，以 onRemoteTurnEnded 收尾。结果不明时绝不自动重发。 */
  remotePrompt(sessionId: string, text: string, requestId: string): Promise<void>;
  /** 停下这个会话的回合；挂着的审批、提问由引擎一并按取消答掉。 */
  remoteCancel(sessionId: string): Promise<void>;
  /** 答审批：true = 允许一次，false = 拒绝（对方没给「拒绝一次」时引擎改走停下这一轮）。false 返回值表示没送出去。不抛。 */
  remoteAnswerPermission(requestKey: string, allow: boolean): boolean;
  /** 答提问。表单模式 Accept 时带 contentJson；不合规抛 REMOTE_FORM_INVALID，什么都不发。 */
  remoteAnswerElicitation(requestKey: string, action: ElicitReply, contentJson: string | null): boolean;
  /** 这个会话最新的配置项；还不知道时为 null。不抛。 */
  remoteConfig(sessionId: string): RemoteConfigInfo | null;
  /** 设一个配置项（值只能从 choices 里选），返回设完以后的整份配置。 */
  remoteSetConfig(sessionId: string, configId: string, value: string): Promise<RemoteConfigInfo>;
  /** 登记远程事件的监听者，返回注销函数。引擎重启后照样有效。 */
  onRemoteEvent(listener: RemoteListener): () => void;

  about(): Promise<AboutInfo>;
}

// —— 构造小工具（ArkTS 不让用对象展开，复制要一项项写） ——

export function phaseOf(kind: PhaseKind, step: number, tool: string): TurnPhase {
  const p: TurnPhase = { kind: kind, step: step, tool: tool };
  return p;
}

export function endOf(kind: EndKind, detail: string): TurnEnd {
  const e: TurnEnd = { kind: kind, detail: detail };
  return e;
}

export function askReply(kind: AskReplyKind, index: number, text: string): AskReply {
  const r: AskReply = { kind: kind, index: index, text: text };
  return r;
}

export function copyTool(t: ToolRun): ToolRun {
  const c: ToolRun = {
    id: t.id,
    name: t.name,
    args: t.args,
    result: t.result,
    status: t.status,
    durationMs: t.durationMs,
    level: t.level,
    batch: t.batch
  };
  return c;
}

/** 拷一份自主设置（设置页编辑前先拷一份）。 */
export function copyAutonomyConfig(s: AutonomyConfig): AutonomyConfig {
  const c: AutonomyConfig = {
    enabled: s.enabled,
    idleThresholdMinutes: s.idleThresholdMinutes,
    warmupMinutes: s.warmupMinutes,
    maxRunsPerDay: s.maxRunsPerDay,
    targetSession: s.targetSession
  };
  const q = s.quietHours;
  if (q !== undefined) {
    const h: QuietHoursInfo = { start: q.start, end: q.end };
    c.quietHours = h;
  }
  return c;
}

/**
 * 保存自主设置前在适配层先查一遍（整数字段在绑定里是 u8 / u32，负数、小数会被悄悄截断）：
 * 分钟数、次数要是非负整数（INVALID_INPUT，field 是字段名），安静时段的小时要是 0..23 的整数（INVALID_QUIET_HOURS, quietHours）。
 */
export function validateAutonomyConfig(s: AutonomyConfig): void {
  checkInt('idleThresholdMinutes', s.idleThresholdMinutes, 0, 4294967295);
  checkInt('warmupMinutes', s.warmupMinutes, 0, 4294967295);
  checkInt('maxRunsPerDay', s.maxRunsPerDay, 0, 4294967295);
  const q = s.quietHours;
  if (q !== undefined && (!Number.isInteger(q.start) || !Number.isInteger(q.end) || q.start < 0 || q.start > 23 ||
    q.end < 0 || q.end > 23)) {
    throw new EngineError('安静时段的小时要在 0–23', 'INVALID_QUIET_HOURS', 'quietHours');
  }
}

/** 默认的自主设置（同内核 autonomy::Settings::default，默认关闭）。 */
export function defaultAutonomyConfig(): AutonomyConfig {
  const c: AutonomyConfig = { enabled: false, idleThresholdMinutes: 15, warmupMinutes: 5, maxRunsPerDay: 8 };
  return c;
}

/** 拷一份价目。 */
export function copyPrice(p: ModelPriceInfo): ModelPriceInfo {
  const c: ModelPriceInfo = {
    provider: p.provider,
    model: p.model,
    currency: p.currency,
    inputPerM: p.inputPerM,
    outputPerM: p.outputPerM,
    cachedInputPerM: p.cachedInputPerM,
    cacheWritePerM: p.cacheWritePerM,
    source: p.source
  };
  return c;
}

/**
 * 保存价目前在适配层先查一遍（同引擎的口径）：provider、model 不能空，currency 只收 CNY / USD，单价要是非负的有限数。
 * 不合规抛 EngineError(INVALID_INPUT, field = `prices[<下标>].<字段>`)。
 */
export function validatePrices(prices: ModelPriceInfo[]): void {
  for (let i = 0; i < prices.length; i++) {
    const p = prices[i];
    const at = `prices[${i}]`;
    if (p.provider.trim().length === 0) {
      throw new EngineError(`第 ${i + 1} 条价目没填供应商`, 'INVALID_INPUT', `${at}.provider`);
    }
    if (p.model.trim().length === 0) {
      throw new EngineError(`第 ${i + 1} 条价目没填模型`, 'INVALID_INPUT', `${at}.model`);
    }
    const cur = p.currency.trim().toUpperCase();
    if (cur !== 'CNY' && cur !== 'USD') {
      throw new EngineError(`第 ${i + 1} 条价目的币种只能是 CNY 或 USD`, 'INVALID_INPUT', `${at}.currency`);
    }
    if (!Number.isFinite(p.inputPerM) || p.inputPerM < 0) {
      throw new EngineError(`第 ${i + 1} 条价目的输入单价要是非负数`, 'INVALID_INPUT', `${at}.inputPerM`);
    }
    if (!Number.isFinite(p.outputPerM) || p.outputPerM < 0) {
      throw new EngineError(`第 ${i + 1} 条价目的输出单价要是非负数`, 'INVALID_INPUT', `${at}.outputPerM`);
    }
    const ci = p.cachedInputPerM;
    if (ci !== undefined && (!Number.isFinite(ci) || ci < 0)) {
      throw new EngineError(`第 ${i + 1} 条价目的缓存命中单价要是非负数`, 'INVALID_INPUT', `${at}.cachedInputPerM`);
    }
    const cw = p.cacheWritePerM;
    if (cw !== undefined && (!Number.isFinite(cw) || cw < 0)) {
      throw new EngineError(`第 ${i + 1} 条价目的缓存写入单价要是非负数`, 'INVALID_INPUT', `${at}.cacheWritePerM`);
    }
  }
}

export function copyProvider(p: ProviderItem): ProviderItem {
  const c: ProviderItem = {
    id: p.id,
    name: p.name,
    proto: p.proto,
    protocolSupported: p.protocolSupported,
    baseUrl: p.baseUrl,
    defaultModel: p.defaultModel,
    models: p.models.slice(),
    keyStatus: p.keyStatus,
    active: p.active,
    custom: p.custom
  };
  return c;
}
