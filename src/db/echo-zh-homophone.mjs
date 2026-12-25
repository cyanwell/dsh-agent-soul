// src/db/echo-zh-homophone.mjs
// Lightweight, zero-dependency, zero-network Chinese toneless pinyin homophone table
// for strictly scoped zero/low-recall proper-noun rescue (ECHO-4.7-C).
// Only matches real existing terms inside the current retrieval scope (never open-dict expansion).

// Grouped by toneless pinyin. Covers common surnames, geographical/narrative nouns,
// tech/domain words, and high-frequency ASR/IME confusion clusters (e.g. 衡/恒/横, 盐/研/严, 岬/夹/甲).
const PINYIN_GROUPS = Object.freeze({
  ai: '艾哀埃爱碍矮挨癌',
  an: '安案按暗岸庵鞍',
  ang: '昂盎',
  ao: '奥傲澳凹熬',
  ba: '巴八把霸罢拔坝疤',
  bai: '白百败摆拜柏稗',
  ban: '班半办版般板伴搬',
  bang: '邦帮榜棒绑',
  bao: '包保报宝抱暴薄饱爆堡',
  bei: '北被备倍背碑悲辈杯',
  ben: '本奔苯笨',
  beng: '崩泵蹦',
  bi: '比必笔闭壁避碧币毕鼻',
  bian: '边变便编辨辩扁鞭',
  biao: '表标票镖飙',
  bie: '别瘪',
  bin: '宾滨斌彬鬓濒',
  bing: '兵病并冰饼丙柄秉',
  bo: '波博伯泊勃柏薄搏拨播玻',
  bu: '不部布步补捕堡怖',
  ca: '擦嚓',
  cai: '才财采彩菜材猜裁',
  can: '参残餐灿惨蚕',
  cang: '仓苍藏舱沧',
  cao: '草操曹槽糙',
  ce: '策测侧册厕',
  ceng: '曾层蹭',
  cha: '查差茶察插叉刹',
  chai: '柴拆差钗',
  chan: '产单蝉禅缠颤铲',
  chang: '长常场厂唱畅昌倡偿肠',
  chao: '超朝潮炒吵巢钞',
  che: '车彻撤扯澈',
  chen: '陈沉辰晨尘臣称衬趁',
  cheng: '成城程承称诚呈乘撑惩澄',
  chi: '持池迟尺齿赤翅斥吃驰',
  chong: '重充冲虫崇宠',
  chou: '抽仇愁筹丑臭稠',
  chu: '出处初除触储楚础厨畜',
  chuan: '传川穿船喘串',
  chuang: '创窗床闯疮',
  chui: '吹垂锤炊',
  chun: '春纯唇醇蠢',
  chuo: '戳绰',
  ci: '此次词辞磁刺慈瓷雌',
  cong: '从丛聪葱匆',
  cou: '凑',
  cu: '醋促粗簇',
  cuan: '窜篡攒',
  cui: '催翠脆粹摧',
  cun: '村存寸',
  cuo: '错措挫搓撮',
  da: '大达打答搭',
  dai: '大代带待戴贷袋呆歹',
  dan: '但单担丹淡胆旦诞弹蛋',
  dang: '当党档荡挡',
  dao: '到道导岛倒刀盗稻祷',
  de: '的得德',
  deng: '等灯登邓凳',
  di: '地第低底敌递帝弟提笛堤滴',
  dian: '电点店典殿垫颠',
  diao: '调掉钓雕吊',
  die: '叠蝶跌爹谍',
  ding: '定订顶丁鼎钉盯',
  diu: '丢',
  dong: '东动冬懂洞冻董栋',
  dou: '都斗豆抖陡兜',
  du: '度都独读渡督毒肚堵赌',
  duan: '段短断端锻',
  dui: '对队堆兑',
  dun: '吨顿盾蹲钝炖墩',
  duo: '多夺躲朵舵堕',
  e: '俄恶额厄鹅饿扼',
  en: '恩',
  er: '二而儿耳尔饵',
  fa: '发法罚乏伐阀',
  fan: '反范繁翻烦凡泛贩犯帆番',
  fang: '方防房访放仿芳坊',
  fei: '非飞费废肥肺菲匪吠',
  fen: '分份粉奋纷芬愤坟',
  feng: '风封丰峰锋逢凤奉讽缝',
  fo: '佛',
  fou: '否',
  fu: '服复副府负付福富附符夫抚覆扶腐赋芙缚',
  ga: '嘎噶',
  gai: '改该盖概钙',
  gan: '感干敢赶肝甘杆',
  gang: '刚钢港岗纲缸',
  gao: '高告搞稿膏糕',
  ge: '个各歌革格哥割隔搁阁戈',
  gei: '给',
  gen: '根跟',
  geng: '更耕梗庚羹',
  gong: '工公共功攻宫供贡弓躬',
  gou: '构够沟购狗钩',
  gu: '古故顾股骨固鼓孤估谷姑雇',
  gua: '挂瓜刮寡卦',
  guai: '怪乖拐',
  guan: '关管观官馆贯冠灌惯罐',
  guang: '光广逛',
  gui: '规归贵鬼桂轨柜跪硅龟',
  gun: '滚棍',
  guo: '国过果锅郭裹',
  ha: '哈',
  hai: '海还害孩骇',
  han: '汉寒含韩汗喊旱憾函',
  hang: '行航杭夯',
  hao: '好号豪毫浩耗郝耗',
  he: '和合河核荷贺喝何赫盒鹤',
  hei: '黑嘿',
  hen: '很恨痕狠',
  heng: '衡恒横亨哼',
  hong: '红洪宏虹轰鸿烘弘',
  hou: '后候厚侯喉吼猴',
  hu: '护户湖呼互胡虎糊壶狐',
  hua: '化话华花画划滑',
  huai: '坏怀淮槐',
  huan: '环换还欢缓幻患唤',
  huang: '黄皇荒慌晃谎煌',
  hui: '会回挥汇灰毁辉慧悔徽惠绘讳',
  hun: '婚混魂昏浑',
  huo: '或火活获货祸惑伙',
  ji: '机计基及级记集际技济纪激奇急继绩既击寄迹极鸡季吉籍积己几挤',
  jia: '家加假价架驾甲夹岬贾嘉佳嫁',
  jian: '建见间件简检坚减渐监肩键尖剑舰健艰贱兼践煎',
  jiang: '将强江讲奖降疆姜匠酱',
  jiao: '交教叫较角脚觉校焦骄胶浇缴',
  jie: '接解结界节街借阶姐杰介届戒洁捷揭截劫',
  jin: '进金近今紧禁仅尽津斤筋锦谨',
  jing: '经精京景境静警竟净镜井晶敬竞径惊',
  jiong: '窘炯',
  jiu: '就久九旧酒究救纠舅',
  ju: '局据具举巨聚剧居拒句距俱橘菊驹',
  juan: '卷捐倦眷圈',
  jue: '决绝觉爵掘倔',
  jun: '军均君俊菌骏',
  ka: '卡咖',
  kai: '开凯慨',
  kan: '看刊坎堪勘砍',
  kang: '康抗慷',
  kao: '考靠烤',
  ke: '可科客克课刻颗渴壳磕',
  ken: '肯垦恳',
  keng: '坑',
  kong: '空控恐孔',
  kou: '口扣寇',
  ku: '苦库哭酷裤枯',
  kua: '跨夸垮',
  kuai: '快块筷',
  kuan: '宽款',
  kuang: '况矿框狂筐',
  kui: '亏愧溃葵魁',
  kun: '困昆坤捆',
  kuo: '扩阔括',
  la: '拉啦辣蜡',
  lai: '来莱赖',
  lan: '兰蓝拦栏篮懒烂览揽',
  lang: '浪狼廊朗郎',
  lao: '老劳牢捞',
  le: '了乐勒',
  lei: '类雷累泪垒蕾肋',
  leng: '冷愣棱',
  li: '理力立利里历离例丽李礼励粒黎历梨厉',
  lian: '联连练脸炼链怜帘莲',
  liang: '量两粮亮梁良凉辆谅',
  liao: '了料聊疗辽撩寥',
  lie: '列烈裂猎劣',
  lin: '林临邻磷淋琳鳞',
  ling: '领零另令灵岭龄凌铃玲陵',
  liu: '流六留刘柳溜硫',
  long: '龙隆笼聋垄',
  lou: '楼漏露陋搂',
  lu: '路陆录露炉鹿鲁卢芦禄',
  luan: '乱卵峦',
  lue: '略掠',
  lun: '论轮伦沦',
  luo: '落罗络骆洛锣萝',
  lv: '率绿律旅虑铝驴屡履吕',
  ma: '马吗妈麻骂码',
  mai: '买脉卖麦埋迈',
  man: '满慢漫曼瞒蛮',
  mang: '忙盲茫芒',
  mao: '毛冒茂猫帽贸矛茅锚',
  mei: '美每没媒梅眉煤霉妹魅枚',
  men: '们门闷',
  meng: '梦盟猛蒙萌孟',
  mi: '米密秘迷蜜弥谜',
  mian: '面免棉眠缅勉',
  miao: '秒妙苗庙描',
  mie: '灭蔑',
  min: '民敏闽悯',
  ming: '明名命鸣铭',
  mo: '莫末模墨磨抹陌魔默摸',
  mou: '某谋',
  mu: '目木母幕牧慕墓暮',
  na: '那拿哪纳',
  nai: '乃耐奶奈',
  nan: '南难男楠',
  nao: '脑闹恼',
  ne: '呢',
  nei: '内',
  nen: '嫩',
  neng: '能',
  ni: '你尼拟泥逆匿腻',
  nian: '年念粘捻',
  niang: '娘酿',
  niao: '鸟',
  nie: '捏镍',
  nin: '您',
  ning: '宁凝拧',
  niu: '牛扭纽',
  nong: '农浓弄',
  nu: '努怒奴',
  nuan: '暖',
  nuo: '诺挪懦',
  nv: '女',
  ou: '欧偶呕',
  pa: '怕爬帕趴',
  pai: '派排牌拍',
  pan: '判盘攀盼潘',
  pang: '旁庞胖',
  pao: '跑炮泡抛袍',
  pei: '配培赔佩陪',
  pen: '喷盆',
  peng: '碰朋彭鹏棚蓬捧',
  pi: '批皮疲匹脾辟',
  pian: '片偏篇骗',
  piao: '票飘漂',
  pie: '撇',
  pin: '品频贫拼聘',
  ping: '平评瓶凭屏苹坪',
  po: '破坡迫婆泼泊魄',
  pou: '剖',
  pu: '普铺谱扑葡朴',
  qi: '起其期气七器齐奇企弃启旗汽契欺妻骑漆泣凄棋',
  qia: '恰卡洽',
  qian: '前千签钱浅潜牵迁谦欠铅遣',
  qiang: '强枪抢墙腔',
  qiao: '桥悄巧敲侨翘',
  qie: '切且窃',
  qin: '亲侵勤琴禽秦',
  qing: '情清请轻庆青倾晴氢',
  qiong: '穷琼',
  qiu: '求球秋丘',
  qu: '去区取曲趣驱趋渠屈',
  quan: '全权圈泉劝拳券',
  que: '确却缺雀',
  qun: '群裙',
  ran: '然染燃',
  rang: '让壤嚷',
  rao: '绕扰',
  re: '热惹',
  ren: '人任认忍刃仁韧',
  reng: '仍扔',
  ri: '日',
  rong: '容荣融绒熔',
  rou: '肉柔揉',
  ru: '如入乳辱儒',
  ruan: '软阮',
  rui: '瑞锐',
  run: '润',
  ruo: '若弱',
  sa: '撒洒萨',
  sai: '赛塞',
  san: '三散伞',
  sang: '丧桑',
  sao: '扫骚',
  se: '色涩瑟',
  sen: '森',
  seng: '僧',
  sha: '沙杀傻纱砂',
  shai: '晒筛',
  shan: '山善闪删扇衫擅陕',
  shang: '上商伤尚赏',
  shao: '少烧绍稍哨',
  she: '设社摄涉蛇舍舌射奢',
  shen: '身深神审申沈慎伸渗',
  sheng: '生声省胜升盛剩圣绳',
  shi: '是时实事使十市世式识师示失视始适室试石势施史食湿狮',
  shou: '收手受首售守兽寿',
  shu: '书数属术树输述署疏叔熟鼠暑舒束竖',
  shua: '刷耍',
  shuai: '衰摔甩帅',
  shuan: '栓拴',
  shuang: '双爽霜',
  shui: '水谁睡税',
  shun: '顺瞬',
  shuo: '说硕朔',
  si: '四思死司丝私斯寺似撕',
  song: '送松宋颂耸',
  sou: '搜艘',
  su: '苏诉速素俗塑肃宿粟',
  suan: '算酸蒜',
  sui: '虽随岁碎',
  sun: '损孙笋',
  suo: '所索锁缩',
  ta: '他她它塔踏塌',
  tai: '太台态抬泰',
  tan: '谈探叹坦碳坛摊炭',
  tang: '堂糖汤唐躺烫',
  tao: '套逃讨陶涛桃',
  te: '特',
  teng: '疼腾藤',
  ti: '体提题替梯踢啼',
  tian: '天田填甜添',
  tiao: '条调跳挑',
  tie: '铁贴',
  ting: '停听厅挺庭亭艇',
  tong: '同通统痛童铜筒桐',
  tou: '头投透偷',
  tu: '图土突徒途涂兔吐',
  tuan: '团湍',
  tui: '推退腿颓',
  tun: '吞屯',
  tuo: '脱托拖驼妥拓',
  wa: '瓦挖娃哇',
  wai: '外歪',
  wan: '万完晚湾玩弯碗顽',
  wang: '王望网往忘旺亡汪',
  wei: '为位维委威微未围卫危违胃伪唯尾慰魏',
  wen: '文问稳闻温纹蚊吻',
  weng: '翁',
  wo: '我握卧窝',
  wu: '无五物武误舞务雾午吴屋污乌伍恶',
  xi: '西系希息喜细习吸戏洗稀锡溪袭熙悉析膝昔',
  xia: '下夏吓峡侠狭霞',
  xian: '先现线显限县鲜险献闲咸仙弦贤掀',
  xiang: '相向想香项像象详响乡箱享',
  xiao: '小效消校笑销晓肖削嚣',
  xie: '些写谢协斜鞋携卸泄谐械',
  xin: '新心信辛欣薪',
  xing: '行性形星兴刑幸醒姓杏',
  xiong: '雄兄胸凶熊',
  xiu: '修休秀锈袖羞',
  xu: '许需续须虚叙序蓄绪徐',
  xuan: '选宣悬旋玄喧',
  xue: '学雪血削穴',
  xun: '训讯寻循巡旬勋熏',
  ya: '亚压牙雅押鸦鸭',
  yan: '言研严演验眼岩盐颜延沿烟炎艳宴燕厌堰',
  yang: '样阳养洋扬羊央仰氧',
  yao: '要药摇腰咬邀遥耀姚',
  ye: '也业夜页野爷叶液耶',
  yi: '一以意已义移议易衣医疑遗益艺亿异依译亦抑夷乙',
  yin: '因引音银印阴隐饮殷',
  ying: '应影英营硬映迎赢樱',
  yong: '用永勇拥泳涌',
  you: '有由又右优油友游邮犹幽幼诱',
  yu: '与于语预余鱼遇域雨育宇愈欲誉玉狱渔愚羽',
  yuan: '元原远员圆院源愿园缘援怨',
  yue: '月越约阅跃岳悦',
  yun: '运云允韵孕匀晕蕴',
  za: '杂扎砸',
  zai: '在再载灾宰',
  zan: '赞暂攒',
  zang: '脏葬藏',
  zao: '早造遭澡燥灶枣',
  ze: '则责择泽',
  zei: '贼',
  zen: '怎',
  zeng: '增赠憎',
  zha: '查炸扎闸眨渣',
  zhai: '债窄宅摘斋',
  zhan: '战展站占斩沾盏',
  zhang: '长张章掌涨帐账障丈',
  zhao: '找照招着召赵罩',
  zhe: '这着者折哲遮',
  zhen: '真针阵震镇珍振侦',
  zheng: '正政整争证征症挣郑',
  zhi: '之只知制至治直指值志织止纸质智置执支址植职滞',
  zhong: '中重种终众钟忠肿仲',
  zhou: '周州洲舟昼骤宙',
  zhu: '主注住助驻猪柱逐筑祝珠著朱',
  zhua: '抓爪',
  zhuai: '拽',
  zhuan: '专转传赚砖',
  zhuang: '装状庄撞壮桩',
  zhui: '追坠缀',
  zhun: '准',
  zhuo: '着桌捉卓浊拙',
  zi: '自子字资紫仔兹滋',
  zong: '总宗纵综踪棕',
  zou: '走奏租',
  zu: '组足族祖阻租',
  zuan: '钻',
  zui: '最嘴罪醉',
  zun: '尊遵',
  zuo: '作做座左昨佐坐',
});

