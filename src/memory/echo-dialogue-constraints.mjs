// AgentSoul 4.5.1 · ECHO Codex Issue 02 (Dialogue Constraints & Minimum Events)
// Pure zero-dependency math & finite-grammar dialogue reading model.
// The only external input is an ordered two-party exchange of [speaker, original words].
// Missing or unsupported context must never be read as negative evidence.
// Public outputs never authorize writes or certify real-world identity.

const INF = Number.POSITIVE_INFINITY;

const validName = (s) => typeof s === 'string' && s.trim().length > 0;

function validateEventQuery(rows, pair, bound) {
  if (!Array.isArray(rows) || !rows.every((r) => r && validName(r.to))) {
    throw new Error('declare the recipient in this reading');
  }
  if (
    !Array.isArray(pair) || pair.length !== 2 || pair[0] === pair[1]
    || pair.some((v) => !Number.isInteger(v) || v < 0 || v >= rows.length)
  ) {
    throw new Error('need two distinct mentions');
  }
  if (bound !== INF && (!Number.isSafeInteger(bound) || bound < 0)) {
    throw new Error('nonnegative upper limit required');
  }
  return [...pair].sort((a, b) => a - b);
}

/**
 * Classify same-event vs separate-event hypotheses against an upper bound.
 * Guards against comparing Infinity <= Infinity.
 */
export function classify(same, apart, bound = INF) {
  const s = Number.isFinite(same) && same <= bound;
  const d = Number.isFinite(apart) && apart <= bound;
  return {
    minSame: same,
    minApart: apart,
    minAny: Math.min(same, apart),
    state: s && d ? 'ambiguous' : s ? 'same' : d ? 'apart' : 'conflict',
  };
}

/**
 * Minimum-event solver under nondecreasing speech dates and relative day words.
 * Each event day is (speechDate + delta) where delta <= 0.
 * Enforces explicit size/width/step budgets and returns { state: 'incomplete' } on overflow.
 */
export function relativeDays(rows, pair, { bound = INF, otherRecipients = [], budget = 200000 } = {}) {
  const [a, b] = validateEventQuery(rows, pair, bound);
  if (rows.some((r) => !Number.isSafeInteger(r.delta) || r.delta > 0)) {
    throw new Error('only asserted current or past calendar days');
  }
  if (!Array.isArray(otherRecipients) || !otherRecipients.every(validName)) {
    throw new Error('invalid recipient coverage');
  }
  if (!Number.isSafeInteger(budget) || budget < 0) {
    throw new Error('invalid work budget');
  }
  const incomplete = () => ({ state: 'incomplete' });
  if (rows.length > 192 || rows.length > budget) return incomplete();

  const recipients = [...new Set(rows.map((r) => r.to))];
  const extras = [...new Set(otherRecipients)].filter((x) => !recipients.includes(x));
  const low = Math.min(...rows.map((r) => r.delta));
  const width = Math.max(...rows.map((r) => r.delta)) - low;
  if (width > 366) return incomplete();

  const base = width + 1;
  const points = rows.map((r) => ({ who: recipients.indexOf(r.to), u: r.delta - low }));
  let steps = 0;

  function solve(forceSame) {
    if (forceSame && points[a].who !== points[b].who) return { cost: INF };
    let current = [{ active: [], anchor: -1, cost: 0, previous: null }];
    for (let i = 0; i < rows.length; i++) {
      const next = new Map();
      const { u, who } = points[i];
      const cell = who * base + u;
      for (const state of current) {
        const maxGap = i === 0 ? 0 : base;
        for (let gap = 0; gap <= maxGap; gap++) {
          if (++steps > budget) return null;
          let anchor = i === a ? u : Math.max(-1, state.anchor - gap);
          const active = state.active.filter((v) => v % base >= gap).map((v) => v - gap);
          const hit = active.includes(cell);
          const sameCell = i === b && who === points[a].who && anchor === u;
          if (i === b && forceSame && !sameCell) continue;
          const cost = state.cost + Number(!hit) + Number(sameCell && !forceSame);
          if (!hit) {
            active.push(cell);
            active.sort((x, y) => x - y);
          }
          if (i >= b) anchor = -1;
          const key = anchor + '|' + active.join(',');
          if ((next.get(key)?.cost ?? INF) <= cost) continue;
          next.set(key, { active, anchor, cost, gap, previous: state });
        }
      }
      current = next.values();
    }
    let best;
    for (const u of current) {
      if (!best || u.cost < best.cost) best = u;
    }
    if (!best) return { cost: INF };
    const gaps = [];
    for (let cell = best; cell.previous; cell = cell.previous) gaps.push(cell.gap);
    gaps.reverse();
    let date = 0;
    const ids = new Map();
    const witness = rows.map((r, i) => {
      date += gaps[i];
      const eventDay = date + r.delta;
      const split = !forceSame && i === b && r.to === rows[a].to
        && eventDay === gaps.slice(0, a + 1).reduce((x, y) => x + y, 0) + rows[a].delta;
      const id = JSON.stringify([r.to, eventDay, split]);
      if (!ids.has(id)) ids.set(id, ids.size + 1);
      return { recipient: r.to, speechDay: date, eventDay, occurrence: ids.get(id) };
    });
    if (ids.size !== best.cost) throw new Error('inconsistent minimum witness');
    return { cost: best.cost + extras.length, witness, extraRecipients: extras };
  }

  const together = solve(true);
  if (!together) return incomplete();
  const separate = solve(false);
  if (!separate) return incomplete();
  return { ...classify(together.cost, separate.cost, bound), together, separate, steps };
}

