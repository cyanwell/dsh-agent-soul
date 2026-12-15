// 本地单测（hypium）：FFI 21 的情绪底色系数和整理页文字规则（和安卓 EmotionTintTest、HygieneTextTest 同一组用例）。
import { describe, expect, it } from '@ohos/hypium';
import { AffectiveModulation } from '../main/ets/stage/logic/AffectiveDirector';
import { EmotionTint, applyEmotionBase, idleAmplitude, sleepyEyes } from '../main/ets/stage/logic/EmotionTint';
import { hygieneKindLabel, purifyMismatch } from '../main/ets/view/ffi21/Ffi21Views';
import { hygieneScanned } from '../main/ets/engine/EngineApi';

function tint(valence: number, arousal: number, dominant: string): EmotionTint {
  const t: EmotionTint = { valence: valence, arousal: arousal, dominant: dominant };
  return t;
}

function near(a: number, b: number): boolean {
  return Math.abs(a - b) < 1e-6;
}

export default function ffi21TextTest() {
  describe('Ffi21Text', () => {
    it('emotion_base', 0, () => {
      const m = new AffectiveModulation();
      expect(applyEmotionBase(m, null) === m).assertTrue();
      const happy = applyEmotionBase(m, tint(1, 0, 'happy'));
      expect(near(happy.smile, 0.15)).assertTrue();
      expect(near(happy.blush, 0.10)).assertTrue();
      // 负的愉悦度不压低导演给的笑
      const sad = applyEmotionBase(new AffectiveModulation(0, 0, 0, 0, 0.5), tint(-0.8, 0.5, 'pout'));
      expect(near(sad.smile, 0.5)).assertTrue();
      // 叠完夹到 1
      expect(near(applyEmotionBase(new AffectiveModulation(0, 0, 0, 0, 0.95), tint(1, 1, 'happy')).smile, 1)).assertTrue();
      expect(near(idleAmplitude(tint(0, 0, 'neutral')), 0.85)).assertTrue();
      expect(near(idleAmplitude(tint(0, 1, 'shock')), 1.15)).assertTrue();
      expect(idleAmplitude(null)).assertEqual(1);
      expect(sleepyEyes(tint(0, 0, 'sleepy'))).assertTrue();
      expect(sleepyEyes(null)).assertFalse();
    });

    it('hygiene_text', 0, () => {
      expect(hygieneKindLabel('secondhand_transcript')).assertEqual('二手转录');
      expect(hygieneKindLabel('manual')).assertEqual('手动隔离');
      expect(hygieneKindLabel('other')).assertEqual('other');
      expect(hygieneScanned({ injection: 2, secondhandTranscript: 3, duplicateLedger: 4, manual: 9 })).assertEqual(9);
      expect(purifyMismatch(5, 5)).assertEqual('');
      expect(purifyMismatch(5, 3).includes('有的已经隔离过')).assertTrue();
      expect(purifyMismatch(3, 5).includes('又多了一些')).assertTrue();
    });
  });
}