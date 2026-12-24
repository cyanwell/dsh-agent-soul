// src/web/notify-settings.js —— 设置页「提示音与语音播报」一节（ES 模块，渲染进 settings.html 的 #sec-notify）。
//
// ★ 和页面上 config.json 那一大张表是两回事：这一节走 /api/notify/config，改一项存一项、立刻生效、不用重启；
//   所以不进底部的「原子保存」栏，每个控件在 change 时自己保存，结果写在本节底部的状态行里。
// ★ 语音接口密钥只写不读：输入框永远是空的，只显示「已保存 / 未保存」和来源。
// ★ 放在 src/web 顶层（不放 shared/）：发版的 htmlpatch 只收 src/web 顶层文件。

import { apiGet, apiPost, apiDelete, escapeHtml, formatBytes } from '/shared/api.js';
import { toast } from '/shared/shell.js';

const host = document.getElementById('sec-notify');

const KINDS = ['attention', 'done'];
const KIND_LABEL = { attention: '需要你操作时', done: '任务完成时' };
const KIND_HINT = {
  attention: '智能体向你提问（ask_user）时立即提示；回合停下等你处理（到步数上限、反复调用被熔断、出错、超时）也提示，'
    + '太短的回合不响（人多半还盯着屏幕）。',
  done: '一轮任务正常做完时提示。回合很短（人多半还盯着屏幕）就不响；'
    + '别的智能体投进来的消息（联邦投递）触发的回合，默认做完不响。',
};
// 两张卡片各自的「最短回合时长」与说明（attention 那条只管停下待处理，提问不受它约束）
const MIN_TURN_LABEL = {
  attention: { before: '停下待处理时，回合至少', after: '秒才提示（提问一律立即提示）', title: '只管到步数上限、熔断、出错、超时停下的那种；ask_user 提问不受它约束' },
  done: { before: '回合至少', after: '秒才提示', title: '只管「任务完成」' },
};
const MODE_LABEL = { chime: '默认提示音', tts: '语音播报', phrase: '常用语音' };
const SINK_LABEL = { native: '原生端', web: '网页端', all: '两端' };
const KEY_SOURCE_LABEL = { dpapi: 'DPAPI 加密保存', env: '环境变量 AGENT_SOUL_TTS_KEY', none: '' };

const S = { cfg: null, phrases: [], voices: null, presets: null, status: null, pendingPhraseMode: {} };

const ION_AUDIO_STORAGE_KEY = 'agentsoul.ion.uiAudioConfig.v1';
const ION_AUDIO_CUES = [
  { id: 'echo_hit', label: '回声命中', motif: 'D4 → A4', durationMs: 490, cooldownMs: 3000, cueDesc: 'ECHO 检索首次命中 / 四象限证据入槽' },
  { id: 'memory_write', label: '记忆写入', motif: 'F4 → D4', durationMs: 510, cooldownMs: 4500, cueDesc: 'JOUSKA 记忆写入确认落位（整批最多一次）' },
  { id: 'stage_complete', label: '阶段完成', motif: 'D4 → F4 → A4 → D5', durationMs: 840, cooldownMs: 5000, cueDesc: '星金完成涟漪 · Epoch 压缩验真通过' },
  { id: 'task_delivered', label: '任务交付', motif: 'D4-F4-A4-C5-E5-D5', durationMs: 1560, cooldownMs: 12000, cueDesc: '主任务完整交付回执（gatesPassed: 20/20）' },
  { id: 'soft_reminder', label: '柔和提醒', motif: 'E4 → D4', durationMs: 1130, cooldownMs: 30000, cueDesc: '前景浮层柔和提醒（待确认到期）' },
];
const ION_AUDIO_DEFAULT = { enabled: false, volume: 55, focusMuted: false, dndMuted: false, duckOnTts: true };

function readIonAudioConfig() {
  const api = window.AgentSoulNotify;
  if (api && typeof api.getIonAudioConfig === 'function') return api.getIonAudioConfig();
  try {
    const raw = window.localStorage.getItem(ION_AUDIO_STORAGE_KEY);
    if (raw) {
      const p = JSON.parse(raw);
      return {
        enabled: p && p.enabled === true,
        volume: Number.isFinite(Number(p && p.volume)) ? Math.max(0, Math.min(100, Math.round(Number(p.volume)))) : 55,
        focusMuted: Boolean(p && p.focusMuted === true),
        dndMuted: Boolean(p && p.dndMuted === true),
        duckOnTts: !p || p.duckOnTts !== false,
      };
    }
  } catch { /* ignore storage restrictions */ }
  return { ...ION_AUDIO_DEFAULT };
}

function writeIonAudioConfig(patch) {
  const api = window.AgentSoulNotify;
  if (api && typeof api.setIonAudioConfig === 'function') return api.setIonAudioConfig(patch);
  const cur = readIonAudioConfig();
  const next = {
    enabled: typeof patch.enabled === 'boolean' ? patch.enabled : cur.enabled,
    volume: patch.volume !== undefined ? Math.max(0, Math.min(100, Math.round(Number(patch.volume) || 0))) : cur.volume,
    focusMuted: typeof patch.focusMuted === 'boolean' ? patch.focusMuted : cur.focusMuted,
    dndMuted: typeof patch.dndMuted === 'boolean' ? patch.dndMuted : cur.dndMuted,
    duckOnTts: typeof patch.duckOnTts === 'boolean' ? patch.duckOnTts : cur.duckOnTts,
  };
  try { window.localStorage.setItem(ION_AUDIO_STORAGE_KEY, JSON.stringify(next)); } catch { /* ignore */ }
  return next;
}

