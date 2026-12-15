// src/notify/settings.mjs —— 提示音配置：默认值、逐项校验、部分更新、落盘。
//
// ★ 存在 <dataDir>/notify/settings.json，**不进 config.json**：
//   ① config.json 在安装根，发版 / 重建时会被模板覆盖；dataDir 是用户数据，升级不动；
//   ② 提示音设置要热生效（改完下一条提示就按新的来），不该和「改了要重启」的那一堆混在一张表里；
//   ③ 别的分支也在改 config.json 的字段表 —— 各管各的文件，合并时不打架。
// ★ 语音接口的密钥**不在这个文件里**：只走 secret.mjs（DPAPI），这里连引用都不记。
// ★ 校验规矩照 /api/config：先攒齐全部错误一次性返回；有一条不过就一个字都不改。

import fs from 'node:fs';
import path from 'node:path';

export const PLAY_ON = Object.freeze(['auto', 'native', 'web', 'both']);
export const SOUND_MODES = Object.freeze(['chime', 'tts', 'phrase']);
export const ENGINES = Object.freeze(['local', 'edge', 'breezeblue', 'api']);
export const API_FORMATS = Object.freeze(['wav', 'mp3', 'auto']);
export const API_PROVIDERS = Object.freeze(['openai', 'fish', 'cosyvoice', 'gptsovits', 'doubao']);
export const EVENT_KINDS = Object.freeze(['attention', 'done']);
export const TEXT_MAX = 500;
export const PHRASE_ID_RE = /^[0-9a-f]{16}$/;

export function defaultSettings() {
  return {
    enabled: true,
    volume: 70,
    playOn: 'auto',
    cooldownSec: 3,
    events: {
      // ★ attention.minTurnSec 只管「回合停下待处理」（步数上限 / 熔断 / 出错 / 超时）；ask_user 提问一律立即提醒
      attention: { enabled: true, minTurnSec: 3, sound: { mode: 'chime', text: '需要你来处理一下', phraseId: null } },
      // ★ includeFederation：别的智能体投进来的消息触发的回合，做完默认不响（那一轮里 ask_user 照样响）
      done: { enabled: true, minTurnSec: 5, includeFederation: false, sound: { mode: 'chime', text: '任务完成了', phraseId: null } },
    },
    tts: {
      engine: 'local',
      local: { voice: '', rate: 0, volume: 100 },
      edge: { voice: 'zh-CN-XiaoxiaoNeural', rate: 0, pitch: 0 },
      breezeblue: {
        baseUrl: 'https://api.breeze.blue/v1',
        voiceId: '',
        voiceIdEn: '',
        voiceIdJa: '',
        stability: 0.5,
        similarityBoost: 0.78,
        cleanMarkdown: true,
      },
      api: { provider: 'openai', baseUrl: '', model: 'tts-1', voice: 'alloy', format: 'wav' },
    },
    cache: { maxEntries: 200, maxMB: 50 },
  };
}

const isObj = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
const isInt = (v, lo, hi) => typeof v === 'number' && Number.isInteger(v) && v >= lo && v <= hi;
// 控制字符（保留换行与制表）
const CTRL_RE = /[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f]/g;
const CTRL_ANY_RE = /[\u0000-\u001f\u007f]/;

/** 文字统一收拾：\r\n → \n，去掉控制字符，去首尾空白。 */
export function cleanText(v) {
  return String(v == null ? '' : v).replace(/\r\n?/g, '\n').replace(CTRL_RE, '').trim();
}

/** 按「字」数（码点），不是 UTF-16 码元：一个表情符号算一个字。 */
export function textLength(s) {
  return Array.from(String(s)).length;
}

/** 语音接口地址：空串（= 没配）或不带账号密码的 http(s) 地址。返回错误句子或 null。 */
export function baseUrlProblem(v) {
  if (v === '') return null;
  let u;
  try { u = new URL(v); } catch { return '语音接口地址不是合法的网址'; }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') return '语音接口地址要以 http:// 或 https:// 开头';
  if (u.username || u.password) return '语音接口地址里不要带账号密码（会被明文存下来）；密钥请填在「密钥」一栏';
  return null;
}

const ok = (value) => ({ ok: true, value });
const bad = (message) => ({ ok: false, message });

