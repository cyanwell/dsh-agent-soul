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
.ab-nav-sub { font-size: 10.5px; color: var(--text-muted); font-weight: 400; display: block; margin-top: 2px; }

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

@media (max-width: 900px) {
  .ab-shell { grid-template-columns: 1fr; }
  .ab-sidebar { position: static; flex-direction: row; flex-wrap: wrap; }
  .ab-nav-btn { width: auto; flex: 1 1 130px; }
  .ab-nav-sub { display: none; }
}
`;

const GROUPS = [
  { id: 'core', label: '1 · 运行与连接', sub: '总览仪盘 · 网关与 QQ 打通' },
  { id: 'persona', label: '2 · 人格与群防', sub: '人格卡 · 群聊策略 · 头衔过滤' },
  { id: 'model', label: '3 · 模型与表达', sub: '对话/识图 · 语音 ASR · 生图' },
  { id: 'social', label: '4 · 社交与生活', sub: '空间日记 · 主动搭话 · B站翻唱' },
  { id: 'sim', label: '5 · 扩展与模拟', sub: '本地槽位 · 离线推演模拟器' },
  { id: 'ops', label: '6 · 观测与安全', sub: '实时日志 · 红线自检 · 快照备份' },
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

function normalizeConfigView(raw) {
  const c = (raw && raw.config && typeof raw.config === 'object') ? raw.config : (raw && typeof raw === 'object' ? raw : {});
  return {
    enabled: Boolean(c.enabled),
    dryRun: Boolean(c.dryRun),
    debug: Boolean(c.debug),
    botQQ: String(c.botQQ || c.botQq || ''),
    ownerQQ: String(c.ownerQQ || c.ownerQq || ''),
    ownerName: String(c.ownerName || '主人'),
    ownerLevel: String(c.ownerLevel || 'full'),
    gateway: String(c.gateway || 'snowluma'),
    safeMode: Boolean(c.safeMode),
    longTasks: Boolean(c.longTasks),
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
      interjectChance: Number((c.group && c.group.interjectChance) ?? 0.15),
      cooldownSec: Number((c.group && c.group.cooldownSec) ?? 90),
      maxPerHour: Number((c.group && c.group.maxPerHour) ?? 6),
      quietHours: Array.isArray(c.group && c.group.quietHours) && c.group.quietHours.length >= 2 ? c.group.quietHours : [1, 8],
      engageSec: Number((c.group && c.group.engageSec) ?? 0),
      burstMax: Number((c.group && c.group.burstMax) ?? 8),
      burstWindowSec: Number((c.group && c.group.burstWindowSec) ?? 120),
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
      vision: String((c.model && c.model.vision) || 'auto'),
    },
    visionModel: {
      provider: String((c.visionModel && c.visionModel.provider) || ''),
      model: String((c.visionModel && c.visionModel.model) || ''),
      baseUrl: String((c.visionModel && c.visionModel.baseUrl) || ''),
    },
    compactionThreshold: Number(c.compactionThreshold ?? 0.8),
    deepseekOffpeakSaver: Boolean(c.deepseekOffpeakSaver),
    voice: {
      enabled: c.voice ? c.voice.enabled !== false : true,
      engine: String((c.voice && c.voice.engine) || 'auto'),
      voice: String((c.voice && c.voice.voice) || 'zh-CN-XiaoyiNeural'),
      rate: String((c.voice && c.voice.rate) || '+0%'),
      pitch: String((c.voice && c.voice.pitch) || '+0Hz'),
      asr: c.voice ? c.voice.asr !== false : true,
      autoChance: Number((c.voice && c.voice.autoChance) ?? 0.15),
    },
    imageGen: {
      enabled: Boolean(c.imageGen && c.imageGen.enabled),
      provider: String((c.imageGen && c.imageGen.provider) || 'openai'),
      model: String((c.imageGen && c.imageGen.model) || ''),
      size: String((c.imageGen && c.imageGen.size) || '1024x1024'),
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
      qzoneSocialEnabled: c.diary ? c.diary.qzoneSocialEnabled !== false : true,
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
      tier: String((c.outboundPolicy && c.outboundPolicy.tier) || 'pass'),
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
    loading: true,
    saving: false,
    dirty: false,
    status: null,
    configPath: '',
    baseConfig: normalizeConfigView({}),
    draft: normalizeConfigView({}),
    personas: [],
    selectedPersona: '',
    personaContent: '',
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

  function setNotice(text, level = 'ok') {
    state.notice = { text, level };
    render();
  }

  function clearNotice() {
    state.notice = null;
    render();
  }

  async function loadAll(silent = false) {
    state.loading = true;
    if (!silent) render();
    const [st, cfgRes, perRes, usageRes, logsRes] = await Promise.all([
      apiGet('/api/aurabot/rust/status', { timeoutMs: 6000 }),
      apiGet('/api/aurabot/rust/api/config', { timeoutMs: 6000 }),
      apiGet('/api/aurabot/rust/api/personas', { timeoutMs: 6000 }),
      apiGet('/api/aurabot/rust/api/usage', { timeoutMs: 6000 }),
      apiGet('/api/aurabot/rust/api/logs?limit=160', { timeoutMs: 6000 }),
    ]);

    state.status = st && st.ok !== false ? st : { ok: false, error: (st && st.error) || 'Rust AuraBot 控制面暂未就绪' };
    if (cfgRes && cfgRes.ok !== false) {
      state.configPath = String(cfgRes.configPath || (st && st.configPath) || '');
      const norm = normalizeConfigView(cfgRes);
      state.baseConfig = deepClone(norm);
      if (!state.dirty) {
        state.draft = deepClone(norm);
      }
    } else if (st && st.configPath) {
      state.configPath = String(st.configPath);
    }

    if (perRes && perRes.ok !== false) {
      const list = Array.isArray(perRes.personas) ? perRes.personas : (Array.isArray(perRes.items) ? perRes.items : []);
      state.personas = list;
      if (!state.selectedPersona && list.length) {
        const first = list[0];
        state.selectedPersona = String(first.name || first.id || 'default');
        state.personaContent = String(first.content || first.prompt || first.text || '');
      }
    }
    if (usageRes && usageRes.ok !== false) {
      state.usage = usageRes;
    }
    if (logsRes && logsRes.ok !== false) {
      const items = Array.isArray(logsRes.runtimeLogs)
        ? logsRes.runtimeLogs
        : (Array.isArray(logsRes.logs) ? logsRes.logs : (Array.isArray(logsRes.items) ? logsRes.items : []));
      state.logs = items;
    }

    state.loading = false;
    render();
  }

  async function saveDraftConfig(overridePatch = null, successPrefix = '配置已落盘生效') {
    if (state.saving) return;
    state.saving = true;
    render();
    try {
      const payload = overridePatch || state.draft;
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
        state.draft = deepClone(norm);
      } else if (!overridePatch) {
        state.baseConfig = deepClone(state.draft);
      }
      if (!overridePatch) state.dirty = false;
      const pathTip = state.configPath ? ` · 权威路径：${state.configPath}` : '';
      setNotice(`✓ ${successPrefix}${pathTip}`, 'ok');
      toast(successPrefix, 'ok', 2600);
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

  async function saveQuickToggle(key, nextVal) {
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
    const res = await apiPost('/api/aurabot/rust/api/groups/policy', state.draft.group, { timeoutMs: 10000 });
    if (!res || res.ok === false) {
      const errMsg = (res && res.error) || '群聊策略保存失败';
      setNotice(`群聊策略保存失败（草稿已保留）：${errMsg}`, 'bad');
      toast(errMsg, 'bad');
      return;
    }
    if (res.configPath) state.configPath = String(res.configPath);
    state.baseConfig.group = deepClone(state.draft.group);
    setNotice(`✓ 群聊防刷屏与追聊策略已落盘${state.configPath ? ` · ${state.configPath}` : ''}`, 'ok');
    toast('群聊策略已保存', 'ok');
  }

  async function saveTitleFilter() {
    const res = await apiPost('/api/aurabot/rust/api/title-filter', state.draft.titleFilter, { timeoutMs: 10000 });
    if (!res || res.ok === false) {
      const errMsg = (res && res.error) || '头衔过滤规则保存失败';
      setNotice(`头衔过滤保存失败（草稿已保留）：${errMsg}`, 'bad');
      toast(errMsg, 'bad');
      return;
    }
    if (res.configPath) state.configPath = String(res.configPath);
    state.baseConfig.titleFilter = deepClone(state.draft.titleFilter);
    setNotice(`✓ 鱼头衔双冷却防护规则已落盘${state.configPath ? ` · ${state.configPath}` : ''}`, 'ok');
    toast('头衔防护规则已保存', 'ok');
  }

  async function savePersona() {
    const name = String(state.selectedPersona || '').trim();
    if (!name) {
      toast('请先输入或选择人格名称', 'warn');
      return;
    }
    const res = await apiPost('/api/aurabot/rust/api/personas', {
      name,
      content: state.personaContent,
      activate: true,
    }, { timeoutMs: 10000 });
    if (!res || res.ok === false) {
      const errMsg = (res && res.error) || '保存人格卡失败';
      setNotice(`人格卡保存失败：${errMsg}`, 'bad');
      toast(errMsg, 'bad');
      return;
    }
    state.draft.persona.current = name;
    setNotice(`✓ 人格卡「${name}」已保存并激活`, 'ok');
    toast(`人格卡「${name}」已保存`, 'ok');
    await loadAll(true);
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

  async function triggerSnowlumaAction(start) {
    const actionPath = start ? '/aurabot/api/snowluma/start' : '/aurabot/api/snowluma/stop';
    setNotice(start ? '正在启动 SnowLuma 网关…' : '正在停止 SnowLuma 网关…', 'info');
    try {
      const res = await apiPost(actionPath, {}, { timeoutMs: 18000 });
      if (!res || res.ok === false) {
        const errMsg = (res && (res.error || res.message)) || (start ? '启动 SnowLuma 失败' : '停止 SnowLuma 失败');
        setNotice(errMsg, 'bad');
        toast(errMsg, 'bad', 3800);
        return;
      }
      const okMsg = res.message || (start ? 'SnowLuma 网关已触发启动' : 'SnowLuma 网关已停止');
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
    return state.logs.filter((l) => String(l.level || '').toLowerCase() === 'error').length;
  }

  function renderGroupContent() {
    const d = state.draft;
    const st = state.status || {};
    const usage = state.usage || {};
    const todayU = usage.today || usage.summary || st.usage || {};

    if (state.group === 'core') {
      const slStat = (st.snowluma && typeof st.snowluma === 'object') ? st.snowluma : {};
      const slRunning = Boolean(slStat.running);
      const slInstalled = slStat.installed === true || Boolean(d.snowluma.dir);
      const slStatusText = slRunning
        ? (slStat.attached ? 'SnowLuma 运行中（已附着）' : 'SnowLuma 运行中')
        : (slInstalled ? 'SnowLuma 已配置 · 未运行' : 'SnowLuma 未检出目录');
      const slPillCls = slRunning ? 'ok' : (slInstalled ? 'warn' : 'info');

      return `
        <div class="ab-kpi-grid">
          <div class="ab-kpi"><div class="ab-kpi-k">今日调用次数</div><div class="ab-kpi-v">${formatNum(todayU.totalCalls || 0)}</div></div>
          <div class="ab-kpi"><div class="ab-kpi-k">今日 Token 消耗</div><div class="ab-kpi-v">${formatNum(todayU.totalTokens || 0)}</div></div>
          <div class="ab-kpi"><div class="ab-kpi-k">白名单群聊 / 活跃会话</div><div class="ab-kpi-v">${st.allowedGroupsCount ?? d.allow.groups.length} / ${st.activeSessions ?? 0}</div></div>
          <div class="ab-kpi"><div class="ab-kpi-k">Outbox 队列深度</div><div class="ab-kpi-v">${st.outboxDepth ?? 0}</div></div>
        </div>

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
              ${onNavigateQqConnect ? '<button type="button" class="as-btn as-btn-sm as-btn-primary" data-ab-act="goto-qq">前往 QQ 一键打通 →</button>' : '<a class="as-btn as-btn-sm as-btn-primary" href="/events#qq-connect">前往 QQ 一键打通 →</a>'}
            </div>
          </div>
          <div class="ab-form-grid">
            <div class="as-field">
              <label class="as-label">机器人 QQ 号 (botQQ)</label>
              <input class="as-input" data-bind="botQQ" value="${escapeHtml(d.botQQ)}" placeholder="例如 123456789">
            </div>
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
            <label class="ab-chk"><input type="checkbox" data-bind="longTasks" data-type="bool"${d.longTasks ? ' checked' : ''}> 允许长任务执行</label>
            <label class="ab-chk"><input type="checkbox" data-bind="safeMode" data-type="bool"${d.safeMode ? ' checked' : ''}> 安全模式 (Safe Mode)</label>
          </div>
        </div>
      `;
    }

    if (state.group === 'persona') {
      const personaOpts = state.personas.length
        ? state.personas.map((p) => {
            const nm = String(p.name || p.id || 'default');
            return `<option value="${escapeHtml(nm)}"${nm === state.selectedPersona ? ' selected' : ''}>${escapeHtml(nm)}</option>`;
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
      return `
        <div class="as-card">
          <div class="as-card-header"><h3 class="as-card-title">主对话与独立识图模型</h3></div>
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
              <label class="as-label">识图模式 (model.vision)</label>
              <select class="as-select" data-bind="model.vision">
                ${['auto', 'native', 'slot', 'off'].map((v) => `<option value="${v}"${d.model.vision === v ? ' selected' : ''}>${v}</option>`).join('')}
              </select>
            </div>
            <div class="as-field">
              <label class="as-label">独立识图模型 (visionModel.model)</label>
              <input class="as-input as-mono" data-bind="visionModel.model" value="${escapeHtml(d.visionModel.model)}" placeholder="可选独立 VLM">
            </div>
            <div class="as-field">
              <label class="as-label">压缩水位阈值 (0.4-0.95)</label>
              <input class="as-input" type="number" step="0.05" min="0.4" max="0.95" data-bind="compactionThreshold" data-type="float" value="${d.compactionThreshold}">
            </div>
          </div>
          <div class="ab-chk-grid" style="margin-top:8px">
            <label class="ab-chk"><input type="checkbox" data-bind="deepseekOffpeakSaver" data-type="bool"${d.deepseekOffpeakSaver ? ' checked' : ''}> DeepSeek 谷时省钱策略</label>
          </div>
        </div>

        <div class="as-card">
          <div class="as-card-header"><h3 class="as-card-title">语音合成 (TTS) 与 ASR</h3></div>
          <div class="ab-chk-grid">
            <label class="ab-chk"><input type="checkbox" data-bind="voice.enabled" data-type="bool"${d.voice.enabled ? ' checked' : ''}> 启用语音表达</label>
            <label class="ab-chk"><input type="checkbox" data-bind="voice.asr" data-type="bool"${d.voice.asr ? ' checked' : ''}> 启用收到语音自动转文字 (ASR)</label>
          </div>
          <div class="ab-form-grid" style="margin-top:8px">
            <div class="as-field">
              <label class="as-label">TTS 引擎</label>
              <select class="as-select" data-bind="voice.engine">
                ${['auto', 'edge', 'breezeblue', 'cosyvoice', 'gptsovits', 'minimax', 'fish', 'volcano'].map((eg) => `<option value="${eg}"${d.voice.engine === eg ? ' selected' : ''}>${eg}</option>`).join('')}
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
          </div>
        </div>

        <div class="as-card">
          <div class="as-card-header"><h3 class="as-card-title">生图与表情包策略</h3></div>
          <div class="ab-chk-grid">
            <label class="ab-chk"><input type="checkbox" data-bind="imageGen.enabled" data-type="bool"${d.imageGen.enabled ? ' checked' : ''}> 启用生图能力</label>
            <label class="ab-chk"><input type="checkbox" data-bind="imageGen.ownerOnly" data-type="bool"${d.imageGen.ownerOnly ? ' checked' : ''}> 仅主人可用生图</label>
            <label class="ab-chk"><input type="checkbox" data-bind="imageGen.fileFirstOver1mb" data-type="bool"${d.imageGen.fileFirstOver1mb ? ' checked' : ''}> >1MB 大图优先 file:/// 发送</label>
            <label class="ab-chk"><input type="checkbox" data-bind="stickers.enabled" data-type="bool"${d.stickers.enabled ? ' checked' : ''}> 启用表情包库</label>
            <label class="ab-chk"><input type="checkbox" data-bind="stickers.collect" data-type="bool"${d.stickers.collect ? ' checked' : ''}> 自动收藏表情</label>
          </div>
          <div class="ab-form-grid" style="margin-top:8px">
            <div class="as-field"><label class="as-label">生图模型</label><input class="as-input as-mono" data-bind="imageGen.model" value="${escapeHtml(d.imageGen.model)}"></div>
            <div class="as-field"><label class="as-label">默认尺寸</label><input class="as-input as-mono" data-bind="imageGen.size" value="${escapeHtml(d.imageGen.size)}"></div>
            <div class="as-field"><label class="as-label">群生图冷却 (秒)</label><input class="as-input" type="number" data-bind="imageGen.groupCooldownSec" data-type="int" value="${d.imageGen.groupCooldownSec}"></div>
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
            <label class="ab-chk"><input type="checkbox" data-bind="diary.qzoneSocialEnabled" data-type="bool"${d.diary.qzoneSocialEnabled ? ' checked' : ''}> 启用空间好友动态互动</label>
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
                ${['pass', 'audit', 'hold', 'block'].map((t) => `<option value="${t}"${d.outboundPolicy.tier === t ? ' selected' : ''}>${t}</option>`).join('')}
              </select>
            </div>
          </div>
        </div>

        <div class="as-card">
          <div class="as-card-header">
            <h3 class="as-card-title">B 站自动值守与 AI 翻唱</h3>
            <span class="as-pill ${d.bili.sessdataSet ? 'ok' : 'info'}">${d.bili.sessdataSet ? 'Cookie 已脱敏配置' : '未配 Cookie'}</span>
          </div>
          <div class="ab-chk-grid">
            <label class="ab-chk"><input type="checkbox" data-bind="bili.enabled" data-type="bool"${d.bili.enabled ? ' checked' : ''}> 启用 B 站值守</label>
            <label class="ab-chk"><input type="checkbox" data-bind="bili.autoBrowse" data-type="bool"${d.bili.autoBrowse ? ' checked' : ''}> 自动浏览推荐</label>
            <label class="ab-chk"><input type="checkbox" data-bind="bili.shareToOwner" data-type="bool"${d.bili.shareToOwner ? ' checked' : ''}> 发现好视频分享给主人</label>
            <label class="ab-chk"><input type="checkbox" data-bind="song.enabled" data-type="bool"${d.song.enabled ? ' checked' : ''}> 启用 AI 翻唱</label>
            <label class="ab-chk"><input type="checkbox" data-bind="song.ownerOnly" data-type="bool"${d.song.ownerOnly ? ' checked' : ''}> 翻唱仅主人可用</label>
          </div>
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
      const lv = String(item.level || '').toLowerCase();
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
                const lv = String(l.level || 'info').toLowerCase();
                const cls = lv.includes('err') ? 'error' : (lv.includes('warn') ? 'warn' : 'info');
                const ts = l.ts ? String(l.ts).replace('T', ' ').slice(0, 19) : '';
                return `<div class="ab-log-row ${cls}">[${escapeHtml(ts)}][${escapeHtml(String(l.level || 'INFO').toUpperCase())}]${l.module ? `[${escapeHtml(l.module)}]` : ''} ${escapeHtml(l.message || JSON.stringify(l))}</div>`;
              }).join('')
            : '<div class="as-empty" style="padding:18px">当前筛选级别下暂无运行日志。</div>'}
        </div>
      </div>

      <div class="as-card">
        <div class="as-card-header">
          <h3 class="as-card-title">安全边界与脱敏快照备份</h3>
          <button type="button" class="as-btn as-btn-sm as-btn-primary" data-ab-act="backup">一键导出脱敏快照 (POST /backup)</button>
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
    const online = Boolean(st.online);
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
              <label class="ab-sw-pill"><input type="checkbox" data-quick-toggle="enabled"${d.enabled ? ' checked' : ''}> 总开关</label>
              <label class="ab-sw-pill"><input type="checkbox" data-quick-toggle="dryRun"${d.dryRun ? ' checked' : ''}> 试运行</label>
              <label class="ab-sw-pill"><input type="checkbox" data-quick-toggle="debug"${d.debug ? ' checked' : ''}> 调试模式</label>
              <button type="button" class="as-btn as-btn-sm as-btn-ghost" data-ab-act="refresh">${state.loading ? '刷新中…' : '刷新状态'}</button>
            </div>
          </div>
          <div class="ab-cfg-path-bar">
            <span>权威配置文件路径 (<code>configPath</code>)：<code>${escapeHtml(state.configPath || '（等待 Rust 控制面返回）')}</code></span>
            <span style="font-size:11px;color:var(--text-muted)">单一真相通道：<code>/api/aurabot/rust/api/*</code> · 零明文凭据</span>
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
            ${GROUPS.map((g) => `
              <button type="button" class="ab-nav-btn${state.group === g.id ? ' active' : ''}" data-ab-group="${g.id}">
                <div>
                  <div>${escapeHtml(g.label)}</div>
                  <span class="ab-nav-sub">${escapeHtml(g.sub)}</span>
                </div>
              </button>
            `).join('')}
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
                  <button type="button" class="as-btn as-btn-primary" data-ab-act="save-all"${state.saving ? ' disabled' : ''}>${state.saving ? '保存中…' : '保存生效'}</button>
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
      state.group = grpBtn.dataset.abGroup;
      render();
      return;
    }
    const logBtn = ev.target.closest('button[data-log-filter]');
    if (logBtn) {
      state.logFilter = logBtn.dataset.logFilter || 'all';
      render();
      return;
    }
    const actEl = ev.target.closest('[data-ab-act]');
    if (!actEl) return;
    const act = actEl.dataset.abAct;
    if (act === 'refresh') loadAll(false);
    else if (act === 'dismiss-notice') clearNotice();
    else if (act === 'jump-errors') {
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
      triggerSnowlumaAction(true);
    } else if (act === 'snowluma-stop') {
      triggerSnowlumaAction(false);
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
      const selName = target.value;
      state.selectedPersona = selName;
      const found = state.personas.find((p) => String(p.name || p.id) === selName);
      state.personaContent = found ? String(found.content || found.prompt || found.text || '') : '';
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
    destroy: () => {
      container.removeEventListener('click', onClick);
      container.removeEventListener('input', onInputOrChange);
      container.removeEventListener('change', onInputOrChange);
    },
  };
}
