// 设置与系统几页（灵魂机制、体检、方舟）共用的小格式化：时间、体检状态、自主判定码的中文。
import { StepLevel } from '../../engine/EngineApi';
import { shortTime } from '../../common/Logic';
import { Palette } from '../../common/Theme';

function pad2(n: number): string {
  return n < 10 ? `0${n}` : `${n}`;
}

/** ISO 时间 → 「MM-DD HH:mm」（本机时区）；空的给「—」，解析不了原样返回。 */
export function isoShort(iso: string | undefined): string {
  if (iso === undefined || iso.trim().length === 0) {
    return '—';
  }
  const ms = Date.parse(iso);
  if (Number.isNaN(ms)) {
    return iso;
  }
  return shortTime(ms);
}

/** ISO 时间 → 「YYYY-MM-DD HH:mm」（本机时区，带年份，导出包的创建时间用）；空的给「—」，解析不了原样返回。 */
export function isoFull(iso: string | undefined): string {
  if (iso === undefined || iso.trim().length === 0) {
    return '—';
  }
  const ms = Date.parse(iso);
  if (Number.isNaN(ms)) {
    return iso;
  }
  const d = new Date(ms);
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
}

/** 体检 / 心跳步骤状态的中文（同安卓体检页的说法）：跳过不等于通过。 */
export function levelLabel(s: StepLevel): string {
  if (s === StepLevel.Ok) {
    return '通过';
  }
  if (s === StepLevel.Warn) {
    return '注意';
  }
  if (s === StepLevel.Error) {
    return '出错';
  }
  if (s === StepLevel.Pending) {
    return '跳过（不等于通过）';
  }
  return '信息';
}

/** 状态色：用主题的语义色（电脑端 semantic_ok / warn / err / info；跳过用弱化色）。 */
export function levelColor(p: Palette, s: StepLevel): string {
  if (s === StepLevel.Ok) {
    return p.ok;
  }
  if (s === StepLevel.Warn) {
    return p.warn;
  }
  if (s === StepLevel.Error) {
    return p.err;
  }
  if (s === StepLevel.Info) {
    return p.info;
  }
  return p.textMuted;
}

/**
 * 自主判定码（AutonomyStatus.decision，契约 §1.17 F）→ 人话。不认识的码返回空串：界面照原样显示 reason。
 */
export function autonomyDecisionLabel(code: string): string {
  if (code === 'READY') {
    return '条件都满足：到点就会主动找你';
  }
  if (code === 'DISABLED') {
    return '自主没打开';
  }
  if (code === 'NO_CHANNEL') {
    return '供应商还没配好，没法主动找你';
  }
  if (code === 'NO_TARGET') {
    return '没有可以发消息的会话';
  }
  if (code === 'NO_ACTIVITY') {
    return '拿不到目标会话的活动时间，先不动';
  }
  if (code === 'USER_PRESENT') {
    return '你还在（静默时间没到），不打扰';
  }
  if (code === 'WARMUP') {
    return '刚回到 App，预热时间内不主动找';
  }
  if (code === 'BUDGET_EXHAUSTED') {
    return '今天的次数用完了';
  }
  if (code === 'QUIET_HOURS') {
    return '现在是安静时段，不主动找';
  }
  if (code === 'BACKOFF') {
    return '上次没成功，正在退避，过一会儿再试';
  }
  if (code === 'READ_ONLY') {
    return '数据只读，不会主动找你';
  }
  if (code === 'TARGET_BUSY') {
    return '目标会话正在跑回合，等它跑完';
  }
  return '';
}