const STYLE = `
#sec-notify .nt-sub { margin: 20px 0 6px; font-size: 13.5px; font-weight: 600; color: var(--text-primary, #eef3ff); }
#sec-notify .nt-inline { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
#sec-notify .nt-num { width: 96px; }
#sec-notify .nt-range { width: min(320px, 100%); }
#sec-notify .nt-val { font-family: var(--font-mono, ui-monospace, Consolas, monospace); font-size: 12px; color: var(--text-secondary, #b2bfd6); min-width: 3.5em; }
#sec-notify .nt-events { display: grid; grid-template-columns: repeat(auto-fit, minmax(280px, 1fr)); gap: 12px; }
#sec-notify .nt-card { padding: 13px 14px; border-radius: 12px; background: rgba(11, 15, 26, 0.55); border: 1px solid var(--border-subtle, rgba(168, 198, 255, 0.14)); display: flex; flex-direction: column; gap: 9px; }
#sec-notify .nt-card-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
#sec-notify .nt-hint { font-size: 11.5px; color: var(--text-muted, #8693ad); line-height: 1.55; }
#sec-notify .nt-pane[hidden] { display: none; }
#sec-notify .nt-msg { margin-top: 14px; font-size: 12px; min-height: 1.4em; color: var(--text-muted, #8693ad); }
#sec-notify .nt-msg.ok { color: var(--status-ok, #5eead4); }
#sec-notify .nt-msg.bad { color: var(--status-bad, #f87171); }
#sec-notify .nt-add { display: grid; grid-template-columns: minmax(0, 2fr) minmax(0, 1fr) auto; gap: 8px; margin-bottom: 10px; }
#sec-notify .nt-text-cell { max-width: 280px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
#sec-notify .nt-row-acts { display: flex; gap: 4px; flex-wrap: wrap; justify-content: flex-end; }
#sec-notify .nt-ion-box { padding: 13px 14px; border-radius: 12px; background: var(--bg-surface, rgba(11, 15, 26, 0.55)); border: 1px solid var(--border-subtle, rgba(168, 198, 255, 0.14)); display: flex; flex-direction: column; gap: 10px; margin-top: 6px; }
#sec-notify .nt-ion-cues { display: grid; grid-template-columns: repeat(auto-fit, minmax(240px, 1fr)); gap: 8px; }
#sec-notify .nt-ion-cue { padding: 10px 12px; border-radius: 10px; background: var(--bg-elevated, rgba(24, 34, 58, 0.65)); border: 1px solid var(--border-subtle, rgba(168, 198, 255, 0.14)); display: flex; align-items: center; justify-content: space-between; gap: 8px; }
#sec-notify .nt-ion-cue-meta { min-width: 0; display: flex; flex-direction: column; gap: 2px; }
#sec-notify .nt-ion-cue-title { font-size: 12.5px; font-weight: 600; color: var(--text-primary, #eef3ff); }
#sec-notify .nt-ion-cue-sub { font-size: 11.5px; color: var(--text-muted, #8693ad); font-family: var(--font-mono, ui-monospace, Consolas, monospace); }
@media (max-width: 920px) { #sec-notify .nt-add { grid-template-columns: 1fr; } }
`;

const $ = (key) => host.querySelector('[data-nt="' + key + '"]');
const $$ = (sel) => Array.from(host.querySelectorAll(sel));

function msg(text, level = '') {
  const el = $('msg');
  if (!el) return;
  el.className = 'nt-msg' + (level ? ' ' + level : '');
  el.textContent = text || '';
}

function isErr(r) {
  return !r || r.ok === false;
}

function errText(r) {
  const d = r && r.data && typeof r.data === 'object' ? r.data : r;
  return (d && (d.error || d.message)) || (r && r.error) || '请求失败';
}

/** 试听 / 播放：优先用 notify-client.js 的播放器（WebAudio、按音量缩放）；没有就退回 <audio>。 */
function play(url, volume) {
  const api = window.AgentSoulNotify;
  if (api && typeof api.play === 'function') return api.play(url, volume);
  try {
    const a = new Audio(url);
    a.volume = Math.max(0, Math.min(1, Number(volume) / 100));
    return a.play().then(() => true, () => false);
  } catch {
    return Promise.resolve(false);
  }
}

function currentVolume() {
  const el = $('volume');
  return el ? Number(el.value) : (S.cfg ? S.cfg.volume : 70);
}

// ═══════════ 骨架 ═══════════
function eventCard(kind) {
  return '<div class="nt-card" data-kind="' + kind + '">'
    + '<div class="nt-card-head"><strong>' + KIND_LABEL[kind] + '</strong>'
    + '<label class="nt-inline" style="font-size:12.5px;cursor:pointer"><input type="checkbox" data-ev="enabled"> 启用</label></div>'
    + '<div class="nt-hint">' + KIND_HINT[kind] + '</div>'
    + '<label class="nt-inline" style="font-size:12.5px" title="' + MIN_TURN_LABEL[kind].title + '">' + MIN_TURN_LABEL[kind].before
    + ' <input type="number" class="as-input nt-num" min="0" max="86400" step="1" data-ev="minTurnSec"> ' + MIN_TURN_LABEL[kind].after + '</label>'
    + (kind === 'done'
      ? '<label class="nt-inline" style="font-size:12.5px;cursor:pointer" title="events.done.includeFederation：这类回合里调用 ask_user 提问照样会响">'
        + '<input type="checkbox" data-ev="includeFederation"> 别的智能体投来的消息（联邦投递）做完也提示</label>'
      : '')
    + '<div class="as-segmented" role="radiogroup" aria-label="提示内容">'
    + Object.keys(MODE_LABEL).map((m) => '<button type="button" data-mode="' + m + '">' + MODE_LABEL[m] + '</button>').join('')
    + '</div>'
    + '<div class="nt-pane" data-pane="tts"><input class="as-input" maxlength="500" data-ev="text" placeholder="要念出来的话，例如「任务完成了」"></div>'
    + '<div class="nt-pane" data-pane="phrase"><select class="as-select" data-ev="phraseId"></select></div>'
    + '<div class="nt-inline">'
    + '<button type="button" class="as-btn as-btn-ghost as-btn-sm" data-act="preview">试听</button>'
    + '<button type="button" class="as-btn as-btn-ghost as-btn-sm" data-act="test" title="走一遍完整链路：内核发事件 → 按播放端路由 → 播放">发一条测试提示</button>'
    + '</div>'
    + '</div>';
}

function row(label, sub, control) {
  return '<div class="field-row"><div><div class="field-label">' + label + '</div>'
    + (sub ? '<div class="field-key">' + sub + '</div>' : '') + '</div><div>' + control + '</div></div>';
}

