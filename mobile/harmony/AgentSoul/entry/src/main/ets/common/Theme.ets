// 12 套旗舰主题（电脑端 theme.rs 的 ThemeId::ALL，v4.2.4-preview.1；色值照安卓 ui/theme/SoulPalette.kt 生成，逐项一致）。色值写成 #AARRGGBB（不透明 FF）。
// 默认跟随系统明暗：深色用「深海鲸歌 · Abyssal」，浅色用「天青宋韵 · Celadon」（同安卓 ThemePrefs.effectiveTheme）。
// 系统明暗由 EntryAbility 写进 AppStorage('isDark')；用户在「设置 → 外观」里选的主题存在 AppStorage('themeId')（持久化，空串 = 跟随系统）。
// 切角主题（棱镜、星象、P3R）这里不画切角，圆角给 4（同安卓 widgetRadius）。onAccent：浅色主题用白字，深色主题用 surface0。

export interface Palette {
  /** 电脑端的主题 slug，比如 abyssal-biolume、tide-letter-r2。 */
  id: string;
  name: string;
  shortName: string;
  isLight: boolean;
  surface0: string;
  surface1: string;
  surface2: string;
  hairline: string;
  accentPrimary: string;
  accentSecondary: string;
  ok: string;
  warn: string;
  err: string;
  info: string;
  textPrimary: string;
  textSecondary: string;
  textMuted: string;
  /** 强调色上的文字颜色。 */
  onAccent: string;
  cardRadius: number;
}

export const ABYSSAL: Palette = {
  id: 'abyssal-biolume',
  name: '深海鲸歌 · Abyssal',
  shortName: '鲸歌',
  isLight: false,
  surface0: '#FF040D16',
  surface1: '#FF081726',
  surface2: '#FF0E2238',
  hairline: '#FF214569',
  accentPrimary: '#FF2CE6D8',
  accentSecondary: '#FF54ACFF',
  ok: '#FF36E5BA',
  warn: '#FFF2C15E',
  err: '#FFFF8288',
  info: '#FF5AB0FF',
  textPrimary: '#FFEFF7FF',
  textSecondary: '#FFA4C6E4',
  textMuted: '#FF8CB2D6',
  onAccent: '#FF040D16',
  cardRadius: 16
};

export const PRISM: Palette = {
  id: 'obsidian-prism',
  name: '玄曜棱镜 · Prism',
  shortName: '棱镜',
  isLight: false,
  surface0: '#FF090C0E',
  surface1: '#FF101418',
  surface2: '#FF171D23',
  hairline: '#FF323E4A',
  accentPrimary: '#FF1CE5A8',
  accentSecondary: '#FF69B4FF',
  ok: '#FF1CE5A8',
  warn: '#FFF5A63D',
  err: '#FFFF6B78',
  info: '#FF69B4FF',
  textPrimary: '#FFF2F5F8',
  textSecondary: '#FFAAB4C0',
  textMuted: '#FF929EAD',
  onAccent: '#FF090C0E',
  cardRadius: 4
};

export const ASTRAL: Palette = {
  id: 'spatial-astral-study',
  name: '星穹液璃 · Astral',
  shortName: '星穹',
  isLight: false,
  surface0: '#FF070B14',
  surface1: '#FF0C1220',
  surface2: '#FF121A2E',
  hairline: '#FF2E4063',
  accentPrimary: '#FF6BB8FF',
  accentSecondary: '#FFA98CFF',
  ok: '#FF4ADEB8',
  warn: '#FFF0BC5E',
  err: '#FFFF8282',
  info: '#FF6BB8FF',
  textPrimary: '#FFEEF3FF',
  textSecondary: '#FFA8B7D8',
  textMuted: '#FF8FA2C9',
  onAccent: '#FF070B14',
  cardRadius: 20
};

export const CELADON: Palette = {
  id: 'neo-celadon-editorial',
  name: '天青宋韵 · Celadon',
  shortName: '天青',
  isLight: true,
  surface0: '#FFF4F1EA',
  surface1: '#FFFAF8F3',
  surface2: '#FFEBE8DF',
  hairline: '#FFBCBFB4',
  accentPrimary: '#FF20625B',
  accentSecondary: '#FF2F5070',
  ok: '#FF196348',
  warn: '#FF874908',
  err: '#FF9C2B21',
  info: '#FF244D75',
  textPrimary: '#FF1E2421',
  textSecondary: '#FF3B4643',
  textMuted: '#FF54605C',
  onAccent: '#FFFFFFFF',
  cardRadius: 6
};