function boolLeaf(label) {
  return (v) => (typeof v === 'boolean' ? ok(v) : bad(label + '只能是 true 或 false'));
}
function intLeaf(label, lo, hi, unit = '') {
  return (v) => (isInt(v, lo, hi) ? ok(v) : bad(label + '要是 ' + lo + ' 到 ' + hi + (unit ? ' ' + unit : '') + ' 之间的整数'));
}
function floatLeaf(label, lo, hi) {
  return (v) => {
    if (typeof v !== 'number' || !Number.isFinite(v) || v < lo || v > hi) {
      return bad(label + '要是 ' + lo + ' 到 ' + hi + ' 之间的数字');
    }
    return ok(Math.round(v * 100) / 100);
  };
}
function enumLeaf(label, list, hint) {
  return (v) => (list.includes(v) ? ok(v) : bad(label + '只能是 ' + (hint || list.join('、'))));
}
function shortText(label, { min = 0, max = 100 } = {}) {
  return (v) => {
    if (typeof v !== 'string') return bad(label + '要是字符串');
    const s = v.trim();
    if (CTRL_ANY_RE.test(s)) return bad(label + '里不能有换行或控制字符');
    if (s.length < min) return bad(label + '不能为空');
    if (s.length > max) return bad(label + '太长（最多 ' + max + ' 个字符）');
    return ok(s);
  };
}
const soundText = (v) => {
  if (typeof v !== 'string') return bad('播报文字要是字符串');
  const s = cleanText(v);
  if (textLength(s) > TEXT_MAX) return bad('播报文字最多 ' + TEXT_MAX + ' 字');
  return ok(s);
};
const phraseIdLeaf = (v) => {
  if (v === null || v === '') return ok(null);
  if (typeof v !== 'string' || !PHRASE_ID_RE.test(v)) return bad('常用语音的编号格式不对（应为 16 位十六进制）');
  return ok(v);
};
const soundMode = enumLeaf('提示内容', SOUND_MODES, 'chime（默认提示音）、tts（语音播报）或 phrase（常用语音）');

/** 字段表：每个叶子一条校验。界面能改的、POST 能写的，只有这些。 */
const LEAVES = new Map([
  ['enabled', boolLeaf('总开关')],
  ['volume', intLeaf('音量', 0, 100)],
  ['playOn', enumLeaf('播放端', PLAY_ON, 'auto、native、web 或 both')],
  ['cooldownSec', intLeaf('冷却时间', 0, 3600, '秒')],
  ['events.attention.enabled', boolLeaf('「需要操作」提示的开关')],
  ['events.attention.minTurnSec', intLeaf('「停下待处理」的回合最短时长', 0, 86400, '秒')],
  ['events.attention.sound.mode', soundMode],
  ['events.attention.sound.text', soundText],
  ['events.attention.sound.phraseId', phraseIdLeaf],
  ['events.done.enabled', boolLeaf('「任务完成」提示的开关')],
  ['events.done.minTurnSec', intLeaf('「任务完成」的回合最短时长', 0, 86400, '秒')],
  ['events.done.includeFederation', boolLeaf('「别的智能体投来的消息做完也提示」')],
  ['events.done.sound.mode', soundMode],
  ['events.done.sound.text', soundText],
  ['events.done.sound.phraseId', phraseIdLeaf],
  ['tts.engine', enumLeaf('语音合成引擎', ENGINES, 'local（本机）、edge（Edge 神经语音）、breezeblue（BreezeBlue）或 api（在线接口）')],
  ['tts.local.voice', shortText('本机语音名', { max: 200 })],
  ['tts.local.rate', intLeaf('语速', -10, 10)],
  ['tts.local.volume', intLeaf('本机合成音量', 0, 100)],
  ['tts.edge.voice', shortText('Edge 神经音色', { min: 1, max: 120 })],
  ['tts.edge.rate', intLeaf('Edge 语速', -10, 10)],
  ['tts.edge.pitch', intLeaf('Edge 音调', -50, 50, 'Hz')],
  ['tts.breezeblue.baseUrl', (v) => {
    if (typeof v !== 'string') return bad('BreezeBlue 接口地址要是字符串');
    const s = v.trim();
    if (s.length > 500) return bad('BreezeBlue 接口地址太长（最多 500 个字符）');
    const p = baseUrlProblem(s);
    return p ? bad(p) : ok(s || 'https://api.breeze.blue/v1');
  }],
  ['tts.breezeblue.voiceId', shortText('BreezeBlue 主音色 ID', { max: 160 })],
  ['tts.breezeblue.voiceIdEn', shortText('BreezeBlue 英文音色 ID', { max: 160 })],
  ['tts.breezeblue.voiceIdJa', shortText('BreezeBlue 日文音色 ID', { max: 160 })],
  ['tts.breezeblue.stability', floatLeaf('BreezeBlue 稳定性', 0, 1)],
  ['tts.breezeblue.similarityBoost', floatLeaf('BreezeBlue 相似度', 0, 1)],
  ['tts.breezeblue.cleanMarkdown', boolLeaf('朗读前清洗 Markdown 与网址')],
  ['tts.api.provider', enumLeaf('在线 API 协议模板', API_PROVIDERS, 'openai、fish、cosyvoice、gptsovits 或 doubao')],
  ['tts.api.baseUrl', (v) => {
    if (typeof v !== 'string') return bad('语音接口地址要是字符串');
    const s = v.trim();
    if (s.length > 500) return bad('语音接口地址太长（最多 500 个字符）');
    const p = baseUrlProblem(s);
    return p ? bad(p) : ok(s);
  }],
  ['tts.api.model', shortText('语音模型名', { min: 1, max: 100 })],
  ['tts.api.voice', shortText('接口音色', { min: 1, max: 100 })],
  ['tts.api.format', enumLeaf('音频格式', API_FORMATS, 'wav、mp3 或 auto（自动兼容）')],
  ['cache.maxEntries', intLeaf('缓存条数上限', 1, 10000)],
  ['cache.maxMB', intLeaf('缓存大小上限', 1, 2048, 'MB')],
]);
const BRANCHES = new Set([
  'events', 'events.attention', 'events.done', 'events.attention.sound', 'events.done.sound',
  'tts', 'tts.local', 'tts.edge', 'tts.breezeblue', 'tts.api', 'cache',
]);
// GET 回显、但不由 POST 写的只读字段：客户端把整份配置原样 POST 回来也不报错
const READ_ONLY = new Set(['tts.api.hasKey', 'tts.api.keySource', 'tts.breezeblue.hasKey', 'tts.breezeblue.keySource']);
const KEY_PATH = 'tts.api.key';
const BREEZEBLUE_KEY_PATH = 'tts.breezeblue.key';

