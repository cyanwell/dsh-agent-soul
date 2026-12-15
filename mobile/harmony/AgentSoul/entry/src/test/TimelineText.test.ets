// 本地单测（hypium）：检查点时间轴（U-24）和检索白盒归因（U-20）的文字规则。
// 和安卓 TimelineTextTest、EchoExplainTextTest，iOS TimelineTextTests 同一组用例。
import { describe, expect, it } from '@ohos/hypium';
import { KindCount } from '../main/ets/engine/EngineApi';
import {
  compactNum,
  cpKindLabel,
  cpReasonLabel,
  cpStatLine,
  cpTitle,
  kindsLine,
  rewindConfirmText,
  rewindDividerText,
  signedNum,
  temporalWindowText,
  verdictText,
  whyChannels,
  whyFormula,
  whyMatchLine,
  whyMissed,
  whyTemporalReason
} from '../main/ets/common/chat/TimelineText';

function kc(kind: string, count: number): KindCount {
  const k: KindCount = { kind: kind, count: count };
  return k;
}

export default function timelineTextTest() {
  describe('TimelineText', () => {
    it('kinds_and_reasons', 0, () => {
      expect(cpKindLabel('bookmark')).assertEqual('书签');
      expect(cpKindLabel('safety')).assertEqual('保护点');
      expect(cpKindLabel('compaction')).assertEqual('换气');
      expect(cpKindLabel('base')).assertEqual('会话开头');
      expect(cpKindLabel('future')).assertEqual('future');
      expect(cpReasonLabel('pre-rewind-safety')).assertEqual('回溯前自动保护');
      expect(cpTitle('bookmark', '  ')).assertEqual('书签');
      expect(cpTitle('bookmark', '定稿前')).assertEqual('定稿前');
    });

    it('numbers', 0, () => {
      expect(compactNum(999)).assertEqual('999');
      expect(compactNum(45678)).assertEqual('45.7K');
      expect(compactNum(1234567)).assertEqual('1.23M');
      expect(signedNum(12)).assertEqual('+12');
      expect(signedNum(-1500)).assertEqual('−1.5K');
      expect(signedNum(0)).assertEqual('0');
      expect(cpStatLine(12, 3400)).assertEqual('12 帧 · 约 3.4K token');
    });

    it('kinds_line', 0, () => {
      expect(kindsLine([kc('user', 3), kc('assistant', 3), kc('tool_result', 1), kc('event', 0)])).assertEqual('回复 3 · 用户 3 · 工具结果 1');
      expect(kindsLine([])).assertEqual('无');
    });

    it('rewind_texts', 0, () => {
      expect(rewindDividerText('定稿前', 8)).assertEqual('回溯到「定稿前」（跳过 8 帧）');
      expect(rewindDividerText('', 2)).assertEqual('回溯到「检查点」（跳过 2 帧）');
      const c = rewindConfirmText('定稿前', 8, 2000);
      expect(c.includes('8 帧') && c.includes('2.0K') && c.includes('撤销')).assertTrue();
    });

    it('echo_explain', 0, () => {
      expect(whyMatchLine('phrase', 1, 1)).assertEqual('整串命中');
      expect(whyMatchLine('terms', 2, 3)).assertEqual('按词命中：2 / 3 个词');
      expect(whyFormula(0.6667, 0, 0.6667)).assertEqual('词面 0.67 = 0.67');
      expect(whyFormula(0.6667, 0.1, 0.7667)).assertEqual('词面 0.67 + 时间 0.10 = 0.77');
      expect(whyMissed(2, 3)).assertEqual(1);
      expect(whyMissed(3, 2)).assertEqual(0);
      expect(whyTemporalReason(undefined)).assertUndefined();
      expect(whyTemporalReason('in_window')).assertEqual('在查询的时间范围内，加分');
      expect(whyChannels(['ngram', 'temporal'])).assertEqual('词面（n-gram） + 时间加分');
      expect(whyChannels([])).assertEqual('词面（n-gram）');
      expect(verdictText(undefined)).assertUndefined();
      expect(verdictText('ambiguous')).assertEqual('结果存疑，建议换个说法再查');
    });

    it('temporal_window', 0, () => {
      expect(temporalWindowText(undefined, undefined, ['上周'], 0)).assertUndefined();
      expect(temporalWindowText(1796083200000, 1796688000000, ['上周'], 0)).assertEqual('时间窗：12-01 00:00 ～ 12-08 00:00（上周）');
      expect(temporalWindowText(undefined, 1796688000000, [], 0)).assertEqual('时间窗：不限 ～ 12-08 00:00');
    });
  });
}
