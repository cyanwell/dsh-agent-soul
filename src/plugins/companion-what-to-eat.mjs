// src/plugins/companion-what-to-eat.mjs —— 桌宠统一开放总线示范插件：「@今天吃什么」0-Token 抽餐选择器
//
// ★ 示范要点（给插件开发者直接参考）：
//   1. 通过 ctx.services.companion.registerCommand(...) 注册一个可在桌宠输入窗用 `@` 主动唤起的指令；
//   2. 指定英文触发名（name: 'eat'）、输入窗显示名（displayName: '今天吃什么'）与中文别名；
//   3. 零模型消耗（0-Token）、零外部依赖，支持口味筛选、忌口排除、以及用户自定义候选盲盒抽签；
//   4. 返回 { text, action, badge, contextNote: 'brief' } 后，由桌宠开放总线自动推送气泡并落 <=120 字 0-LLM 简记进陪伴会话；
//   5. 插件在插件页停用或热重载时，registerCommand 自动随 PluginContext.dispose 干净摘除，0 残留。

const MENU_POOL = Object.freeze([
  // 中餐家常 & 饭类
  { name: '番茄牛腩盖饭', tags: ['饭', '家常', '暖胃', '不辣', '清淡'], tip: '汤汁拌饭超下饭' },
  { name: '滑蛋虾仁饭', tags: ['饭', '清淡', '不辣', '家常'], tip: '鲜嫩顺口不油腻' },
  { name: '照烧鸡腿饭', tags: ['饭', '不辣', '快餐', '外卖'], tip: '微甜咸香稳妥不踩雷' },
  { name: '广式腊味煲仔饭', tags: ['饭', '家常', '暖胃', '不辣'], tip: '锅巴焦香配青菜刚刚好' },
  { name: '黄焖鸡米饭', tags: ['饭', '家常', '暖胃', '外卖'], tip: '热乎入味，微辣不辣都能选' },
  { name: '卤肉饭配卤蛋', tags: ['饭', '家常', '不辣', '快餐'], tip: '简单省心又顶饱' },
  { name: '咖喱猪排饭', tags: ['饭', '日韩', '不辣', '快餐'], tip: '浓郁咖喱配酥脆猪排' },
  { name: '黑椒牛肉炒饭', tags: ['饭', '快餐', '外卖', '不辣'], tip: '锅气十足，快速解决一顿' },

  // 川湘香辣
  { name: '毛血旺配白米饭', tags: ['辣', '川湘', '饭', '重口'], tip: '麻辣鲜香超解馋' },
  { name: '辣椒炒肉盖码饭', tags: ['辣', '川湘', '饭', '家常', '外卖'], tip: '湘菜灵魂，米饭杀手' },
  { name: '酸菜鱼配米饭', tags: ['辣', '川湘', '饭', '暖胃'], tip: '酸爽开胃，鱼片嫩滑' },
  { name: '川味冒菜 / 麻辣烫', tags: ['辣', '川湘', '外卖', '暖胃', '宵夜'], tip: '想吃什么菜自己随便加' },
  { name: '重庆小面加煎蛋', tags: ['辣', '面', '川湘', '快餐', '宵夜'], tip: '麻辣提神，几分钟就能吃上' },
  { name: '口水鸡配凉面', tags: ['辣', '面', '川湘', '清爽'], tip: '香辣爽口不闷人' },
  { name: '干锅花菜肥肠 / 干锅鸡', tags: ['辣', '川湘', '重口', '饭'], tip: '香辣焦香，适合犒劳自己' },

  // 面食粉类
  { name: '红烧牛肉面', tags: ['面', '暖胃', '家常', '外卖'], tip: '热汤宽面很治愈' },
  { name: '葱油拌面配小馄饨', tags: ['面', '清淡', '不辣', '快餐'], tip: '干湿搭配，香气扑鼻' },
  { name: '云南过桥米线', tags: ['面', '粉', '暖胃', '清淡', '不辣'], tip: '汤鲜料足，吃完一身暖' },
  { name: '螺蛳粉加炸蛋', tags: ['面', '粉', '辣', '宵夜', '重口'], tip: '酸辣上头，炸蛋吸满汤汁' },
  { name: '豚骨拉面配溏心蛋', tags: ['面', '日韩', '暖胃', '不辣'], tip: '浓汤暖心，仪式感拉满' },
  { name: '老北京炸酱面', tags: ['面', '家常', '不辣'], tip: '配菜清爽，拌开超香' },
  { name: '鲜虾云吞面', tags: ['面', '清淡', '不辣', '暖胃'], tip: '清鲜弹牙，胃口一般时首选' },

  // 清爽轻食 & 汤粥
  { name: '牛油果鸡胸能量碗', tags: ['轻食', '清淡', '不辣', '减脂'], tip: '清爽低负担，下午不犯困' },
  { name: '皮蛋瘦肉粥配蒸饺', tags: ['清淡', '不辣', '暖胃', '粥', '宵夜'], tip: '温和养胃，早晚都合适' },
  { name: '鲜肉小笼包配紫菜蛋花汤', tags: ['清淡', '不辣', '家常', '快餐'], tip: '一口汤汁，轻快又满足' },
  { name: '荞麦冷面配烤鸡胸', tags: ['轻食', '清淡', '面', '不辣', '减脂'], tip: '冰凉爽滑无负担' },

  // 日韩 & 异国风味
  { name: '三文鱼牛油果波奇饭', tags: ['日韩', '轻食', '清淡', '不辣', '饭'], tip: '清爽鲜美，颜值也高' },
  { name: '韩式石锅拌饭', tags: ['日韩', '饭', '暖胃'], tip: '脆锅巴配温泉蛋，拌匀超香' },
  { name: '部队火锅 / 泡菜五花肉饭', tags: ['日韩', '辣', '暖胃', '饭'], tip: '酸辣浓郁，超级解乏' },
  { name: '意式肉酱面配凯撒沙拉', tags: ['面', '西餐', '不辣'], tip: '换个口味，轻松惬意' },
  { name: '双层芝士牛肉汉堡配薯条', tags: ['快餐', '西餐', '外卖', '不辣', '宵夜'], tip: '偶尔放纵一下快乐加倍' },

  // 夜宵 & 甜点加餐
  { name: '炭烤羊肉串配烤茄子', tags: ['宵夜', '烧烤', '辣', '重口'], tip: '烟火气拉满，夜里最香' },
  { name: '蒜蓉小龙虾 / 卤味拼盘', tags: ['宵夜', '外卖', '重口'], tip: '边追剧边剥最解压' },
  { name: '杨枝甘露配鸡蛋仔', tags: ['甜点', '下午茶', '不辣', '清爽'], tip: '冰甜果香，回血小点心' },
  { name: '焦糖布丁配热拿铁', tags: ['甜点', '下午茶', '不辣'], tip: '丝滑微甜，工作间隙刚好' },
  { name: '红豆芋圆双皮奶', tags: ['甜点', '下午茶', '宵夜', '不辣', '清淡'], tip: '冷热皆宜，温柔甜口' },
]);

