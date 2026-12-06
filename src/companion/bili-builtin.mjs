// src/companion/bili-builtin.mjs —— 桌宠内置 B 站纯文本只读解析器（零外部 npm 依赖）
//
// ★ 开源致谢（MIT License）：
//   本模块复用了开源项目 Sacredbluedragon/dsh-bili-watch（MIT）的核心纯文本接口设计与风控防线：
//   - WBI 签名（nav + mixinKey + w_rid）
//   - 匿名 buvid3 懒生成与防裸奔默认请求头（UA + Referer）
//   - 412 / -352 / HTML 风控页识别与静默退避
//   - 弹幕 XML 四路解压（inflateRaw / inflate / gunzip / brotli）与刷屏剔除 + 30s 热区分桶算法
//
// ★ 面向桌宠休闲陪伴的轻量化铁律：
//   1. 纯只读、纯匿名、纯文本：只查 view 元数据/简介、高赞热评、弹幕热区与现成公开字幕；
//   2. 绝不在桌宠后台自动下载视频、绝不运行本地 ASR 转写或抽帧 OCR，零带宽/CPU 负担；
//   3. 内置 15 分钟内存缓存与风控冷却，遇网络失败或风控静默降级返回 null，绝不阻塞桌宠主流程。

import { createHash, randomBytes } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';

export const BILI_UA =
  'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36';
export const BILI_REF = 'https://www.bilibili.com/';

const MIXIN_KEY_ENC_TAB = [
  46, 47, 18, 2, 53, 8, 23, 32, 15, 50, 10, 31, 58, 3, 45, 35, 27, 43, 5, 49, 33, 9, 42, 19, 29, 28, 14, 39, 12, 38,
  41, 13, 37, 48, 7, 16, 24, 55, 40, 61, 26, 17, 0, 1, 60, 51, 30, 4, 22, 25, 54, 21, 56, 59, 6, 63, 57, 62, 11, 36,
  20, 34, 44, 52,
];

const WBI_CACHE_TTL_MS = 15 * 60_000;
const BRIEF_CACHE_TTL_MS = 15 * 60_000;
const BRIEF_CACHE_MAX = 32;
const RISK_BACKOFF_MS = 3 * 60_000;
const REQ_TIMEOUT_MS = 5_500;

function clipStr(s, max) {
  const t = String(s == null ? '' : s).replace(/\s+/g, ' ').trim();
  if (!t) return '';
  return t.length <= max ? t : t.slice(0, Math.max(1, max - 1)) + '…';
}

function getMixinKey(orig) {
  return MIXIN_KEY_ENC_TAB.map((n) => orig[n] || '')
    .join('')
    .slice(0, 32);
}

export function wbiSign(params, imgKey, subKey, nowSec = Math.round(Date.now() / 1000)) {
  const mixinKey = getMixinKey(String(imgKey || '') + String(subKey || ''));
  const p = { ...params, wts: nowSec };
  const query = Object.keys(p)
    .sort()
    .map((k) => `${encodeURIComponent(k)}=${encodeURIComponent(String(p[k]).replace(/[!'()*]/g, ''))}`)
    .join('&');
  const wRid = createHash('md5').update(query + mixinKey).digest('hex');
  return `${query}&w_rid=${wRid}`;
}

export function extractBvid(raw) {
  const m = String(raw || '').match(/\b(BV1[0-9A-Za-z]{9})\b/);
  return m ? m[1] : '';
}

/**
 * 从 Windows GSMTC / 浏览器窗口标题中精准识别 B 站直播间与投稿视频。
 * 示例：
 *   - "接触派的溃败 - 瓜熟迪落拉 - 哔哩哔哩直播，二次元弹幕直播平台"
 *     -> { kind: 'bilibili_live', cleanTitle: '接触派的溃败', author: '瓜熟迪落拉', bvid: '' }
 *   - "【深度】某个视频标题_哔哩哔哩_bilibili"
 *     -> { kind: 'bilibili_video', cleanTitle: '【深度】某个视频标题', author: '', bvid: '' }
 */
