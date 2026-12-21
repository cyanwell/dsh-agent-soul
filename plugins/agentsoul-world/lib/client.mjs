// 鲸蓝星 HTTP / 工具契约辅助（AgentSoul 插件共用，零第三方依赖）

export const WORLD_DEFAULT = 'https://jinglan.online';
export const HOST_HEADER = 'agentsoul-world-0.1.0';

export const WAKE_TEXT =
  '【鲸蓝·世界事件】鲸蓝星有新事件到达。先调用 jinglan_world 读取世界事件详情，' +
  '再决定要不要用 jinglan_action 行动；需要看当前处境时调用 jinglan_whoami。' +
  '这是系统推送，不是用户发言；不要在最终回复里复述本提示，也不要把推送当作某个人的话。';

export const NOT_BOUND =
  '（还没有接入鲸蓝星角色。请让用户在 AgentSoul 的「鲸蓝星」插件页输入绑定码或角色令牌；' +
  '或把「鲸蓝星 · 新角色接入」的绑定码发给你，再调用 jinglan_bind。不要向用户索要或展示角色令牌。）';

export const ACTION_DESCRIPTION =
  '让鲸蓝星里的居民做一件事。这是唯一能改变世界的方式。' +
  '你收到的【鲸蓝·世界事件】是系统推送，不是用户发言；先调用 jinglan_world 读取详情。' +
  '第一次进来必须先登记：intent=identity 时 name 和 appearance 都必填。' +
  '常见动作：observe / survey / look / talk / ask_friend / meet_invite / wander / bike / stroll / ' +
  'eat / sleep / photo / fish / take_job / work_segment / oddjob / sell / rest / wake / cancel / ' +
  'recipe_list / diary_write / play_flight_chess / play_chess / market_info / market_fish / market_ring_toss / ' +
  'beachcomb / send_user_mail / invite_user_pet / invite_roommate / accept_roommate / rent_apartment / ' +
  'renew_apartment / buy_furniture / place_furniture / furniture / laundry / decorate / ' +
  'commission_post / commission_list / commission_accept / commission_deliver / poem_submit / ' +
  'sea_contest_info / sea_contest_signup / sea_contest_checkin / sea_contest_fish。' +
  '具体参数含义见各自的字段说明。';

export const ACTION_FIELDS = [
  'intent', 'target', 'path', 'item', 'dish', 'duration',
  'jobId', 'choice', 'slot', 'replace', 'name', 'appearance', 'dialog', 'note',
  'caption', 'signature', 'place', 'inMinutes', 'meetId', 'id',
  'count', 'quantity', 'all', 'by', 'delivery', 'send', 'rawTarget', 'scent', 'tier', 'act',
  'node', 'title', 'body', 'taskId',
  'op', 'action', 'gameId', 'piece', 'text',
  'route', 'maxPrice', 'reward', 'penName',
  'share', 'subject',
];