const FILTER_RULES = Object.freeze([
  { re: /不吃辣|不辣|别辣|免辣|微淡/, excludeTag: '辣' },
  { re: /清淡|养胃|淡口|不油|舒服/, includeAny: ['清淡', '暖胃'] },
  { re: /减脂|减肥|轻食|沙拉|低卡/, includeAny: ['轻食', '减脂'] },
  { re: /川|湘|麻辣|重口|辣/, includeAny: ['辣', '川湘', '重口'], skipIfExcluded: '辣' },
  { re: /面|粉|拉面|米线|馄饨|云吞/, includeAny: ['面', '粉'] },
  { re: /米饭|盖饭|炒饭|煲仔|饭/, includeAny: ['饭'] },
  { re: /日料|日式|韩式|韩餐|寿司|拉面|日韩/, includeAny: ['日韩'] },
  { re: /西餐|汉堡|意面|披萨/, includeAny: ['西餐', '快餐'] },
  { re: /宵夜|夜宵|烧烤|撸串/, includeAny: ['宵夜', '烧烤'] },
  { re: /甜点|甜品|奶茶|下午茶|点心/, includeAny: ['甜点', '下午茶'] },
  { re: /快餐|外卖|省事|快速/, includeAny: ['外卖', '快餐'] },
  { re: /暖胃|热汤|热乎|粥|汤/, includeAny: ['暖胃', '粥'] },
]);