function setIn(obj, dotted, value) {
  const ks = dotted.split('.');
  let o = obj;
  for (let i = 0; i < ks.length - 1; i++) o = o[ks[i]];
  o[ks[ks.length - 1]] = value;
}

/**
 * 部分更新。patch 只写要改的项。
 * @returns {{ ok: boolean, next: object, errors: Array<{field,message}>, key: undefined|string }}
 *   key：undefined = 这次不动密钥；'' = 清除；其它 = 新密钥（只在内存里过，绝不放进 next）。
 *   ★ 错误句子里绝不回显密钥。
 */
export function applyPatch(current, patch, { phraseExists = () => true } = {}) {
  const errors = [];
  const err = (field, message) => errors.push({ field, message });
  const next = structuredClone(current);
  let key;
  let breezeBlueKey;
  if (!isObj(patch)) {
    return { ok: false, next: current, errors: [{ field: '(body)', message: '请求体要是一个 JSON 对象' }], key, breezeBlueKey };
  }
  const walk = (node, prefix) => {
    for (const [k, v] of Object.entries(node)) {
      const p = prefix ? prefix + '.' + k : k;
      if (p === KEY_PATH || p === BREEZEBLUE_KEY_PATH) {
        if (typeof v !== 'string') { err(p, 'API 密钥要是字符串（传空字符串表示清除）'); continue; }
        const s = v.trim();
        if (!s) {
          if (p === BREEZEBLUE_KEY_PATH) breezeBlueKey = '';
          else key = '';
          continue;
        }
        if (/[\s\u0000-\u001f\u007f]/.test(s)) { err(p, 'API 密钥里不能有空格、换行或控制字符'); continue; }
        if (s.length > 1024) { err(p, 'API 密钥太长（超过 1024 个字符）'); continue; }
        if (p === BREEZEBLUE_KEY_PATH) breezeBlueKey = s;
        else key = s;
        continue;
      }
      if (READ_ONLY.has(p)) continue;
      if (BRANCHES.has(p)) {
        if (!isObj(v)) err(p, p + ' 要是一个对象');
        else walk(v, p);
        continue;
      }
      const leaf = LEAVES.get(p);
      if (!leaf) { err(p, '没有这个配置项：' + p); continue; }
      const r = leaf(v);
      if (r.ok) setIn(next, p, r.value);
      else err(p, r.message);
    }
  };
  walk(patch, '');

  // 跨字段：只查这次动到的那一类事件（磁盘上已有的旧状态不在这里翻旧账）
  for (const kind of EVENT_KINDS) {
    const touched = isObj(patch.events) && isObj(patch.events[kind]) && isObj(patch.events[kind].sound);
    if (!touched) continue;
    const snd = next.events[kind].sound;
    const at = 'events.' + kind + '.sound.';
    if (snd.mode === 'tts' && !snd.text) err(at + 'text', '选了语音播报，但播报文字是空的');
    if (snd.mode === 'phrase') {
      if (!snd.phraseId) err(at + 'phraseId', '选了常用语音，但还没指定是哪一条');
      else if (!phraseExists(snd.phraseId)) err(at + 'phraseId', '常用语音库里没有这一条（' + snd.phraseId + '）');
    }
  }
  return { ok: errors.length === 0, next: errors.length ? current : next, errors, key, breezeBlueKey };
}