function skeleton() {
  return '<div class="sec-head"><div><h2>提示音与语音播报</h2>'
    + '<div class="sec-note">智能体需要你操作、或者一轮任务做完时提示你。改一项存一项，立刻生效，不用重启。</div></div>'
    + '<span class="as-pill info" data-nt="pill">读取中…</span></div>'
    + row('总开关', 'enabled', '<label class="nt-inline" style="cursor:pointer;font-size:13px"><input type="checkbox" data-nt="enabled"> <span data-nt="enabledText"></span></label>')
    + row('音量', 'volume · 松手试听', '<div class="nt-inline"><input type="range" class="nt-range" min="0" max="100" step="1" data-nt="volume"><span class="nt-val" data-nt="volumeVal"></span></div>')
    + row('播放端', 'playOn', '<select class="as-select" style="max-width:420px" data-nt="playOn">'
      + '<option value="auto">自动：原生桌面端在线时由它放，否则网页放</option>'
      + '<option value="native">只在原生桌面端放</option>'
      + '<option value="web">只在网页端放</option>'
      + '<option value="both">两端都放</option></select>'
      + '<div class="field-note" data-nt="routeNote"></div>')
    + row('冷却时间', 'cooldownSec', '<label class="nt-inline" style="font-size:12.5px"><input type="number" class="as-input nt-num" min="0" max="3600" step="1" data-nt="cooldownSec"> 秒内同一类只响一次</label>')
    + '<div class="nt-sub">两类提示</div>'
    + '<div class="nt-events">' + KINDS.map(eventCard).join('') + '</div>'
    + '<div class="nt-sub">ION 交互轻音（WebAudio 合成 · 默认静音）</div>'
    + '<div class="nt-ion-box" data-nt="ionAudioBox">'
    + '<div class="nt-inline" style="justify-content:space-between">'
    + '<label class="nt-inline" style="cursor:pointer;font-size:12.5px"><input type="checkbox" data-nt="ionEnabled"> <span>启用 ION 5 枚交互轻音（出厂默认静音 · 本地持久化）</span></label>'
    + '<span class="as-pill" data-nt="ionStatusPill">已静音（默认）</span></div>'
    + '<div class="nt-inline" style="font-size:12.5px">'
    + '<span>轻音音量</span><input type="range" class="nt-range" min="0" max="100" step="1" data-nt="ionVolume">'
    + '<span class="nt-val" data-nt="ionVolumeVal">55%</span></div>'
    + '<div class="nt-inline" style="font-size:12px;gap:14px">'
    + '<label class="nt-inline" style="cursor:pointer"><input type="checkbox" data-nt="ionFocusMuted"> Focus 专注模式静音</label>'
    + '<label class="nt-inline" style="cursor:pointer"><input type="checkbox" data-nt="ionDndMuted"> 免打扰静音 (DND)</label>'
    + '<label class="nt-inline" style="cursor:pointer"><input type="checkbox" data-nt="ionDuckTts"> TTS 播报期避让 (play_hold)</label>'
    + '</div>'
    + '<div class="nt-hint">纯程序化 WebAudio 合成（零外部音频资产），严格遵循各枚独立冷却时间与 TTS 人声避让。</div>'
    + '<div class="nt-ion-cues">'
    + ION_AUDIO_CUES.map((c) => '<div class="nt-ion-cue" data-ion-cue="' + c.id + '">'
      + '<div class="nt-ion-cue-meta">'
      + '<div class="nt-ion-cue-title">' + escapeHtml(c.label) + ' <span style="font-weight:400;color:var(--text-muted)">(' + escapeHtml(c.id) + ')</span></div>'
      + '<div class="nt-ion-cue-sub">' + escapeHtml(c.motif) + ' · ' + c.durationMs + 'ms / 冷却 ' + (c.cooldownMs / 1000) + 's</div>'
      + '<div class="nt-hint">' + escapeHtml(c.cueDesc) + '</div>'
      + '</div>'
      + '<button type="button" class="as-btn as-btn-ghost as-btn-sm" data-ion-preview="' + c.id + '">试听</button>'
      + '</div>').join('')
    + '</div>'
    + '</div>'
    + '<div class="nt-sub">语音合成（4 引擎对齐）</div>'
    + row('合成引擎', 'tts.engine', '<div class="as-segmented" role="radiogroup" aria-label="合成引擎" data-nt="engine">'
      + '<button type="button" data-engine="local">系统 SAPI</button>'
      + '<button type="button" data-engine="edge">Edge Neural</button>'
      + '<button type="button" data-engine="breezeblue">BreezeBlue</button>'
      + '<button type="button" data-engine="api">在线 API</button></div>'
      + '<div class="field-note" data-nt="engineNote"></div>')
    + row('快速试听', 'POST /api/tts/speak', '<div class="nt-inline">'
      + '<input class="as-input" style="max-width:340px" maxlength="200" data-nt="ttsTestText" value="你好，AgentSoul 语音合成测试已就绪。">'
      + '<button type="button" class="as-btn as-btn-primary as-btn-sm" data-nt="ttsTestBtn">试听语音</button></div>')
    + '<div class="nt-pane" data-nt="localPane">'
    + row('本机语音', 'tts.local.voice', '<div class="nt-inline"><select class="as-select" style="max-width:360px" data-nt="voice"></select>'
      + '<button type="button" class="as-btn as-btn-ghost as-btn-sm" data-nt="voiceRefresh">刷新</button></div><div class="field-note" data-nt="voiceNote"></div>')
    + row('语速', 'tts.local.rate', '<div class="nt-inline"><input type="range" class="nt-range" min="-10" max="10" step="1" data-nt="rate"><span class="nt-val" data-nt="rateVal"></span></div>')
    + '</div>'
    + '<div class="nt-pane" data-nt="edgePane">'
    + row('Edge 音色', 'tts.edge.voice', '<select class="as-select" style="max-width:380px" data-nt="edgeVoice"></select>'
      + '<div class="field-note">Microsoft Edge Neural 免费云端神经语音，无需 API Key。</div>')
    + row('Edge 语速', 'tts.edge.rate · -10 ~ +10 档', '<div class="nt-inline"><input type="range" class="nt-range" min="-10" max="10" step="1" data-nt="edgeRate"><span class="nt-val" data-nt="edgeRateVal"></span></div>')
    + row('Edge 音调', 'tts.edge.pitch', '<div class="nt-inline"><label style="font-size:12px">音调 <input type="number" class="as-input nt-num" min="-50" max="50" step="2" data-nt="edgePitch"> Hz</label></div>')
    + '</div>'
    + '<div class="nt-pane" data-nt="breezePane">'
    + row('接口地址', 'tts.breezeblue.baseUrl', '<input class="as-input" data-nt="bbBase" placeholder="https://api.breeze.blue/v1">')
    + row('默认音色 ID', 'tts.breezeblue.voiceId', '<input class="as-input" style="max-width:320px" data-nt="bbVoice" placeholder="中文默认 voice_id">')
    + row('稳定度 / 相似度', 'stability · similarityBoost', '<div class="nt-inline">'
      + '<label style="font-size:12px">稳定度 <input type="number" class="as-input nt-num" min="0" max="1" step="0.05" data-nt="bbStability"></label>'
      + '<label style="font-size:12px">相似度 <input type="number" class="as-input nt-num" min="0" max="1" step="0.05" data-nt="bbSimilarity"></label></div>')
    + row('BreezeBlue 密钥', 'tts.breezeblue.key · 只写不读', '<div class="nt-inline"><input type="password" class="as-input" style="max-width:320px" autocomplete="new-password" data-nt="bbKey" placeholder="填入后点「保存密钥」">'
      + '<button type="button" class="as-btn as-btn-primary as-btn-sm" data-nt="bbKeySave">保存密钥</button>'
      + '<button type="button" class="as-btn as-btn-ghost as-btn-sm" data-nt="bbKeyClear">清除</button></div>'
      + '<div class="field-note" data-nt="bbKeyState"></div>')
    + '</div>'
    + '<div class="nt-pane" data-nt="apiPane">'
    + row('兼容类型', 'tts.api.provider', '<select class="as-select" style="max-width:280px" data-nt="apiProvider">'
      + '<option value="openai">OpenAI 兼容 (/v1/audio/speech)</option>'
      + '<option value="fish">Fish Audio</option>'
      + '<option value="cosyvoice">CosyVoice 本地/远端</option>'
      + '<option value="gptsovits">GPT-SoVITS</option>'
      + '<option value="doubao">豆包 / 火山引擎</option></select>')
    + row('接口地址', 'tts.api.baseUrl', '<input class="as-input" data-nt="apiBase" placeholder="https://api.openai.com/v1（填到 /v1 或域名都行）">'
      + '<div class="field-note">请求发往 <code>{地址}/v1/audio/speech</code>（或按兼容类型适配）。</div>')
    + row('模型', 'tts.api.model', '<input class="as-input" style="max-width:260px" data-nt="apiModel" placeholder="tts-1">')
    + row('音色', 'tts.api.voice', '<input class="as-input" style="max-width:260px" data-nt="apiVoice" placeholder="alloy">')
    + row('密钥', 'tts.api.key · 只写不读', '<div class="nt-inline"><input type="password" class="as-input" style="max-width:320px" autocomplete="new-password" data-nt="apiKey" placeholder="填入后点「保存密钥」">'
      + '<button type="button" class="as-btn as-btn-primary as-btn-sm" data-nt="keySave">保存密钥</button>'
      + '<button type="button" class="as-btn as-btn-ghost as-btn-sm" data-nt="keyClear">清除</button></div>'
      + '<div class="field-note" data-nt="keyState"></div>')
    + '</div>'
    + '<div class="nt-sub">常用语音库</div>'
    + '<div class="nt-hint" style="margin-bottom:8px">合成过的语音都存在本地、重复使用；「固定」的永不淘汰，就是你的常用语音。没固定的超过上限时按最近使用淘汰。</div>'
    + '<div class="nt-add"><input class="as-input" maxlength="500" data-nt="newText" placeholder="写一句常用的话，例如「老板，活干完了」">'
    + '<input class="as-input" maxlength="60" data-nt="newName" placeholder="名字（可不填）">'
    + '<button type="button" class="as-btn as-btn-primary as-btn-sm" data-nt="add">合成并存下</button></div>'
    + '<div class="as-table-wrap"><table class="as-table"><thead><tr><th>名称</th><th>文字</th><th>声音</th><th>时长</th><th>大小</th><th>用过</th><th></th></tr></thead>'
    + '<tbody data-nt="rows"><tr><td colspan="7"><div class="as-empty">读取中…</div></td></tr></tbody></table></div>'
    + '<div class="nt-inline" style="margin-top:10px;font-size:12.5px;color:var(--text-secondary,#b2bfd6)">缓存上限（只算没固定的）：'
    + '<input type="number" class="as-input nt-num" min="1" max="10000" step="1" data-nt="maxEntries"> 条 ·'
    + '<input type="number" class="as-input nt-num" min="1" max="2048" step="1" data-nt="maxMB"> MB'
    + '<span data-nt="cacheStat" style="color:var(--text-muted,#8693ad)"></span></div>'
    + '<div class="nt-msg" data-nt="msg"></div>';
}

