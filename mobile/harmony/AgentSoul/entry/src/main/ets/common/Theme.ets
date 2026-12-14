// 默认主题：跟随系统明暗——深色用「深海鲸歌 · Abyssal」，浅色用「天青宋韵 · Celadon」（同安卓 ThemePrefs.effectiveTheme）。
// 色值写成 #AARRGGBB（不透明 FF）。色值照安卓 ui/theme/SoulPalette.kt（源自电脑端 theme.rs）。系统明暗由 EntryAbility 写进 AppStorage('isDark')。

export interface Palette {
  name: string;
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
  name: '深海鲸歌 · Abyssal',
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

export const CELADON: Palette = {
  name: '天青宋韵 · Celadon',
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

export function paletteFor(dark: boolean): Palette {
  return dark ? ABYSSAL : CELADON;
}