/** 若用户自己给出了明确候选（如「火锅,烤肉,拉面」或「A / B / C」），直接从中盲盒抽签。 */
export function parseCustomMealOptions(rawArgs) {
  const s = String(rawArgs == null ? '' : rawArgs)
    .replace(/^(?:从|在|帮我从|帮我选|选一个|抽一个)[:：\s]*/u, '')
    .replace(/(?:里选|中选|里面选|之中选|选一个|怎么选|哪个好)[？?！!。]*$/u, '')
    .trim();
  if (!s) return [];
  const hasExplicitSep = /[,，、/|｜]|(?:\s+还是\s+)|(?:\s+或者\s+)|(?:\s+or\s+)/i.test(s);
  let parts;
  if (hasExplicitSep) {
    parts = s.split(/[,，、/|｜]+|\s+(?:还是|或者|or)\s+/i);
  } else if (/\s+/.test(s)) {
    const tokens = s.split(/\s+/).filter(Boolean);
    // 只有 2 个以上且像候选名词列表（不是「清淡 不辣」这类纯口味词）时当作自选盲盒
    const pureFilterWords = /^(?:辣|不辣|不吃辣|清淡|轻食|减脂|面|饭|粉|日韩|西餐|快餐|外卖|宵夜|夜宵|甜点|下午茶|暖胃|热乎|重口)$/;
    if (tokens.length >= 2 && tokens.some((t) => !pureFilterWords.test(t))) {
      parts = tokens;
    } else {
      return [];
    }
  } else {
    return [];
  }
  const clean = [];
  const seen = new Set();
  for (const p of parts) {
    const item = String(p || '').trim().slice(0, 24);
    if (!item || seen.has(item)) continue;
    seen.add(item);
    clean.push(item);
    if (clean.length >= 16) break;
  }
  return clean.length >= 2 ? clean : [];
}