function coverIntervals(demands) {
  const last = new Map();
  let count = 0;
  const ordered = [...demands].sort((a, b) => a.hi - b.hi);
  for (const { to, lo, hi, need = 1 } of ordered) {
    const recent = last.get(to) ?? [];
    let missing = need - recent.filter((x) => x >= lo).length;
    while (missing-- > 0) {
      recent.push(hi);
      count++;
    }
    last.set(to, recent.slice(-2));
  }
  return count;
}

/**
 * Alternative fragment: finite independent closed intervals on a single common scale.
 */
export function independentIntervals(rows, pair, { bound = INF } = {}) {
  const [i, j] = validateEventQuery(rows, pair, bound);
  if (rows.some((r) => !Number.isSafeInteger(r.lo) || !Number.isSafeInteger(r.hi) || r.hi < r.lo)) {
    throw new Error('finite independent closed intervals required');
  }
  const a = rows[i];
  const b = rows[j];
  const to = a.to;
  const joint = { to, lo: Math.max(a.lo, b.lo), hi: Math.min(a.hi, b.hi) };
  const inputs = rows.map(({ to: recipient, lo, hi }) => ({ to: recipient, lo, hi }));
  if (a.to !== b.to || joint.lo > joint.hi) {
    return classify(INF, coverIntervals(inputs), bound);
  }
  const combined = { to, lo: Math.min(a.lo, b.lo), hi: Math.max(a.hi, b.hi), need: 2 };
  return classify(coverIntervals([...inputs, joint]), coverIntervals([...inputs, combined]), bound);
}

// ── Finite-grammar dialogue reading model (Codex Issue 02 dialogue.mjs) ──

const normText = (s) => s.normalize('NFKC').trim().replace(/\s+/gu, '').replace(/[。!.]+$/u, '');
const DAY_MAP = new Map([['今天', 0], ['今儿', 0], ['昨天', -1], ['昨儿', -1], ['前天', -2]]);
const CN_NUMS = new Map([...'零一二三四五六七八九十'].map((s, i) => [s, i]));
CN_NUMS.set('两', 2);