/**
 * 从磁盘读来的内容（可能是旧版本、被手改过、半截）→ 一份完整合法的配置。
 * ★ 宽进：哪一项不合法就退回那一项的默认值，绝不因为一个字段让整个提示音起不来。
 */
export function sanitizeLoaded(raw) {
  const out = defaultSettings();
  if (!isObj(raw)) return out;
  const pick = (node, prefix) => {
    for (const [k, v] of Object.entries(node)) {
      const p = prefix ? prefix + '.' + k : k;
      if (BRANCHES.has(p)) { if (isObj(v)) pick(v, p); continue; }
      const leaf = LEAVES.get(p);
      if (!leaf) continue;
      const r = leaf(v);
      if (r.ok) setIn(out, p, r.value);
    }
  };
  pick(raw, '');
  for (const kind of EVENT_KINDS) {
    const snd = out.events[kind].sound;
    if (snd.mode === 'tts' && !snd.text) snd.text = defaultSettings().events[kind].sound.text;
    if (snd.mode === 'phrase' && !snd.phraseId) snd.mode = 'chime';
  }
  return out;
}

/** GET /api/notify/config 的形状：配置 + 密钥只给「有没有」和「从哪来」。 */
export function publicConfig(settings, { hasKey = false, keySource = 'none', breezeBlueHasKey = false, breezeBlueKeySource = 'none' } = {}) {
  const c = structuredClone(settings);
  c.tts.api.hasKey = Boolean(hasKey);
  c.tts.api.keySource = keySource;
  if (c.tts.breezeblue) {
    c.tts.breezeblue.hasKey = Boolean(breezeBlueHasKey);
    c.tts.breezeblue.keySource = breezeBlueKeySource;
  }
  return c;
}

/** 读配置文件。文件不在 = 默认值；读坏了 = 默认值 + loadError（下次保存时覆盖）。 */
export function loadSettings(file) {
  let text;
  try { text = fs.readFileSync(file, 'utf8'); }
  catch (e) {
    if (e && e.code === 'ENOENT') return { settings: defaultSettings(), loadError: null, exists: false };
    return { settings: defaultSettings(), loadError: '读不了提示音配置：' + String((e && e.message) || e), exists: true };
  }
  try {
    return { settings: sanitizeLoaded(JSON.parse(text.replace(/^\uFEFF/, ''))), loadError: null, exists: true };
  } catch (e) {
    return { settings: defaultSettings(), loadError: '提示音配置不是合法 JSON（已按默认值运行）：' + String((e && e.message) || e), exists: true };
  }
}

let tmpSeq = 0;

/**
 * 原子写：同目录 .tmp → rename。要么旧文件整份还在，要么新文件整份在位。
 * ★ Windows 上文件正被杀毒 / 索引占着时 rename 会 EBUSY / EPERM —— 退避重试几次再报错。
 */
export async function writeJsonAtomic(file, obj) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  tmpSeq += 1;
  const tmp = file + '.' + process.pid + '.' + tmpSeq + '.tmp';
  fs.writeFileSync(tmp, JSON.stringify(obj, null, 2) + '\n', 'utf8');
  let lastErr = null;
  for (let i = 0; i < 5; i++) {
    try { fs.renameSync(tmp, file); return; }
    catch (e) { lastErr = e; await new Promise((r) => setTimeout(r, 40 * (i + 1))); }
  }
  try { fs.unlinkSync(tmp); } catch { /* ignore */ }
  throw new Error('写盘失败（文件可能正被别的程序占着）：' + String((lastErr && lastErr.message) || lastErr));
}

export function saveSettings(file, settings) {
  return writeJsonAtomic(file, settings);
}