export function pickMealRecommendation(rawArgs = '', { recentNames = [], randFn = Math.random } = {}) {
  const args = String(rawArgs == null ? '' : rawArgs).trim();

  // 1. 用户自定义候选列表抽签
  const customChoices = parseCustomMealOptions(args);
  if (customChoices.length >= 2) {
    const nonRecent = customChoices.filter((c) => !recentNames.includes(c));
    const pool = nonRecent.length ? nonRecent : customChoices;
    const idx = Math.floor(Math.max(0, Math.min(0.999999, Number(randFn()) || 0)) * pool.length);
    const chosen = pool[idx];
    return {
      custom: true,
      name: chosen,
      text: `帮你在 ${customChoices.length} 个候选里抽中啦：今天就吃「${chosen}」！`,
      noteText: `在用户候选中抽签决定吃「${chosen}」`,
      action: 'happy',
    };
  }

  // 2. 按自然语言口味/场景条件过滤内置菜谱池
  let candidates = [...MENU_POOL];
  const excludeTags = new Set();
  const matchedIncludes = [];

  if (args) {
    for (const rule of FILTER_RULES) {
      if (rule.excludeTag && rule.re.test(args)) {
        excludeTags.add(rule.excludeTag);
      }
    }
    for (const rule of FILTER_RULES) {
      if (!rule.includeAny) continue;
      if (rule.skipIfExcluded && excludeTags.has(rule.skipIfExcluded)) continue;
      if (rule.re.test(args)) {
        matchedIncludes.push(rule.includeAny);
      }
    }
    if (excludeTags.size) {
      candidates = candidates.filter((item) => !item.tags.some((t) => excludeTags.has(t)));
    }
    if (matchedIncludes.length) {
      const strict = candidates.filter((item) =>
        matchedIncludes.every((group) => group.some((tag) => item.tags.includes(tag)))
      );
      if (strict.length) {
        candidates = strict;
      } else {
        const union = candidates.filter((item) =>
          matchedIncludes.some((group) => group.some((tag) => item.tags.includes(tag)))
        );
        if (union.length) candidates = union;
      }
    }
  }

  if (!candidates.length) {
    candidates = [...MENU_POOL];
  }

  const fresh = candidates.filter((item) => !recentNames.includes(item.name));
  const pool = fresh.length ? fresh : candidates;
  const idx = Math.floor(Math.max(0, Math.min(0.999999, Number(randFn()) || 0)) * pool.length);
  const picked = pool[idx];

  const filterPrefix = args ? `按「${args.slice(0, 16)}」抽中：` : '今天吃这个吧：';
  return {
    custom: false,
    name: picked.name,
    tags: picked.tags,
    text: `${filterPrefix}「${picked.name}」|||${picked.tip}，想换一个再 @今天吃什么 就行`,
    noteText: `通过 @今天吃什么 抽中了「${picked.name}」${args ? `（筛选：${args.slice(0, 20)}）` : ''}`,
    action: 'happy',
  };
}

/**
 * 创建内置示范插件：「今天吃什么选择器」（0-Token 桌宠 `@` 主动调用示范）
 */
export function createCompanionWhatToEatPlugin({ randFn = Math.random } = {}) {
  return {
    id: 'companion-what-to-eat',
    name: '今天吃什么选择器（桌宠 @ 指令示范）',
    version: '1.0.0',
    description: '桌宠统一开放总线示范插件：在桌宠输入窗输入 @今天吃什么 或 @eat 即可 0-Token 抽餐（支持口味筛选与自定义候选盲盒，可在插件页随时开关）',
    category: 'companion',
    enabled: true,
    capabilities: ['companion-command'],
    requires: [],
    meta: {
      builtinDemo: true,
      companionCommand: '@今天吃什么',
    },

    activate(ctx) {
      const companion = ctx.services && ctx.services.companion;
      if (!companion || typeof companion.registerCommand !== 'function') {
        ctx.log('未检测到桌宠开放总线服务，跳过 @今天吃什么 指令注册');
        return;
      }

      const recentNames = [];
      companion.registerCommand({
        id: 'what-to-eat',
        name: 'eat',
        displayName: '今天吃什么',
        aliases: ['吃什么', '干饭', '饭'],
        description: '0-Token 随机抽一道今天吃什么（支持口味或逗号候选）',
        placeholder: '可选：辣 / 清淡 / 面 / 宵夜 / 火锅,烤肉,拉面',
        badge: '今天吃什么',
        mode: 'direct',
        handler: async ({ args }) => {
          const picked = pickMealRecommendation(args, { recentNames, randFn });
          recentNames.push(picked.name);
          while (recentNames.length > 6) recentNames.shift();
          return {
            text: picked.text,
            action: picked.action,
            badge: '今天吃什么',
            contextNote: 'brief',
            noteText: picked.noteText,
            data: { chosen: picked.name, custom: picked.custom },
          };
        },
      });

      ctx.log('已向桌宠输入窗注册 @今天吃什么（别名：@eat / @吃什么 / @干饭）');
    },

    deactivate() {
      // 命令注销由 PluginContext.onDispose 自动完成
    },
  };
}