const AMBIGUOUS_RE = /可能|应该|好像|大概|估计|也许|如果|计划|准备|要是|打算|听说|据说|改口|更正|搞错|记错|说错|刚才说|开玩笑|假设|大约|并非|不|没|未|否认|吗|呢|吧|嘛|[“”「」‘’"'《》:]/u;
const NON_PERSON_RE = /谁|他们|她们|大家|有人|别人|我|你|她|他|自己|对方|一人|个人|其他|另外|同事们|和|及|与|还有|小组|一遍|一次|明天|算了|稍后|等等|等会|刚才|这个|当然|就是|两次|昨天|今天|前天|两个|一共|私发|是|忘了|记得|知道/u;
const SUSPENDED_RE = /说错|记错|搞错|更正|改口|其实是|并非|撤回|没发|重发|补发|不是|口误/u;
const INJECTED_TURN_RE = /<!--\s*memory-system:echo-aside\s*-->|\[ECHO\s+(?:L0|L1|ASIDE)|<(?:system|tool|runtime_tail)\b|\[TOOL_REF/i;

const isAmbiguous = (s) => AMBIGUOUS_RE.test(s);
const isOnePerson = (s) => /^[\p{Script=Han}A-Za-z·]{2,10}$/u.test(s) && !NON_PERSON_RE.test(s) && !isAmbiguous(s);

const MENTION_PATTERNS = [
  /^(?<day>今天|昨天|前天|昨儿|今儿)?,?我把(?<item>[\p{Script=Han}A-Za-z0-9_-]{2,16}?)私发给(?:了)?(?<to>[\p{Script=Han}A-Za-z·]{2,10}?)了$/u,
  /^我(?<day>今天|昨天|前天|昨儿|今儿)把(?<item>[\p{Script=Han}A-Za-z0-9_-]{2,16}?)私发给(?:了)?(?<to>[\p{Script=Han}A-Za-z·]{2,10}?)了$/u,
  /^(?<item>[\p{Script=Han}A-Za-z0-9_-]{2,16}?),?我(?<day>今天|昨天|前天|昨儿|今儿)?私发给(?<to>[\p{Script=Han}A-Za-z·]{2,10}?)了$/u,
  /^(?<day>今天|昨天|前天|昨儿|今儿)?,?我给(?<to>[\p{Script=Han}A-Za-z·]{2,10}?)私发了(?<item>[\p{Script=Han}A-Za-z0-9_-]{2,16})$/u,
];

function parseMention(s) {
  if (isAmbiguous(s) || /[?]|计划|再|又|重发|补发|只是说/u.test(s)) return null;
  for (const re of MENTION_PATTERNS) {
    const hit = re.exec(s);
    if (!hit) continue;
    const { day, item, to } = hit.groups;
    if (!isOnePerson(to) || /私发|几次|一共|今天|昨天|前天|发给/u.test(item)) return null;
    return { to, item, delta: DAY_MAP.get(day) ?? null, day: day ?? null };
  }
  return null;
}

function parseGapQuestion(s) {
  const cleanQ = s.replace(/呢\?$/u, '?');
  if (!cleanQ.endsWith('?') || isAmbiguous(cleanQ)) return null;
  const count = /^([\p{Script=Han}A-Za-z0-9_-]{2,16}?),?你(?:一共|总共)私发(?:了|过)?几(?:次|回)\?$/u.exec(cleanQ);
  if (count) return { item: count[1], slot: 'count' };
  const to = /^([\p{Script=Han}A-Za-z0-9_-]{2,16}?),?你(?:还)?私发给(?:了|过)?谁(?:了)?\?$/u.exec(cleanQ);
  if (to) return { item: to[1], slot: 'recipient' };
  return null;
}

function parseFiller(slot, s) {
  if (isAmbiguous(s)) return null;
  if (slot === 'recipient') {
    const hit = /^(?:还(?:给了|给)|给了|给)?([\p{Script=Han}A-Za-z·]{2,10})$/u.exec(s);
    return hit && isOnePerson(hit[1]) ? hit[1] : null;
  }
  const m = /^(?:就|只|总共|一共|只有)?([零一二三四五六七八九十两]|\d{1,3})(?:次|回)(?:而已)?$/u.exec(s);
  return m ? CN_NUMS.get(m[1]) ?? Number(m[1]) : null;
}

export function readTurns(lines) {
  if (
    !Array.isArray(lines)
    || lines.some((r) => !Array.isArray(r) || r.length !== 2 || r.some((s) => typeof s !== 'string' || !s.trim()))
  ) {
    throw new Error('each turn needs a speaker and words');
  }
  if (lines.length > 64 || lines.some((r) => r[1].length > 280)) {
    return { state: 'incomplete' };
  }
  const speakers = new Set(lines.map((r) => r[0]));
  if (speakers.size > 2) return { state: 'group-ambiguous' };

  const mentions = [];
  const slots = [];
  const unread = [];
  const suspended = [];
  let pending = null;

  for (let k = 0; k < lines.length; k++) {
    const [who, line] = lines[k];
    const s = normText(line);
    const turn = k + 1;
    const previous = pending;
    pending = null;
    const q = parseGapQuestion(s);
    if (q) {
      pending = { ...q, who, turn };
      continue;
    }
    if (previous && previous.who !== who) {
      const value = parseFiller(previous.slot, s);
      if (value !== null) {
        slots.push({ owner: who, item: previous.item, slot: previous.slot, value, from: [previous.turn, turn] });
        continue;
      }
    }
    const m = parseMention(s);
    if (m) {
      mentions.push({ owner: who, turn, ...m });
    } else {
      unread.push(turn);
      if (SUSPENDED_RE.test(s)) suspended.push(turn);
    }
  }
  return { state: 'proposals', mentions, slots, unread, suspended };
}

/**
 * Learn tentative lexical substitution patterns from FULL original answers only.
 * Never feed guessed completions back into mineFrames.
 */
export function mineFrames(lines) {
  if (!Array.isArray(lines) || lines.length < 2) return [];
  const frames = new Map();
  for (let i = 1; i < lines.length; i++) {
    const pairPrev = lines[i - 1];
    const pairCurr = lines[i];
    if (!Array.isArray(pairPrev) || !Array.isArray(pairCurr)) continue;
    const [who, q] = pairPrev;
    const [reply, answer] = pairCurr;
    if (typeof who !== 'string' || typeof reply !== 'string' || typeof q !== 'string' || typeof answer !== 'string') continue;
    const s = normText(q);
    const t = normText(answer);
    if (
      who === reply || !s.endsWith('?') || !s.startsWith('你') || !t.startsWith('我')
      || isAmbiguous(s) || isAmbiguous(t) || t.includes('?')
    ) continue;
    const normalized = '我' + s.slice(1, -1);
    const pieces = normalized.split(/(谁|几|哪天|哪里|什么)/u);
    if (pieces.length !== 3) continue;
    const [left, word, right] = pieces;
    if (left.length + right.length < 4 || !t.startsWith(left) || !t.endsWith(right)) continue;
    const value = t.slice(left.length, t.length - right.length);
    if (!value || value.length > 15 || /[?!,。]|谁|几|哪天|哪里|什么/u.test(value)) continue;
    const key = JSON.stringify([left, word, right]);
    if (!frames.has(key)) frames.set(key, { left, word, right, values: new Set(), sources: [] });
    const f = frames.get(key);
    if (!f.values.has(value)) f.sources.push([i, i + 1]);
    f.values.add(value);
  }
  return [...frames.values()].map((f) => ({ ...f, values: [...f.values], status: 'lexical-proposal' }));
}

/**
 * Inspect conditional identity constraints between two mentions in a two-party exchange.
 * Always read-only ({ realWorld: 'unverified', write: false }).
 */
export function inspectDialogue(lines, { pair = [0, 1] } = {}) {
  const parsed = readTurns(lines);
  const safe = { realWorld: 'unverified', write: false };
  if (parsed.state !== 'proposals') return { ...safe, state: parsed.state };
  if (parsed.suspended.length) return { ...safe, state: 'review', parsed };

  const { mentions } = parsed;
  if (
    mentions.length < 2 || !Array.isArray(pair) || pair.length !== 2 || pair[0] === pair[1]
    || pair.some((k) => !Number.isInteger(k) || k < 0 || k >= mentions.length)
  ) {
    return { ...safe, state: 'need-two-mentions', parsed };
  }
  const [a, b] = [...pair].sort((x, y) => x - y).map((i) => mentions[i]);
  if (mentions.some((m) => m.owner !== a.owner || m.item !== a.item)) {
    return { ...safe, state: 'scope-unresolved', parsed };
  }
  const unknown = mentions.filter((m) => m.delta === null).length;
  if (unknown && unknown < mentions.length && mentions.length > 2) {
    return { ...safe, state: 'mixed-calendar-unresolved', parsed };
  }
  const fill = mentions.find((m) => m.delta !== null)?.delta ?? 0;
  const rows = mentions.map((m) => ({ ...m, delta: m.delta ?? fill }));
  const candidates = parsed.slots.filter((x) => x.owner === a.owner && x.item === a.item && x.from[0] > mentions.at(-1).turn);
  const cut = Math.max(0, ...candidates.filter((x) => x.slot === 'recipient').map((x) => x.from[1]));
  const links = candidates.filter((x) => x.slot !== 'count' || x.from[0] > cut);
  const counts = [...new Set(links.filter((x) => x.slot === 'count').map((x) => x.value))];
  if (counts.length > 1) return { ...safe, state: 'scope-or-revision-conflict', parsed };
  const recipients = [...new Set(links.filter((x) => x.slot === 'recipient').map((x) => x.value))];
  const bound = counts[0] ?? INF;

  const check = (obs, limit, otherRecipients) => relativeDays(obs, pair, { bound: limit, otherRecipients });
  const v = check(rows, bound, recipients);
  if (v.state === 'incomplete') return { ...safe, state: 'incomplete', parsed };
  const free = check(rows, INF, []);
  const scenarios = {
    literalAdjacent: v.state,
    noCount: check(rows, INF, recipients).state,
    noRecipient: check(rows, bound, []).state,
    noAdjacency: free.state,
    namesPossiblyAliases: check(rows.map((r) => ({ ...r, to: a.to })), bound, []).state,
  };
  if (unknown) {
    for (const part of [v.together, v.separate]) {
      for (const entry of part.witness ?? []) {
        delete entry.speechDay;
        delete entry.eventDay;
      }
    }
  }
  return {
    ...safe,
    state: 'conditional',
    parsed,
    links,
    scenarios,
    comparison: v,
    requiredSpeechDayGap: v.state === 'same' && !unknown ? a.delta - b.delta : null,
    assumptions: [
      'one-scope',
      'literal-self-report',
      'stable-names',
      'one-recipient-per-send',
      'same-local-calendar-in-order',
      'one-question-one-short-answer',
    ],
  };
}

/**
 * Offer tentative readings of a short reply fragment using ONLY earlier original full answers.
 * Output is permanently marked sourceKind: 'derived-reading', allowedAsOriginal: false.
 */
export function proposeCompletion(history, question, reply) {
  const [asker, questionText] = question;
  const [speaker, replyText] = reply;
  const q = normText(questionText);
  const value = normText(replyText);
  const open = { alternatives: ['not-an-answer', 'another-thread'], proposals: [], write: false };
  if (
    asker === speaker || !q.startsWith('你') || !q.endsWith('?') || isAmbiguous(q)
    || isAmbiguous(value) || !value || value.length > 15 || /[“”？?!,。]/u.test(value)
  ) {
    return open;
  }
  const normalized = '我' + q.slice(1, -1);
  for (const frame of mineFrames(history)) {
    if (frame.left + frame.word + frame.right !== normalized) continue;
    if (frame.word === '谁' && !isOnePerson(value)) continue;
    if (frame.word === '几' && !/^[一二三四五六七八九十两零\d]+$/u.test(value)) continue;
    open.proposals.push({
      template: [frame.left, frame.word, frame.right],
      fragment: value,
      tentative: frame.left + value + frame.right,
      evidence: frame.sources,
      sourceKind: 'derived-reading',
      allowedAsOriginal: false,
    });
  }
  return open;
}

/**
 * Read-only adapter: extract an authorized, single-source, single-session [speaker, text]
 * turn stream from recalled records. Strictly excludes denied, injected, tool, system,
 * truncated, or cross-source/cross-session rows.
 */
export function extractAuthorizedDialogueTurns(records, { maxTurns = 64 } = {}) {
  if (!Array.isArray(records) || records.length < 2) return [];
  const cap = Number.isSafeInteger(maxTurns) && maxTurns > 0 ? Math.min(64, maxTurns) : 64;
  const scopeGroups = new Map();
  for (let i = 0; i < records.length; i++) {
    const r = records[i];
    if (!r || typeof r !== 'object') continue;
    if (r.allowed === false || r.truncated === true || r.echoAside === true || r.autoInjected === true) continue;
    if (r.sourceKind === 'derived-reading' || r.allowedAsOriginal === false) continue;
    const role = typeof r.role === 'string' ? r.role.trim().toLowerCase() : '';
    const kind = typeof r.kind === 'string' ? r.kind.trim().toLowerCase() : '';
    if (role === 'system' || role === 'tool' || kind === 'tool' || kind === 'system') continue;
    const speaker = typeof r.speaker === 'string' && r.speaker.trim()
      ? r.speaker.trim()
      : (role === 'user' || role === 'assistant' ? role : '');
    const rawText = typeof r.text === 'string' ? r.text : (typeof r.snippet === 'string' ? r.snippet : '');
    const text = rawText.trim();
    if (!speaker || !text || text.length > 280 || INJECTED_TURN_RE.test(text)) continue;

    const src = String(r.echoSourceId ?? r.sourceId ?? '').trim();
    const sid = String(r.sessionId ?? r.session ?? '').trim();
    if (!src && !sid) continue;
    const scopeKey = `${src}\u0000${sid}`;
    if (!scopeGroups.has(scopeKey)) scopeGroups.set(scopeKey, []);
    scopeGroups.get(scopeKey).push({
      speaker,
      text,
      order: Number.isFinite(Number(r.seq)) ? Number(r.seq) : (Number.isFinite(Number(r.wordOrd)) ? Number(r.wordOrd) : i),
      idx: i,
    });
  }
  // Never merge turns across multiple sources or sessions.
  if (scopeGroups.size !== 1) return [];
  const entries = [...scopeGroups.values()][0];
  if (entries.length < 2 || entries.length > cap) return [];
  entries.sort((a, b) => a.order - b.order || a.idx - b.idx);
  return entries.map((e) => [e.speaker, e.text]);
}