// ═══════════ 填值 ═══════════
function voiceLabel(v) {
  return v.name + (v.culture ? '（' + v.culture + (v.gender ? '，' + v.gender : '') + '）' : '');
}

function fillVoices() {
  const sel = $('voice');
  if (!sel || !S.cfg) return;
  const cur = S.cfg.tts.local.voice || '';
  const v = S.voices;
  const list = v && Array.isArray(v.local) ? v.local : [];
  const opts = ['<option value="">系统默认（念中文时自动换成已安装的中文语音）</option>']
    .concat(list.map((x) => '<option value="' + escapeHtml(x.name) + '">' + escapeHtml(voiceLabel(x)) + '</option>'));
  if (cur && !list.some((x) => x.name === cur)) opts.push('<option value="' + escapeHtml(cur) + '">' + escapeHtml(cur) + '（本机没找到）</option>');
  sel.innerHTML = opts.join('');
  sel.value = cur;
  sel.disabled = Boolean(v && !v.available);
  $('voiceNote').textContent = !v ? '正在列出本机语音…'
    : (v.available ? '本机装了 ' + list.length + ' 个语音。' : ('本机语音不可用：' + (v.error || '只支持 Windows')));
}

function fillPhraseSelects() {
  for (const kind of KINDS) {
    const sel = host.querySelector('.nt-card[data-kind="' + kind + '"] [data-ev="phraseId"]');
    if (!sel || !S.cfg) continue;
    const cur = S.cfg.events[kind].sound.phraseId || '';
    const opts = ['<option value="">— 选一条常用语音 —</option>']
      .concat(S.phrases.map((p) => '<option value="' + escapeHtml(p.id) + '">' + escapeHtml((p.pinned ? '★ ' : '') + (p.name || p.text)) + '</option>'));
    if (cur && !S.phrases.some((p) => p.id === cur)) opts.push('<option value="' + escapeHtml(cur) + '">（已删除的语音 · 会改用默认提示音）</option>');
    sel.innerHTML = opts.join('');
    sel.value = cur;
  }
}

function fillEvents() {
  for (const kind of KINDS) {
    const card = host.querySelector('.nt-card[data-kind="' + kind + '"]');
    const ev = S.cfg.events[kind];
    card.querySelector('[data-ev="enabled"]').checked = Boolean(ev.enabled);
    const mt = card.querySelector('[data-ev="minTurnSec"]');
    if (mt) mt.value = String(ev.minTurnSec);
    const fed = card.querySelector('[data-ev="includeFederation"]');
    if (fed) fed.checked = Boolean(ev.includeFederation);
    const mode = S.pendingPhraseMode[kind] ? 'phrase' : ev.sound.mode;
    card.querySelectorAll('[data-mode]').forEach((b) => b.classList.toggle('active', b.dataset.mode === mode));
    card.querySelectorAll('[data-pane]').forEach((p) => { p.hidden = p.dataset.pane !== mode; });
    const t = card.querySelector('[data-ev="text"]');
    if (document.activeElement !== t) t.value = ev.sound.text || '';
  }
  fillPhraseSelects();
}