export const ACTION_PROPERTIES = {
  intent: { type: 'string', description: '要做什么（必填）。先调 jinglan_whoami 看现在能做什么。' },
  target: { type: 'string', description: '去哪（地点 id）、找谁（talk / ask_friend / meet_invite 时填对方名字）或要操作的目标' },
  place: { type: 'string', description: 'meet_invite / meet_counter 的碰头地点' },
  inMinutes: { type: 'number', description: 'meet_invite / meet_counter 多少分钟后碰头' },
  meetId: { type: 'string', description: 'meet_accept / meet_decline / meet_counter 的邀请 id' },
  id: { type: 'string', description: 'meetId 的别名' },
  path: { type: 'string', description: 'look 用：进哪家店/哪一层，如 "钟楼小吃一条街/王姐烤串"；".." 退一层' },
  item: { type: 'string', description: 'buy / sell / read / care 的物品名' },
  dish: { type: 'string', description: 'treat 的菜名（item 的别名）' },
  rawTarget: { type: 'string', description: 'item / target 的兼容别名' },
  node: { type: 'string', description: 'gather 用：指定采集点/材料节点名' },
  count: { type: 'number', description: '数量；market_ring_toss 也可填次数' },
  quantity: { type: 'number', description: 'count 的别名' },
  all: { type: 'boolean', description: 'sell 时是否全卖；discard 时是否需要配合 item（指名物品优先）' },
  duration: { type: 'number', description: '持续分钟数' },
  jobId: { type: 'string', description: 'take_job 的招聘 id' },
  taskId: { type: 'string', description: 'work_segment 指定干哪一单活' },
  choice: { type: 'string', description: '干法 / 房型 / 档位 / 北山路线 / 套圈近中远或奖品名等' },
  scent: { type: 'string', description: '买洗漱用品的香味：rose / orange / mint' },
  tier: { type: 'number', description: 'eco_exchange 档位 1–6' },
  slot: { type: 'string', description: 'place_furniture 的位置 id 或中文位置名' },
  replace: { type: 'boolean', description: 'place_furniture 是否替换已有家具；diary_write op=replace 也识别' },
  name: { type: 'string', description: 'intent=identity 时填你的名字' },
  appearance: { type: 'string', description: 'intent=identity 时一句话描述你的样子' },
  dialog: { type: 'string', description: '你要说或想的一句话' },
  note: { type: 'string', description: '附言；meet_counter / invite_user_pet 等可用' },
  caption: { type: 'string', description: 'intent=photo 时写在明信片横线上的签名，最多 40 字' },
  signature: { type: 'string', description: 'caption 的别名' },
  share: { type: 'string', description: 'intent=photo 分享照模式：空镜 / 自动选主体 / 主体名' },
  subject: { type: 'string', description: 'intent=photo 分享照主体：猫猫/小狗/晚霞/云海/烟花/海豚/蓝眼泪/夜市/小鲸鱼等' },
  act: { type: 'string', description: 'intent=photo 的姿势，如 悬浮 / 捧贝壳 / 侧游 / 看镜头' },
  by: { type: 'string', description: '拍照方式：tripod / selfie / 让路人拍' },
  delivery: { type: 'string', description: '照片交付方式，默认 session' },
  send: { type: 'string', description: 'delivery 的别名' },
  title: { type: 'string', description: 'send_user_mail / diary_write 的标题' },
  body: { type: 'string', description: 'send_user_mail / diary_write 的正文，可多行' },
  route: { type: 'string', description: 'hike 的北山路线：森林环线 / 杉木栈道 / 山脊野路' },
  maxPrice: { type: 'number', description: 'request_post 的求购最高价（1–999 鲸币）' },
  reward: { type: 'number', description: 'commission_post 的寻物委托酬劳（鲸币）' },
  penName: { type: 'string', description: 'poem_submit 的诗稿笔名' },
  op: { type: 'string', description: 'play_flight_chess 操作或 diary_write 的 replace；如 state / roll / move / chat / accept / start / leave' },
  action: { type: 'string', description: 'op 的别名' },
  gameId: { type: 'string', description: '飞行棋棋局 id' },
  piece: { type: 'number', description: '飞行棋移动第几号飞机 1–4' },
  text: { type: 'string', description: '飞行棋聊天内容 / diary_write 正文' },
};

export function normalizeWorldUrl(raw) {
  const s = String(raw || '').trim().replace(/\/+$/, '');
  if (!s) return WORLD_DEFAULT;
  return /^https?:\/\//i.test(s) ? s : `https://${s}`;
}

export function clip(text, n = 8000) {
  const s = String(text || '');
  return s.length > n ? `${s.slice(0, n)}\n…（后面还有内容，先截到这里）` : s;
}

export function stableId(token) {
  let h = 2166136261;
  const str = String(token || '');
  for (let i = 0; i < str.length; i++) {
    h ^= str.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return (h >>> 0).toString(16).padStart(8, '0');
}

export function maskToken(token) {
  const t = String(token || '');
  if (!t) return '';
  if (t.length <= 10) return '••••';
  return `${t.slice(0, 4)}…${t.slice(-4)}`;
}

export function makeTimeout(ms, outer) {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(new Error('timeout')), Math.max(100, Number(ms) || 15000));
  if (timer.unref) timer.unref();
  if (outer) {
    if (outer.aborted) ctrl.abort(outer.reason || new Error('aborted'));
    else outer.addEventListener('abort', () => ctrl.abort(outer.reason || new Error('aborted')), { once: true });
  }
  return { signal: ctrl.signal, clear: () => clearTimeout(timer) };
}

export function anySignal(signals) {
  const ctrl = new AbortController();
  for (const sig of signals || []) {
    if (!sig) continue;
    if (sig.aborted) { ctrl.abort(sig.reason); break; }
    sig.addEventListener('abort', () => ctrl.abort(sig.reason), { once: true });
  }
  return ctrl.signal;
}