// Build reverse char -> Array<pinyin> map once (compact, < 50ms init, ~15KB source)
const CHAR_TO_PINYIN = new Map();
for (const [py, chars] of Object.entries(PINYIN_GROUPS)) {
  for (const ch of chars) {
    let list = CHAR_TO_PINYIN.get(ch);
    if (!list) {
      list = [];
      CHAR_TO_PINYIN.set(ch, list);
    }
    if (!list.includes(py)) list.push(py);
  }
}

export function charToPinyins(ch) {
  return CHAR_TO_PINYIN.get(ch) || [];
}

/**
 * Returns true if two Chinese characters share at least one toneless pinyin.
 */
export function isHomophoneChar(a, b) {
  if (!a || !b || a === b) return false;
  const pa = CHAR_TO_PINYIN.get(a);
  if (!pa) return false;
  const pb = CHAR_TO_PINYIN.get(b);
  if (!pb) return false;
  for (let i = 0; i < pa.length; i += 1) {
    for (let j = 0; j < pb.length; j += 1) {
      if (pa[i] === pb[j]) return true;
    }
  }
  return false;
}

/**
 * Returns true iff `a` and `b` have equal length (2..4), exact edit distance = 1,
 * and the single differing character pair are toneless homophones.
 * Strictly prevents multi-character drift or non-homophone fuzzy matching.
 */