function fillStatus() {
  const st = S.status;
  const pill = $('pill');
  if (!S.cfg) return;
  if (!S.cfg.enabled) {
    pill.className = 'as-pill';
    pill.textContent = '已关闭';
  } else if (st) {
    const nativeOn = Boolean(st.clients && st.clients.native) || Boolean(st.nativePolling);
    pill.className = 'as-pill ' + (nativeOn ? 'ok' : 'info');
    pill.textContent = (nativeOn ? '原生端在线' : '原生端未连接') + ' · 现在由' + (SINK_LABEL[st.sinkNow] || st.sinkNow) + '放';
  }
  const note = $('routeNote');
  if (note && st) {
    const web = (st.clients && st.clients.web) || 0;
    const unverified = (st.clients && st.clients.nativeUnverified) || 0;
    note.textContent = '连着事件流的网页端 ' + web + ' 个（同一个浏览器不管开几个页面只占一条）、原生端 ' + ((st.clients && st.clients.native) || 0) + ' 个。同一条提示在同一个浏览器里只由一个页面出声。'
      + (unverified ? ' 另有 ' + unverified + ' 个自称原生端的连接没带对内核令牌，不算在线（原生端读不到 data/token.txt 时会这样）。' : '')
      + (st.lastEvent ? ' 最近一条：' + st.lastEvent.title + ' → ' + (SINK_LABEL[st.lastEvent.sink] || st.lastEvent.sink) + '。' : '');
  }
  const cs = $('cacheStat');
  if (cs && st && st.cache) cs.textContent = ' · 现有 ' + st.cache.entries + ' 条（固定 ' + st.cache.pinned + '），共 ' + formatBytes(st.cache.bytes);
}

function fillEdgeVoices() {
  const sel = $('edgeVoice');
  if (!sel || !S.cfg) return;
  const cur = (S.cfg.tts.edge && S.cfg.tts.edge.voice) || 'zh-CN-XiaoxiaoNeural';
  const list = (S.presets && Array.isArray(S.presets.edgeVoices)) ? S.presets.edgeVoices : [
    { id: 'zh-CN-XiaoxiaoNeural', label: '晓晓 (zh-CN · 女声 · 温暖自然)' },
    { id: 'zh-CN-XiaoyiNeural', label: '晓伊 (zh-CN · 女声 · 清亮活泼)' },
    { id: 'zh-CN-YunxiNeural', label: '云希 (zh-CN · 男声 · 阳光清爽)' },
    { id: 'zh-CN-YunjianNeural', label: '云健 (zh-CN · 男声 · 沉稳大气)' },
  ];
  const opts = list.map((x) => {
    const id = typeof x === 'string' ? x : (x.id || x.name || '');
    const lbl = typeof x === 'string' ? x : (x.label || x.name || id);
    return '<option value="' + escapeHtml(id) + '">' + escapeHtml(lbl) + '</option>';
  });
  if (cur && !list.some((x) => (typeof x === 'string' ? x : (x.id || x.name)) === cur)) {
    opts.push('<option value="' + escapeHtml(cur) + '">' + escapeHtml(cur) + '</option>');
  }
  sel.innerHTML = opts.join('');
  sel.value = cur;
}

function fillTts() {
  const t = S.cfg.tts;
  const eng = t.engine || 'local';
  $$('[data-nt="engine"] [data-engine]').forEach((b) => b.classList.toggle('active', b.dataset.engine === eng));
  $('localPane').hidden = eng !== 'local';
  $('edgePane').hidden = eng !== 'edge';
  $('breezePane').hidden = eng !== 'breezeblue';
  $('apiPane').hidden = eng !== 'api';

  const notes = {
    local: '使用 Windows 自带 SAPI（System.Speech）本机离线合成，不联网、不花钱。',
    edge: '使用 Microsoft Edge Neural 免费高质量云端神经语音，免 Key 开箱即用。',
    breezeblue: '使用 BreezeBlue 拟真情感语音接口（支持多语种 voiceId 与 DPAPI 加密存密钥）。',
    api: '调用 OpenAI / Fish / CosyVoice / GPT-SoVITS / 豆包等兼容语音接口，合成结果自动缓存。',
  };
  $('engineNote').textContent = notes[eng] || notes.local;

  $('rate').value = String((t.local && t.local.rate) ?? 0);
  $('rateVal').textContent = (((t.local && t.local.rate) || 0) > 0 ? '+' : '') + ((t.local && t.local.rate) ?? 0);

  if (t.edge) {
    const er = Math.max(-10, Math.min(10, Math.round(Number(t.edge.rate ?? 0)) || 0));
    if ($('edgeRate')) $('edgeRate').value = String(er);
    if ($('edgeRateVal')) $('edgeRateVal').textContent = (er > 0 ? '+' : '') + er + ' 档';
    if ($('edgePitch') && document.activeElement !== $('edgePitch')) $('edgePitch').value = String(t.edge.pitch ?? 0);
  }
  fillEdgeVoices();

  if (t.breezeblue) {
    if ($('bbBase') && document.activeElement !== $('bbBase')) $('bbBase').value = t.breezeblue.baseUrl || '';
    if ($('bbVoice') && document.activeElement !== $('bbVoice')) $('bbVoice').value = t.breezeblue.voiceId || '';
    if ($('bbStability') && document.activeElement !== $('bbStability')) $('bbStability').value = String(t.breezeblue.stability ?? 0.5);
    if ($('bbSimilarity') && document.activeElement !== $('bbSimilarity')) $('bbSimilarity').value = String(t.breezeblue.similarityBoost ?? 0.78);
    if ($('bbKeyState')) {
      $('bbKeyState').textContent = t.breezeblue.hasKey
        ? '已保存（' + (KEY_SOURCE_LABEL[t.breezeblue.keySource] || t.breezeblue.keySource || 'DPAPI') + '），内容绝不回显。'
        : '尚未保存 BreezeBlue 密钥。';
    }
  }

  if (t.api) {
    if ($('apiProvider')) $('apiProvider').value = t.api.provider || 'openai';
    for (const [k, f] of [['apiBase', 'baseUrl'], ['apiModel', 'model'], ['apiVoice', 'voice']]) {
      const el = $(k);
      if (el && document.activeElement !== el) el.value = t.api[f] || '';
    }
    $('keyState').textContent = t.api.hasKey
      ? '已保存（' + (KEY_SOURCE_LABEL[t.api.keySource] || t.api.keySource) + '）。内容不回显；要换就直接填新的再保存。'
      : '还没保存密钥。本地自建、不需要密钥的服务可以不填。';
  }
  fillVoices();
}

