/**
 * AgentSoul v4 Unified AuraBot Native Web Studio
 * -----------------------------------------------------------------------------
 * Shared by /events (#aurabot tab) and /aurabot standalone page.
 * Aligned 1:1 with Rust Desktop AuraBot Studio (`native/agent-soul-desktop/src/aurabot_ui/`):
 * - Single Source of Truth API: /api/aurabot/rust/status & /api/aurabot/rust/api/*
 * - Explicit authoritative `configPath` & Engine Badge + Outbox + Error Count
 * - Top Quick Switches (Enabled / DryRun / Debug) + 6-Group Navigation
 * - Real save receipts & draft preservation on failure (never fakes success)
 */

import { apiGet, apiPost, escapeHtml, formatNum } from './api.js';
import { toast } from './shell.js';

const STYLE_ID = 'as-aurabot-studio-css';

const STUDIO_CSS = `
.ab-studio { display: flex; flex-direction: column; gap: 14px; }
.ab-hero {
  display: flex; flex-direction: column; gap: 12px;
  padding: 16px 18px;
  border-radius: var(--radius-lg);
  background: radial-gradient(520px 180px at 8% 0%, var(--card-spotlight), transparent 68%), var(--bg-surface-strong);
  border: 1px solid var(--border-glow);
  box-shadow: var(--shadow-glass);
}
.ab-hero-top { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
.ab-hero-badges { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
.ab-hero-switches { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
.ab-sw-pill {
  display: inline-flex; align-items: center; gap: 7px;
  padding: 5px 11px; border-radius: var(--radius-pill);
  border: 1px solid var(--border-default);
  background: var(--bg-elevated);
  font-size: 12px; color: var(--text-primary); cursor: pointer; user-select: none;
}
.ab-sw-pill input { accent-color: var(--accent-ice); cursor: pointer; }
.ab-cfg-path-bar {
  display: flex; align-items: center; justify-content: space-between; gap: 10px; flex-wrap: wrap;
  padding: 7px 11px; border-radius: var(--radius-sm);
  background: var(--bg-input); border: 1px solid var(--border-subtle);
  font-size: 11.5px; color: var(--text-secondary);
}
.ab-cfg-path-bar code { font-family: var(--font-mono); color: var(--accent-ice); word-break: break-all; }

.ab-notice {
  padding: 10px 14px; border-radius: var(--radius-sm); font-size: 12.5px;
  display: flex; align-items: center; justify-content: space-between; gap: 10px; flex-wrap: wrap;
}
.ab-notice.ok { background: var(--status-ok-bg); border: 1px solid var(--status-ok-border); color: var(--status-ok); }
.ab-notice.bad { background: var(--status-bad-bg); border: 1px solid var(--status-bad-border); color: var(--status-bad); }
.ab-notice.warn { background: var(--status-warn-bg); border: 1px solid var(--status-warn-border); color: var(--status-warn); }

.ab-shell {
  display: grid; grid-template-columns: 224px minmax(0, 1fr); gap: 16px; align-items: start;
}
.ab-sidebar {
  position: sticky; top: 64px;
  display: flex; flex-direction: column; gap: 5px;
  padding: 10px; border-radius: var(--radius-md);
  background: var(--bg-surface); border: 1px solid var(--border-subtle);
}
.ab-nav-btn {
  display: flex; align-items: center; justify-content: space-between; gap: 8px;
  width: 100%; padding: 9px 11px; border-radius: 10px;
  border: 1px solid transparent; background: transparent;
  color: var(--text-secondary); font-size: 12.5px; font-weight: 500;
  text-align: left; cursor: pointer;
  transition: background 150ms var(--ease-out), border-color 150ms var(--ease-out), color 150ms var(--ease-out);
}
.ab-nav-btn:hover { color: var(--text-primary); background: var(--bg-hover); }
.ab-nav-btn.active {
  color: var(--text-primary); background: var(--bg-active);
  border-color: var(--border-glow); font-weight: 600;
}
.ab-nav-sub { font-size: 11.5px; color: var(--text-muted); font-weight: 400; display: block; margin-top: 2px; }

.ab-content { display: flex; flex-direction: column; gap: 14px; min-width: 0; }
.ab-kpi-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(165px, 1fr)); gap: 10px; }
.ab-kpi {
  padding: 12px 14px; border-radius: var(--radius-md);
  background: var(--bg-surface); border: 1px solid var(--border-subtle);
}
.ab-kpi-v { font-family: var(--font-mono); font-size: 20px; font-weight: 650; color: var(--text-primary); margin-top: 4px; }
.ab-kpi-k { font-size: 11.5px; color: var(--text-muted); }

.ab-form-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 12px; }
.ab-chk-grid { display: flex; flex-wrap: wrap; gap: 12px; padding: 6px 0; }
.ab-chk {
  display: inline-flex; align-items: center; gap: 6px;
  font-size: 12.5px; color: var(--text-secondary); cursor: pointer;
}
.ab-chk input { accent-color: var(--accent-ice); }

.ab-log-box {
  max-height: 360px; overflow-y: auto;
  padding: 10px 12px; border-radius: var(--radius-sm);
  background: var(--bg-input); border: 1px solid var(--border-subtle);
  font-family: var(--font-mono); font-size: 11.5px; line-height: 1.55;
  display: flex; flex-direction: column; gap: 4px;
}
.ab-log-row { padding: 4px 6px; border-radius: 6px; word-break: break-word; }
.ab-log-row.error { background: var(--status-bad-bg); color: var(--status-bad); }
.ab-log-row.warn { background: var(--status-warn-bg); color: var(--status-warn); }
.ab-log-row.info { color: var(--text-secondary); }

.ab-dirty-bar {
  position: sticky; bottom: 14px; z-index: 40;
  display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap;
  padding: 12px 16px; border-radius: var(--radius-md);
  background: var(--bg-surface-strong);
  border: 1px solid var(--status-warn-border);
  box-shadow: var(--shadow-elevated);
}
.ab-nav-section-title {
  padding: 4px 10px 2px; font-size: 11.5px; font-weight: 600;
  color: var(--text-muted); letter-spacing: 0.04em; text-transform: uppercase;
}
.ab-nav-divider { height: 1px; background: var(--border-subtle); margin: 6px 4px; }
.ab-nav-collapse-btn {
  display: flex; align-items: center; justify-content: space-between; gap: 6px;
  width: 100%; padding: 8px 10px; border-radius: 9px;
  border: 1px dashed var(--border-default); background: var(--bg-elevated);
  color: var(--text-secondary); font-size: 12px; font-weight: 600; cursor: pointer;
}
.ab-nav-collapse-btn:hover { color: var(--text-primary); border-color: var(--border-glow); }
.ab-wiz-steps {
  display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 8px; margin-top: 10px;
}
.ab-wiz-step {
  padding: 9px 11px; border-radius: 10px; text-align: left; cursor: pointer;
  border: 1px solid var(--border-subtle); background: var(--bg-elevated);
  color: var(--text-secondary); font-size: 12px; font-weight: 500;
}
.ab-wiz-step.active {
  border-color: var(--border-glow); background: var(--bg-active);
  color: var(--text-primary); font-weight: 600;
}
.ab-wiz-step.done { border-color: var(--status-ok-border); color: var(--status-ok); }
.ab-guide-banner {
  padding: 13px 15px; border-radius: var(--radius-md);
  background: var(--status-warn-bg); border: 1px solid var(--status-warn-border);
  display: flex; flex-direction: column; gap: 8px;
}
.ab-welcome-card {
  padding: 16px 18px; border-radius: var(--radius-lg);
  background: radial-gradient(480px 160px at 4% 0%, var(--card-spotlight), transparent 70%), var(--bg-surface-strong);
  border: 1px solid var(--border-glow);
  display: flex; flex-direction: column; gap: 10px;
}
.ab-choice-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(210px, 1fr)); gap: 10px; }
.ab-choice-card {
  padding: 12px 14px; border-radius: 10px; text-align: left; cursor: pointer;
  border: 1px solid var(--border-subtle); background: var(--bg-elevated); color: var(--text-secondary);
}
.ab-choice-card.active {
  border-color: var(--border-glow); background: var(--bg-active); color: var(--text-primary);
}
.ab-choice-card strong { display: block; font-size: 13px; color: var(--text-primary); margin-bottom: 4px; }
.ab-choice-card span { font-size: 11.5px; line-height: 1.5; }

@media (max-width: 900px) {
  .ab-shell { grid-template-columns: 1fr; }
  .ab-sidebar { position: static; flex-direction: row; flex-wrap: wrap; }
  .ab-nav-btn { width: auto; flex: 1 1 130px; }
  .ab-nav-sub { display: none; }
  .ab-wiz-steps { grid-template-columns: repeat(2, minmax(0, 1fr)); }
}
`;

const QUICK_GROUPS = [
  { id: 'wizard', label: '新手引导', sub: '4 步极速接通 QQ' },
  { id: 'core', label: '总览仪盘', sub: '运行态势 · 快捷 QQ 身份' },
  { id: 'gateway', label: '网关与 QQ 身份', sub: 'SnowLuma · OneBot · 绑定' },
  { id: 'persona', label: '人格与群聊', sub: '人格卡 · 防刷屏 · 白名单' },
];

const ADVANCED_GROUPS = [
  { id: 'model', label: '模型与表达', sub: '对话/识图 · 语音 ASR · 生图' },
  { id: 'social', label: '社交与生活', sub: '空间日记 · 主动搭话 · B站翻唱' },
  { id: 'sim', label: '扩展与模拟', sub: '本地槽位 · 离线推演模拟器' },
  { id: 'ops', label: '观测与安全', sub: '实时日志 · 红线自检 · 快照备份' },
];

const WIZ_STEP_TITLES = [
  '1 · 网关与 QQ 就绪',
  '2 · 填写身份与 QQ 号',
  '3 · 模型与人格选择',
  '4 · 群聊策略与启航',
];

function ensureStyle() {
  if (typeof document === 'undefined' || document.getElementById(STYLE_ID)) return;
  const el = document.createElement('style');
  el.id = STYLE_ID;
  el.textContent = STUDIO_CSS;
  document.head.appendChild(el);
}

function deepClone(obj) {
  try {
    return JSON.parse(JSON.stringify(obj == null ? {} : obj));
  } catch {
    return {};
  }
}

function isPlainObject(v) {
  return Boolean(v) && typeof v === 'object' && !Array.isArray(v);
}

function isVisionModelEmpty(vm) {
  if (!isPlainObject(vm)) return true;
  return !String(vm.provider || '').trim()
    && !String(vm.model || '').trim()
    && !String(vm.baseUrl || '').trim();
}

/**
 * 计算相对基线快照的最小增量 diff（P4 防未水合整份回写清零）：
 * - 递归对比对象，仅输出用户实际改动过的脏字段/脏子对象；
 * - visionModel 前后均为空时不发出空对象，避免误覆盖后端配置；
 * - 数组与原始值按深等对比，未变更字段绝不出现在返回对象中。
 */
export function computeConfigDiff(base, next) {
  if (!isPlainObject(next)) return {};
  const prev = isPlainObject(base) ? base : {};
  const diff = {};
  for (const key of Object.keys(next)) {
    const nextVal = next[key];
    const prevVal = prev[key];
    if (key === 'visionModel' && isVisionModelEmpty(prevVal) && isVisionModelEmpty(nextVal)) {
      continue;
    }
    if (isPlainObject(nextVal) && isPlainObject(prevVal)) {
      const sub = computeConfigDiff(prevVal, nextVal);
      if (Object.keys(sub).length > 0) {
        diff[key] = sub;
      }
      continue;
    }
    if (JSON.stringify(prevVal) !== JSON.stringify(nextVal)) {
      diff[key] = deepClone(nextVal);
    }
  }
  return diff;
}

function splitList(text) {
  return String(text || '')
    .split(/[\r\n,，]+/)
    .map((s) => s.trim())
    .filter(Boolean);
}

function joinList(arr) {
  return Array.isArray(arr) ? arr.join(', ') : '';
}

function setByPath(obj, pathStr, val) {
  const parts = pathStr.split('.');
  let cur = obj;
  for (let i = 0; i < parts.length - 1; i += 1) {
    const k = parts[i];
    if (!cur[k] || typeof cur[k] !== 'object' || Array.isArray(cur[k])) {
      cur[k] = {};
    }
    cur = cur[k];
  }
  cur[parts[parts.length - 1]] = val;
}

function getByPath(obj, pathStr, fallback = '') {
  const parts = pathStr.split('.');
  let cur = obj;
  for (const k of parts) {
    if (!cur || typeof cur !== 'object') return fallback;
    cur = cur[k];
  }
  return cur === undefined || cur === null ? fallback : cur;
}

function cleanQqDigits(raw) {
  return String(raw || '').replace(/\D+/g, '');
}

function validateQqIdentity(botRaw, ownerRaw) {
  const bot = cleanQqDigits(botRaw);
  const owner = cleanQqDigits(ownerRaw);
  if (bot.length < 5 || bot.length > 11) {
    return { ok: false, error: '机器人 QQ 号应为 5 到 11 位数字（强烈建议使用小号）' };
  }
  if (owner.length < 5 || owner.length > 11) {
    return { ok: false, error: '主人 QQ 号应为 5 到 11 位数字（填写你的常用大号）' };
  }
  if (bot === owner) {
    return { ok: false, error: '机器人 QQ 号和主人 QQ 号不能是同一个账号' };
  }
  return { ok: true, bot, owner };
}

function snowlumaWebuiUrl(port) {
  const p = Number(port) || 5099;
  const safePort = p > 0 && p <= 65535 ? p : 5099;
  return `http://127.0.0.1:${safePort}`;
}