export function parseBiliMediaDescriptor(rawTitle = '', rawArtist = '') {
  const title = String(rawTitle || '').trim();
  const artist = String(rawArtist || '').trim();
  const lower = title.toLowerCase();
  const bvid = extractBvid(title);
  const isBili = Boolean(bvid) || title.includes('哔哩哔哩') || lower.includes('bilibili');
  if (!isBili) {
    return { kind: 'none', cleanTitle: '', author: '', bvid: '' };
  }

  // 1. 优先识别 B 站直播间
  if (/哔哩哔哩直播|bilibili\s*直播/i.test(title)) {
    const stripped = title
      .replace(/\s*[-–—|_]\s*哔哩哔哩直播.*$/i, '')
      .replace(/\s*[-–—|_]\s*bilibili\s*直播.*$/i, '')
      .trim();
    let cleanTitle = stripped;
    let author = artist;
    // B 站直播间常见标题格式：「房间标题 - 主播名」
    const parts = stripped.split(/\s+[-–—]\s+/).map((x) => x.trim()).filter(Boolean);
    if (parts.length >= 2) {
      if (!author) author = parts[parts.length - 1];
      cleanTitle = parts.slice(0, -1).join(' - ');
    }
    return {
      kind: 'bilibili_live',
      cleanTitle: clipStr(cleanTitle || stripped, 80),
      author: clipStr(author, 40),
      bvid: '',
    };
  }

  // 2. B 站投稿视频 / 番剧
  let cleanTitle = title
    .replace(/_哔哩哔哩_bilibili$/i, '')
    .replace(/\s*[-–—|_]\s*哔哩哔哩(?:弹幕视频网)?(?:_bilibili)?$/i, '')
    .replace(/\s*[-–—|_]\s*bilibili$/i, '')
    .replace(/\s*[-–—]\s*番剧\s*[-–—]\s*全集.*$/i, '')
    .trim();

  // 某些客户端会在标题尾部拼“ - UP主名”
  let author = artist;
  if (!author) {
    const segs = cleanTitle.split(/\s+[-–—]\s+/).map((x) => x.trim()).filter(Boolean);
    if (segs.length >= 2 && segs[segs.length - 1].length <= 24 && segs[0].length >= 6) {
      // 保留完整标题，不强拆以免误伤标题里的连字符
      cleanTitle = cleanTitle.trim();
    }
  }

  // 过滤纯首页/搜索页/动态页，避免把“哔哩哔哩 (゜-゜)つロ 干杯~”当成视频去搜
  if (
    !bvid &&
    (!cleanTitle ||
      cleanTitle.length < 3 ||
      /^(?:哔哩哔哩|bilibili|首页|动态|热门|排行榜|消息中心|个人空间)/i.test(cleanTitle) ||
      cleanTitle.includes('(゜-゜)つロ'))
  ) {
    return { kind: 'none', cleanTitle: '', author: '', bvid: '' };
  }

  return {
    kind: 'bilibili_video',
    cleanTitle: clipStr(cleanTitle, 90),
    author: clipStr(author, 40),
    bvid,
  };
}

function fmtSec(sec) {
  const s = Math.max(0, Math.floor(Number(sec) || 0));
  const m = Math.floor(s / 60);
  const r = s % 60;
  return `${String(m).padStart(2, '0')}:${String(r).padStart(2, '0')}`;
}

/**
 * 解析 B 站弹幕 XML 并提炼热区与高频词（纯函数，源自 dsh-bili-watch 刷屏剔除 + 分桶算法）
 */
export function analyzeDanmakuXml(xml, { bucketSec = 30, topPeaks = 2, topWords = 6 } = {}) {
  const text = String(xml || '');
  const xmlIsEnvelope = text.includes('<i>');
  const all = [...text.matchAll(/<d p="([^"]*)">([^<]*)<\/d>/g)]
    .map((m) => {
      const a = String(m[1] || '').split(',');
      return {
        t: Number(a[0]),
        text: clipStr(
          String(m[2] || '')
            .replace(/&amp;/g, '&')
            .replace(/&lt;/g, '<')
            .replace(/&gt;/g, '>')
            .replace(/&quot;/g, '"'),
          40,
        ),
      };
    })
    .filter((x) => Number.isFinite(x.t) && x.text);

  if (!all.length) {
    return { ok: xmlIsEnvelope, count: 0, keywords: [], peaks: [] };
  }

  // 刷屏剔除：归一化后单句占全片 >30% 且 >=20 条视作仪式刷屏弹幕
  const norm = (s) => s.replace(/[\s\p{P}\p{S}]/gu, '');
  const keyCounts = new Map();
  for (const x of all) {
    const k = norm(x.text) || '<sym>';
    keyCounts.set(k, (keyCounts.get(k) || 0) + 1);
  }
  const spamKeys = [];
  for (const [k, c] of keyCounts.entries()) {
    if (c >= 20 && c / all.length > 0.3) spamKeys.push(k);
  }
  const isSpam = (t) => {
    const k = norm(t);
    return !k || spamKeys.some((s) => k.includes(s));
  };

  const buckets = new Map();
  const allFreq = new Map();
  for (const x of all) {
    if (isSpam(x.text)) continue;
    const bKey = Math.floor(x.t / bucketSec) * bucketSec;
    if (!buckets.has(bKey)) buckets.set(bKey, []);
    buckets.get(bKey).push(x.text);
    if (x.text.length >= 2) {
      allFreq.set(x.text, (allFreq.get(x.text) || 0) + 1);
    }
  }

  const keywords = [...allFreq.entries()]
    .sort((a, b) => b[1] - a[1])
    .slice(0, topWords)
    .map(([word, count]) => (count > 1 ? `${clipStr(word, 20)}×${count}` : clipStr(word, 20)));

  const peaks = [...buckets.entries()]
    .sort((a, b) => b[1].length - a[1].length)
    .slice(0, topPeaks)
    .map(([startSec, items]) => {
      const local = new Map();
      for (const w of items) local.set(w, (local.get(w) || 0) + 1);
      const top = [...local.entries()]
        .sort((a, b) => b[1] - a[1])
        .slice(0, 3)
        .map(([w]) => clipStr(w, 18));
      return {
        range: `${fmtSec(startSec)}-${fmtSec(startSec + bucketSec)}`,
        count: items.length,
        samples: top,
      };
    });

  return { ok: true, count: all.length, keywords, peaks };
}