function fillIonAudio() {
  const cfg = readIonAudioConfig();
  if ($('ionEnabled')) $('ionEnabled').checked = Boolean(cfg.enabled);
  if ($('ionVolume')) $('ionVolume').value = String(cfg.volume);
  if ($('ionVolumeVal')) $('ionVolumeVal').textContent = cfg.volume + '%';
  if ($('ionFocusMuted')) $('ionFocusMuted').checked = Boolean(cfg.focusMuted);
  if ($('ionDndMuted')) $('ionDndMuted').checked = Boolean(cfg.dndMuted);
  if ($('ionDuckTts')) $('ionDuckTts').checked = cfg.duckOnTts !== false;
  const pill = $('ionStatusPill');
  if (pill) {
    if (!cfg.enabled) {
      pill.className = 'as-pill';
      pill.textContent = '已静音（默认）';
    } else if (cfg.focusMuted || cfg.dndMuted) {
      pill.className = 'as-pill warn';
      pill.textContent = cfg.focusMuted ? 'Focus 静音守卫中' : 'DND 免打扰静音中';
    } else {
      pill.className = 'as-pill ok';
      pill.textContent = '已启用（WebAudio 合成）';
    }
  }
}

function fillAll() {
  const c = S.cfg;
  fillIonAudio();
  if (!c) return;
  $('enabled').checked = Boolean(c.enabled);
  $('enabledText').textContent = c.enabled ? '已开启' : '已关闭（测试按钮照样能响）';
  $('volume').value = String(c.volume);
  $('volumeVal').textContent = c.volume + '%';
  $('playOn').value = c.playOn;
  $('cooldownSec').value = String(c.cooldownSec);
  $('maxEntries').value = String(c.cache.maxEntries);
  $('maxMB').value = String(c.cache.maxMB);
  fillEvents();
  fillTts();
  fillStatus();
}

function fillPhrases() {
  const tb = $('rows');
  if (!S.phrases.length) {
    tb.innerHTML = '<tr><td colspan="7"><div class="as-empty">还没有存下的语音。上面写一句话点「合成并存下」，或者把事件的提示内容设成语音播报。</div></td></tr>';
    fillPhraseSelects();
    return;
  }
  tb.innerHTML = S.phrases.map((p) => '<tr data-id="' + escapeHtml(p.id) + '">'
    + '<td>' + (p.pinned ? '<span class="as-pill ok" title="固定的永不淘汰">固定</span> ' : '') + escapeHtml(p.name || '') + '</td>'
    + '<td class="nt-text-cell" title="' + escapeHtml(p.text) + '">' + escapeHtml(p.text) + '</td>'
    + '<td style="font-size:11.5px;color:var(--text-muted,#8693ad)">' + escapeHtml(p.engine === 'api' ? '接口 · ' + (p.voice || '') : '本机 · ' + (p.voice || '默认')) + '</td>'
    + '<td>' + (Number(p.durationMs) / 1000).toFixed(1) + ' 秒</td>'
    + '<td>' + formatBytes(p.bytes) + '</td>'
    + '<td>' + Number(p.uses || 0) + ' 次</td>'
    + '<td><div class="nt-row-acts">'
    + '<button type="button" class="as-btn as-btn-ghost as-btn-sm" data-pa="play">播放</button>'
    + '<button type="button" class="as-btn as-btn-ghost as-btn-sm" data-pa="pin">' + (p.pinned ? '取消固定' : '固定') + '</button>'
    + '<button type="button" class="as-btn as-btn-ghost as-btn-sm" data-pa="rename">改名</button>'
    + '<button type="button" class="as-btn as-btn-danger as-btn-sm" data-pa="delete">删除</button>'
    + '</div></td></tr>').join('');
  fillPhraseSelects();
}

// ═══════════ 读写 ═══════════
async function loadStatus() {
  const st = await apiGet('/api/notify/status');
  if (!isErr(st)) { S.status = st; fillStatus(); }
}

async function loadPhrases() {
  const r = await apiGet('/api/notify/phrases');
  if (!isErr(r) && Array.isArray(r.items)) { S.phrases = r.items; fillPhrases(); }
}

async function loadVoices(refresh = false) {
  S.voices = null;
  fillVoices();
  const r = await apiGet('/api/notify/voices' + (refresh ? '?refresh=1' : ''), { timeoutMs: 30000 });
  S.voices = isErr(r) ? { available: false, local: [], error: errText(r) } : r;
  fillVoices();
}

async function loadAll() {
  const [cfg, presets] = await Promise.all([
    apiGet('/api/notify/config'),
    apiGet('/api/tts/presets').catch(() => null),
  ]);
  if (presets && presets.ok !== false) S.presets = presets;
  if (isErr(cfg) || !cfg.events) {
    host.querySelector('.sec-note').textContent = '读不到提示音设置：' + errText(cfg);
    return;
  }
  S.cfg = cfg;
  fillAll();
  await Promise.all([loadPhrases(), loadStatus()]);
  if (S.cfg.tts.engine === 'local') loadVoices(false);
}

/** 保存一个部分更新。失败时把界面退回服务端的值。 */
async function save(patch, okText = '已保存，立即生效') {
  msg('保存中…');
  const r = await apiPost('/api/notify/config', patch, { timeoutMs: 30000 });
  if (isErr(r) || !r.events) {
    const e = errText(r);
    msg('没保存：' + e, 'bad');
    toast('提示音设置没保存：' + e, 'bad');
    fillAll();
    return false;
  }
  S.cfg = r;
  fillAll();
  msg(okText, 'ok');
  loadStatus();
  return true;
}

function eventPatch(kind, ev) {
  return { events: { [kind]: ev } };
}

/** 数字框的值。★ 清空了不能当 0 存（Number('') 是 0，冷却、最短时长会被悄悄改成 0）—— 退回服务端的值。 */
function numFrom(e) {
  const s = String(e.target.value).trim();
  if (s === '') { fillAll(); return null; }
  return Number(s);
}

/** 数字框 change 时保存：mk(数) → 部分更新。 */
function onNumber(el, mk) {
  el.addEventListener('change', (e) => { const v = numFrom(e); if (v !== null) save(mk(v)); });
}

async function preview(kind) {
  const card = host.querySelector('.nt-card[data-kind="' + kind + '"]');
  const active = card.querySelector('[data-mode].active');
  const mode = active ? active.dataset.mode : 'chime';
  const vol = currentVolume();
  if (mode === 'tts') {
    const text = card.querySelector('[data-ev="text"]').value.trim();
    if (!text) { msg('先写要念的文字', 'bad'); return; }
    msg('合成中…');
    const r = await apiPost('/api/notify/tts', { text }, { timeoutMs: 60000 });
    if (isErr(r) || !r.url) { msg('合成失败：' + errText(r), 'bad'); return; }
    msg((r.cached ? '用的是缓存里的语音' : '合成好了，已存进缓存') + '（' + (r.durationMs / 1000).toFixed(1) + ' 秒）', 'ok');
    if (window.AgentSoulNotify && typeof window.AgentSoulNotify.holdTts === 'function') {
      window.AgentSoulNotify.holdTts((Number(r.durationMs) || 3500) + 500);
    }
    play(r.url, vol);
    loadPhrases();
    return;
  }
  if (mode === 'phrase') {
    const id = card.querySelector('[data-ev="phraseId"]').value;
    if (!id) { msg('先选一条常用语音', 'bad'); return; }
    if (window.AgentSoulNotify && typeof window.AgentSoulNotify.holdTts === 'function') {
      window.AgentSoulNotify.holdTts(4000);
    }
    play('/api/notify/audio/' + id, vol);
    return;
  }
  play('/api/notify/chime/' + kind, vol);
}