function normalizeConfigView(raw) {
  const c = (raw && raw.config && typeof raw.config === 'object') ? raw.config : (raw && typeof raw === 'object' ? raw : {});
  return {
    enabled: Boolean(c.enabled),
    dryRun: Boolean(c.dryRun),
    debug: Boolean(c.debug),
    setupDone: Boolean(c.setupDone),
    botQQ: String(c.botQQ || c.botQq || ''),
    ownerQQ: String(c.ownerQQ || c.ownerQq || ''),
    ownerName: String(c.ownerName || '主人'),
    ownerLevel: ['full', 'social', 'chat'].includes(String(c.ownerLevel || 'full').toLowerCase())
      ? String(c.ownerLevel || 'full').toLowerCase()
      : 'full',
    workspaceDir: String(c.workspaceDir || ''),
    rustDirectWs: c.rustDirectWs !== undefined
      ? Boolean(c.rustDirectWs)
      : ((c.snowluma && c.snowluma.rustDirectWs !== undefined)
        ? Boolean(c.snowluma.rustDirectWs)
        : ((c.onebot && c.onebot.rustDirectWs !== undefined) ? Boolean(c.onebot.rustDirectWs) : true)),
    gateway: String(c.gateway || 'snowluma'),
    safeMode: Boolean(c.safeMode),
    longTasks: Boolean(c.longTasks),
    merge: {
      enabled: c.merge ? c.merge.enabled !== false : true,
      waitSec: Number((c.merge && c.merge.waitSec) ?? 2.5),
      maxSec: Number((c.merge && c.merge.maxSec) ?? 8.0),
      groupWaitSec: Number((c.merge && c.merge.groupWaitSec) ?? 5.0),
      groupMaxSec: Number((c.merge && c.merge.groupMaxSec) ?? 15.0),
    },
    files: {
      enabled: c.files ? c.files.enabled !== false : true,
      maxMb: Number((c.files && (c.files.maxMb ?? c.files.maxMB)) ?? 50),
      imageByPath: c.files ? c.files.imageByPath !== false : true,
    },
    memory: {
      enabled: c.memory ? c.memory.enabled !== false : true,
      recallCount: Number((c.memory && c.memory.recallCount) ?? 6),
      dailyConsolidate: c.memory ? c.memory.dailyConsolidate !== false : true,
      consolidateTimes: Array.isArray(c.memory && c.memory.consolidateTimes) ? c.memory.consolidateTimes : ['04:00', '16:00'],
    },
    allow: {
      private: Array.isArray(c.allow && c.allow.private) ? c.allow.private : [],
      groups: Array.isArray(c.allow && c.allow.groups) ? c.allow.groups : [],
    },
    onebot: {
      httpUrl: String((c.onebot && c.onebot.httpUrl) || 'http://127.0.0.1:3002'),
      wsUrl: String((c.onebot && c.onebot.wsUrl) || 'ws://127.0.0.1:3003/'),
      accessTokenSet: Boolean(c.onebot && c.onebot.accessTokenSet),
      timeoutMs: Number((c.onebot && c.onebot.timeoutMs) || 30000),
    },
    snowluma: {
      dir: String((c.snowluma && c.snowluma.dir) || ''),
      autoStart: c.snowluma ? c.snowluma.autoStart !== false : true,
      autoAttach: c.snowluma ? c.snowluma.autoAttach !== false : true,
      webuiPort: Number((c.snowluma && c.snowluma.webuiPort) || 5099),
    },
    persona: {
      current: String((c.persona && c.persona.current) || 'default'),
    },
    group: {
      wakeWords: Array.isArray(c.group && c.group.wakeWords) ? c.group.wakeWords : [],
      interests: Array.isArray(c.group && c.group.interests) ? c.group.interests : [],
      minRelevance: Number((c.group && c.group.minRelevance) ?? 0.35),
      minRecentMessages: Number((c.group && c.group.minRecentMessages) ?? 2),
      activeWindowSec: Number((c.group && c.group.activeWindowSec) ?? 180),
      interjectChance: Number((c.group && c.group.interjectChance) ?? 0.15),
      cooldownSec: Number((c.group && c.group.cooldownSec) ?? 90),
      maxPerHour: Number((c.group && c.group.maxPerHour) ?? 6),
      quietHours: Array.isArray(c.group && c.group.quietHours) && c.group.quietHours.length >= 2 ? c.group.quietHours : [1, 8],
      engageSec: Number((c.group && c.group.engageSec) ?? 0),
      burstMax: Number((c.group && c.group.burstMax) ?? 8),
      burstWindowSec: Number((c.group && c.group.burstWindowSec) ?? 120),
      overrides: (c.group && c.group.overrides && typeof c.group.overrides === 'object' && !Array.isArray(c.group.overrides)) ? c.group.overrides : {},
    },
    titleFilter: {
      enabled: c.titleFilter ? c.titleFilter.enabled !== false : true,
      title: String((c.titleFilter && c.titleFilter.title) || '鱼'),
      allowAt: c.titleFilter ? c.titleFilter.allowAt !== false : true,
      atCooldownSec: Number((c.titleFilter && c.titleFilter.atCooldownSec) ?? 300),
      groupAtCooldownSec: Number((c.titleFilter && c.titleFilter.groupAtCooldownSec) ?? 180),
      allAllowedGroups: c.titleFilter ? c.titleFilter.allAllowedGroups !== false : true,
      groups: Array.isArray(c.titleFilter && c.titleFilter.groups) ? c.titleFilter.groups : [],
    },
    model: {
      provider: String((c.model && c.model.provider) || ''),
      model: String((c.model && c.model.model) || ''),
      baseUrl: String((c.model && c.model.baseUrl) || ''),
      reasoningEffort: String((c.model && c.model.reasoningEffort) || 'low'),
      vision: (() => {
        const rawV = String((c.model && c.model.vision) || 'auto').toLowerCase();
        if (rawV === 'off') return 'off';
        if (rawV === 'on' || rawV === 'native' || rawV === 'slot') return 'on';
        return 'auto';
      })(),
    },
    visionModel: {
      provider: String((c.visionModel && c.visionModel.provider) || ''),
      model: String((c.visionModel && c.visionModel.model) || ''),
      baseUrl: String((c.visionModel && c.visionModel.baseUrl) || ''),
    },
    compactionThreshold: Number(c.compactionThreshold ?? 0.8),
    cost: {
      offPeak: Boolean((c.cost && c.cost.offPeak !== undefined) ? c.cost.offPeak : c.deepseekOffpeakSaver),
    },
    voice: {
      enabled: c.voice ? c.voice.enabled !== false : true,
      engine: (() => {
        const rawE = String((c.voice && c.voice.engine) || 'auto').toLowerCase();
        return rawE === 'breezeblue' ? 'breeze' : rawE;
      })(),
      voice: String((c.voice && c.voice.voice) || 'zh-CN-XiaoyiNeural'),
      rate: String((c.voice && c.voice.rate) || '+0%'),
      pitch: String((c.voice && c.voice.pitch) || '+0Hz'),
      asr: c.voice ? c.voice.asr !== false : true,
      autoChance: Number((c.voice && c.voice.autoChance) ?? 0.15),
      autoMaxChars: Number((c.voice && c.voice.autoMaxChars) ?? 120),
      httpUrlTemplate: String((c.voice && c.voice.httpUrlTemplate) || ''),
      breezeMode: String((c.voice && c.voice.breezeMode) || ''),
      breezeUrl: String((c.voice && c.voice.breezeUrl) || ''),
      breezeVoiceId: String((c.voice && c.voice.breezeVoiceId) || ''),
      breezeVoiceIdEn: String((c.voice && c.voice.breezeVoiceIdEn) || ''),
      breezeVoiceIdJa: String((c.voice && c.voice.breezeVoiceIdJa) || ''),
      breezeKeyFile: String((c.voice && c.voice.breezeKeyFile) || ''),
    },
    imageGen: {
      enabled: Boolean(c.imageGen && c.imageGen.enabled),
      provider: ['openai', 'custom', 'codex'].includes(String((c.imageGen && c.imageGen.provider) || 'openai').toLowerCase())
        ? String((c.imageGen && c.imageGen.provider) || 'openai').toLowerCase()
        : 'openai',
      baseUrl: String((c.imageGen && c.imageGen.baseUrl) || ''),
      model: String((c.imageGen && c.imageGen.model) || ''),
      size: String((c.imageGen && c.imageGen.size) || '1024x1024'),
      shape: String((c.imageGen && c.imageGen.shape) || 'her'),
      stylePrompt: String((c.imageGen && c.imageGen.stylePrompt) || ''),
      img2img: c.imageGen ? c.imageGen.img2img !== false : true,
      ownerOnly: Boolean(c.imageGen && c.imageGen.ownerOnly),
      groupCooldownSec: Number((c.imageGen && c.imageGen.groupCooldownSec) ?? 300),
      fileFirstOver1mb: c.imageGen ? c.imageGen.fileFirstOver1mb !== false : true,
    },
    stickers: {
      enabled: c.stickers ? c.stickers.enabled !== false : true,
      autoAppend: c.stickers ? c.stickers.autoAppend !== false : true,
      autoChance: Number((c.stickers && c.stickers.autoChance) ?? 0.35),
      collect: c.stickers ? c.stickers.collect !== false : true,
      maxLibrary: Number((c.stickers && c.stickers.maxLibrary) ?? 300),
    },
    diary: {
      enabled: c.diary ? c.diary.enabled !== false : true,
      timesPerDay: Number((c.diary && c.diary.timesPerDay) ?? 2),
      windowStart: String((c.diary && c.diary.windowStart) || '10:00'),
      windowEnd: String((c.diary && c.diary.windowEnd) || '23:30'),
      attachImage: c.diary ? c.diary.attachImage !== false : true,
    },
    qzoneSocial: {
      enabled: (c.qzoneSocial && c.qzoneSocial.enabled !== undefined)
        ? Boolean(c.qzoneSocial.enabled)
        : (c.diary && c.diary.qzoneSocialEnabled !== undefined ? Boolean(c.diary.qzoneSocialEnabled) : true),
    },
    speakUp: {
      enabled: c.speakUp ? c.speakUp.enabled !== false : true,
      idleMinutes: Number((c.speakUp && c.speakUp.idleMinutes) ?? 40),
      maxPerDay: Number((c.speakUp && c.speakUp.maxPerDay) ?? 4),
      awakeFrom: Number((c.speakUp && c.speakUp.awakeFrom) ?? 8),
      awakeTo: Number((c.speakUp && c.speakUp.awakeTo) ?? 23),
    },
    mood: {
      enabled: c.mood ? c.mood.enabled !== false : true,
      halfLifeHours: Number((c.mood && c.mood.halfLifeHours) ?? 3.0),
    },
    outboundPolicy: {
      tier: (() => {
        const t = String((c.outboundPolicy && c.outboundPolicy.tier) || 'pass').toLowerCase();
        return (t === 'gate' || t === 'broker' || t === 'pass') ? t : 'pass';
      })(),
      activePolicy: String((c.outboundPolicy && c.outboundPolicy.activePolicy) || 'auto'),
    },
    bili: {
      enabled: Boolean(c.bili && c.bili.enabled),
      autoBrowse: c.bili ? c.bili.autoBrowse !== false : true,
      sessdataSet: Boolean(c.bili && c.bili.sessdataSet),
      intervalHours: Number((c.bili && c.bili.intervalHours) ?? 4),
      maxRunsPerDay: Number((c.bili && c.bili.maxRunsPerDay) ?? 3),
      shareToOwner: c.bili ? c.bili.shareToOwner !== false : true,
    },
    douyin: {
      enabled: Boolean(c.douyin && c.douyin.enabled),
      autoBrowse: c.douyin ? c.douyin.autoBrowse !== false : true,
      intervalHours: Number((c.douyin && c.douyin.intervalHours) ?? 4),
      maxRunsPerDay: Number((c.douyin && c.douyin.maxRunsPerDay) ?? 3),
    },
    song: {
      enabled: Boolean(c.song && c.song.enabled),
      ownerOnly: c.song ? c.song.ownerOnly !== false : true,
      maxVoiceSec: Number((c.song && c.song.maxVoiceSec) ?? 120),
    },
    local: {
      tts: Boolean(c.local && c.local.tts),
      image: Boolean(c.local && c.local.image),
      song: Boolean(c.local && c.local.song),
      asr: Boolean(c.local && c.local.asr),
      video: Boolean(c.local && c.local.video),
    },
    security: {
      dangerConfirm: c.security ? c.security.dangerConfirm !== false : true,
      ssrfMode: String((c.security && c.security.ssrfMode) || 'strict'),
      panelRemoteAccess: Boolean(c.security && c.security.panelRemoteAccess),
    },
  };
}