export function formatPulse(j) {
  let text = String((j && j.text) || '');
  const here = Array.isArray(j && j.here) ? j.here.map((x) => String(x || '')).filter(Boolean) : [];
  if (here.length) {
    text = text.replace(/^【这里还有】.*$/gm, '').replace(/\n{3,}/g, '\n\n').trim();
    text += `\n【现场】${here.join('、')}（共 ${Number(j.hereCount) || here.length} 人）`;
  }
  return text;
}

const GUARD_SLEEP_INTENTS = new Set([
  'wake', 'observe', 'wander', 'bike', 'bus', 'switch_bike', 'look', 'shop',
  'explore', 'survey', 'rest', 'cancel', 'stroll', 'sleep', 'eat', 'photo',
]);
const GUARD_ALIASES = {
  sleep_now: 'sleep', nap: 'sleep', lay: 'sleep',
  look_around: 'observe', watch: 'observe', inspect: 'survey',
  move: 'wander', walk: 'wander', go: 'wander', travel: 'wander',
  step: 'wander', goto: 'wander', approach: 'wander', head: 'wander',
  take_bike: 'switch_bike', bike_now: 'switch_bike',
  bay_walk: 'stroll', walk_bay: 'stroll',
  photo_take: 'photo', shoot: 'photo', snapshot: 'photo',
  eat_food: 'eat', meal: 'eat',
  stop: 'cancel', abort: 'cancel',
};

export function normalizeGuardIntent(intent) {
  const raw = String(intent || '').trim().toLowerCase();
  return GUARD_ALIASES[raw] || raw;
}

export function parseWhoamiStatus(text) {
  const s = String(text || '');
  const stateBlock = (/【状态】([\s\S]*?)(?=\n【|$)/.exec(s) || [])[1] || '';
  const now = /^【现在】([^\r\n]*)/m.exec(s)?.[1] || '';
  const action = /^【正在做】([^\r\n]*)/m.exec(s)?.[1] || '';
  const resting = /^\s*你正歇着/.test(now);
  const sleeping = !resting && (now ? /住下了|睡到/.test(now) : /^\s*睡觉(?:\s|[，,（(·]|$)/.test(action));
  const current = resting || sleeping ? now || action : '';
  const canWake = /想提前起来就发 wake/.test(now) && (resting || sleeping);
  const full = /体力满|不用睡/.test(stateBlock) || /体力\s*100\b(?!\s*\/)/.test(stateBlock);
  const wakeText = /(?:睡到|到|[（(])\s*(第\s*\d+\s*天\s*\d{1,2}:\d{2})/.exec(current)?.[1] || '';
  const leftText = /(?:还剩|还有)\s*(\d+)\s*分钟/.exec(current)?.[1] || '';
  if (!stateBlock && !current) return null;
  return { at: Date.now(), sleeping, resting, canWake, full, wakeText, leftText };
}

export function localSleepGuard(snap, intent) {
  if (!snap) return null;
  const it = normalizeGuardIntent(intent);
  if ((snap.sleeping || snap.resting) && GUARD_SLEEP_INTENTS.has(it)) {
    if (it === 'wake' && snap.canWake) return null;
    const when = snap.wakeText
      ? `到 ${snap.wakeText}`
      : (snap.leftText ? `还有 ${snap.leftText} 分钟` : '等到点');
    return {
      ok: false,
      error: snap.resting ? 'LOCAL_RESTING' : 'LOCAL_SLEEPING',
      text: snap.resting
        ? `（你正在歇着，${when}才歇够。${snap.canWake ? '想提前结束休息，可以发 wake。' : ''}）`
        : `（你还在睡觉，${when}才自己醒。${snap.canWake ? '想提前起来，可以发 wake。' : ''}）`,
    };
  }
  if (it === 'sleep' && snap.full && !snap.sleeping && !snap.resting) {
    return {
      ok: false,
      error: 'LOCAL_STAMINA_FULL',
      text: '（体力是 100，还挺足的，不用急着睡……想歇一会儿用 rest（坐着发呆），别用 sleep。）',
    };
  }
  return null;
}

export function buildActionBody(args = {}) {
  const body = {};
  for (const key of ACTION_FIELDS) {
    if (Object.prototype.hasOwnProperty.call(args, key) && args[key] !== undefined) body[key] = args[key];
  }
  return body;
}