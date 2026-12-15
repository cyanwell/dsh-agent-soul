// 导入的社区主题（U-14），照安卓 ui/theme/community/CommunityThemes.kt：
// - 存在 filesDir/community-themes/<id>.json（审核通过后的色值和几样元数据，不存原文件），最多 8 套；
// - 选中时 AppStorage('themeId') 存「community:<id>」（和旗舰主题同一个键：点回旗舰或「跟随系统」就自然不用了）；
// - 色板映射：有的槽位用主题包的颜色，没有的用底子主题（深色深海鲸歌、浅色视界瓷白）；读盘后登记进 Theme.ets 的社区色板表。
// - 列表变了 AppStorage('communityRev') 加一，主题页跟着重画。
import common from '@ohos.app.ability.common';
import fs from '@ohos.file.fs';
import {
  ABYSSAL,
  COMMUNITY_PREFIX,
  HORIZON_PORCELAIN,
  Palette,
  registerCommunityPalettes
} from '../Theme';
import { CommunityTheme, JN_BOOL, JN_NUM, JN_OBJ, JN_STR, JNode, THEME_SLOTS, parseStrictJson } from './SoulthemeAudit';

export const COMMUNITY_MAX: number = 8;
export const COMMUNITY_REV_KEY: string = 'communityRev';

/** 社区主题 → 色板。 */
export function communityPalette(t: CommunityTheme): Palette {
  const b = t.isLight ? HORIZON_PORCELAIN : ABYSSAL;
  const c = (slot: string, fallback: string): string => {
    const v = t.colors[slot];
    return v !== undefined ? v : fallback;
  };
  const canvas = c('surface.canvas', b.surface1);
  const card = c('surface.card', b.surface2);
  const primary = c('accent.primary', b.accentPrimary);
  const p: Palette = {
    id: COMMUNITY_PREFIX + t.id,
    name: t.name,
    shortName: t.shortLabel.length > 0 ? t.shortLabel : t.name,
    isLight: t.isLight,
    surface0: c('surface.void', canvas),
    surface1: canvas,
    surface2: card,
    hairline: c('border.subtle', c('border.default', b.hairline)),
    accentPrimary: primary,
    accentSecondary: c('accent.secondary', primary),
    ok: c('semantic.ok', b.ok),
    warn: c('semantic.warn', b.warn),
    err: c('semantic.err', b.err),
    info: c('semantic.info', b.info),
    textPrimary: c('text.primary', b.textPrimary),
    textSecondary: c('text.secondary', b.textSecondary),
    textMuted: c('text.muted', b.textMuted),
    // 强调色上的字：浅色主题用白，深色主题用画布色（同旗舰的做法）
    onAccent: t.isLight ? '#FFFFFFFF' : canvas,
    cardRadius: Math.min(36, Math.max(0, t.radiusPx))
  };
  return p;
}

function strOf(n: JNode, k: string): string {
  return n.str(k) ?? '';
}

function decode(text: string): CommunityTheme | undefined {
  try {
    const n = parseStrictJson(text);
    if (n.kind !== JN_OBJ) {
      return undefined;
    }
    const id = n.str('id');
    const name = n.str('name');
    const colorsNode = n.get('colors');
    if (id === undefined || name === undefined || colorsNode === undefined || colorsNode.kind !== JN_OBJ) {
      return undefined;
    }
    const colors: Record<string, string> = {};
    for (const k of colorsNode.keys) {
      const v = colorsNode.get(k);
      if (v !== undefined && v.kind === JN_STR && THEME_SLOTS.includes(k)) {
        colors[k] = v.s;
      }
    }
    const light = n.get('isLight');
    const radius = n.get('radiusPx');
    const bw = n.get('borderWidthPx');
    const t: CommunityTheme = {
      id: id,
      name: name,
      shortLabel: strOf(n, 'shortLabel'),
      isLight: light !== undefined && light.kind === JN_BOOL && light.b,
      author: strOf(n, 'author'),
      version: strOf(n, 'version'),
      colors: colors,
      radiusPx: radius !== undefined && radius.kind === JN_NUM ? radius.n : 12,
      borderWidthPx: bw !== undefined && bw.kind === JN_NUM ? bw.n : 1
    };
    return t;
  } catch (e) {
    return undefined;
  }
}

