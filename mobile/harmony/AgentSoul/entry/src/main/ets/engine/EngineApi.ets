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

/** 会话（对应 SessionSummary）。 */
export interface SessionItem {
  id: string;
  title?: string;
  updatedAt: number;
  frames: number;
  archived: boolean;
  activeTurn?: string;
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
  total: number;
  name: string;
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
  Usage = 8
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
   */
  startTurn(sessionId: string, text: string, sink: TurnSink, images?: ImageBytes[]): Promise<TurnControl>;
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
  /** 手动换气。useModel = false 是纯规则版（毫秒级）；true 用当前模型填写（最长约 25 秒，失败退回规则版）。 */
  compactSession(sessionId: string, useModel: boolean): Promise<CompactResult>;

  // —— 账本 ——

  ledgerPage(afterRow: number, limit: number): Promise<LedgerBatch>;
  /** 写一条（G08）。返回写好的那一行。 */
  ledgerAppend(draft: LedgerDraftInput): Promise<LedgerRow>;

  // —— 收件箱（G10） ——

  /** includeDone = false 只列待处理（含被拦下的）；true 连已读、已回复的一起列。 */
  inbox(includeDone: boolean): Promise<InboxEntry[]>;
  /** 标成已读。 */
  inboxAck(id: string): Promise<void>;
  /** 回复一条；id 传 null 是不针对哪一条、直接给灵魂留言。text 不能空。 */
  inboxReply(id: string | null, text: string): Promise<void>;

  // —— 导出（G14） ——

  /** 导出方舟包。见 ExportResult：blocked 非空时没有文件；否则界面把 path 存出去后删掉缓存。 */
  exportBundle(): Promise<ExportResult>;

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
    level: t.level
  };
  return c;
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