async function sendTest(kind) {
  const r = await apiPost('/api/notify/test', { kind });
  if (isErr(r) || !r.event) { toast('测试没发出去：' + errText(r), 'bad'); return; }
  const ev = r.event;
  toast('测试提示已发出（第 ' + ev.seq + ' 条，由' + (SINK_LABEL[ev.sink] || ev.sink) + '播放'
    + (ev.fallback ? '；语音没合成出来，改用默认提示音' : '') + '）', ev.fallback ? 'warn' : 'ok');
  loadStatus();
}

// ═══════════ 事件绑定 ═══════════
function wire() {
  $('enabled').addEventListener('change', (e) => save({ enabled: e.target.checked }));
  $('volume').addEventListener('input', (e) => { $('volumeVal').textContent = e.target.value + '%'; });
  $('volume').addEventListener('change', async (e) => {
    const v = Number(e.target.value);
    play('/api/notify/chime/done', v);   // ★ 松手试听：用新音量放一声
    await save({ volume: v });
  });
  $('playOn').addEventListener('change', (e) => save({ playOn: e.target.value }));
  onNumber($('cooldownSec'), (v) => ({ cooldownSec: v }));
  onNumber($('maxEntries'), (v) => ({ cache: { maxEntries: v } }));
  onNumber($('maxMB'), (v) => ({ cache: { maxMB: v } }));

  for (const kind of KINDS) {
    const card = host.querySelector('.nt-card[data-kind="' + kind + '"]');
    card.querySelector('[data-ev="enabled"]').addEventListener('change', (e) => save(eventPatch(kind, { enabled: e.target.checked })));
    const mt = card.querySelector('[data-ev="minTurnSec"]');
    if (mt) onNumber(mt, (v) => eventPatch(kind, { minTurnSec: v }));
    const fed = card.querySelector('[data-ev="includeFederation"]');
    if (fed) fed.addEventListener('change', (e) => save(eventPatch(kind, { includeFederation: e.target.checked })));
    card.querySelectorAll('[data-mode]').forEach((b) => b.addEventListener('click', async () => {
      const mode = b.dataset.mode;
      const snd = S.cfg.events[kind].sound;
      if (mode === 'phrase') {
        const id = snd.phraseId && S.phrases.some((p) => p.id === snd.phraseId) ? snd.phraseId : '';
        if (!id) {
          // 还没挑是哪一条：先把下拉框亮出来，挑好了再保存
          S.pendingPhraseMode[kind] = true;
          fillEvents();
          msg(S.phrases.length ? '在下拉框里挑一条常用语音' : '常用语音库还是空的：先在下面添加一条', '');
          return;
        }
        S.pendingPhraseMode[kind] = false;
        await save(eventPatch(kind, { sound: { mode: 'phrase', phraseId: id } }));
        return;
      }
      S.pendingPhraseMode[kind] = false;
      const patch = { mode };
      if (mode === 'tts' && !snd.text) patch.text = kind === 'done' ? '任务完成了' : '需要你来处理一下';
      await save(eventPatch(kind, { sound: patch }), mode === 'tts' ? '已保存；会先把这句话合成好放进缓存' : undefined);
    }));
    card.querySelector('[data-ev="text"]').addEventListener('change', (e) => save(eventPatch(kind, { sound: { text: e.target.value } })));
    card.querySelector('[data-ev="phraseId"]').addEventListener('change', async (e) => {
      if (!e.target.value) return;
      S.pendingPhraseMode[kind] = false;
      await save(eventPatch(kind, { sound: { mode: 'phrase', phraseId: e.target.value } }));
    });
    card.querySelector('[data-act="preview"]').addEventListener('click', () => preview(kind));
    card.querySelector('[data-act="test"]').addEventListener('click', () => sendTest(kind));
  }

  $$('[data-nt="engine"] [data-engine]').forEach((b) => b.addEventListener('click', async () => {
    const ok = await save({ tts: { engine: b.dataset.engine } });
    if (ok && b.dataset.engine === 'local' && !S.voices) loadVoices(false);
  }));
  $('ttsTestBtn').addEventListener('click', async () => {
    const text = ($('ttsTestText') && $('ttsTestText').value || '').trim() || '语音合成测试';
    const btn = $('ttsTestBtn');
    btn.disabled = true;
    msg('正在调用当前引擎合成试听语音…');
    try {
      const r = await apiPost('/api/tts/speak', { text }, { timeoutMs: 60000 });
      if (isErr(r) || !r.url) {
        msg('试听合成失败：' + errText(r), 'bad');
        toast('试听合成失败：' + errText(r), 'bad');
        return;
      }
      msg('✓ 试听合成成功（' + ((Number(r.durationMs) || 0) / 1000).toFixed(1) + ' 秒' + (r.cached ? ' · 命中缓存' : '') + '）', 'ok');
      play(r.url, currentVolume());
      loadPhrases();
    } finally {
      btn.disabled = false;
    }
  });
  $('voice').addEventListener('change', (e) => save({ tts: { local: { voice: e.target.value } } }));
  $('voiceRefresh').addEventListener('click', () => loadVoices(true));
  $('rate').addEventListener('input', (e) => { const v = Number(e.target.value); $('rateVal').textContent = (v > 0 ? '+' : '') + v; });
  $('rate').addEventListener('change', (e) => save({ tts: { local: { rate: Number(e.target.value) } } }));

  $('edgeVoice').addEventListener('change', (e) => save({ tts: { edge: { voice: e.target.value } } }));
  $('edgeRate').addEventListener('input', (e) => {
    const v = Number(e.target.value);
    if ($('edgeRateVal')) $('edgeRateVal').textContent = (v > 0 ? '+' : '') + v + ' 档';
  });
  $('edgeRate').addEventListener('change', (e) => save({ tts: { edge: { rate: Number(e.target.value) } } }));
  onNumber($('edgePitch'), (v) => ({ tts: { edge: { pitch: v } } }));

  $('bbBase').addEventListener('change', (e) => save({ tts: { breezeblue: { baseUrl: e.target.value.trim() } } }));
  $('bbVoice').addEventListener('change', (e) => save({ tts: { breezeblue: { voiceId: e.target.value.trim() } } }));
  onNumber($('bbStability'), (v) => ({ tts: { breezeblue: { stability: v } } }));
  onNumber($('bbSimilarity'), (v) => ({ tts: { breezeblue: { similarityBoost: v } } }));
  $('bbKeySave').addEventListener('click', async () => {
    const el = $('bbKey');
    const v = el.value.trim();
    if (!v) { msg('先填 BreezeBlue 密钥再保存', 'bad'); return; }
    const ok = await save({ tts: { breezeblue: { key: v } } }, 'BreezeBlue 密钥已加密保存（不回显）');
    el.value = '';
    if (!ok) el.focus();
  });
  $('bbKeyClear').addEventListener('click', async () => {
    if (!S.cfg.tts.breezeblue || !S.cfg.tts.breezeblue.hasKey) { msg('本来就没有保存 BreezeBlue 密钥'); return; }
    if (!window.confirm('清除已保存的 BreezeBlue 密钥？')) return;
    await save({ tts: { breezeblue: { key: '' } } }, 'BreezeBlue 密钥已清除');
  });

  $('apiProvider').addEventListener('change', (e) => save({ tts: { api: { provider: e.target.value } } }));
  $('apiBase').addEventListener('change', (e) => save({ tts: { api: { baseUrl: e.target.value.trim() } } }));
  $('apiModel').addEventListener('change', (e) => save({ tts: { api: { model: e.target.value.trim() } } }));
  $('apiVoice').addEventListener('change', (e) => save({ tts: { api: { voice: e.target.value.trim() } } }));
  $('keySave').addEventListener('click', async () => {
    const el = $('apiKey');
    const v = el.value.trim();
    if (!v) { msg('先填密钥再保存（要清除请点「清除」）', 'bad'); return; }
    const ok = await save({ tts: { api: { key: v } } }, '密钥已加密保存（不回显）');
    el.value = '';   // ★ 无论成败都不把密钥留在输入框里
    if (!ok) el.focus();
  });
  $('keyClear').addEventListener('click', async () => {
    if (!S.cfg.tts.api.hasKey) { msg('本来就没有保存密钥'); return; }
    if (!window.confirm('清除已保存的语音接口密钥？')) return;
    await save({ tts: { api: { key: '' } } }, '密钥已清除');
  });

  $('add').addEventListener('click', async () => {
    const text = $('newText').value.trim();
    const name = $('newName').value.trim();
    if (!text) { msg('先写一句话', 'bad'); return; }
    msg('合成中…');
    const r = await apiPost('/api/notify/phrases', name ? { text, name } : { text }, { timeoutMs: 60000 });
    if (isErr(r) || !r.id) { msg('没存下：' + errText(r), 'bad'); return; }
    $('newText').value = '';
    $('newName').value = '';
    msg('已存进常用语音库并固定' + (r.cached ? '（缓存里本来就有，直接用了）' : ''), 'ok');
    await loadPhrases();
    loadStatus();
  });

  $('rows').addEventListener('click', async (e) => {
    const btn = e.target.closest('[data-pa]');
    if (!btn) return;
    const id = btn.closest('tr').dataset.id;
    const p = S.phrases.find((x) => x.id === id);
    if (!p) return;
    const act = btn.dataset.pa;
    if (act === 'play') { play('/api/notify/audio/' + id, currentVolume()); return; }
    let r;
    if (act === 'pin') r = await apiPost('/api/notify/phrases/' + id, { pinned: !p.pinned });
    if (act === 'rename') {
      const name = window.prompt('新名字（最多 60 字）', p.name || '');
      if (name === null) return;
      r = await apiPost('/api/notify/phrases/' + id, { name });
    }
    if (act === 'delete') {
      const used = KINDS.filter((k) => S.cfg.events[k].sound.mode === 'phrase' && S.cfg.events[k].sound.phraseId === id);
      const warn = used.length ? '「' + used.map((k) => KIND_LABEL[k]).join('、') + '」正用着它，删掉后会改用默认提示音。\n' : '';
      if (!window.confirm(warn + '删除「' + (p.name || p.text) + '」？')) return;
      r = await apiDelete('/api/notify/phrases/' + id);
    }
    if (isErr(r)) { msg('操作失败：' + errText(r), 'bad'); return; }
    msg('已更新常用语音库', 'ok');
    await loadPhrases();
    loadStatus();
  });

  // 收到提示事件时刷新一下状态行（「最近一条 → 谁放的」）
  if (window.AgentSoulNotify && typeof window.AgentSoulNotify.onEvent === 'function') {
    window.AgentSoulNotify.onEvent(() => { loadStatus(); });
  }

  // ION 5 枚交互轻音设置绑定（localStorage 持久化 + Focus/DND + TTS play_hold 避让）
  const syncIon = (patch, note) => {
    writeIonAudioConfig(patch);
    fillIonAudio();
    if (note) msg(note, 'ok');
  };
  if ($('ionEnabled')) $('ionEnabled').addEventListener('change', (e) => syncIon({ enabled: e.target.checked }, e.target.checked ? 'ION 交互轻音已启用（本地保存）' : 'ION 交互轻音已静音（本地保存）'));
  if ($('ionFocusMuted')) $('ionFocusMuted').addEventListener('change', (e) => syncIon({ focusMuted: e.target.checked }, 'Focus 静音守卫已更新'));
  if ($('ionDndMuted')) $('ionDndMuted').addEventListener('change', (e) => syncIon({ dndMuted: e.target.checked }, 'DND 免打扰守卫已更新'));
  if ($('ionDuckTts')) $('ionDuckTts').addEventListener('change', (e) => syncIon({ duckOnTts: e.target.checked }, 'TTS play_hold 避让设置已更新'));
  if ($('ionVolume')) {
    $('ionVolume').addEventListener('input', (e) => {
      if ($('ionVolumeVal')) $('ionVolumeVal').textContent = e.target.value + '%';
    });
    $('ionVolume').addEventListener('change', (e) => syncIon({ volume: Number(e.target.value) }, 'ION 轻音音量已保存'));
  }
  $$('[data-ion-preview]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const cueId = btn.dataset.ionPreview;
      const api = window.AgentSoulNotify;
      if (api && typeof api.triggerIonCue === 'function') {
        const res = await api.triggerIonCue(cueId, { audition: true });
        if (res && res.played) msg('已试听 ION 轻音：' + cueId, 'ok');
        else msg('当前被守卫拦截（' + ((res && res.reason) || 'blocked') + '）', 'bad');
        return;
      }
      msg('通知客户端未挂载，仅保存 ION 轻音配置', 'bad');
    });
  });
  fillIonAudio();
}

if (host) {
  const style = document.createElement('style');
  style.textContent = STYLE;
  document.head.appendChild(style);
  host.innerHTML = skeleton();
  wire();
  loadAll().catch((e) => { msg('读取提示音设置失败：' + String((e && e.message) || e), 'bad'); });
}