export function mountAurabotStudio(container, { onNavigateQqConnect = null } = {}) {
  ensureStyle();

  const state = {
    group: 'core',
    wizardStep: 0,
    wizardModelCustom: false,
    wizardGroupPreset: 0,
    wizardTestGroup: '',
    welcomeDismissed: false,
    advancedExpanded: false,
    probing: false,
    connecting: false,
    qqProbe: null,
    connectResult: null,
    loading: true,
    configHydrated: false,
    lastLoadedConfig: null,
    saving: false,
    dirty: false,
    status: null,
    configPath: '',
    baseConfig: normalizeConfigView({}),
    draft: normalizeConfigView({}),
    personas: [],
    selectedPersonaId: '',
    selectedPersona: '',
    personaTags: [],
    personaContent: '',
    ttsTesting: false,
    ttsTestText: '你好，我是 AuraBot 语音试听测试。',
    ttsTestResult: null,
    stickersState: { status: 'Unloaded', count: 0, dir: '', items: [], error: '' },
    modulesState: { status: 'Unloaded', items: [], error: '' },
    moodState: { status: 'Unloaded', data: null, error: '' },
    diaryState: { status: 'Unloaded', data: null, error: '' },
    reloadingConfig: false,
    reloadingModuleId: '',
    testSendInput: {
      targetType: 'private',
      targetId: '',
      text: '你好，这是 AuraBot 联调测试消息。',
      imageBase64: '',
      allowGroupImage: false,
    },
    testSending: false,
    testSendResult: null,
    groupOverridesText: '{}',
    groupOverridesError: '',
    usage: null,
    logs: [],
    logFilter: 'all',
    simResult: null,
    simInput: {
      scene: 'group',
      groupId: '',
      userId: '10001',
      senderTitle: '鱼',
      mentioned: false,
      text: '今天吃什么白米饭呀',
    },
    notice: null,
    backupResult: null,
  };

  function isGatewayConnected() {
    const st = state.status || {};
    const p = state.qqProbe || {};
    return Boolean(st.online || p.status === 'ready');
  }

  function isHookPending() {
    const p = state.qqProbe || {};
    const st = state.status || {};
    const sl = (st.snowluma && typeof st.snowluma === 'object') ? st.snowluma : {};
    const hint = String(p.hint || '').toLowerCase();
    return !isGatewayConnected() && (
      p.substatus === 'snowluma_hook_pending'
      || (p.snowluma && p.snowluma.webUi && p.snowluma.webUi.reachable)
      || (sl.running && !sl.attached)
      || hint.includes('5099')
      || hint.includes('hook')
    );
  }

  function isInstalledNotRunning() {
    const p = state.qqProbe || {};
    const slStatus = String(p.snowlumaStatus || '');
    const slInstall = (p.snowlumaInstall && typeof p.snowlumaInstall === 'object') ? p.snowlumaInstall : null;
    return !isGatewayConnected() && !isHookPending() && (
      slStatus === 'installed_not_running'
      || p.nextAction === 'start_snowluma'
      || (slInstall && (slInstall.installed || slInstall.hasDir) && !slInstall.running)
    );
  }

  function needsOnboarding() {
    const d = state.draft;
    const missingId = !cleanQqDigits(d.botQQ) || !cleanQqDigits(d.ownerQQ);
    return missingId && !isGatewayConnected();
  }

  function openWizard(step = 0) {
    state.group = 'wizard';
    state.wizardStep = Math.max(0, Math.min(3, Number(step) || 0));
    const m = state.draft.model || {};
    state.wizardModelCustom = Boolean((m.provider || '').trim() || (m.model || '').trim() || (m.baseUrl || '').trim());
    const gp = state.draft.group || {};
    if (Number(gp.interjectChance) <= 0.001 && Number(gp.engageSec) === 0) state.wizardGroupPreset = 0;
    else if (Number(gp.interjectChance) <= 0.2) state.wizardGroupPreset = 1;
    else state.wizardGroupPreset = 2;
    render();
  }

  function applyGroupPreset(preset) {
    const p = Math.max(0, Math.min(2, Number(preset) || 0));
    state.wizardGroupPreset = p;
    if (p === 0) {
      state.draft.group.interjectChance = 0;
      state.draft.group.engageSec = 0;
      state.draft.group.cooldownSec = 120;
      state.draft.group.maxPerHour = 6;
    } else if (p === 1) {
      state.draft.group.interjectChance = 0.15;
      state.draft.group.engageSec = 0;
      state.draft.group.cooldownSec = 90;
      state.draft.group.maxPerHour = 6;
    } else {
      state.draft.group.interjectChance = 0.35;
      state.draft.group.engageSec = 45;
      state.draft.group.cooldownSec = 60;
      state.draft.group.maxPerHour = 12;
    }
    state.dirty = true;
    render();
  }

  function setNotice(text, level = 'ok') {
    state.notice = { text, level };
    render();
  }

  function clearNotice() {
    state.notice = null;
    render();
  }

  async function runProbe(silent = false) {
    state.probing = true;
    if (!silent) render();
    try {
      const res = await apiGet('/api/aurabot/qq-probe', { timeoutMs: 10000 });
      if (res && typeof res === 'object') {
        state.qqProbe = res;
        if (!silent) {
          toast(res.status === 'ready' ? 'QQ / OneBot 网关已就绪' : (res.hint || '探诊完成'), res.status === 'ready' ? 'ok' : 'warn');
        }
      }
    } catch (err) {
      if (!silent) toast('探诊异常：' + (err.message || err), 'bad');
    } finally {
      state.probing = false;
      render();
    }
  }

  async function loadAll(silent = false) {
    state.loading = true;
    if (!silent) render();
    const [st, cfgRes, perRes, usageRes, logsRes, probeRes] = await Promise.all([
      apiGet('/api/aurabot/rust/status', { timeoutMs: 6000 }),
      apiGet('/api/aurabot/rust/api/config', { timeoutMs: 6000 }),
      apiGet('/api/aurabot/rust/api/personas', { timeoutMs: 6000 }),
      apiGet('/api/aurabot/rust/api/usage', { timeoutMs: 6000 }),
      apiGet('/api/aurabot/rust/api/logs?limit=160', { timeoutMs: 6000 }),
      apiGet('/api/aurabot/qq-probe', { timeoutMs: 6000 }).catch(() => null),
    ]);

    state.status = st && st.ok !== false ? st : { ok: false, error: (st && st.error) || 'Rust AuraBot 控制面暂未就绪' };
    if (probeRes && typeof probeRes === 'object' && probeRes.status) {
      state.qqProbe = probeRes;
    }
    if (cfgRes && cfgRes.ok !== false && cfgRes.available !== false) {
      state.configPath = String(cfgRes.configPath || (st && st.configPath) || '');
      const norm = normalizeConfigView(cfgRes);
      state.baseConfig = deepClone(norm);
      state.lastLoadedConfig = deepClone(norm);
      if (!state.dirty || !state.configHydrated) {
        state.draft = deepClone(norm);
        state.groupOverridesText = JSON.stringify(norm.group.overrides || {}, null, 2);
      }
      state.configHydrated = true;
    } else if (st && st.configPath) {
      state.configPath = String(st.configPath);
    }

    if (perRes && perRes.ok !== false) {
      const list = Array.isArray(perRes.personas) ? perRes.personas : (Array.isArray(perRes.items) ? perRes.items : []);
      state.personas = list;
      if (!state.selectedPersonaId && list.length) {
        const curId = state.draft && state.draft.persona && state.draft.persona.current;
        const first = (curId && list.find((p) => String(p.id || '') === curId))
          || (curId && list.find((p) => String(p.name || '') === curId))
          || list[0];
        state.selectedPersonaId = String(first.id || first.name || 'default');
        state.selectedPersona = String(first.name || first.id || 'default');
        state.personaTags = Array.isArray(first.tags) ? first.tags.slice() : [];
        state.personaContent = String(first.body ?? first.content ?? first.prompt ?? first.text ?? '');
      }
    }
    if (usageRes && usageRes.ok !== false) {
      state.usage = usageRes;
    }
    if (logsRes && logsRes.ok !== false) {
      const items = Array.isArray(logsRes.entries)
        ? logsRes.entries
        : (Array.isArray(logsRes.runtimeLogs)
          ? logsRes.runtimeLogs
          : (Array.isArray(logsRes.logs) ? logsRes.logs : (Array.isArray(logsRes.items) ? logsRes.items : [])));
      state.logs = items;
    }

    state.loading = false;
    render();
  }

  function buildConfigPayload(source) {
    const p = deepClone(source || {});
    if (Object.prototype.hasOwnProperty.call(p, 'botQQ') || Object.prototype.hasOwnProperty.call(p, 'botQq')) {
      const bot = cleanQqDigits(p.botQq ?? p.botQQ);
      delete p.botQQ;
      p.botQq = bot;
    }
    if (Object.prototype.hasOwnProperty.call(p, 'ownerQQ') || Object.prototype.hasOwnProperty.call(p, 'ownerQq')) {
      const owner = cleanQqDigits(p.ownerQq ?? p.ownerQQ);
      delete p.ownerQQ;
      p.ownerQq = owner;
    }
    if (p.botQq && p.ownerQq) {
      p.setupDone = true;
    }
    return p;
  }

  async function saveDraftConfig(overridePatch = null, successPrefix = '配置已落盘生效') {
    if (state.saving) return false;
    // P4 第一道闸：首次成功加载配置并完成水合前，严禁触发任何保存写回！
    if (!state.configHydrated) {
      const msg = '配置尚未完成首次加载与水合，已拦截保存以防覆盖磁盘配置，请稍候或点击「刷新状态」后重试';
      setNotice(msg, 'warn');
      toast('配置尚未加载完成，暂不可保存', 'warn', 3200);
      return false;
    }
    const rawPatch = overridePatch
      ? overridePatch
      : computeConfigDiff(state.lastLoadedConfig || state.baseConfig, state.draft);
    const payload = buildConfigPayload(rawPatch);
    if (!overridePatch && Object.keys(payload).length === 0) {
      state.dirty = false;
      setNotice('未检测到实际配置变化，无需写入磁盘', 'ok');
      render();
      return true;
    }

    state.saving = true;
    render();
    try {
      const res = await apiPost('/api/aurabot/rust/api/config', payload, { timeoutMs: 10000 });
      if (!res || res.ok === false || res.available === false) {
        const errMsg = (res && (res.error || res.message || res.reason)) || '保存到 /api/aurabot/rust/api/config 失败';
        setNotice(`保存失败（草稿已完整保留，未丢弃）：${errMsg}`, 'bad');
        toast(`保存失败：${errMsg}`, 'bad', 3800);
        return false;
      }
      if (res.configPath) state.configPath = String(res.configPath);
      if (res.config && typeof res.config === 'object') {
        const norm = normalizeConfigView(res);
        state.baseConfig = deepClone(norm);
        state.lastLoadedConfig = deepClone(norm);
        state.draft = deepClone(norm);
      } else if (!overridePatch) {
        state.baseConfig = deepClone(state.draft);
        state.lastLoadedConfig = deepClone(state.draft);
      }
      if (!overridePatch) state.dirty = false;
      const warnings = Array.isArray(res.warnings) ? res.warnings.filter(Boolean) : [];
      const pathTip = state.configPath ? ` · 权威路径：${state.configPath}` : '';
      if (warnings.length > 0) {
        setNotice(`⚠ ${successPrefix}${pathTip}；服务端提示：${warnings.join('；')}`, 'warn');
        toast(`${successPrefix}（含 ${warnings.length} 条服务端保护提示）`, 'warn', 4200);
      } else {
        setNotice(`✓ ${successPrefix}${pathTip}`, 'ok');
        toast(successPrefix, 'ok', 2600);
      }
      loadAll(true);
      return true;
    } catch (err) {
      const msg = err.message || String(err);
      setNotice(`保存请求异常（草稿已保留）：${msg}`, 'bad');
      toast(`保存异常：${msg}`, 'bad', 3800);
      return false;
    } finally {
      state.saving = false;
      render();
    }
  }

  async function saveIdentityOnly() {
    if (!state.configHydrated) {
      setNotice('配置尚未完成首次加载，请等待刷新后再保存 QQ 身份', 'warn');
      toast('配置尚未加载完成', 'warn');
      return false;
    }
    const v = validateQqIdentity(state.draft.botQQ, state.draft.ownerQQ);
    if (!v.ok) {
      setNotice(v.error, 'bad');
      toast(v.error, 'bad', 3400);
      return false;
    }
    state.draft.botQQ = v.bot;
    state.draft.ownerQQ = v.owner;
    if (!String(state.draft.ownerName || '').trim()) {
      state.draft.ownerName = '主人';
    }
    state.draft.setupDone = true;
    const ok = await saveDraftConfig({
      botQq: v.bot,
      ownerQq: v.owner,
      ownerName: state.draft.ownerName.trim(),
      ownerLevel: state.draft.ownerLevel || 'full',
      setupDone: true,
    }, 'QQ 身份已保存并落盘');
    if (ok) state.dirty = false;
    return ok;
  }

  async function autofillBotQqFromConnected() {
    const probeLogin = state.qqProbe && state.qqProbe.login;
    let detected = cleanQqDigits(
      (probeLogin && (probeLogin.uin || probeLogin.userId || probeLogin.user_id))
      || (state.status && (state.status.botQq || state.status.botQQ))
      || '',
    );
    if (!detected) {
      await runProbe(true);
      const p2 = state.qqProbe && state.qqProbe.login;
      detected = cleanQqDigits((p2 && (p2.uin || p2.userId || p2.user_id)) || '');
    }
    if (!detected) {
      const rustSt = await apiGet('/api/aurabot/rust/status', { timeoutMs: 4000 }).catch(() => null);
      detected = cleanQqDigits((rustSt && (rustSt.botQq || rustSt.botQQ || (rustSt.onebot && rustSt.onebot.login && rustSt.onebot.login.uin))) || '');
    }
    if (detected.length >= 5 && detected.length <= 11) {
      state.draft.botQQ = detected;
      state.dirty = true;
      setNotice(`✓ 已从当前已连接 QQ 自动读取机器人账号：${detected}，请点击「保存 QQ 身份」落盘`, 'ok');
      toast(`已读取机器人 QQ：${detected}`, 'ok');
      render();
    } else {
      setNotice('当前未检测到已登录的 QQ 账号，请先完成步骤 1 并确认机器人 QQ 已上线', 'warn');
      toast('未检测到在线 QQ 登录态', 'warn');
    }
  }

  async function restartSnowluma() {
    setNotice('正在重启 SnowLuma 网关，请稍候…', 'warn');
    await apiPost('/api/aurabot/rust/api/snowluma/stop', {}, { timeoutMs: 12000 }).catch(() => null);
    await new Promise((r) => setTimeout(r, 900));
    await triggerSnowlumaAction('start');
    setTimeout(() => runProbe(true), 1800);
  }

  async function finishWizardAndConnect() {
    const v = validateQqIdentity(state.draft.botQQ, state.draft.ownerQQ);
    if (!v.ok) {
      state.wizardStep = 1;
      setNotice(`请先补全 QQ 身份：${v.error}`, 'bad');
      toast(v.error, 'bad', 3400);
      render();
      return;
    }
    state.draft.botQQ = v.bot;
    state.draft.ownerQQ = v.owner;
    if (!String(state.draft.ownerName || '').trim()) state.draft.ownerName = '主人';
    state.draft.enabled = true;
    state.draft.setupDone = true;
    const saved = await saveDraftConfig(null, '新手引导配置已保存');
    if (!saved) return;

    state.connecting = true;
    render();
    try {
      const res = await apiPost('/api/aurabot/qq-connect', { autoStartSnowluma: true }, { timeoutMs: 25000 });
      state.connectResult = res;
      if (res && res.probe) state.qqProbe = res.probe;
      if (res && res.ok && res.connected) {
        setNotice('✓ 新手引导完成！QQ / OneBot 通道已一键打通并实时生效', 'ok');
        toast('QQ 通道已连通！', 'ok', 3200);
        state.group = 'core';
        await loadAll(true);
      } else {
        const msg = (res && (res.hint || res.why || res.error)) || '配置已保存，但 QQ 网关尚未就绪，请按上方提示检查 QQ 登录与注入状态';
        setNotice(msg, 'warn');
        toast(msg, 'warn', 4200);
      }
    } catch (err) {
      setNotice(`配置已保存，但触发一键打通异常：${err.message || err}`, 'warn');
    } finally {
      state.connecting = false;
      render();
    }
  }

  async function saveQuickToggle(key, nextVal) {
    if (!state.configHydrated) {
      toast('配置尚未完成加载，暂不可切换开关', 'warn');
      render();
      return;
    }
    const prev = { enabled: state.draft.enabled, dryRun: state.draft.dryRun, debug: state.draft.debug };
    state.draft[key] = nextVal;
    const patch = { [key]: nextVal };
    if (key === 'dryRun' && nextVal) {
      state.draft.debug = false;
      patch.debug = false;
    } else if (key === 'debug' && nextVal) {
      state.draft.dryRun = false;
      patch.dryRun = false;
    }
    const ok = await saveDraftConfig(patch, `已更新开关 ${key} = ${nextVal ? '开' : '关'}`);
    if (!ok) {
      state.draft.enabled = prev.enabled;
      state.draft.dryRun = prev.dryRun;
      state.draft.debug = prev.debug;
      render();
    }
  }

  async function saveGroupPolicy() {
    if (!state.configHydrated) {
      toast('配置尚未完成加载，暂不可保存群聊策略', 'warn');
      return;
    }
    const res = await apiPost('/api/aurabot/rust/api/groups/policy', { policy: state.draft.group }, { timeoutMs: 10000 });
    if (!res || res.ok === false) {
      const errMsg = (res && res.error) || '群聊策略保存失败';
      setNotice(`群聊策略保存失败（草稿已保留）：${errMsg}`, 'bad');
      toast(errMsg, 'bad');
      return;
    }
    if (res.configPath) state.configPath = String(res.configPath);
    state.baseConfig.group = deepClone(state.draft.group);
    if (state.lastLoadedConfig) state.lastLoadedConfig.group = deepClone(state.draft.group);
    setNotice(`✓ 群聊防刷屏与追聊策略已落盘${state.configPath ? ` · ${state.configPath}` : ''}`, 'ok');
    toast('群聊策略已保存', 'ok');
  }

  async function saveTitleFilter() {
    if (!state.configHydrated) {
      toast('配置尚未完成加载，暂不可保存头衔规则', 'warn');
      return;
    }
    const res = await apiPost('/api/aurabot/rust/api/title-filter', state.draft.titleFilter, { timeoutMs: 10000 });
    if (!res || res.ok === false) {
      const errMsg = (res && res.error) || '头衔过滤规则保存失败';
      setNotice(`头衔过滤保存失败（草稿已保留）：${errMsg}`, 'bad');
      toast(errMsg, 'bad');
      return;
    }
    if (res.configPath) state.configPath = String(res.configPath);
    state.baseConfig.titleFilter = deepClone(state.draft.titleFilter);
    if (state.lastLoadedConfig) state.lastLoadedConfig.titleFilter = deepClone(state.draft.titleFilter);
    setNotice(`✓ 鱼头衔双冷却防护规则已落盘${state.configPath ? ` · ${state.configPath}` : ''}`, 'ok');
    toast('头衔防护规则已保存', 'ok');
  }

  function derivePersonaId(name, selectedId) {
    // P3 防同名串卡：优先精确匹配当前选中的 id（只要用户未改名，绝不串写同名卡）
    if (selectedId) {
      const exactSelected = state.personas.find((p) => String(p.id || '') === selectedId);
      if (exactSelected && String(exactSelected.name || exactSelected.id || '') === name) {
        return String(exactSelected.id);
      }
    }
    const asciiSlug = String(name || '')
      .trim()
      .toLowerCase()
      .replace(/[^a-z0-9_-]+/g, '-')
      .replace(/^-+|-+$/g, '')
      .slice(0, 40);
    if (asciiSlug) return asciiSlug;
    // 纯中文名生成与 Rust 端一致的稳定 ASCII slug（fnv1a）
    let hash = 2166136261 >>> 0;
    const bytes = new TextEncoder().encode(String(name || '').trim());
    for (const b of bytes) {
      hash ^= b;
      hash = Math.imul(hash, 16777619) >>> 0;
    }
    return `persona-${hash.toString(16).padStart(8, '0')}`;
  }

  async function savePersona() {
    const name = String(state.selectedPersona || '').trim();
    if (!name) {
      toast('请先输入或选择人格名称', 'warn');
      return;
    }
    const id = derivePersonaId(name, state.selectedPersonaId);
    const matched = state.personas.find((p) => String(p.id || '') === id);
    const tags = Array.isArray(state.personaTags) && state.personaTags.length
      ? state.personaTags.slice()
      : (matched && Array.isArray(matched.tags) ? matched.tags.slice() : []);
    const res = await apiPost('/api/aurabot/rust/api/personas', {
      id,
      name,
      tags,
      body: state.personaContent,
      activate: true,
    }, { timeoutMs: 10000 });
    if (!res || res.ok === false) {
      const errMsg = (res && res.error) || '保存人格卡失败';
      setNotice(`人格卡保存失败：${errMsg}`, 'bad');
      toast(errMsg, 'bad');
      return;
    }
    const savedId = String((res.persona && res.persona.id) || id);
    state.selectedPersonaId = savedId;
    state.draft.persona.current = savedId;
    if (state.lastLoadedConfig && state.lastLoadedConfig.persona) {
      state.lastLoadedConfig.persona.current = savedId;
    }
    setNotice(`✓ 人格卡「${name}」(${savedId}) 已保存并激活`, 'ok');
    toast(`人格卡「${name}」已保存`, 'ok');
    await loadAll(true);
  }

  async function testVoiceTts() {
    if (state.ttsTesting) return;
    state.ttsTesting = true;
    state.ttsTestResult = null;
    render();
    try {
      const v = state.draft.voice || {};
      const res = await apiPost('/api/aurabot/rust/api/tts/test', {
        text: String(state.ttsTestText || '你好，我是 AuraBot 语音试听测试。').trim() || '你好，我是 AuraBot 语音试听测试。',
        engine: v.engine || 'auto',
        voice: v.voice || '',
        rate: v.rate || '+0%',
        pitch: v.pitch || '+0Hz',
        breezeMode: v.breezeMode || '',
        breezeUrl: v.breezeUrl || '',
        breezeVoiceId: v.breezeVoiceId || '',
        breezeVoiceIdEn: v.breezeVoiceIdEn || '',
        breezeVoiceIdJa: v.breezeVoiceIdJa || '',
        httpUrlTemplate: v.httpUrlTemplate || '',
        breezeKeyFile: v.breezeKeyFile || '',
      }, { timeoutMs: 20000 });
      state.ttsTestResult = res;
      if (!res || res.ok === false) {
        const msg = (res && (res.error || res.message)) || 'TTS 试听测试失败';
        setNotice(`语音试听失败：${msg}`, 'bad');
        toast(msg, 'bad', 3600);
      } else {
        const msg = res.message || `TTS 试听成功（引擎：${res.engine || v.engine || 'auto'}）`;
        setNotice(`✓ ${msg}`, 'ok');
        toast('语音试听测试通过', 'ok');
      }
    } catch (err) {
      const msg = err.message || String(err);
      state.ttsTestResult = { ok: false, error: msg };
      setNotice(`语音试听请求异常：${msg}`, 'bad');
      toast(msg, 'bad');
    } finally {
      state.ttsTesting = false;
      render();
    }
  }

  async function loadStickers() {
    state.stickersState = { ...state.stickersState, status: 'Unloaded', error: '' };
    render();
    try {
      const res = await apiGet('/api/aurabot/rust/api/stickers', { timeoutMs: 8000 });
      if (!res || res.ok === false) {
        state.stickersState = { status: 'Disconnected', count: 0, dir: '', items: [], error: (res && res.error) || '表情包接口不可用' };
      } else {
        const items = Array.isArray(res.items) ? res.items : [];
        const cnt = Number(res.count ?? items.length) || 0;
        state.stickersState = {
          status: cnt === 0 ? 'TrueZero' : 'Ready',
          count: cnt,
          dir: String(res.dir || ''),
          items,
          error: '',
        };
      }
    } catch (err) {
      state.stickersState = { status: 'Disconnected', count: 0, dir: '', items: [], error: err.message || String(err) };
    }
    render();
  }

  async function loadModules() {
    state.modulesState = { ...state.modulesState, status: 'Unloaded', error: '' };
    render();
    try {
      const res = await apiGet('/api/aurabot/rust/api/modules', { timeoutMs: 8000 });
      if (!res || res.ok === false) {
        state.modulesState = { status: 'Disconnected', items: [], error: (res && res.error) || '模块接口不可用' };
      } else {
        const items = Array.isArray(res.modules) ? res.modules : [];
        state.modulesState = { status: items.length === 0 ? 'Empty' : 'Ready', items, error: '' };
      }
    } catch (err) {
      state.modulesState = { status: 'Disconnected', items: [], error: err.message || String(err) };
    }
    render();
  }

  async function reloadModules(moduleId = '') {
    state.reloadingModuleId = moduleId || '*';
    render();
    try {
      const payload = moduleId ? { id: moduleId } : {};
      const res = await apiPost('/api/aurabot/rust/api/modules/reload', payload, { timeoutMs: 12000 });
      if (!res || res.ok === false) {
        toast((res && res.error) || '模块重载失败', 'bad');
      } else {
        const items = Array.isArray(res.modules) ? res.modules : state.modulesState.items;
        state.modulesState = { status: items.length === 0 ? 'Empty' : 'Ready', items, error: '' };
        toast(moduleId ? `模块 ${moduleId} 已重载` : '全部原生模块已重载', 'ok');
      }
    } catch (err) {
      toast('模块重载异常：' + (err.message || String(err)), 'bad');
    } finally {
      state.reloadingModuleId = '';
      render();
    }
  }

  async function loadMood() {
    try {
      const res = await apiGet('/api/aurabot/rust/api/mood', { timeoutMs: 8000 });
      if (!res || res.ok === false) {
        state.moodState = { status: 'Disconnected', data: null, error: (res && res.error) || '心情 SSOT 接口不可用' };
      } else {
        state.moodState = { status: res.mood ? 'Ready' : 'Empty', data: res.mood || null, error: '' };
      }
    } catch (err) {
      state.moodState = { status: 'Disconnected', data: null, error: err.message || String(err) };
    }
    render();
  }

  async function loadDiary() {
    try {
      const res = await apiGet('/api/aurabot/rust/api/diary', { timeoutMs: 8000 });
      if (!res || res.ok === false) {
        state.diaryState = { status: 'Disconnected', data: null, error: (res && res.error) || '日记接口不可用' };
      } else {
        state.diaryState = { status: res.state ? 'Ready' : 'Empty', data: res, error: '' };
      }
    } catch (err) {
      state.diaryState = { status: 'Disconnected', data: null, error: err.message || String(err) };
    }
    render();
  }

  async function reloadConfigFromDisk() {
    if (state.reloadingConfig) return;
    state.reloadingConfig = true;
    render();
    try {
      const res = await apiPost('/api/aurabot/rust/api/reload', {}, { timeoutMs: 10000 });
      if (!res || res.ok === false) {
        setNotice(`强制重载失败：${(res && res.error) || '未知错误'}`, 'bad');
        toast('强制重载失败', 'bad');
      } else {
        if (res.config && typeof res.config === 'object') {
          const norm = normalizeConfigView(res);
          state.baseConfig = deepClone(norm);
          state.lastLoadedConfig = deepClone(norm);
          state.draft = deepClone(norm);
          state.groupOverridesText = JSON.stringify(norm.group.overrides || {}, null, 2);
          state.configHydrated = true;
          state.dirty = false;
        }
        setNotice('✓ 已从磁盘强制重载 AuraBot 配置到内存 (POST /reload)', 'ok');
        toast('配置已重载', 'ok');
      }
    } catch (err) {
      setNotice(`强制重载异常：${err.message || String(err)}`, 'bad');
    } finally {
      state.reloadingConfig = false;
      render();
    }
  }

  async function runTestSend() {
    if (state.testSending) return;
    const inp = state.testSendInput;
    const tid = cleanQqDigits(inp.targetId);
    if (!tid) {
      toast('请先填写测试发送目标 QQ 号或群号', 'warn');
      return;
    }
    state.testSending = true;
    state.testSendResult = null;
    render();
    try {
      const isGroup = inp.targetType === 'group';
      const body = {
        targetType: isGroup ? 'group' : 'private',
        targetId: tid,
        ...(isGroup ? { groupId: tid } : { userId: tid }),
        ...(String(inp.text || '').trim() ? { text: String(inp.text).trim() } : {}),
        ...(String(inp.imageBase64 || '').trim() ? { imageBase64: String(inp.imageBase64).trim() } : {}),
        allowGroupImage: Boolean(inp.allowGroupImage),
      };
      const res = await apiPost('/api/aurabot/rust/api/test-send', body, { timeoutMs: 15000 });
      state.testSendResult = res;
      if (!res || res.ok === false) {
        setNotice(`测试发送失败：${(res && (res.error || res.message)) || '未知错误'}`, 'bad');
        toast('测试发送失败', 'bad');
      } else {
        setNotice('✓ 测试发送已提交 (POST /api/aurabot/rust/api/test-send)', 'ok');
        toast('测试发送成功', 'ok');
      }
    } catch (err) {
      state.testSendResult = { ok: false, error: err.message || String(err) };
      toast('测试发送异常', 'bad');
    } finally {
      state.testSending = false;
      render();
    }
  }

  async function runSimulate() {
    const res = await apiPost('/api/aurabot/rust/api/simulate', {
      scene: state.simInput.scene,
      groupId: state.simInput.groupId || 'demo-group',
      userId: state.simInput.userId || '10001',
      senderTitle: state.simInput.senderTitle,
      mentioned: Boolean(state.simInput.mentioned),
      text: state.simInput.text,
    }, { timeoutMs: 10000 });
    state.simResult = res;
    if (!res || res.ok === false) {
      toast((res && res.error) || '模拟推演失败', 'bad');
    } else {
      toast('离线沙盒推演完成（零真 QQ 发送）', 'ok');
    }
    render();
  }

  async function clearLogs() {
    const res = await apiPost('/api/aurabot/rust/api/logs/clear', {}, { timeoutMs: 8000 });
    if (!res || res.ok === false) {
      toast((res && res.error) || '清空日志失败', 'bad');
      return;
    }
    state.logs = [];
    toast('运行日志已清空', 'ok');
    await loadAll(true);
  }

  async function triggerSnowlumaAction(actionOrStart) {
    const action = actionOrStart === true ? 'start' : (actionOrStart === false ? 'stop' : String(actionOrStart || 'start'));
    const actionPath = `/api/aurabot/rust/api/snowluma/${action}`;
    const labelMap = {
      start: ['正在启动 SnowLuma 网关…', '启动 SnowLuma 失败', 'SnowLuma 网关已触发启动'],
      stop: ['正在停止 SnowLuma 网关…', '停止 SnowLuma 失败', 'SnowLuma 网关已停止'],
      attach: ['正在附着本机 SnowLuma / QQ 进程…', '附着 SnowLuma 失败', '已触发 SnowLuma 附着检测'],
    };
    const [pendingMsg, failFallback, okFallback] = labelMap[action] || labelMap.start;
    setNotice(pendingMsg, 'info');
    try {
      const res = await apiPost(actionPath, {}, { timeoutMs: 18000 });
      if (!res || res.ok === false) {
        const errMsg = (res && (res.error || res.message)) || failFallback;
        setNotice(errMsg, 'bad');
        toast(errMsg, 'bad', 3800);
        return;
      }
      const okMsg = res.message || okFallback;
      setNotice(`✓ ${okMsg}`, 'ok');
      toast(okMsg, 'ok', 3000);
      await loadAll(true);
    } catch (err) {
      const msg = err.message || String(err);
      setNotice(`SnowLuma 控制请求异常：${msg}`, 'bad');
      toast(msg, 'bad', 3800);
    }
  }

  async function triggerBackup() {
    const res = await apiPost('/api/aurabot/rust/api/backup', {}, { timeoutMs: 12000 });
    state.backupResult = res;
    if (!res || res.ok === false) {
      setNotice(`快照备份失败：${(res && res.error) || '未知错误'}`, 'bad');
      toast('快照备份失败', 'bad');
    } else {
      setNotice(`✓ 脱敏快照已生成${res.path ? `：${res.path}` : ''}`, 'ok');
      toast('脱敏配置快照已导出', 'ok');
    }
    render();
  }

  function countErrors() {
    if (state.status && Number.isFinite(Number(state.status.recentErrorCount))) {
      return Number(state.status.recentErrorCount);
    }
    return state.logs.filter((l) => {
      if (typeof l === 'string') return /\bERROR\b|\[ERR/i.test(l);
      return String((l && l.level) || '').toLowerCase().includes('err');
    }).length;
  }

  function renderSnowlumaGuideBanner() {
    const d = state.draft;
    const webui = snowlumaWebuiUrl(d.snowluma.webuiPort);
    const port = Number(d.snowluma.webuiPort) || 5099;
    if (isHookPending()) {
      return `
        <div class="ab-guide-banner">
          <div style="display:flex;align-items:center;justify-content:space-between;gap:8px;flex-wrap:wrap">
            <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap">
              <span class="as-pill warn">SnowLuma WebUI 在线 · 等待 QQ Hook 注入</span>
              <code style="font-size:12px">${escapeHtml(webui)}</code>
            </div>
            <div style="display:flex;gap:8px;flex-wrap:wrap">
              <a class="as-btn as-btn-sm as-btn-primary" href="${escapeHtml(webui)}" target="_blank" rel="noopener noreferrer">打开 SnowLuma WebUI (127.0.0.1:${port}) ↗</a>
              <button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="probe-gateway">${state.probing ? '探诊中…' : '一键重新探诊'}</button>
              <button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="snowluma-restart">重启 SnowLuma</button>
            </div>
          </div>
          <div style="font-size:12px;color:var(--text-secondary);line-height:1.65">
            SnowLuma 控制台已经在线，但 OneBot HTTP/WS 端口尚未就绪，请按下面 3 步检查：<br>
            1) 确认电脑上已打开桌面版 QQ 并登录<strong>机器人小号</strong>（你的常用大号可照常开着，互不干扰）；<br>
            2) 点击右侧「打开 SnowLuma WebUI」，在 <code>127.0.0.1:${port}</code> 页面确认该机器人 QQ 已挂载并启用 OneBot 服务；<br>
            3) 挂载完成后回到这里点击「一键重新探诊」，若仍卡在注入等待可点「重启 SnowLuma」。
          </div>
        </div>
      `;
    }
    if (isInstalledNotRunning()) {
      return `
        <div class="ab-guide-banner">
          <div style="display:flex;align-items:center;justify-content:space-between;gap:8px;flex-wrap:wrap">
            <span class="as-pill warn">SnowLuma 已安装但未运行</span>
            <div style="display:flex;gap:8px;flex-wrap:wrap">
              <button type="button" class="as-btn as-btn-sm as-btn-primary" data-ab-act="snowluma-start">▶ 启动 SnowLuma</button>
              <button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="probe-gateway">${state.probing ? '探诊中…' : '一键重新探诊'}</button>
            </div>
          </div>
          <div style="font-size:12px;color:var(--text-secondary)">点击「启动 SnowLuma」即可在后台拉起本地 QQ 网关，启动完成后会自动重新探诊。</div>
        </div>
      `;
    }
    return '';
  }

  function renderQuickIdentityCard(title = '当前身份与 QQ 快捷设置', desc = '可直接在此填写或修改机器人 QQ 号、主人 QQ 号与称呼，点击「保存 QQ 身份」立即落盘生效。') {
    const d = state.draft;
    const sameQq = cleanQqDigits(d.botQQ) && cleanQqDigits(d.botQQ) === cleanQqDigits(d.ownerQQ);
    const missingQq = !cleanQqDigits(d.botQQ) || !cleanQqDigits(d.ownerQQ);
    return `
      <div class="as-card">
        <div class="as-card-header">
          <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap">
            <h3 class="as-card-title">${escapeHtml(title)}</h3>
            <span class="as-pill ${missingQq ? 'warn' : 'ok'}">${missingQq ? '待填写 QQ 账号' : '身份已配置'}</span>
          </div>
          <div style="display:flex;gap:8px;flex-wrap:wrap">
            <button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="autofill-bot-qq">从已连接 QQ 自动读取</button>
            <button type="button" class="as-btn as-btn-sm as-btn-primary" data-ab-act="save-identity"${(state.saving || !state.configHydrated) ? ' disabled' : ''}>${state.saving ? '保存中…' : '保存 QQ 身份'}</button>
          </div>
        </div>
        <div style="font-size:12px;color:var(--text-muted);margin-bottom:10px">${escapeHtml(desc)}</div>
        <div class="ab-form-grid">
          <div class="as-field">
            <label class="as-label">机器人 QQ 号 (botQQ)</label>
            <input class="as-input as-mono" data-bind="botQQ" value="${escapeHtml(d.botQQ)}" placeholder="强烈建议使用独立 QQ 小号，如 123456789">
          </div>
          <div class="as-field">
            <label class="as-label">主人 QQ 号 (ownerQQ)</label>
            <input class="as-input as-mono" data-bind="ownerQQ" value="${escapeHtml(d.ownerQQ)}" placeholder="填写你的常用大号 QQ（群管与本机工具仅认主人）">
          </div>
          <div class="as-field">
            <label class="as-label">对主人的称呼 (ownerName)</label>
            <input class="as-input" data-bind="ownerName" value="${escapeHtml(d.ownerName)}" placeholder="主人">
          </div>
        </div>
        ${sameQq ? '<div style="margin-top:8px;font-size:12px;color:var(--status-bad)">提示：机器人 QQ 号和主人 QQ 号不能是同一个账号，建议机器人使用独立小号。</div>' : ''}
      </div>
    `;
  }

  function renderWizardView() {
    const d = state.draft;
    const step = state.wizardStep;
    const port = Number(d.snowluma.webuiPort) || 5099;
    const webui = snowlumaWebuiUrl(port);
    const connected = isGatewayConnected();

    let stepBody = '';
    if (step === 0) {
      stepBody = `
        <div class="as-card">
          <div class="as-card-header">
            <h3 class="as-card-title">步骤 1 · 选择 QQ 网关并确认客户端就绪</h3>
            <span class="as-pill ${connected ? 'ok' : (isHookPending() ? 'warn' : 'info')}">
              ${connected ? 'QQ 网关已连通' : (isHookPending() ? 'WebUI 在线 · 待挂载 QQ' : ((state.qqProbe && state.qqProbe.status) || '待探测'))}
            </span>
          </div>
          <div class="ab-choice-grid" style="margin-bottom:12px">
            <button type="button" class="ab-choice-card${d.gateway !== 'onebot' ? ' active' : ''}" data-wiz-gateway="snowluma">
              <strong>SnowLuma 一体化网关（推荐）</strong>
              <span>自动管理本机 SnowLuma，支持自动拉起与 QQ 进程附着。</span>
            </button>
            <button type="button" class="ab-choice-card${d.gateway === 'onebot' ? ' active' : ''}" data-wiz-gateway="onebot">
              <strong>外部 OneBot v11 服务</strong>
              <span>对接你已部署的 NapCat、LLOneBot、Lagrange 或 Docker 网关。</span>
            </button>
          </div>
          ${d.gateway === 'onebot' ? `
            <div class="ab-form-grid">
              <div class="as-field"><label class="as-label">OneBot HTTP 地址</label><input class="as-input as-mono" data-bind="onebot.httpUrl" value="${escapeHtml(d.onebot.httpUrl)}" placeholder="http://127.0.0.1:3002"></div>
              <div class="as-field"><label class="as-label">OneBot 正向 WS 地址</label><input class="as-input as-mono" data-bind="onebot.wsUrl" value="${escapeHtml(d.onebot.wsUrl)}" placeholder="ws://127.0.0.1:3003/"></div>
            </div>
          ` : `
            <div class="ab-form-grid" style="margin-bottom:10px">
              <div class="as-field"><label class="as-label">SnowLuma 安装目录 (snowluma.dir)</label><input class="as-input as-mono" data-bind="snowluma.dir" value="${escapeHtml(d.snowluma.dir)}" placeholder="推荐纯英文目录如 C:\\Aurabot\\snowluma（留空自动探测）"></div>
              <div class="as-field"><label class="as-label">SnowLuma WebUI 端口</label><input class="as-input as-mono" type="number" data-bind="snowluma.webuiPort" data-type="int" value="${port}"></div>
            </div>
            ${renderSnowlumaGuideBanner()}
          `}
          <div style="display:flex;gap:8px;flex-wrap:wrap;margin-top:12px">
            ${d.gateway !== 'onebot' ? `
              <button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="snowluma-start">▶ 启动 SnowLuma</button>
              <a class="as-btn as-btn-sm as-btn-ghost" href="${escapeHtml(webui)}" target="_blank" rel="noopener noreferrer">打开 SnowLuma WebUI (127.0.0.1:${port}) ↗</a>
            ` : ''}
            <button type="button" class="as-btn as-btn-sm as-btn-primary" data-ab-act="probe-gateway">${state.probing ? '探诊中…' : '一键重新探诊'}</button>
          </div>
        </div>
      `;
    } else if (step === 1) {
      stepBody = renderQuickIdentityCard(
        '步骤 2 · 填写机器人与主人 QQ 号',
        '强烈建议为机器人准备独立 QQ 小号；你的常用大号填在「主人 QQ 号」，群管与本机工具仅认主人。点击「保存 QQ 身份」立刻落盘并刷新状态。',
      );
    } else if (step === 2) {
      const personas = state.personas.length
        ? state.personas
        : [{ id: d.persona.current || 'default', name: d.persona.current || '默认人格', body: '默认对话人格卡' }];
      stepBody = `
        <div class="as-card">
          <div class="as-card-header"><h3 class="as-card-title">步骤 3A · 选择对话模型</h3></div>
          <div class="ab-choice-grid">
            <button type="button" class="ab-choice-card${!state.wizardModelCustom ? ' active' : ''}" data-wiz-model="reuse">
              <strong>复用 AgentSoul 主模型（推荐）</strong>
              <span>自动继承核心模型与凭据，零重复配置即可开聊。</span>
            </button>
            <button type="button" class="ab-choice-card${state.wizardModelCustom ? ' active' : ''}" data-wiz-model="custom">
              <strong>自定义独立对话模型</strong>
              <span>为 QQ 聊天单独指定供应商、模型名和 Base URL。</span>
            </button>
          </div>
          ${state.wizardModelCustom ? `
            <div class="ab-form-grid" style="margin-top:12px">
              <div class="as-field"><label class="as-label">供应商 (model.provider)</label><input class="as-input" data-bind="model.provider" value="${escapeHtml(d.model.provider)}" placeholder="openai / deepseek / anthropic"></div>
              <div class="as-field"><label class="as-label">模型名 (model.model)</label><input class="as-input as-mono" data-bind="model.model" value="${escapeHtml(d.model.model)}" placeholder="如 deepseek-chat / gpt-4o"></div>
              <div class="as-field"><label class="as-label">Base URL（可选）</label><input class="as-input as-mono" data-bind="model.baseUrl" value="${escapeHtml(d.model.baseUrl)}" placeholder="留空使用默认接口"></div>
            </div>
          ` : ''}
        </div>

        <div class="as-card">
          <div class="as-card-header">
            <h3 class="as-card-title">步骤 3B · 一键挑选当前生效人格卡</h3>
            <span class="as-pill ok">当前已选：${escapeHtml(d.persona.current || 'default')}</span>
          </div>
          <div class="ab-choice-grid">
            ${personas.map((p) => {
              const pid = String(p.id || p.name || 'default');
              const pname = String(p.name || pid);
              const pdesc = String(p.body ?? p.content ?? p.prompt ?? p.text ?? '').slice(0, 80);
              const isCur = d.persona.current === pid;
              return `
                <button type="button" class="ab-choice-card${isCur ? ' active' : ''}" data-wiz-persona="${escapeHtml(pid)}">
                  <strong>${escapeHtml(pname)}${isCur ? ' · 已选' : ''}</strong>
                  <span>${escapeHtml(pdesc || '点击选用此人格卡')}</span>
                </button>
              `;
            }).join('')}
          </div>
        </div>
      `;
    } else {
      stepBody = `
        <div class="as-card">
          <div class="as-card-header"><h3 class="as-card-title">步骤 4 · 群聊防刷屏策略与完成启航</h3></div>
          <div class="ab-choice-grid">
            <button type="button" class="ab-choice-card${state.wizardGroupPreset === 0 ? ' active' : ''}" data-wiz-group-preset="0">
              <strong>仅 @ 提及回复（防刷屏推荐）</strong>
              <span>主动插话概率 0%，只响应 @ 机器人或回复消息，新手首选。</span>
            </button>
            <button type="button" class="ab-choice-card${state.wizardGroupPreset === 1 ? ' active' : ''}" data-wiz-group-preset="1">
              <strong>适度参与讨论</strong>
              <span>插话概率 15%，冷却 90 秒，每小时最多 6 次。</span>
            </button>
            <button type="button" class="ab-choice-card${state.wizardGroupPreset === 2 ? ' active' : ''}" data-wiz-group-preset="2">
              <strong>积极互动</strong>
              <span>插话概率 35%，开启 45 秒追聊窗口。</span>
            </button>
          </div>
          <div class="ab-form-grid" style="margin-top:12px">
            <div class="as-field">
              <label class="as-label">白名单群号（可选，逗号分隔）</label>
              <input class="as-input as-mono" data-bind="allow.groups" data-type="list" value="${escapeHtml(joinList(d.allow.groups))}" placeholder="填写要启用的测试 QQ 群号">
            </div>
            <div class="as-field">
              <label class="as-label">上线模式</label>
              <div class="ab-chk-grid">
                <label class="ab-chk"><input type="checkbox" data-bind="enabled" data-type="bool"${d.enabled ? ' checked' : ''}> 开启总开关</label>
                <label class="ab-chk"><input type="checkbox" data-bind="dryRun" data-type="bool"${d.dryRun ? ' checked' : ''}> 先试运行（只记日志不发消息）</label>
              </div>
            </div>
          </div>
          <div style="margin-top:12px;padding:10px 12px;border-radius:10px;background:var(--bg-input);border:1px solid var(--border-subtle);font-size:12px;color:var(--text-secondary)">
            核对清单：网关 <strong>${escapeHtml(d.gateway)}</strong> · 机器人 QQ <strong>${escapeHtml(d.botQQ || '未填写')}</strong> · 主人 QQ <strong>${escapeHtml(d.ownerQQ || '未填写')}</strong> (${escapeHtml(d.ownerName || '主人')}) · 人格 <strong>${escapeHtml(d.persona.current || 'default')}</strong> · ${d.dryRun ? '试运行观察' : '正式上线'}
          </div>
          ${state.connectResult ? `
            <div style="margin-top:10px;padding:10px 12px;border-radius:10px;background:var(--bg-elevated);border:1px solid var(--border-subtle);font-size:12px;color:var(--text-secondary)">
              最近一次连通反馈：${escapeHtml(state.connectResult.connected ? '已连通 QQ / OneBot 通道！' : (state.connectResult.hint || state.connectResult.why || state.connectResult.error || '等待网关就绪'))}
            </div>
          ` : ''}
        </div>
      `;
    }

    return `
      <div class="as-card">
        <div class="as-card-header">
          <div>
            <h3 class="as-card-title" style="font-size:16px">AuraBot 4 步极速新手引导</h3>
            <div style="font-size:12px;color:var(--text-muted);margin-top:2px">顺着 4 个简单步骤，几分钟即可把 QQ 身份、网关、人格和防刷屏策略全部配好。</div>
          </div>
          <button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-group="core">返回总览仪盘</button>
        </div>
        <div class="ab-wiz-steps">
          ${WIZ_STEP_TITLES.map((t, i) => `
            <button type="button" class="ab-wiz-step${i === step ? ' active' : (i < step ? ' done' : '')}" data-wiz-step="${i}">${escapeHtml(t)}</button>
          `).join('')}
        </div>
      </div>

      ${stepBody}

      <div class="as-card" style="display:flex;align-items:center;justify-content:space-between;gap:10px;flex-wrap:wrap">
        <div>
          ${step > 0 ? '<button type="button" class="as-btn as-btn-ghost" data-ab-act="wiz-prev">← 上一步</button>' : ''}
        </div>
        <div style="display:flex;gap:8px;flex-wrap:wrap">
          ${step < 3 ? `
            <button type="button" class="as-btn as-btn-ghost" data-ab-act="wiz-next-skip">跳过此步</button>
            <button type="button" class="as-btn as-btn-primary" data-ab-act="wiz-next"${state.saving ? ' disabled' : ''}>保存并进入下一步 →</button>
          ` : `
            <button type="button" class="as-btn as-btn-ghost" data-ab-act="wiz-save-only"${state.saving ? ' disabled' : ''}>仅保存配置并进入总览</button>
            <button type="button" class="as-btn as-btn-primary" data-ab-act="wiz-finish"${(state.saving || state.connecting) ? ' disabled' : ''}>${state.connecting ? '正在连通 QQ…' : '完成引导并连通 QQ'}</button>
          `}
        </div>
      </div>
    `;
  }

  function renderGroupContent() {
    const d = state.draft;
    const st = state.status || {};
    const usage = state.usage || {};
    const todayU = usage.today || usage.summary || st.usage || {};

    if (state.group === 'wizard') {
      return renderWizardView();
    }

    if (state.group === 'core' || state.group === 'gateway') {
      const slStat = (st.snowluma && typeof st.snowluma === 'object') ? st.snowluma : {};
      const slRunning = Boolean(slStat.running);
      const slInstalled = slStat.installed === true || Boolean(d.snowluma.dir);
      const slStatusText = slRunning
        ? (slStat.attached ? 'SnowLuma 运行中（已附着）' : 'SnowLuma 运行中')
        : (slInstalled ? 'SnowLuma 已配置 · 未运行' : 'SnowLuma 未检出目录');
      const slPillCls = slRunning ? 'ok' : (slInstalled ? 'warn' : 'info');
      const port = Number(d.snowluma.webuiPort) || 5099;
      const webui = snowlumaWebuiUrl(port);

      const welcomeBanner = (state.group === 'core' && needsOnboarding() && !state.welcomeDismissed) ? `
        <div class="ab-welcome-card">
          <div style="display:flex;align-items:center;justify-content:space-between;gap:10px;flex-wrap:wrap">
            <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap">
              <strong style="font-size:15px">欢迎使用 AuraBot · 4 步接通 QQ</strong>
              <span class="as-pill info">首次使用推荐</span>
            </div>
            <button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="dismiss-welcome">收起引导卡</button>
          </div>
          <div style="font-size:12.5px;color:var(--text-secondary);line-height:1.6">
            检测到你尚未填完机器人 QQ 号或主人 QQ 号且网关未连通。顺着 4 步新手引导，几分钟就能把 SnowLuma 网关、QQ 身份、人格与防刷屏全部接好。
          </div>
          <div style="display:flex;gap:8px;flex-wrap:wrap">
            <button type="button" class="as-btn as-btn-primary" data-ab-act="open-wizard">开始 4 步新手引导</button>
            <button type="button" class="as-btn as-btn-ghost" data-ab-act="open-wizard-step2">直接填写 QQ 身份</button>
            <button type="button" class="as-btn as-btn-ghost" data-ab-act="probe-gateway">${state.probing ? '探诊中…' : '探诊网关状态'}</button>
          </div>
        </div>
      ` : '';

      const guideBanner = renderSnowlumaGuideBanner();

      return `
        ${welcomeBanner}
        ${guideBanner}
        ${state.group === 'core' ? `
          <div class="ab-kpi-grid">
            <div class="ab-kpi"><div class="ab-kpi-k">今日调用次数</div><div class="ab-kpi-v">${formatNum(todayU.totalCalls || 0)}</div></div>
            <div class="ab-kpi"><div class="ab-kpi-k">今日 Token 消耗</div><div class="ab-kpi-v">${formatNum(todayU.totalTokens || 0)}</div></div>
            <div class="ab-kpi"><div class="ab-kpi-k">白名单群聊 / 活跃会话</div><div class="ab-kpi-v">${st.allowedGroupsCount ?? d.allow.groups.length} / ${st.activeSessions ?? 0}</div></div>
            <div class="ab-kpi"><div class="ab-kpi-k">Outbox 队列深度</div><div class="ab-kpi-v">${st.outboxDepth ?? 0}</div></div>
          </div>
        ` : ''}

        ${renderQuickIdentityCard()}

        <div class="as-card">
          <div class="as-card-header">
            <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap">
              <h3 class="as-card-title">网关与 QQ / OneBot 连接配置</h3>
              <span class="as-pill ${slPillCls}">${escapeHtml(slStatusText)}</span>
            </div>
            <div style="display:flex;gap:8px;flex-wrap:wrap">
              ${!slRunning
                ? '<button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="snowluma-start" style="border-color:var(--status-warn-border);color:var(--status-warn)">▶ 启动 SnowLuma 网关</button>'
                : '<button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="snowluma-stop">停止 SnowLuma</button>'}
              <button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="snowluma-attach">附着已有 SnowLuma</button>
              <a class="as-btn as-btn-sm as-btn-ghost" href="${escapeHtml(webui)}" target="_blank" rel="noopener noreferrer">打开 SnowLuma WebUI (127.0.0.1:${port}) ↗</a>
              <button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="probe-gateway">${state.probing ? '探诊中…' : '一键重新探诊'}</button>
              ${onNavigateQqConnect ? '<button type="button" class="as-btn as-btn-sm as-btn-primary" data-ab-act="goto-qq">前往 QQ 一键打通 →</button>' : '<a class="as-btn as-btn-sm as-btn-primary" href="/events#qq-connect">前往 QQ 一键打通 →</a>'}
            </div>
          </div>
          <div class="ab-form-grid">
            <div class="as-field">
              <label class="as-label">网关类型 (gateway)</label>
              <select class="as-select" data-bind="gateway">
                <option value="snowluma"${d.gateway === 'snowluma' ? ' selected' : ''}>snowluma（内置托管 / 自动附着）</option>
                <option value="onebot"${d.gateway === 'onebot' ? ' selected' : ''}>onebot（独立 OneBot v11）</option>
              </select>
            </div>
            <div class="as-field">
              <label class="as-label">OneBot HTTP 地址</label>
              <input class="as-input as-mono" data-bind="onebot.httpUrl" value="${escapeHtml(d.onebot.httpUrl)}">
            </div>
            <div class="as-field">
              <label class="as-label">OneBot 正向 WS 地址</label>
              <input class="as-input as-mono" data-bind="onebot.wsUrl" value="${escapeHtml(d.onebot.wsUrl)}">
            </div>
            <div class="as-field">
              <label class="as-label">SnowLuma 安装目录 (snowluma.dir)</label>
              <input class="as-input as-mono" data-bind="snowluma.dir" value="${escapeHtml(d.snowluma.dir)}" placeholder="留空则自动探测本机安装目录">
            </div>
            <div class="as-field">
              <label class="as-label">SnowLuma WebUI 端口</label>
              <input class="as-input as-mono" type="number" data-bind="snowluma.webuiPort" data-type="int" value="${d.snowluma.webuiPort}">
            </div>
            <div class="as-field">
              <label class="as-label">请求超时 (ms)</label>
              <input class="as-input as-mono" type="number" data-bind="onebot.timeoutMs" data-type="int" value="${d.onebot.timeoutMs}">
            </div>
          </div>
          <div class="ab-chk-grid" style="margin-top:8px">
            <label class="ab-chk"><input type="checkbox" data-bind="snowluma.autoStart" data-type="bool"${d.snowluma.autoStart ? ' checked' : ''}> 自动启动 SnowLuma</label>
            <label class="ab-chk"><input type="checkbox" data-bind="snowluma.autoAttach" data-type="bool"${d.snowluma.autoAttach ? ' checked' : ''}> 自动附着已有网关</label>
            <label class="ab-chk"><input type="checkbox" data-bind="rustDirectWs" data-type="bool"${d.rustDirectWs ? ' checked' : ''}> Rust 直连 OneBot WS（默认开启；<code>rust_connector</code> 单租约通道，显式关闭时交回 Core 托管）</label>
            <label class="ab-chk"><input type="checkbox" data-bind="longTasks" data-type="bool"${d.longTasks ? ' checked' : ''}> 允许长任务执行</label>
            <label class="ab-chk"><input type="checkbox" data-bind="safeMode" data-type="bool"${d.safeMode ? ' checked' : ''}> 安全模式 (Safe Mode)</label>
          </div>
          <div class="ab-form-grid" style="margin-top:8px">
            <div class="as-field">
              <label class="as-label">AuraBot 独立工作目录 (workspaceDir)</label>
              <input class="as-input as-mono" data-bind="workspaceDir" value="${escapeHtml(d.workspaceDir)}" placeholder="留空使用默认 dataDir/workspace">
            </div>
            <div class="as-field">
              <label class="as-label">主人权限档位 (ownerLevel)</label>
              <select class="as-select" data-bind="ownerLevel">
                <option value="full"${d.ownerLevel === 'full' ? ' selected' : ''}>full（完整授权）</option>
                <option value="social"${d.ownerLevel === 'social' ? ' selected' : ''}>social（仅社交）</option>
                <option value="chat"${d.ownerLevel === 'chat' ? ' selected' : ''}>chat（仅对话）</option>
              </select>
            </div>
          </div>
        </div>

        <div class="as-card">
          <div class="as-card-header">
            <h3 class="as-card-title">真实测试发消息 (POST /api/aurabot/rust/api/test-send)</h3>
            <span class="as-pill warn">发送文本或图片至指定 QQ</span>
          </div>
          <div class="ab-form-grid">
            <div class="as-field">
              <label class="as-label">目标类型</label>
              <select class="as-select" id="abTestSendType">
                <option value="private"${state.testSendInput.targetType === 'private' ? ' selected' : ''}>私聊 (private)</option>
                <option value="group"${state.testSendInput.targetType === 'group' ? ' selected' : ''}>群聊 (group)</option>
              </select>
            </div>
            <div class="as-field">
              <label class="as-label">目标 QQ / 群号</label>
              <input class="as-input as-mono" id="abTestSendTarget" value="${escapeHtml(state.testSendInput.targetId)}" placeholder="填写目标号码">
            </div>
            <div class="as-field">
              <label class="as-label">可选图片 (PNG/JPEG/GIF/WEBP Base64 或 data URL)</label>
              <input class="as-input as-mono" id="abTestSendImage" value="${escapeHtml(state.testSendInput.imageBase64)}" placeholder="留空仅发文本">
            </div>
          </div>
          <div class="as-field" style="margin-top:8px">
            <label class="as-label">测试消息文本</label>
            <input class="as-input" id="abTestSendText" value="${escapeHtml(state.testSendInput.text)}">
          </div>
          <div class="ab-chk-grid" style="margin-top:6px">
            <label class="ab-chk"><input type="checkbox" id="abTestSendAllowGroupImg"${state.testSendInput.allowGroupImage ? ' checked' : ''}> 允许向群发送测试图片 (allowGroupImage)</label>
          </div>
          <div style="display:flex;justify-content:flex-end;margin-top:8px">
            <button type="button" class="as-btn as-btn-primary" data-ab-act="test-send"${state.testSending ? ' disabled' : ''}>${state.testSending ? '发送中…' : '发送联调测试消息'}</button>
          </div>
          ${state.testSendResult ? `<pre style="margin:10px 0 0;padding:10px 12px;border-radius:10px;background:var(--bg-input);border:1px solid var(--border-subtle);font-size:11.5px;white-space:pre-wrap;color:var(--text-secondary)">${escapeHtml(JSON.stringify(state.testSendResult, null, 2))}</pre>` : ''}
        </div>
      `;
    }

    if (state.group === 'persona') {
      const nameCounts = new Map();
      for (const p of state.personas) {
        const nm = String(p.name || p.id || 'default');
        nameCounts.set(nm, (nameCounts.get(nm) || 0) + 1);
      }
      const personaOpts = state.personas.length
        ? state.personas.map((p) => {
            const pid = String(p.id || p.name || 'default');
            const nm = String(p.name || pid);
            const label = (nameCounts.get(nm) || 0) > 1 ? `${nm} (${pid})` : nm;
            return `<option value="${escapeHtml(pid)}"${pid === state.selectedPersonaId ? ' selected' : ''}>${escapeHtml(label)}</option>`;
          }).join('')
        : `<option value="${escapeHtml(d.persona.current || 'default')}">${escapeHtml(d.persona.current || 'default')}</option>`;

      return `
        <div class="as-card">
          <div class="as-card-header">
            <h3 class="as-card-title">人格工坊 (POST /api/aurabot/rust/api/personas)</h3>
            <span class="as-pill info">当前生效：${escapeHtml(d.persona.current || 'default')}</span>
          </div>
          <div class="ab-form-grid" style="margin-bottom:10px">
            <div class="as-field">
              <label class="as-label">选择已有人格卡</label>
              <select class="as-select" id="abPersonaSelect">${personaOpts}</select>
            </div>
            <div class="as-field">
              <label class="as-label">人格名称（可修改新建）</label>
              <input class="as-input" id="abPersonaName" value="${escapeHtml(state.selectedPersona || d.persona.current || 'default')}">
            </div>
          </div>
          <div class="as-field">
            <label class="as-label">人格设定正文</label>
            <textarea class="as-textarea" id="abPersonaContent" rows="5" placeholder="输入或编辑人格设定 Markdown…">${escapeHtml(state.personaContent)}</textarea>
          </div>
          <div style="display:flex;justify-content:flex-end;gap:8px;margin-top:10px">
            <button type="button" class="as-btn as-btn-primary" data-ab-act="save-persona">保存并激活人格卡</button>
          </div>
        </div>

        <div class="as-card">
          <div class="as-card-header">
            <h3 class="as-card-title">群聊防刷屏与追聊策略 (groups/policy)</h3>
            <button type="button" class="as-btn as-btn-sm as-btn-primary" data-ab-act="save-group">单独落盘群聊策略</button>
          </div>
          <div class="ab-form-grid">
            <div class="as-field">
              <label class="as-label">唤醒词（逗号分隔）</label>
              <input class="as-input" data-bind="group.wakeWords" data-type="list" value="${escapeHtml(joinList(d.group.wakeWords))}">
            </div>
            <div class="as-field">
              <label class="as-label">插话概率 (0-1)</label>
              <input class="as-input" type="number" step="0.05" min="0" max="1" data-bind="group.interjectChance" data-type="float" value="${d.group.interjectChance}">
            </div>
            <div class="as-field">
              <label class="as-label">冷却时间 (秒)</label>
              <input class="as-input" type="number" data-bind="group.cooldownSec" data-type="int" value="${d.group.cooldownSec}">
            </div>
            <div class="as-field">
              <label class="as-label">每小时发言上限</label>
              <input class="as-input" type="number" data-bind="group.maxPerHour" data-type="int" value="${d.group.maxPerHour}">
            </div>
            <div class="as-field">
              <label class="as-label">追聊窗口 engageSec (秒)</label>
              <input class="as-input" type="number" data-bind="group.engageSec" data-type="int" value="${d.group.engageSec}">
            </div>
            <div class="as-field">
              <label class="as-label">防刷屏阈值 burstMax</label>
              <input class="as-input" type="number" data-bind="group.burstMax" data-type="int" value="${d.group.burstMax}">
            </div>
            <div class="as-field">
              <label class="as-label">兴趣词 interests（逗号分隔）</label>
              <input class="as-input" data-bind="group.interests" data-type="list" value="${escapeHtml(joinList(d.group.interests))}">
            </div>
            <div class="as-field">
              <label class="as-label">最小相关性 minRelevance (0-1)</label>
              <input class="as-input" type="number" step="0.05" min="0" max="1" data-bind="group.minRelevance" data-type="float" value="${d.group.minRelevance}">
            </div>
            <div class="as-field">
              <label class="as-label">最少近期消息 minRecentMessages</label>
              <input class="as-input" type="number" min="0" data-bind="group.minRecentMessages" data-type="int" value="${d.group.minRecentMessages}">
            </div>
            <div class="as-field">
              <label class="as-label">活跃窗口 activeWindowSec (秒)</label>
              <input class="as-input" type="number" min="0" data-bind="group.activeWindowSec" data-type="int" value="${d.group.activeWindowSec}">
            </div>
            <div class="as-field">
              <label class="as-label">免打扰时段 quietHours (如 1, 8)</label>
              <input class="as-input as-mono" id="abGroupQuietHours" value="${escapeHtml(joinList(d.group.quietHours))}" placeholder="1, 8">
            </div>
          </div>
          <div class="as-field" style="margin-top:8px">
            <label class="as-label">单群覆盖策略 group.overrides (JSON 对象)</label>
            <textarea class="as-textarea as-mono" id="abGroupOverrides" rows="3" placeholder='{"123456":{"interjectChance":0.1}}'>${escapeHtml(state.groupOverridesText)}</textarea>
            <div id="abGroupOverridesErr" style="margin-top:4px;font-size:11.5px;color:var(--status-bad);${state.groupOverridesError ? '' : 'display:none'}">${escapeHtml(state.groupOverridesError || '')}</div>
          </div>
        </div>

        <div class="as-card">
          <div class="as-card-header"><h3 class="as-card-title">消息合并、文件传输与轻量记忆</h3></div>
          <div class="ab-chk-grid">
            <label class="ab-chk"><input type="checkbox" data-bind="merge.enabled" data-type="bool"${d.merge.enabled ? ' checked' : ''}> 启用连续消息合并 (merge.enabled)</label>
            <label class="ab-chk"><input type="checkbox" data-bind="files.enabled" data-type="bool"${d.files.enabled ? ' checked' : ''}> 启用文件收发 (files.enabled)</label>
            <label class="ab-chk"><input type="checkbox" data-bind="files.imageByPath" data-type="bool"${d.files.imageByPath ? ' checked' : ''}> 本地路径传图 (files.imageByPath)</label>
            <label class="ab-chk"><input type="checkbox" data-bind="memory.enabled" data-type="bool"${d.memory.enabled ? ' checked' : ''}> 启用轻量记忆 (memory.enabled)</label>
            <label class="ab-chk"><input type="checkbox" data-bind="memory.dailyConsolidate" data-type="bool"${d.memory.dailyConsolidate ? ' checked' : ''}> 每日自动整合 (memory.dailyConsolidate)</label>
          </div>
          <div class="ab-form-grid" style="margin-top:8px">
            <div class="as-field"><label class="as-label">私聊等待 merge.waitSec</label><input class="as-input" type="number" step="0.5" data-bind="merge.waitSec" data-type="float" value="${d.merge.waitSec}"></div>
            <div class="as-field"><label class="as-label">私聊上限 merge.maxSec</label><input class="as-input" type="number" step="0.5" data-bind="merge.maxSec" data-type="float" value="${d.merge.maxSec}"></div>
            <div class="as-field"><label class="as-label">群聊等待 merge.groupWaitSec</label><input class="as-input" type="number" step="0.5" data-bind="merge.groupWaitSec" data-type="float" value="${d.merge.groupWaitSec}"></div>
            <div class="as-field"><label class="as-label">群聊上限 merge.groupMaxSec</label><input class="as-input" type="number" step="0.5" data-bind="merge.groupMaxSec" data-type="float" value="${d.merge.groupMaxSec}"></div>
            <div class="as-field"><label class="as-label">文件大小上限 files.maxMb (MB)</label><input class="as-input" type="number" min="1" data-bind="files.maxMb" data-type="int" value="${d.files.maxMb}"></div>
            <div class="as-field"><label class="as-label">记忆召回条数 memory.recallCount</label><input class="as-input" type="number" min="1" data-bind="memory.recallCount" data-type="int" value="${d.memory.recallCount}"></div>
            <div class="as-field"><label class="as-label">整合时间点 memory.consolidateTimes</label><input class="as-input as-mono" data-bind="memory.consolidateTimes" data-type="list" value="${escapeHtml(joinList(d.memory.consolidateTimes))}" placeholder="04:00, 16:00"></div>
          </div>
        </div>

        <div class="as-card">
          <div class="as-card-header">
            <h3 class="as-card-title">鱼头衔双冷却防护 (title-filter)</h3>
            <button type="button" class="as-btn as-btn-sm as-btn-primary" data-ab-act="save-title-filter">单独落盘头衔规则</button>
          </div>
          <div class="ab-chk-grid">
            <label class="ab-chk"><input type="checkbox" data-bind="titleFilter.enabled" data-type="bool"${d.titleFilter.enabled ? ' checked' : ''}> 启用头衔过滤防护</label>
            <label class="ab-chk"><input type="checkbox" data-bind="titleFilter.allowAt" data-type="bool"${d.titleFilter.allowAt ? ' checked' : ''}> 允许被 @ 时在冷却外放行</label>
            <label class="ab-chk"><input type="checkbox" data-bind="titleFilter.allAllowedGroups" data-type="bool"${d.titleFilter.allAllowedGroups ? ' checked' : ''}> 应用于全部白名单群</label>
          </div>
          <div class="ab-form-grid" style="margin-top:8px">
            <div class="as-field">
              <label class="as-label">限定头衔关键词</label>
              <input class="as-input" data-bind="titleFilter.title" value="${escapeHtml(d.titleFilter.title)}">
            </div>
            <div class="as-field">
              <label class="as-label">个人 @ 冷却 (秒)</label>
              <input class="as-input" type="number" data-bind="titleFilter.atCooldownSec" data-type="int" value="${d.titleFilter.atCooldownSec}">
            </div>
            <div class="as-field">
              <label class="as-label">全群 @ 冷却 (秒)</label>
              <input class="as-input" type="number" data-bind="titleFilter.groupAtCooldownSec" data-type="int" value="${d.titleFilter.groupAtCooldownSec}">
            </div>
          </div>
        </div>

        <div class="as-card">
          <div class="as-card-header"><h3 class="as-card-title">权限与白名单隔离</h3></div>
          <div class="ab-form-grid">
            <div class="as-field">
              <label class="as-label">主人称呼</label>
              <input class="as-input" data-bind="ownerName" value="${escapeHtml(d.ownerName)}">
            </div>
            <div class="as-field">
              <label class="as-label">主人 QQ 号</label>
              <input class="as-input as-mono" data-bind="ownerQQ" value="${escapeHtml(d.ownerQQ)}">
            </div>
            <div class="as-field">
              <label class="as-label">白名单群号（逗号分隔）</label>
              <input class="as-input as-mono" data-bind="allow.groups" data-type="list" value="${escapeHtml(joinList(d.allow.groups))}">
            </div>
            <div class="as-field">
              <label class="as-label">白名单私聊 QQ（逗号分隔）</label>
              <input class="as-input as-mono" data-bind="allow.private" data-type="list" value="${escapeHtml(joinList(d.allow.private))}">
            </div>
          </div>
        </div>
      `;
    }

    if (state.group === 'model') {
      const visionLabels = {
        auto: 'auto · 自动检测（仅预设纯文本模型跳过看图，其余直传）',
        on: 'on · 强制开启（QQ 图片与表情包直接传给当前对话模型）',
        off: 'off · 关闭看图（纯文本模式，不下载也不传图片）',
      };
      return `
        <div class="as-card">
          <div class="as-card-header"><h3 class="as-card-title">主对话模型与多模态识图（QQ 图片与表情包直接传给当前对话模型）</h3></div>
          <div class="ab-form-grid">
            <div class="as-field">
              <label class="as-label">主对话供应商 (model.provider)</label>
              <input class="as-input" data-bind="model.provider" value="${escapeHtml(d.model.provider)}" placeholder="留空跟随 AgentSoul 核心">
            </div>
            <div class="as-field">
              <label class="as-label">主对话模型名 (model.model)</label>
              <input class="as-input as-mono" data-bind="model.model" value="${escapeHtml(d.model.model)}">
            </div>
            <div class="as-field">
              <label class="as-label">思考强度 (reasoningEffort)</label>
              <select class="as-select" data-bind="model.reasoningEffort">
                ${['off', 'low', 'medium', 'high', 'max'].map((lv) => `<option value="${lv}"${d.model.reasoningEffort === lv ? ' selected' : ''}>${lv}</option>`).join('')}
              </select>
            </div>
            <div class="as-field">
              <label class="as-label">多模态识图模式 (model.vision，图片直接传给当前对话模型)</label>
              <select class="as-select" data-bind="model.vision">
                ${['auto', 'on', 'off'].map((v) => `<option value="${v}"${d.model.vision === v ? ' selected' : ''}>${escapeHtml(visionLabels[v] || v)}</option>`).join('')}
              </select>
            </div>
            <div class="as-field">
              <label class="as-label">压缩水位阈值 (0.4-0.95)</label>
              <input class="as-input" type="number" step="0.05" min="0.4" max="0.95" data-bind="compactionThreshold" data-type="float" value="${d.compactionThreshold}">
            </div>
          </div>
          <div class="ab-chk-grid" style="margin-top:8px">
            <label class="ab-chk"><input type="checkbox" data-bind="cost.offPeak" data-type="bool"${d.cost.offPeak ? ' checked' : ''}> DeepSeek 谷时省钱策略 (cost.offPeak)</label>
          </div>
        </div>

        <div class="as-card">
          <div class="as-card-header">
            <h3 class="as-card-title">语音合成 (TTS) 与 ASR</h3>
            <button type="button" class="as-btn as-btn-sm as-btn-primary" data-ab-act="tts-test"${state.ttsTesting ? ' disabled' : ''}>${state.ttsTesting ? '试听合成中…' : '试听测试'}</button>
          </div>
          <div class="ab-chk-grid">
            <label class="ab-chk"><input type="checkbox" data-bind="voice.enabled" data-type="bool"${d.voice.enabled ? ' checked' : ''}> 启用语音表达</label>
            <label class="ab-chk"><input type="checkbox" data-bind="voice.asr" data-type="bool"${d.voice.asr ? ' checked' : ''}> 启用收到语音自动转文字 (ASR)</label>
          </div>
          <div class="ab-form-grid" style="margin-top:8px">
            <div class="as-field">
              <label class="as-label">TTS 引擎</label>
              <select class="as-select" data-bind="voice.engine">
                ${[
                  ['auto', 'auto'],
                  ['edge', 'edge'],
                  ['breeze', 'Breeze (BreezeBlue)'],
                  ['windows', 'windows'],
                  ['http', 'http'],
                  ['cosyvoice', 'cosyvoice'],
                  ['gptsovits', 'gptsovits'],
                  ['minimax', 'minimax'],
                  ['fish', 'fish'],
                  ['volcano', 'volcano'],
                ].map(([val, lbl]) => `<option value="${val}"${d.voice.engine === val ? ' selected' : ''}>${escapeHtml(lbl)}</option>`).join('')}
              </select>
            </div>
            <div class="as-field">
              <label class="as-label">音色名称</label>
              <input class="as-input as-mono" data-bind="voice.voice" value="${escapeHtml(d.voice.voice)}">
            </div>
            <div class="as-field">
              <label class="as-label">语速 / 音调</label>
              <div style="display:flex;gap:8px">
                <input class="as-input as-mono" data-bind="voice.rate" value="${escapeHtml(d.voice.rate)}" placeholder="+0%">
                <input class="as-input as-mono" data-bind="voice.pitch" value="${escapeHtml(d.voice.pitch)}" placeholder="+0Hz">
              </div>
            </div>
            <div class="as-field">
              <label class="as-label">Breeze 模式 (voice.breezeMode)</label>
              <input class="as-input as-mono" data-bind="voice.breezeMode" value="${escapeHtml(d.voice.breezeMode)}" placeholder="cloud / local">
            </div>
            <div class="as-field">
              <label class="as-label">Breeze 地址 (voice.breezeUrl)</label>
              <input class="as-input as-mono" data-bind="voice.breezeUrl" value="${escapeHtml(d.voice.breezeUrl)}" placeholder="可选自定义 Breeze 接口 URL">
            </div>
            <div class="as-field">
              <label class="as-label">Breeze 主音色 ID (voice.breezeVoiceId)</label>
              <input class="as-input as-mono" data-bind="voice.breezeVoiceId" value="${escapeHtml(d.voice.breezeVoiceId)}" placeholder="中文默认音色 ID">
            </div>
            <div class="as-field">
              <label class="as-label">Breeze 英文音色 ID (voice.breezeVoiceIdEn)</label>
              <input class="as-input as-mono" data-bind="voice.breezeVoiceIdEn" value="${escapeHtml(d.voice.breezeVoiceIdEn)}" placeholder="可选英文音色 ID">
            </div>
            <div class="as-field">
              <label class="as-label">Breeze 日文音色 ID (voice.breezeVoiceIdJa)</label>
              <input class="as-input as-mono" data-bind="voice.breezeVoiceIdJa" value="${escapeHtml(d.voice.breezeVoiceIdJa)}" placeholder="可选日文音色 ID">
            </div>
            <div class="as-field">
              <label class="as-label">HTTP TTS URL 模板 (voice.httpUrlTemplate)</label>
              <input class="as-input as-mono" data-bind="voice.httpUrlTemplate" value="${escapeHtml(d.voice.httpUrlTemplate)}" placeholder="http://127.0.0.1:9880/?text={text}">
            </div>
            <div class="as-field">
              <label class="as-label">Breeze 密钥文件路径 (voice.breezeKeyFile)</label>
              <input class="as-input as-mono" data-bind="voice.breezeKeyFile" value="${escapeHtml(d.voice.breezeKeyFile)}" placeholder="受控密钥文件路径（不回显内容）">
            </div>
            <div class="as-field">
              <label class="as-label">自动语音概率 voice.autoChance (0-1)</label>
              <input class="as-input" type="number" step="0.05" min="0" max="1" data-bind="voice.autoChance" data-type="float" value="${d.voice.autoChance}">
            </div>
            <div class="as-field">
              <label class="as-label">自动语音字数上限 voice.autoMaxChars</label>
              <input class="as-input" type="number" min="1" data-bind="voice.autoMaxChars" data-type="int" value="${d.voice.autoMaxChars}">
            </div>
            <div class="as-field">
              <label class="as-label">试听预览文本</label>
              <input class="as-input" id="abTtsTestText" value="${escapeHtml(state.ttsTestText)}">
            </div>
          </div>
          ${state.ttsTestResult ? `<pre style="margin:10px 0 0;padding:10px 12px;border-radius:10px;background:var(--bg-input);border:1px solid var(--border-subtle);font-size:11.5px;white-space:pre-wrap;color:var(--text-secondary)">${escapeHtml(JSON.stringify(state.ttsTestResult, null, 2))}</pre>` : ''}
        </div>

        <div class="as-card">
          <div class="as-card-header">
            <h3 class="as-card-title">生图与表情包策略</h3>
            <button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="load-stickers">刷新表情包库 (GET /stickers)</button>
          </div>
          <div class="ab-chk-grid">
            <label class="ab-chk"><input type="checkbox" data-bind="imageGen.enabled" data-type="bool"${d.imageGen.enabled ? ' checked' : ''}> 启用生图能力</label>
            <label class="ab-chk"><input type="checkbox" data-bind="imageGen.ownerOnly" data-type="bool"${d.imageGen.ownerOnly ? ' checked' : ''}> 仅主人可用生图</label>
            <label class="ab-chk"><input type="checkbox" data-bind="imageGen.img2img" data-type="bool"${d.imageGen.img2img ? ' checked' : ''}> 启用图生图 (imageGen.img2img)</label>
            <label class="ab-chk"><input type="checkbox" data-bind="imageGen.fileFirstOver1mb" data-type="bool"${d.imageGen.fileFirstOver1mb ? ' checked' : ''}> >1MB 大图优先 file:/// 发送</label>
            <label class="ab-chk"><input type="checkbox" data-bind="stickers.enabled" data-type="bool"${d.stickers.enabled ? ' checked' : ''}> 启用表情包库</label>
            <label class="ab-chk"><input type="checkbox" data-bind="stickers.collect" data-type="bool"${d.stickers.collect ? ' checked' : ''}> 自动收藏表情</label>
          </div>
          <div class="ab-form-grid" style="margin-top:8px">
            <div class="as-field">
              <label class="as-label">生图提供方 (imageGen.provider)</label>
              <select class="as-select" data-bind="imageGen.provider">
                <option value="openai"${d.imageGen.provider === 'openai' ? ' selected' : ''}>openai</option>
                <option value="custom"${d.imageGen.provider === 'custom' ? ' selected' : ''}>custom</option>
                <option value="codex"${d.imageGen.provider === 'codex' ? ' selected' : ''}>codex</option>
              </select>
            </div>
            <div class="as-field"><label class="as-label">生图接口地址 (imageGen.baseUrl，必填)</label><input class="as-input as-mono" data-bind="imageGen.baseUrl" value="${escapeHtml(d.imageGen.baseUrl)}" placeholder="https://api.openai.com/v1"></div>
            <div class="as-field"><label class="as-label">生图模型</label><input class="as-input as-mono" data-bind="imageGen.model" value="${escapeHtml(d.imageGen.model)}"></div>
            <div class="as-field"><label class="as-label">默认尺寸</label><input class="as-input as-mono" data-bind="imageGen.size" value="${escapeHtml(d.imageGen.size)}"></div>
            <div class="as-field"><label class="as-label">画面形态 (imageGen.shape)</label><input class="as-input as-mono" data-bind="imageGen.shape" value="${escapeHtml(d.imageGen.shape)}" placeholder="her / square / wide"></div>
            <div class="as-field"><label class="as-label">默认画风提示词 (imageGen.stylePrompt)</label><input class="as-input" data-bind="imageGen.stylePrompt" value="${escapeHtml(d.imageGen.stylePrompt)}"></div>
            <div class="as-field"><label class="as-label">群生图冷却 (秒)</label><input class="as-input" type="number" data-bind="imageGen.groupCooldownSec" data-type="int" value="${d.imageGen.groupCooldownSec}"></div>
          </div>
          <div style="margin-top:10px;font-size:12px;color:var(--text-secondary)">
            表情库状态：<span class="as-pill ${state.stickersState.status === 'Ready' ? 'ok' : (state.stickersState.status === 'Disconnected' ? 'bad' : 'info')}">${escapeHtml(state.stickersState.status)}</span>
            ${state.stickersState.status === 'Ready' ? ` · 共 ${state.stickersState.count} 个表情` : ''}
            ${state.stickersState.status === 'TrueZero' ? ' · 已读取，当前数量为 0' : ''}
            ${state.stickersState.error ? ` · ${escapeHtml(state.stickersState.error)}` : ''}
          </div>
        </div>
      `;
    }

    if (state.group === 'social') {
      return `
        <div class="as-card">
          <div class="as-card-header"><h3 class="as-card-title">QQ 空间定时日记与互动</h3></div>
          <div class="ab-chk-grid">
            <label class="ab-chk"><input type="checkbox" data-bind="diary.enabled" data-type="bool"${d.diary.enabled ? ' checked' : ''}> 启用空间日记</label>
            <label class="ab-chk"><input type="checkbox" data-bind="diary.attachImage" data-type="bool"${d.diary.attachImage ? ' checked' : ''}> 自动配图</label>
            <label class="ab-chk"><input type="checkbox" data-bind="qzoneSocial.enabled" data-type="bool"${d.qzoneSocial.enabled ? ' checked' : ''}> 启用空间好友动态互动 (qzoneSocial.enabled)</label>
          </div>
          <div class="ab-form-grid" style="margin-top:8px">
            <div class="as-field"><label class="as-label">每日发帖次数</label><input class="as-input" type="number" data-bind="diary.timesPerDay" data-type="int" value="${d.diary.timesPerDay}"></div>
            <div class="as-field"><label class="as-label">窗口开始时间</label><input class="as-input as-mono" data-bind="diary.windowStart" value="${escapeHtml(d.diary.windowStart)}"></div>
            <div class="as-field"><label class="as-label">窗口结束时间</label><input class="as-input as-mono" data-bind="diary.windowEnd" value="${escapeHtml(d.diary.windowEnd)}"></div>
          </div>
        </div>

        <div class="as-card">
          <div class="as-card-header"><h3 class="as-card-title">主动搭话、心情半衰期与出站治理</h3></div>
          <div class="ab-chk-grid">
            <label class="ab-chk"><input type="checkbox" data-bind="speakUp.enabled" data-type="bool"${d.speakUp.enabled ? ' checked' : ''}> 启用主动私聊搭话</label>
            <label class="ab-chk"><input type="checkbox" data-bind="mood.enabled" data-type="bool"${d.mood.enabled ? ' checked' : ''}> 启用心情状态机</label>
          </div>
          <div class="ab-form-grid" style="margin-top:8px">
            <div class="as-field"><label class="as-label">静默触发分钟数</label><input class="as-input" type="number" data-bind="speakUp.idleMinutes" data-type="int" value="${d.speakUp.idleMinutes}"></div>
            <div class="as-field"><label class="as-label">每日搭话上限</label><input class="as-input" type="number" data-bind="speakUp.maxPerDay" data-type="int" value="${d.speakUp.maxPerDay}"></div>
            <div class="as-field"><label class="as-label">心情半衰期 (小时)</label><input class="as-input" type="number" step="0.5" data-bind="mood.halfLifeHours" data-type="float" value="${d.mood.halfLifeHours}"></div>
            <div class="as-field">
              <label class="as-label">出站宪章档位 (outboundPolicy.tier)</label>
              <select class="as-select" data-bind="outboundPolicy.tier">
                ${['pass', 'gate', 'broker'].map((t) => `<option value="${t}"${d.outboundPolicy.tier === t ? ' selected' : ''}>${t}</option>`).join('')}
              </select>
            </div>
          </div>
        </div>

        <div class="as-card">
          <div class="as-card-header">
            <h3 class="as-card-title">B 站自动值守、抖音与 AI 翻唱（Tier 2 桥接诚实六态）</h3>
            <div style="display:flex;gap:6px;flex-wrap:wrap">
              <span class="as-pill ${d.bili.sessdataSet ? 'ok' : 'info'}">${d.bili.sessdataSet ? 'Cookie 已脱敏配置' : '未配 Cookie'}</span>
              <button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="load-mood">读取心情 SSOT (GET /mood)</button>
              <button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="load-diary">读取日记 (GET /diary)</button>
            </div>
          </div>
          <div class="ab-chk-grid">
            <label class="ab-chk"><input type="checkbox" data-bind="bili.enabled" data-type="bool"${d.bili.enabled ? ' checked' : ''}> 启用 B 站值守</label>
            <label class="ab-chk"><input type="checkbox" data-bind="bili.autoBrowse" data-type="bool"${d.bili.autoBrowse ? ' checked' : ''}> 自动浏览推荐</label>
            <label class="ab-chk"><input type="checkbox" data-bind="bili.shareToOwner" data-type="bool"${d.bili.shareToOwner ? ' checked' : ''}> 发现好视频分享给主人</label>
            <label class="ab-chk"><input type="checkbox" data-bind="douyin.enabled" data-type="bool"${d.douyin.enabled ? ' checked' : ''}> 启用抖音值守</label>
            <label class="ab-chk"><input type="checkbox" data-bind="song.enabled" data-type="bool"${d.song.enabled ? ' checked' : ''}> 启用 AI 翻唱</label>
            <label class="ab-chk"><input type="checkbox" data-bind="song.ownerOnly" data-type="bool"${d.song.ownerOnly ? ' checked' : ''}> 翻唱仅主人可用</label>
          </div>
          <div style="display:flex;gap:8px;flex-wrap:wrap;margin-top:8px">
            <span class="as-pill ${d.bili.enabled ? (d.bili.sessdataSet ? 'Ready ok' : 'warn') : 'info'}">bili: ${d.bili.enabled ? (d.bili.sessdataSet ? 'Cached' : 'Disconnected') : 'Empty'}</span>
            <span class="as-pill ${d.douyin.enabled ? 'warn' : 'info'}">douyin: ${d.douyin.enabled ? 'Unloaded' : 'Empty'}</span>
            <span class="as-pill ${d.song.enabled ? 'warn' : 'info'}">song: ${d.song.enabled ? 'Unloaded' : 'Empty'}</span>
            <span class="as-pill ${d.qzoneSocial.enabled ? 'ok' : 'info'}">qzone_social: ${d.qzoneSocial.enabled ? 'Ready' : 'Empty'}</span>
            <span class="as-pill info">local.*: ${['tts', 'image', 'song', 'asr', 'video'].filter((k) => d.local[k]).length === 0 ? 'TrueZero' : 'Ready'}</span>
          </div>
          ${state.moodState.data ? `<pre style="margin:10px 0 0;padding:10px 12px;border-radius:10px;background:var(--bg-input);border:1px solid var(--border-subtle);font-size:11.5px;white-space:pre-wrap;color:var(--text-secondary)">心情 SSOT (${escapeHtml(state.moodState.status)}): ${escapeHtml(JSON.stringify(state.moodState.data, null, 2))}</pre>` : (state.moodState.error ? `<div style="margin-top:8px;font-size:11.5px;color:var(--status-bad)">心情读取失败 (${escapeHtml(state.moodState.status)})：${escapeHtml(state.moodState.error)}</div>` : '')}
          ${state.diaryState.data ? `<pre style="margin:10px 0 0;padding:10px 12px;border-radius:10px;background:var(--bg-input);border:1px solid var(--border-subtle);font-size:11.5px;white-space:pre-wrap;color:var(--text-secondary)">空间日记 (${escapeHtml(state.diaryState.status)}): ${escapeHtml(JSON.stringify(state.diaryState.data, null, 2).slice(0, 600))}</pre>` : (state.diaryState.error ? `<div style="margin-top:8px;font-size:11.5px;color:var(--status-bad)">日记读取失败 (${escapeHtml(state.diaryState.status)})：${escapeHtml(state.diaryState.error)}</div>` : '')}
        </div>
      `;
    }

    if (state.group === 'sim') {
      return `
        <div class="as-card">
          <div class="as-card-header">
            <h3 class="as-card-title">离线沙盒模拟器 (POST /api/aurabot/rust/api/simulate)</h3>
            <span class="as-pill ok">零真 QQ 发送 · 纯本地推演</span>
          </div>
          <div class="ab-form-grid">
            <div class="as-field">
              <label class="as-label">模拟场景</label>
              <select class="as-select" id="abSimScene">
                <option value="group"${state.simInput.scene === 'group' ? ' selected' : ''}>群聊消息 (group)</option>
                <option value="private"${state.simInput.scene === 'private' ? ' selected' : ''}>私聊消息 (private)</option>
              </select>
            </div>
            <div class="as-field"><label class="as-label">模拟群号</label><input class="as-input as-mono" id="abSimGroup" value="${escapeHtml(state.simInput.groupId)}" placeholder="留空使用测试群"></div>
            <div class="as-field"><label class="as-label">发送者群头衔</label><input class="as-input" id="abSimTitle" value="${escapeHtml(state.simInput.senderTitle)}" placeholder="如 鱼 / 管理员"></div>
            <div class="as-field" style="justify-content:flex-end">
              <label class="ab-chk"><input type="checkbox" id="abSimMentioned"${state.simInput.mentioned ? ' checked' : ''}> 消息中 @ 了机器人</label>
            </div>
          </div>
          <div class="as-field" style="margin-top:10px">
            <label class="as-label">模拟消息文本</label>
            <textarea class="as-textarea" id="abSimText" rows="3">${escapeHtml(state.simInput.text)}</textarea>
          </div>
          <div style="display:flex;justify-content:flex-end;margin-top:10px">
            <button type="button" class="as-btn as-btn-primary" data-ab-act="run-sim">运行离线模拟推演</button>
          </div>
          ${state.simResult ? `<pre style="margin:12px 0 0;padding:10px 12px;border-radius:10px;background:var(--bg-input);border:1px solid var(--border-subtle);font-size:11.5px;white-space:pre-wrap;max-height:240px;overflow:auto;color:var(--text-secondary)">${escapeHtml(JSON.stringify(state.simResult, null, 2))}</pre>` : ''}
        </div>

        <div class="as-card">
          <div class="as-card-header"><h3 class="as-card-title">本地自托管槽位开关</h3></div>
          <div class="ab-chk-grid">
            <label class="ab-chk"><input type="checkbox" data-bind="local.tts" data-type="bool"${d.local.tts ? ' checked' : ''}> 本地 TTS 槽位</label>
            <label class="ab-chk"><input type="checkbox" data-bind="local.image" data-type="bool"${d.local.image ? ' checked' : ''}> 本地生图槽位</label>
            <label class="ab-chk"><input type="checkbox" data-bind="local.song" data-type="bool"${d.local.song ? ' checked' : ''}> 本地翻唱槽位</label>
            <label class="ab-chk"><input type="checkbox" data-bind="local.asr" data-type="bool"${d.local.asr ? ' checked' : ''}> 本地 ASR 槽位</label>
            <label class="ab-chk"><input type="checkbox" data-bind="local.video" data-type="bool"${d.local.video ? ' checked' : ''}> 本地视频槽位</label>
          </div>
        </div>
      `;
    }

    // group === 'ops'
    const filteredLogs = state.logs.filter((item) => {
      if (state.logFilter === 'all') return true;
      const lv = typeof item === 'string'
        ? (/\bERROR\b|\[ERR/i.test(item) ? 'error' : (/\bWARN\b|\[WARN/i.test(item) ? 'warn' : 'info'))
        : String((item && item.level) || '').toLowerCase();
      if (state.logFilter === 'error') return lv.includes('err');
      if (state.logFilter === 'warn') return lv.includes('warn');
      return !lv.includes('err') && !lv.includes('warn');
    });

    return `
      <div class="as-card">
        <div class="as-card-header">
          <h3 class="as-card-title">实时脱敏运行日志 (${filteredLogs.length} / ${state.logs.length})</h3>
          <div style="display:flex;gap:6px;flex-wrap:wrap">
            ${[
              ['all', '全部'],
              ['info', '信息'],
              ['warn', '警告'],
              ['error', '错误'],
            ].map(([k, lbl]) => `<button type="button" class="as-btn as-btn-sm ${state.logFilter === k ? 'as-btn-primary' : 'as-btn-ghost'}" data-log-filter="${k}">${lbl}</button>`).join('')}
            <button type="button" class="as-btn as-btn-sm as-btn-danger" data-ab-act="clear-logs">清空日志</button>
          </div>
        </div>
        <div class="ab-log-box">
          ${filteredLogs.length
            ? filteredLogs.map((l) => {
                if (typeof l === 'string') {
                  const cls = /\bERROR\b|\[ERR/i.test(l) ? 'error' : (/\bWARN\b|\[WARN/i.test(l) ? 'warn' : 'info');
                  return `<div class="ab-log-row ${cls}">${escapeHtml(l)}</div>`;
                }
                const lv = String((l && l.level) || 'info').toLowerCase();
                const cls = lv.includes('err') ? 'error' : (lv.includes('warn') ? 'warn' : 'info');
                const ts = l && l.ts ? String(l.ts).replace('T', ' ').slice(0, 19) : '';
                return `<div class="ab-log-row ${cls}">[${escapeHtml(ts)}][${escapeHtml(String((l && l.level) || 'INFO').toUpperCase())}]${l && l.module ? `[${escapeHtml(l.module)}]` : ''} ${escapeHtml((l && l.message) || JSON.stringify(l))}</div>`;
              }).join('')
            : '<div class="as-empty" style="padding:18px">当前筛选级别下暂无运行日志。</div>'}
        </div>
      </div>

      <div class="as-card">
        <div class="as-card-header">
          <h3 class="as-card-title">原生模块管理 (GET /modules · POST /modules/reload)</h3>
          <div style="display:flex;gap:6px;flex-wrap:wrap">
            <button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="load-modules">读取模块清单</button>
            <button type="button" class="as-btn as-btn-sm as-btn-primary" data-ab-act="reload-modules"${state.reloadingModuleId === '*' ? ' disabled' : ''}>重载全部模块</button>
          </div>
        </div>
        <div style="font-size:12px;color:var(--text-secondary)">
          模块状态：<span class="as-pill ${state.modulesState.status === 'Ready' ? 'ok' : (state.modulesState.status === 'Disconnected' ? 'bad' : 'info')}">${escapeHtml(state.modulesState.status)}</span>
          ${state.modulesState.error ? ` · ${escapeHtml(state.modulesState.error)}` : ''}
        </div>
        ${state.modulesState.items.length ? `<div class="ab-form-grid" style="margin-top:10px">${state.modulesState.items.map((m) => `<div style="display:flex;align-items:center;justify-content:space-between;gap:8px;padding:8px 10px;border-radius:8px;background:var(--bg-elevated);border:1px solid var(--border-subtle);font-size:12px"><span>${escapeHtml(m.name || m.id)} <span style="color:var(--text-muted)">(${escapeHtml(m.id)})</span></span><button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-reload-mod="${escapeHtml(m.id)}">重载</button></div>`).join('')}</div>` : ''}
      </div>

      <div class="as-card">
        <div class="as-card-header">
          <h3 class="as-card-title">安全边界、配置重载与脱敏快照备份</h3>
          <div style="display:flex;gap:6px;flex-wrap:wrap">
            <button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="reload-config"${state.reloadingConfig ? ' disabled' : ''}>${state.reloadingConfig ? '重载中…' : '强制重载配置 (POST /reload)'}</button>
            <button type="button" class="as-btn as-btn-sm as-btn-primary" data-ab-act="backup">一键导出脱敏快照 (POST /backup)</button>
          </div>
        </div>
        <div class="ab-chk-grid">
          <label class="ab-chk"><input type="checkbox" data-bind="security.dangerConfirm" data-type="bool"${d.security.dangerConfirm ? ' checked' : ''}> 高危操作二次确认</label>
          <label class="ab-chk"><input type="checkbox" data-bind="security.panelRemoteAccess" data-type="bool"${d.security.panelRemoteAccess ? ' checked' : ''}> 允许非回环远程管理（谨慎开启）</label>
        </div>
        <div class="as-field" style="max-width:280px;margin-top:8px">
          <label class="as-label">SSRF 防护模式</label>
          <select class="as-select" data-bind="security.ssrfMode">
            <option value="strict"${d.security.ssrfMode === 'strict' ? ' selected' : ''}>strict（严格反 SSRF）</option>
            <option value="balanced"${d.security.ssrfMode === 'balanced' ? ' selected' : ''}>balanced（平衡）</option>
          </select>
        </div>
        ${state.backupResult ? `<pre style="margin:10px 0 0;padding:10px 12px;border-radius:10px;background:var(--bg-input);border:1px solid var(--border-subtle);font-size:11.5px;white-space:pre-wrap;color:var(--text-secondary)">${escapeHtml(JSON.stringify(state.backupResult, null, 2))}</pre>` : ''}
      </div>
    `;
  }

  function render() {
    const st = state.status || {};
    const d = state.draft;
    const isRust = String(st.engine || '').toLowerCase().startsWith('rust');
    const online = isGatewayConnected();
    const errCount = countErrors();

    container.innerHTML = `
      <div class="ab-studio">
        <div class="ab-hero">
          <div class="ab-hero-top">
            <div class="ab-hero-badges">
              <strong style="font-size:16px">AuraBot 原生工坊</strong>
              <span class="as-pill ${isRust ? 'ok' : (st.ok === false ? 'bad' : 'info')}">
                ${isRust ? `⚡ Rust 原生引擎 (${escapeHtml(st.engine)})` : (st.ok === false ? '控制面未就绪' : `兼容引擎 (${escapeHtml(st.engine || 'standby')})`)}
              </span>
              <span class="as-pill ${online ? 'ok' : 'warn'}">
                <span class="as-dot ${online ? 'ok pulse' : 'warn'}"></span>
                ${online ? 'OneBot 在线' : 'OneBot 待命'}
              </span>
              <span class="as-pill ${(st.outboxDepth || 0) > 0 ? 'warn' : 'info'}">Outbox ${st.outboxDepth ?? 0}</span>
              ${errCount > 0 ? `<button type="button" class="as-pill bad" style="cursor:pointer" data-ab-act="jump-errors">报错 ${errCount} 条 · 查看日志</button>` : ''}
            </div>
            <div class="ab-hero-switches">
              <button type="button" class="as-btn as-btn-sm ${state.group === 'wizard' || needsOnboarding() ? 'as-btn-primary' : 'as-btn-ghost'}" data-ab-act="open-wizard">${state.group === 'wizard' ? '新手引导向导 (进行中)' : '新手引导向导'}</button>
              <label class="ab-sw-pill"><input type="checkbox" data-quick-toggle="enabled"${d.enabled ? ' checked' : ''}${!state.configHydrated ? ' disabled' : ''}> 总开关</label>
              <label class="ab-sw-pill"><input type="checkbox" data-quick-toggle="dryRun"${d.dryRun ? ' checked' : ''}${!state.configHydrated ? ' disabled' : ''}> 试运行</label>
              <label class="ab-sw-pill"><input type="checkbox" data-quick-toggle="debug"${d.debug ? ' checked' : ''}${!state.configHydrated ? ' disabled' : ''}> 调试模式</label>
              <button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="refresh">${state.loading ? '刷新中…' : '刷新状态'}</button>
            </div>
          </div>
          <div class="ab-cfg-path-bar">
            <span>权威配置文件路径 (<code>configPath</code>)：<code>${escapeHtml(state.configPath || '（等待 Rust 控制面返回）')}</code></span>
            <span style="font-size:11.5px;color:var(--text-muted)">单一真相通道：<code>/api/aurabot/rust/api/*</code> · 零明文凭据</span>
          </div>
        </div>

        ${state.notice ? `
          <div class="ab-notice ${state.notice.level}">
            <span>${escapeHtml(state.notice.text)}</span>
            <button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="dismiss-notice">关闭</button>
          </div>
        ` : ''}

        <div class="ab-shell">
          <nav class="ab-sidebar" aria-label="AuraBot 工坊分组">
            <div class="ab-nav-section-title">快速上手</div>
            ${QUICK_GROUPS.map((g) => `
              <button type="button" class="ab-nav-btn${state.group === g.id ? ' active' : ''}" data-ab-group="${g.id}">
                <div>
                  <div>${escapeHtml(g.label)}</div>
                  <span class="ab-nav-sub">${escapeHtml(g.sub)}</span>
                </div>
              </button>
            `).join('')}
            <div class="ab-nav-divider"></div>
            <button type="button" class="ab-nav-collapse-btn" data-ab-act="toggle-advanced">
              <span>进阶工坊 (${ADVANCED_GROUPS.length} 组)</span>
              <span>${state.advancedExpanded ? '收起 ▲' : '展开 ▼'}</span>
            </button>
            ${state.advancedExpanded ? ADVANCED_GROUPS.map((g) => `
              <button type="button" class="ab-nav-btn${state.group === g.id ? ' active' : ''}" data-ab-group="${g.id}">
                <div>
                  <div>${escapeHtml(g.label)}</div>
                  <span class="ab-nav-sub">${escapeHtml(g.sub)}</span>
                </div>
              </button>
            `).join('') : ''}
          </nav>

          <div class="ab-content">
            ${renderGroupContent()}
            ${state.dirty ? `
              <div class="ab-dirty-bar">
                <div>
                  <strong style="font-size:13px;color:var(--status-warn)">有未保存的配置更改</strong>
                  <div style="font-size:11.5px;color:var(--text-muted)">点击「保存生效」将写盘至权威配置路径并实时热生效</div>
                </div>
                <div style="display:flex;gap:8px">
                  <button type="button" class="as-btn as-btn-ghost" data-ab-act="discard">放弃更改</button>
                  <button type="button" class="as-btn as-btn-primary" data-ab-act="save-all"${(state.saving || !state.configHydrated) ? ' disabled' : ''}>${state.saving ? '保存中…' : '保存生效'}</button>
                </div>
              </div>
            ` : ''}
          </div>
        </div>
      </div>
    `;
  }

  function onClick(ev) {
    const grpBtn = ev.target.closest('button[data-ab-group]');
    if (grpBtn) {
      const g = grpBtn.dataset.abGroup;
      if (g === 'wizard') openWizard(state.wizardStep);
      else {
        state.group = g;
        if (ADVANCED_GROUPS.some((x) => x.id === g)) state.advancedExpanded = true;
        render();
      }
      return;
    }
    const wizStepBtn = ev.target.closest('[data-wiz-step]');
    if (wizStepBtn) {
      state.wizardStep = Math.max(0, Math.min(3, Number(wizStepBtn.dataset.wizStep) || 0));
      render();
      return;
    }
    const wizGwBtn = ev.target.closest('[data-wiz-gateway]');
    if (wizGwBtn) {
      state.draft.gateway = wizGwBtn.dataset.wizGateway === 'onebot' ? 'onebot' : 'snowluma';
      state.dirty = true;
      render();
      return;
    }
    const wizModelBtn = ev.target.closest('[data-wiz-model]');
    if (wizModelBtn) {
      const custom = wizModelBtn.dataset.wizModel === 'custom';
      state.wizardModelCustom = custom;
      if (!custom) {
        state.draft.model.provider = '';
        state.draft.model.model = '';
        state.draft.model.baseUrl = '';
        state.dirty = true;
      }
      render();
      return;
    }
    const wizPersonaBtn = ev.target.closest('[data-wiz-persona]');
    if (wizPersonaBtn) {
      state.draft.persona.current = wizPersonaBtn.dataset.wizPersona || 'default';
      state.dirty = true;
      render();
      return;
    }
    const wizPresetBtn = ev.target.closest('[data-wiz-group-preset]');
    if (wizPresetBtn) {
      applyGroupPreset(Number(wizPresetBtn.dataset.wizGroupPreset) || 0);
      return;
    }
    const logBtn = ev.target.closest('button[data-log-filter]');
    if (logBtn) {
      state.logFilter = logBtn.dataset.logFilter || 'all';
      render();
      return;
    }
    const modReloadBtn = ev.target.closest('button[data-ab-reload-mod]');
    if (modReloadBtn) {
      reloadModules(modReloadBtn.dataset.abReloadMod || '');
      return;
    }
    const actEl = ev.target.closest('[data-ab-act]');
    if (!actEl) return;
    const act = actEl.dataset.abAct;
    if (act === 'refresh') loadAll(false);
    else if (act === 'dismiss-notice') clearNotice();
    else if (act === 'dismiss-welcome') {
      state.welcomeDismissed = true;
      render();
    } else if (act === 'toggle-advanced') {
      state.advancedExpanded = !state.advancedExpanded;
      render();
    } else if (act === 'open-wizard') {
      openWizard(isGatewayConnected() ? 1 : 0);
    } else if (act === 'open-wizard-step2') {
      openWizard(1);
    } else if (act === 'probe-gateway') {
      runProbe(false);
    } else if (act === 'autofill-bot-qq') {
      autofillBotQqFromConnected();
    } else if (act === 'save-identity') {
      saveIdentityOnly();
    } else if (act === 'snowluma-restart') {
      restartSnowluma();
    } else if (act === 'wiz-prev') {
      state.wizardStep = Math.max(0, state.wizardStep - 1);
      render();
    } else if (act === 'wiz-next-skip') {
      state.wizardStep = Math.min(3, state.wizardStep + 1);
      render();
    } else if (act === 'wiz-next') {
      if (state.wizardStep === 1) {
        saveIdentityOnly().then((ok) => {
          if (ok) {
            state.wizardStep = 2;
            render();
          }
        });
      } else {
        const go = () => {
          state.wizardStep = Math.min(3, state.wizardStep + 1);
          render();
        };
        if (state.dirty) saveDraftConfig(null, '当前步骤配置已保存').then((ok) => { if (ok) go(); });
        else go();
      }
    } else if (act === 'wiz-save-only') {
      state.draft.setupDone = true;
      saveDraftConfig(null, '引导配置已保存').then((ok) => {
        if (ok) {
          state.group = 'core';
          render();
        }
      });
    } else if (act === 'wiz-finish') {
      finishWizardAndConnect();
    } else if (act === 'jump-errors') {
      state.advancedExpanded = true;
      state.group = 'ops';
      state.logFilter = 'error';
      render();
    } else if (act === 'goto-qq' && typeof onNavigateQqConnect === 'function') {
      onNavigateQqConnect();
    } else if (act === 'discard') {
      state.draft = deepClone(state.baseConfig);
      state.dirty = false;
      toast('已放弃未保存更改', 'info');
      render();
    } else if (act === 'save-all') {
      saveDraftConfig();
    } else if (act === 'save-group') {
      saveGroupPolicy();
    } else if (act === 'save-title-filter') {
      saveTitleFilter();
    } else if (act === 'save-persona') {
      savePersona();
    } else if (act === 'run-sim') {
      runSimulate();
    } else if (act === 'clear-logs') {
      clearLogs();
    } else if (act === 'snowluma-start') {
      triggerSnowlumaAction('start');
    } else if (act === 'snowluma-stop') {
      triggerSnowlumaAction('stop');
    } else if (act === 'snowluma-attach') {
      triggerSnowlumaAction('attach');
    } else if (act === 'tts-test') {
      testVoiceTts();
    } else if (act === 'test-send') {
      runTestSend();
    } else if (act === 'load-stickers') {
      loadStickers();
    } else if (act === 'load-modules') {
      loadModules();
    } else if (act === 'reload-modules') {
      reloadModules('');
    } else if (act === 'load-mood') {
      loadMood();
    } else if (act === 'load-diary') {
      loadDiary();
    } else if (act === 'reload-config') {
      reloadConfigFromDisk();
    } else if (act === 'backup') {
      triggerBackup();
    }
  }

  function onInputOrChange(ev) {
    const target = ev.target;
    if (!target) return;

    if (target.dataset && target.dataset.quickToggle) {
      if (ev.type === 'change') {
        saveQuickToggle(target.dataset.quickToggle, Boolean(target.checked));
      }
      return;
    }

    if (target.id === 'abPersonaSelect' && ev.type === 'change') {
      const selId = target.value;
      const found = state.personas.find((p) => String(p.id || '') === selId)
        || state.personas.find((p) => String(p.name || '') === selId);
      state.selectedPersonaId = found ? String(found.id || selId) : selId;
      state.selectedPersona = found ? String(found.name || found.id || selId) : selId;
      state.personaTags = found && Array.isArray(found.tags) ? found.tags.slice() : [];
      state.personaContent = found ? String(found.body ?? found.content ?? found.prompt ?? found.text ?? '') : '';
      render();
      return;
    }
    if (target.id === 'abPersonaName') {
      state.selectedPersona = target.value;
      return;
    }
    if (target.id === 'abPersonaContent') {
      state.personaContent = target.value;
      return;
    }
    if (target.id === 'abSimScene') { state.simInput.scene = target.value; return; }
    if (target.id === 'abSimGroup') { state.simInput.groupId = target.value; return; }
    if (target.id === 'abSimTitle') { state.simInput.senderTitle = target.value; return; }
    if (target.id === 'abSimMentioned') { state.simInput.mentioned = Boolean(target.checked); return; }
    if (target.id === 'abSimText') { state.simInput.text = target.value; return; }
    if (target.id === 'abTtsTestText') { state.ttsTestText = target.value; return; }
    if (target.id === 'abTestSendType') { state.testSendInput.targetType = target.value; return; }
    if (target.id === 'abTestSendTarget') { state.testSendInput.targetId = target.value; return; }
    if (target.id === 'abTestSendImage') { state.testSendInput.imageBase64 = target.value; return; }
    if (target.id === 'abTestSendText') { state.testSendInput.text = target.value; return; }
    if (target.id === 'abTestSendAllowGroupImg') { state.testSendInput.allowGroupImage = Boolean(target.checked); return; }
    if (target.id === 'abGroupQuietHours') {
      const nums = splitList(target.value).map((n) => parseInt(n, 10)).filter((n) => Number.isFinite(n) && n >= 0 && n <= 23);
      if (nums.length >= 2) {
        state.draft.group.quietHours = [nums[0], nums[1]];
        state.dirty = true;
      }
      return;
    }
    if (target.id === 'abGroupOverrides') {
      state.groupOverridesText = target.value;
      const errEl = container.querySelector('#abGroupOverridesErr');
      try {
        const parsed = JSON.parse(target.value || '{}');
        if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
          state.draft.group.overrides = parsed;
          state.groupOverridesError = '';
          if (errEl) { errEl.textContent = ''; errEl.style.display = 'none'; }
          state.dirty = true;
        } else {
          state.groupOverridesError = 'group.overrides 必须是 JSON 对象（例如 {"123456":{...}}），当前改动未写入草稿';
          if (errEl) { errEl.textContent = state.groupOverridesError; errEl.style.display = 'block'; }
        }
      } catch {
        state.groupOverridesError = 'JSON 语法无效，当前改动未写入草稿，请修正后再保存';
        if (errEl) { errEl.textContent = state.groupOverridesError; errEl.style.display = 'block'; }
      }
      return;
    }

    const bindPath = target.dataset && target.dataset.bind;
    if (!bindPath) return;
    const dtype = target.dataset.type || 'string';
    let val;
    if (dtype === 'bool') val = Boolean(target.checked);
    else if (dtype === 'int') val = parseInt(target.value, 10) || 0;
    else if (dtype === 'float') val = parseFloat(target.value) || 0;
    else if (dtype === 'list') val = splitList(target.value);
    else val = target.value;

    setByPath(state.draft, bindPath, val);
    if (!state.dirty) {
      state.dirty = true;
      // 仅在首次变脏时增量补出底部保存条，不整屏重建打断当前输入焦点
      const contentEl = container.querySelector('.ab-content');
      if (contentEl && !contentEl.querySelector('.ab-dirty-bar')) {
        const bar = document.createElement('div');
        bar.className = 'ab-dirty-bar';
        bar.innerHTML = `
          <div>
            <strong style="font-size:13px;color:var(--status-warn)">有未保存的配置更改</strong>
            <div style="font-size:11.5px;color:var(--text-muted)">点击「保存生效」将写盘至权威配置路径并实时热生效</div>
          </div>
          <div style="display:flex;gap:8px">
            <button type="button" class="as-btn as-btn-ghost" data-ab-act="discard">放弃更改</button>
            <button type="button" class="as-btn as-btn-primary" data-ab-act="save-all">保存生效</button>
          </div>
        `;
        contentEl.appendChild(bar);
      }
    }
  }

  container.addEventListener('click', onClick);
  container.addEventListener('input', onInputOrChange);
  container.addEventListener('change', onInputOrChange);

  render();
  loadAll(false);

  return {
    refresh: () => loadAll(true),
    openWizard: (step = 0) => openWizard(step),
    destroy: () => {
      container.removeEventListener('click', onClick);
      container.removeEventListener('input', onInputOrChange);
      container.removeEventListener('change', onInputOrChange);
    },
  };
}