export const SUNLIT: Palette = {
  id: 'sunlit-conservatory',
  name: '白昼温室 · Sunlit',
  shortName: '温室',
  isLight: true,
  surface0: '#FFF7F3EB',
  surface1: '#FFFCF9F3',
  surface2: '#FFEDE8DE',
  hairline: '#FFC6BBA8',
  accentPrimary: '#FF245F4A',
  accentSecondary: '#FF6E4726',
  ok: '#FF1F6347',
  warn: '#FF84480A',
  err: '#FF9A2D22',
  info: '#FF254F73',
  textPrimary: '#FF29241E',
  textSecondary: '#FF4E453B',
  textMuted: '#FF685D51',
  onAccent: '#FFFFFFFF',
  cardRadius: 12
};

export const ASTROLABE: Palette = {
  id: 'astrolabe-lattice',
  name: '星象仪轨 · Astrolabe',
  shortName: '星象',
  isLight: false,
  surface0: '#FF070A18',
  surface1: '#FF0D1228',
  surface2: '#FF141C3B',
  hairline: '#FF3F3D5E',
  accentPrimary: '#FFE4C380',
  accentSecondary: '#FF52C7FF',
  ok: '#FF4EE0BA',
  warn: '#FFF2C265',
  err: '#FFFF858E',
  info: '#FF52C7FF',
  textPrimary: '#FFF2F4FF',
  textSecondary: '#FFAEB9DC',
  textMuted: '#FF96A4CE',
  onAccent: '#FF070A18',
  cardRadius: 4
};

export const DUSK: Palette = {
  id: 'golden-dusk-study',
  name: '暖暮书斋 · Dusk',
  shortName: '暖暮',
  isLight: false,
  surface0: '#FF16111D',
  surface1: '#FF1F1829',
  surface2: '#FF292036',
  hairline: '#FF513F64',
  accentPrimary: '#FFF49B60',
  accentSecondary: '#FFC4A1F5',
  ok: '#FF5CE0B8',
  warn: '#FFF7BA58',
  err: '#FFFF8C8C',
  info: '#FF82BEFF',
  textPrimary: '#FFFDF4EC',
  textSecondary: '#FFD5C2D1',
  textMuted: '#FFB9A6BF',
  onAccent: '#FF16111D',
  cardRadius: 16
};

export const STARCAT: Palette = {
  id: 'gemini-starcat',
  name: 'Gemini 星语猫娘 · Starcat',
  shortName: '星语猫娘',
  isLight: false,
  surface0: '#FF060918',
  surface1: '#FF0B1024',
  surface2: '#FF131B3A',
  hairline: '#FF313D6B',
  accentPrimary: '#FFF6C86E',
  accentSecondary: '#FFF59AC2',
  ok: '#FF5CE6C8',
  warn: '#FFF6C86E',
  err: '#FFFF8AA8',
  info: '#FF9BB6FF',
  textPrimary: '#FFF3F5FF',
  textSecondary: '#FFB8C3E6',
  textMuted: '#FF8F9DC6',
  onAccent: '#FF060918',
  cardRadius: 16
};

export const P3R_RELOAD: Palette = {
  id: 'p3r-reload',
  name: '午夜电青 · P3R Reload',
  shortName: 'P3R电青',
  isLight: false,
  surface0: '#FF050C1F',
  surface1: '#FF081538',
  surface2: '#FF0D1F4F',
  hairline: '#FF2D56A3',
  accentPrimary: '#FF49E6FF',
  accentSecondary: '#FFAE9DFF',
  ok: '#FF3BE8B0',
  warn: '#FFFFBE55',
  err: '#FFFF7C9A',
  info: '#FF49E6FF',
  textPrimary: '#FFF5FAFF',
  textSecondary: '#FFB6D8FA',
  textMuted: '#FF9AC0EA',
  onAccent: '#FF050C1F',
  cardRadius: 4
};

