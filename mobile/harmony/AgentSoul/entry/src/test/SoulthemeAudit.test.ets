// 本地单测（hypium）：导入主题包的本地审核（U-14）。完整的标准答案比对在安卓 SoulthemeAuditTest、iOS SoulthemeAuditTests
// （同一份电脑端 theme-audit.mjs 跑出来的 fixtures.json）；这里放几条代表性的，确认鸿蒙移植的规则一致。
import { describe, expect, it } from '@ohos/hypium';
import { AuditIssue, auditSoultheme, contrastRatio, parseColorText, parseStrictJson } from '../main/ets/common/theme/SoulthemeAudit';
import { SAMPLE_SOULTHEME } from '../main/ets/common/theme/CommunityThemes';

function codes(raw: string, builtin: string[]): string {
  return auditSoultheme(raw, builtin).blockers.map((i: AuditIssue) => i.code).sort().join(',');
}

export default function soulthemeAuditTest() {
  describe('SoulthemeAudit', () => {
    it('sample_passes', 0, () => {
      const r = auditSoultheme(SAMPLE_SOULTHEME, ['abyssal-biolume']);
      expect(r.blockers.length).assertEqual(0);
      expect(r.isPackage).assertTrue();
      expect(r.theme?.id).assertEqual('sample-paper');
      expect(r.theme?.colors['surface.canvas']).assertEqual('#FFF4F1EA');
    });

    it('rejections', 0, () => {
      expect(codes('{"a":1,"a":2}', [])).assertEqual('JSON_INVALID');
      expect(codes(SAMPLE_SOULTHEME.replace('"sample-paper"', '"abyssal-biolume"'), ['abyssal-biolume']))
        .assertEqual('R2_BUILTIN_ID_COLLISION');
      expect(codes(SAMPLE_SOULTHEME.replace('"#1D232C", "secondary"', '"#E0E0E0", "secondary"'), []))
        .assertEqual('R1_ELEVATED_TEXT_CONTRAST,R1_INPUT_TEXT_CONTRAST,R1_TEXT_CONTRAST');
      expect(codes(SAMPLE_SOULTHEME.replace('"radiusPx": 10', '"radiusPx": 40'), [])).assertEqual('R3_GEOMETRY_OUT_OF_RANGE');
      expect(codes(SAMPLE_SOULTHEME.replace('"colorScheme": "light"', '"colorScheme": "auto"'), []))
        .assertEqual('MOBILE_COLOR_SCHEME_INVALID');
    });

    // U-39：colorScheme 大小写照认，没写按画布亮度推断；U-38：v1.2 的 shell_profile 照收、列为已忽略
    it('scheme_inferred_and_shell_profile', 0, () => {
      expect(auditSoultheme(SAMPLE_SOULTHEME.replace('"colorScheme": "light"', '"colorScheme": " Light "'), []).theme?.isLight).assertTrue();
      const missing = auditSoultheme(SAMPLE_SOULTHEME.replace('"colorScheme": "light",', ''), []);
      expect(missing.blockers.length).assertEqual(0);
      expect(missing.theme?.isLight).assertTrue();
      const v12 = auditSoultheme(SAMPLE_SOULTHEME.replace('"id": "sample-paper",', '"id": "sample-paper", "shell_profile": "tide-arc",'), []);
      expect(v12.blockers.length).assertEqual(0);
      expect(v12.ignored.some((s: string) => s.includes('shell_profile'))).assertTrue();
    });

    it('json_and_colors', 0, () => {
      expect(parseStrictJson('"\\u4e2d"').s).assertEqual('中');
      expect(parseColorText('rgba(1, 2, 3, 0.5)')?.a).assertEqual(0.5);
      expect(parseColorText('hsl(0, 0%, 0%)')).assertUndefined();
      const w = parseColorText('#FFFFFF');
      const k = parseColorText('#000');
      if (w !== undefined && k !== undefined) {
        expect(Math.abs(contrastRatio(w, k) - 21) < 1e-9).assertTrue();
      }
    });
  });
}
