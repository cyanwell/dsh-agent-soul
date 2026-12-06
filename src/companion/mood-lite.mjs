// src/companion/mood-lite.mjs —— 桌宠轻量半衰期心情状态（复用 aurabot/src/features/companion.js 思路）
//
// ★ 设计要点：
//   1. 零额外 LLM 调用（纯关键词微调 + 3 小时半衰期回落至基线 60）；
//   2. 平常区间（50~69）返回空串，绝不写入包尾、绝不污染上下文；
//   3. 明显开心或低落时才通过 <runtime_tail> 包尾注入一句极短语气提示，100% 保护前缀缓存；
//   4. 只读模式下（readonly=true）只在内存推算，不写盘。

import fs from 'node:fs';
import path from 'node:path';

const UP_WORDS = [
  '喜欢你', '爱你', '想你', '可爱', '好看', '漂亮', '聪明', '真棒', '厉害',
  '谢谢', '辛苦', '晚安', '早安', '抱抱', '摸摸', '贴贴', '乖', '宝贝', '哈哈哈', '好耶',
];
const DOWN_WORDS = [
  '讨厌', '烦死', '闭嘴', '笨', '蠢', '无聊', '走开', '别理我', '不理你', '别说话', '生气', '难过', '烦人',
];

const DEFAULT_BASE = 60;
const DEFAULT_HALF_LIFE_HOURS = 3;

export function moodLabel(v) {
  if (v >= 85) return '超开心';
  if (v >= 70) return '心情不错';
  if (v >= 50) return '平平常常';
  if (v >= 35) return '有点低落';
  return '不太开心';
}

const MOOD_STYLE = Object.freeze({
  超开心: '语气轻快活泼些，可以带点小雀跃或调皮',
  心情不错: '语气柔和轻快，自然接话',
  平平常常: '',
  有点低落: '话稍微少一点、语气偏软偏懒',
  不太开心: '带一点小委屈或小脾气，回得更简短',
});

export function decayedMoodValue(value, at, halfLifeHours = DEFAULT_HALF_LIFE_HOURS, now = Date.now(), base = DEFAULT_BASE) {
  const h = Math.max(0, (now - (Number(at) || now)) / 3600_000);
  const hl = Number(halfLifeHours) > 0 ? Number(halfLifeHours) : DEFAULT_HALF_LIFE_HOURS;
  return base + ((Number(value) || base) - base) * Math.pow(0.5, h / hl);
}

export function scoreMoodDelta(text) {
  const t = String(text == null ? '' : text);
  let d = 0;
  for (const w of UP_WORDS) if (t.includes(w)) d += 6;
  for (const w of DOWN_WORDS) if (t.includes(w)) d -= 8;
  return Math.max(-18, Math.min(18, d));
}

function moodFilePath(dataDir) {
  return path.join(String(dataDir || 'data'), 'companion-mood.json');
}

function readMoodState(file) {
  try {
    if (fs.existsSync(file)) {
      const parsed = JSON.parse(fs.readFileSync(file, 'utf8'));
      if (parsed && typeof parsed === 'object') {
        return {
          value: Number.isFinite(Number(parsed.value)) ? Number(parsed.value) : DEFAULT_BASE,
          at: Number.isFinite(Number(parsed.at)) ? Number(parsed.at) : Date.now(),
          reason: String(parsed.reason || ''),
        };
      }
    }
  } catch { /* ignore */ }
  return { value: DEFAULT_BASE, at: Date.now(), reason: '' };
}

function writeMoodStateAtomic(file, state) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const tmp = file + '.tmp.' + process.pid + '.' + Date.now();
  fs.writeFileSync(tmp, JSON.stringify(state, null, 2) + '\n', 'utf8');
  fs.renameSync(tmp, file);
}

export function createCompanionMood({ dataDir = 'data', halfLifeHours = DEFAULT_HALF_LIFE_HOURS } = {}) {
  const file = moodFilePath(dataDir);
  let memState = null;

  function load() {
    if (!memState) memState = readMoodState(file);
    return memState;
  }

  function current(now = Date.now()) {
    const s = load();
    return Math.round(decayedMoodValue(s.value, s.at, halfLifeHours, now, DEFAULT_BASE));
  }

  function snapshot(now = Date.now()) {
    const s = load();
    const v = current(now);
    const label = moodLabel(v);
    return {
      value: v,
      label,
      reason: s.reason || '',
      updatedAt: new Date(s.at || now).toISOString(),
    };
  }

  function observe(text, { readonly = false } = {}) {
    const d = scoreMoodDelta(text);
    if (!d) return snapshot();
    const now = Date.now();
    const before = current(now);
    const next = {
      value: Math.max(10, Math.min(100, before + d)),
      at: now,
      reason: String(text || '').trim().slice(0, 20),
    };
    memState = next;
    if (!readonly) {
      try { writeMoodStateAtomic(file, next); } catch { /* 写盘失败不影响对话 */ }
    }
    return snapshot(now);
  }

  /** 仅在心情偏离平常（<50 或 >=70）时返回附注；平常返回空串（0 字节，不进包尾）。 */
  function tailSection(now = Date.now()) {
    const s = load();
    const v = current(now);
    const label = moodLabel(v);
    const style = MOOD_STYLE[label];
    if (!style) return null;
    const reasonText = s.reason ? `（因「${s.reason}」）` : '';
    return {
      id: 'companion-mood',
      title: '当前桌宠心情',
      text: `你现在${label}${reasonText}。这会自然影响语气：${style}。不用刻意说出自己的心情分数。`,
    };
  }

  return { current, snapshot, observe, tailSection };
}