export const HORIZON_PORCELAIN: Palette = {
  id: 'horizon-porcelain',
  name: '视界瓷白 · Horizon Porcelain',
  shortName: '视界瓷白',
  isLight: true,
  surface0: '#FFF3F7FD',
  surface1: '#FFFBFDFF',
  surface2: '#FFEAF0FA',
  hairline: '#FF98B3DB',
  accentPrimary: '#FF1646CC',
  accentSecondary: '#FF035E91',
  ok: '#FF046A4C',
  warn: '#FF964406',
  err: '#FFAE1238',
  info: '#FF035E91',
  textPrimary: '#FF0B1E46',
  textSecondary: '#FF234170',
  textMuted: '#FF3D5B88',
  onAccent: '#FFFFFFFF',
  cardRadius: 18
};

export const HORIZON_VOID: Palette = {
  id: 'horizon-void',
  name: '事件视界 · Horizon Void',
  shortName: '事件视界',
  isLight: false,
  surface0: '#FF030816',
  surface1: '#FF091634',
  surface2: '#FF0F2149',
  hairline: '#FF2E5792',
  accentPrimary: '#FF38BDF8',
  accentSecondary: '#FFAA9FFF',
  ok: '#FF6EE7B7',
  warn: '#FFFBBF24',
  err: '#FFFF8298',
  info: '#FF7DD3FC',
  textPrimary: '#FFF4F9FF',
  textSecondary: '#FFBFD7F0',
  textMuted: '#FF98BADE',
  onAccent: '#FF030816',
  cardRadius: 18
};

export const TIDE_LETTER_R2: Palette = {
  id: 'tide-letter-r2',
  name: '潮汐来信 · Tide R2',
  shortName: '潮汐来信',
  isLight: true,
  surface0: '#FFECF1F3',
  surface1: '#FFF5FAF6',
  surface2: '#FFFFFFFF',
  hairline: '#FF96A9BB',
  accentPrimary: '#FF002FA7',
  accentSecondary: '#FF3A5B79',
  ok: '#FF005E53',
  warn: '#FF844008',
  err: '#FF982623',
  info: '#FF3F5066',
  textPrimary: '#FF081922',
  textSecondary: '#FF3F5066',
  textMuted: '#FF3F5066',
  onAccent: '#FFFFFFFF',
  cardRadius: 2
};

/** 顺序同电脑端 ThemeId::ALL。 */
export const ALL_PALETTES: Palette[] = [ABYSSAL, PRISM, ASTRAL, CELADON, SUNLIT, ASTROLABE, DUSK, STARCAT, P3R_RELOAD, HORIZON_PORCELAIN, HORIZON_VOID, TIDE_LETTER_R2];

/** 存主题选择的 AppStorage 键（PersistentStorage 持久化）。 */
export const THEME_ID_KEY: string = 'themeId';

// —— 社区主题（U-14，手写部分：重新生成本文件时要保留，见 _audit/theme-gen-NOTE.md） ——

/** themeId 里社区主题的前缀。 */
export const COMMUNITY_PREFIX: string = 'community:';

/** 导入的社区主题的色板（common/theme/CommunityThemes.ets 读盘后登记）。 */
const COMMUNITY_PALETTES: Map<string, Palette> = new Map<string, Palette>();

/** 换掉全部社区主题色板（按 Palette.id，即 community:<id>）。 */
export function registerCommunityPalettes(list: Palette[]): void {
  COMMUNITY_PALETTES.clear();
  for (const p of list) {
    COMMUNITY_PALETTES.set(p.id, p);
  }
}

/** 选了主题就用它（社区主题先查登记的色板）；没选（空串）或者认不出，就跟随系统明暗。 */
export function paletteFor(dark: boolean, themeId?: string): Palette {
  if (themeId !== undefined && themeId.startsWith(COMMUNITY_PREFIX)) {
    const c = COMMUNITY_PALETTES.get(themeId);
    if (c !== undefined) {
      return c;
    }
  }
  if (themeId !== undefined && themeId.length > 0) {
    for (const p of ALL_PALETTES) {
      if (p.id === themeId) {
        return p;
      }
    }
  }
  return dark ? ABYSSAL : CELADON;
}