export function isSingleCharHomophonePair(a, b) {
  const s1 = Array.from(String(a || ''));
  const s2 = Array.from(String(b || ''));
  if (s1.length < 2 || s1.length > 4 || s1.length !== s2.length) return false;
  let diffIdx = -1;
  for (let i = 0; i < s1.length; i += 1) {
    if (s1[i] !== s2[i]) {
      if (diffIdx !== -1) return false; // edit distance >= 2
      diffIdx = i;
    }
  }
  if (diffIdx === -1) return false; // identical
  return isHomophoneChar(s1[diffIdx], s2[diffIdx]);
}

/**
 * Extract all 1-char-wildcard homophone bucket keys for a 2..4 char Chinese term.
 * Used for O(1) lookup against a scoped candidate index.
 */
export function buildHomophoneQueryKeys(term) {
  const chars = Array.from(String(term || ''));
  if (chars.length < 2 || chars.length > 4) return [];
  const keys = [];
  for (let i = 0; i < chars.length; i += 1) {
    const pys = CHAR_TO_PINYIN.get(chars[i]);
    if (!pys || pys.length === 0) continue;
    for (const py of pys) {
      const pattern = chars.slice(0, i).join('') + `[${py}]` + chars.slice(i + 1).join('');
      keys.push(pattern);
    }
  }
  return keys;
}