export class CommunityThemes {
  private static instance: CommunityThemes | null = null;
  private dir: string = '';
  private items: CommunityTheme[] = [];

  static get(): CommunityThemes {
    if (CommunityThemes.instance === null) {
      CommunityThemes.instance = new CommunityThemes();
    }
    return CommunityThemes.instance as CommunityThemes;
  }

  /** App 启动时调一次：读盘、登记色板。坏了的文件（手改过、写到一半断电）跳过。 */
  load(ctx: common.Context): void {
    this.dir = `${ctx.filesDir}/community-themes`;
    try {
      if (!fs.accessSync(this.dir)) {
        fs.mkdirSync(this.dir);
      }
      const names = fs.listFileSync(this.dir).filter((n: string) => n.endsWith('.json'));
      const out: CommunityTheme[] = [];
      for (const n of names) {
        const t = decode(fs.readTextSync(`${this.dir}/${n}`));
        if (t !== undefined && out.length < COMMUNITY_MAX) {
          out.push(t);
        }
      }
      this.items = out;
    } catch (e) {
      this.items = [];
    }
    this.publish();
  }

  list(): CommunityTheme[] {
    return this.items;
  }

  find(id: string): CommunityTheme | undefined {
    return this.items.find((t: CommunityTheme) => t.id === id);
  }

  exists(id: string): boolean {
    return this.find(id) !== undefined;
  }

  /** 存一套（同 id 覆盖）。满了而且不是覆盖，返回 false。 */
  save(t: CommunityTheme): boolean {
    if (!this.exists(t.id) && this.items.length >= COMMUNITY_MAX) {
      return false;
    }
    try {
      const f = fs.openSync(`${this.dir}/${t.id}.json`, fs.OpenMode.CREATE | fs.OpenMode.WRITE_ONLY | fs.OpenMode.TRUNC);
      fs.writeSync(f.fd, JSON.stringify(t));
      fs.closeSync(f);
    } catch (e) {
      return false;
    }
    this.items = this.items.filter((x: CommunityTheme) => x.id !== t.id).concat([t]);
    this.items.sort((a: CommunityTheme, b: CommunityTheme) => a.name < b.name ? -1 : (a.name > b.name ? 1 : 0));
    this.publish();
    return true;
  }

  delete(id: string): void {
    try {
      fs.unlinkSync(`${this.dir}/${id}.json`);
    } catch (e) {
      // 文件已经不在了：照样从列表里拿掉
    }
    this.items = this.items.filter((x: CommunityTheme) => x.id !== id);
    this.publish();
  }

  private publish(): void {
    registerCommunityPalettes(this.items.map((t: CommunityTheme) => communityPalette(t)));
    const rev = AppStorage.get<number>(COMMUNITY_REV_KEY) ?? 0;
    AppStorage.setOrCreate<number>(COMMUNITY_REV_KEY, rev + 1);
  }
}

/** 内置样本（调试包「从内置样本导入」用）：一套能过审的浅色主题。和安卓 SAMPLE_SOULTHEME 一样。 */
export const SAMPLE_SOULTHEME: string = `{
  "schema": "agentsoul.soultheme/v1",
  "manifest": {
    "schema": "agentsoul.theme/v1",
    "id": "sample-paper",
    "name": "样本纸页 · Sample Paper",
    "shortLabel": "纸页",
    "author": "agentsoul-sample",
    "version": "1.0.0",
    "colorScheme": "light",
    "tokens": {
      "surface": { "void": "#F4F1EA", "canvas": "#F4F1EA", "card": "#FFFFFF", "elevated": "#FFFFFF", "input": "#FFFFFF", "code": "#F7F3EB" },
      "text": { "primary": "#1D232C", "secondary": "#3B4656", "muted": "#5D6878", "code": "#1D232C" },
      "accent": { "primary": "#00557A", "secondary": "#6A3E8C", "highlight": "#00557A", "warm": "#8A4B12" },
      "semantic": { "ok": "#1E6B3A", "warn": "#8A5A00", "err": "#A12B2B", "info": "#2B5A8A" },
      "border": { "subtle": "#C9CFD8", "default": "#8C97A6" }
    },
    "surface": { "style": "paper", "radiusPx": 10, "borderWidthPx": 1 },
    "backdrop": { "mode": "minimal", "image": null }
  },
  "assets": {},
  "sha256": "0000000000000000000000000000000000000000000000000000000000000000"
}`;