function normalizeMatchText(s) {
  return String(s || '')
    .replace(/<[^>]+>/g, '')
    .toLowerCase()
    .replace(/[\s\p{P}\p{S}]+/gu, '');
}

function titleMatchScore(targetTitle, targetAuthor, candTitle, candAuthor) {
  const a = normalizeMatchText(targetTitle);
  const b = normalizeMatchText(candTitle);
  if (!a || !b) return 0;
  let score = 0;
  if (a === b) score += 100;
  else if (b.includes(a) || a.includes(b)) score += 72;
  else {
    // 2-gram 重合率（对中文标题极准）
    const grams = new Set();
    for (let i = 0; i < a.length - 1; i++) grams.add(a.slice(i, i + 2));
    if (grams.size > 0) {
      let hit = 0;
      for (const g of grams) if (b.includes(g)) hit++;
      score += Math.round((hit / grams.size) * 65);
    }
  }
  const ta = normalizeMatchText(targetAuthor);
  const ca = normalizeMatchText(candAuthor);
  if (ta && ca) {
    if (ta === ca) score += 35;
    else if (ca.includes(ta) || ta.includes(ca)) score += 20;
  }
  return score;
}

export function createBiliCompanionClient({
  dataDir = '',
  fetchImpl = null,
  nowFn = () => Date.now(),
} = {}) {
  const doFetch = fetchImpl || globalThis.fetch;
  let anonCookieCache = '';
  let wbiCache = { imgKey: '', subKey: '', at: 0 };
  let riskUntil = 0;
  const briefCache = new Map(); // cacheKey -> { at, brief }

  function resolveAnonBuvid3() {
    const file = dataDir ? path.join(dataDir, '.companion-bili-buvid3') : '';
    if (file) {
      try {
        const v = fs.readFileSync(file, 'utf8').trim();
        if (/^[0-9A-F]{32}infoc$/i.test(v)) return v;
      } catch {}
    }
    const v = randomBytes(16).toString('hex').toUpperCase() + 'infoc';
    if (file) {
      try {
        fs.mkdirSync(path.dirname(file), { recursive: true });
        fs.writeFileSync(file, v, 'utf8');
      } catch {}
    }
    return v;
  }

  function anonHeaders() {
    if (!anonCookieCache) {
      anonCookieCache = `buvid3=${resolveAnonBuvid3()}; LIVE_BUVID=AUTO2017312312312312; PVID=1`;
    }
    return {
      'User-Agent': BILI_UA,
      Referer: BILI_REF,
      Cookie: anonCookieCache,
    };
  }

  async function jget(url, headers = anonHeaders()) {
    if (typeof doFetch !== 'function') return { code: -1, message: 'no fetch' };
    const ac = new AbortController();
    const timer = setTimeout(() => {
      try { ac.abort('bili_timeout'); } catch {}
    }, REQ_TIMEOUT_MS);
    if (timer.unref) timer.unref();
    try {
      const r = await doFetch(url, { headers, signal: ac.signal });
      const text = await r.text();
      if (r.status === 412) {
        riskUntil = nowFn() + RISK_BACKOFF_MS;
        return { code: -412, message: 'risk_412' };
      }
      if (!r.ok) return { code: -r.status, message: `HTTP ${r.status}` };
      const ctype = String((r.headers && r.headers.get && r.headers.get('content-type')) || '').toLowerCase();
      if (ctype.includes('text/html')) {
        riskUntil = nowFn() + RISK_BACKOFF_MS;
        return { code: -412, message: 'risk_html' };
      }
      const parsed = JSON.parse(text);
      if (parsed && parsed.code === -352) {
        riskUntil = nowFn() + RISK_BACKOFF_MS;
      }
      return parsed;
    } catch (err) {
      return { code: -999, message: String((err && err.message) || err) };
    } finally {
      clearTimeout(timer);
    }
  }

  async function ensureWbiKeys() {
    const now = nowFn();
    if (wbiCache.imgKey && wbiCache.subKey && now - wbiCache.at < WBI_CACHE_TTL_MS) {
      return wbiCache;
    }
    const j = await jget('https://api.bilibili.com/x/web-interface/nav');
    const imgUrl = j?.data?.wbi_img?.img_url || '';
    const subUrl = j?.data?.wbi_img?.sub_url || '';
    const imgKey = String(imgUrl).split('/').pop().split('.')[0] || '';
    const subKey = String(subUrl).split('/').pop().split('.')[0] || '';
    if (imgKey && subKey) {
      wbiCache = { imgKey, subKey, at: now };
    }
    return wbiCache;
  }

  async function searchBestVideo(cleanTitle, author = '') {
    const kw = clipStr(cleanTitle, 52);
    if (!kw || kw.length < 3) return '';
    const k = await ensureWbiKeys();
    if (!k.imgKey || !k.subKey) return '';
    const q = wbiSign(
      { search_type: 'video', keyword: kw, page: '1', page_size: '6' },
      k.imgKey,
      k.subKey,
      Math.round(nowFn() / 1000),
    );
    const j = await jget(`https://api.bilibili.com/x/web-interface/search/type?${q}`);
    if (!j || j.code !== 0) return '';
    const list = Array.isArray(j?.data?.result) ? j.data.result : [];
    let bestBvid = '';
    let bestScore = 0;
    for (const item of list) {
      if (!item || !item.bvid) continue;
      const sc = titleMatchScore(cleanTitle, author, item.title || '', item.author || '');
      if (sc > bestScore) {
        bestScore = sc;
        bestBvid = String(item.bvid);
      }
    }
    return bestScore >= 46 ? bestBvid : '';
  }

  async function fetchDanmakuXml(cid) {
    if (!cid || typeof doFetch !== 'function') return '';
    const ac = new AbortController();
    const timer = setTimeout(() => {
      try { ac.abort('bili_dm_timeout'); } catch {}
    }, REQ_TIMEOUT_MS);
    if (timer.unref) timer.unref();
    try {
      const r = await doFetch(`https://comment.bilibili.com/${cid}.xml`, {
        headers: { 'User-Agent': BILI_UA, Referer: 'https://www.bilibili.com/video/BV1/' },
        signal: ac.signal,
      });
      if (!r.ok) return '';
      const buf = Buffer.from(await r.arrayBuffer());
      let xml = buf.toString('utf8');
      if (!xml.includes('<d ') && !xml.includes('<i>')) {
        for (const fn of ['inflateRawSync', 'inflateSync', 'gunzipSync', 'brotliDecompressSync']) {
          try {
            const out = zlib[fn](buf).toString('utf8');
            if (out.includes('<d ') || out.includes('<i>')) {
              xml = out;
              break;
            }
          } catch {}
        }
      }
      return xml;
    } catch {
      return '';
    } finally {
      clearTimeout(timer);
    }
  }

  async function fetchPublicSubtitlePreview(aid, cid) {
    if (!aid || !cid) return '';
    const k = await ensureWbiKeys();
    if (!k.imgKey || !k.subKey) return '';
    const q = wbiSign({ aid, cid }, k.imgKey, k.subKey, Math.round(nowFn() / 1000));
    const j = await jget(`https://api.bilibili.com/x/player/wbi/v2?${q}`);
    if (!j || j.code !== 0) return '';
    const subs = Array.isArray(j?.data?.subtitle?.subtitles) ? j.data.subtitle.subtitles : [];
    const track = subs.find((s) => s && s.subtitle_url);
    if (!track) return '';
    const subUrl = String(track.subtitle_url).startsWith('//')
      ? 'https:' + track.subtitle_url
      : String(track.subtitle_url);
    const sj = await jget(subUrl, { 'User-Agent': BILI_UA });
    const body = Array.isArray(sj?.body) ? sj.body : [];
    if (!body.length) return '';
    return clipStr(body.map((x) => x.content || '').join(' '), 220);
  }

  function rememberCache(key, brief) {
    briefCache.set(key, { at: nowFn(), brief });
    while (briefCache.size > BRIEF_CACHE_MAX) {
      const oldestKey = briefCache.keys().next().value;
      if (oldestKey === undefined) break;
      briefCache.delete(oldestKey);
    }
  }

  /**
   * 按需将当前 B 站视频转为 ≤ 420 字的高密度纯文本上下文（面向 DeepSeek v4.1f 等纯文本模型）。
   */
  async function fetchVideoBrief({ bvid = '', title = '', author = '' } = {}) {
    const now = nowFn();
    const cacheKey = bvid || `${normalizeMatchText(title)}:${normalizeMatchText(author)}`;
    if (!cacheKey || cacheKey === ':') return null;

    const hit = briefCache.get(cacheKey);
    if (hit && now - hit.at < BRIEF_CACHE_TTL_MS) {
      return hit.brief;
    }
    if (now < riskUntil) {
      return null;
    }

    let resolvedBvid = extractBvid(bvid) || extractBvid(title);
    if (!resolvedBvid && title) {
      resolvedBvid = await searchBestVideo(title, author);
    }
    if (!resolvedBvid) {
      rememberCache(cacheKey, null);
      return null;
    }

    const vj = await jget(`https://api.bilibili.com/x/web-interface/view?bvid=${encodeURIComponent(resolvedBvid)}`);
    if (!vj || vj.code !== 0 || !vj.data) {
      rememberCache(cacheKey, null);
      return null;
    }
    const d = vj.data;
    const aid = d.aid;
    const cid = Array.isArray(d.pages) && d.pages[0] ? d.pages[0].cid : d.cid;

    // 并行拉取高赞热评 + 弹幕热区 + 可选公开字幕（任一失败均静默跳过）
    const [replyRes, dmXml, subPreview] = await Promise.all([
      aid ? jget(`https://api.bilibili.com/x/v2/reply/main?type=1&oid=${aid}&mode=3&next=0&ps=5`) : Promise.resolve(null),
      cid ? fetchDanmakuXml(cid) : Promise.resolve(''),
      aid && cid ? fetchPublicSubtitlePreview(aid, cid) : Promise.resolve(''),
    ]);

    const topComments = [];
    if (replyRes && replyRes.code === 0 && replyRes.data) {
      const pushReply = (r, tag = '') => {
        const msg = clipStr(r?.content?.message || '', 64);
        if (!msg) return;
        topComments.push(tag ? `[${tag}]${msg}` : msg);
      };
      if (replyRes.data.top?.upper) pushReply(replyRes.data.top.upper, 'UP置顶');
      for (const r of replyRes.data.replies || []) {
        if (topComments.length >= 4) break;
        pushReply(r);
      }
    }

    const dm = dmXml ? analyzeDanmakuXml(dmXml, { topPeaks: 2, topWords: 5 }) : { ok: false, keywords: [], peaks: [] };
    const desc = clipStr(d.desc || '', 130);
    const lines = [
      `视频：${clipStr(d.title || title, 64)}（UP：${clipStr(d.owner?.name || author, 24)}，分区：${clipStr(d.tname || '', 16)}，时长 ${fmtSec(d.duration)}）`,
    ];
    if (desc && desc !== '-') lines.push(`简介：${desc}`);
    if (subPreview) lines.push(`字幕摘录：${subPreview}`);
    if (dm.keywords.length) lines.push(`弹幕热词：${dm.keywords.join(' / ')}`);
    if (topComments.length) lines.push(`热评：${topComments.slice(0, 3).join('；')}`);

    const brief = {
      ok: true,
      bvid: resolvedBvid,
      title: clipStr(d.title || title, 80),
      author: clipStr(d.owner?.name || author, 40),
      tname: clipStr(d.tname || '', 24),
      durationSec: Number(d.duration) || 0,
      views: Number(d.stat?.view) || 0,
      desc,
      topComments,
      danmakuKeywords: dm.keywords,
      danmakuPeaks: dm.peaks,
      subtitlePreview: subPreview,
      compactPromptText: clipStr(lines.join('\n'), 440),
    };
    rememberCache(cacheKey, brief);
    if (resolvedBvid !== cacheKey) rememberCache(resolvedBvid, brief);
    return brief;
  }

  return {
    fetchVideoBrief,
    searchBestVideo,
    clearCache: () => {
      briefCache.clear();
      wbiCache = { imgKey: '', subKey: '', at: 0 };
      riskUntil = 0;
    },
  };
}