/**
 * Build a bounded in-memory 1-char homophone bucket index from real scoped terms.
 * Input `terms`: iterable of 2..4 char Chinese strings drawn ONLY from within retrieval scope.
 * Hard cap `maxTerms = 4096` to bound memory < 200KB.
 */
export function buildScopedHomophoneIndex(terms, maxTerms = 4096) {
  const buckets = new Map();
  let count = 0;
  for (const raw of terms) {
    if (count >= maxTerms) break;
    const term = String(raw || '').trim();
    const chars = Array.from(term);
    if (chars.length < 2 || chars.length > 4) continue;
    let valid = true;
    for (const ch of chars) {
      if (ch < '\u4e00' || ch > '\u9fff') { valid = false; break; }
    }
    if (!valid) continue;
    let indexed = false;
    for (let i = 0; i < chars.length; i += 1) {
      const pys = CHAR_TO_PINYIN.get(chars[i]);
      if (!pys || pys.length === 0) continue;
      for (const py of pys) {
        const key = chars.slice(0, i).join('') + `[${py}]` + chars.slice(i + 1).join('');
        let list = buckets.get(key);
        if (!list) {
          list = [];
          buckets.set(key, list);
        }
        if (list.length < 8 && !list.includes(term)) {
          list.push(term);
          indexed = true;
        }
      }
    }
    if (indexed) count += 1;
  }
  return buckets;
}

/**
 * Find up to `maxMatches` (default 3) real scoped terms that differ from `queryTerm`
 * by EXACTLY 1 homophone character.
 */
export function findScopedHomophoneMatches(queryTerm, buckets, maxMatches = 3) {
  const q = String(queryTerm || '').trim();
  const qChars = Array.from(q);
  if (qChars.length < 2 || qChars.length > 4 || !buckets || buckets.size === 0) return [];
  const hits = [];
  const seen = new Set();
  for (let i = 0; i < qChars.length; i += 1) {
    const pys = CHAR_TO_PINYIN.get(qChars[i]);
    if (!pys || pys.length === 0) continue;
    for (const py of pys) {
      const key = qChars.slice(0, i).join('') + `[${py}]` + qChars.slice(i + 1).join('');
      const bucket = buckets.get(key);
      if (!bucket) continue;
      for (const cand of bucket) {
        if (cand === q || seen.has(cand)) continue;
        if (isSingleCharHomophonePair(q, cand)) {
          seen.add(cand);
          hits.push(cand);
          if (hits.length >= maxMatches) return hits;
        }
      }
    }
  }
  return hits;
}
