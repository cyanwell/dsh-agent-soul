// 本地单测（hypium）：会话列表折叠和相对时间（U-07），和安卓 SessionListRulesTest、iOS SessionListRulesTests 同一组用例。
import { describe, expect, it } from '@ohos/hypium';
import {
  sessionFoldLabel,
  sessionHasFoldToggle,
  sessionRelativeTime,
  sessionVisibleCount
} from '../main/ets/common/chat/SessionListRules';

export default function sessionListRulesTest() {
  describe('SessionListRules', () => {
    it('folds_after_ten', 0, () => {
      expect(sessionVisibleCount(15, false, false)).assertEqual(10);
      expect(sessionVisibleCount(15, true, false)).assertEqual(15);
      expect(sessionVisibleCount(15, false, true)).assertEqual(15);
      expect(sessionVisibleCount(7, false, false)).assertEqual(7);
    });

    it('fold_toggle_only_over_limit_and_not_searching', 0, () => {
      expect(sessionHasFoldToggle(10, false)).assertFalse();
      expect(sessionHasFoldToggle(11, false)).assertTrue();
      expect(sessionHasFoldToggle(11, true)).assertFalse();
      expect(sessionFoldLabel(15, false)).assertEqual('展开更多（5）');
      expect(sessionFoldLabel(15, true)).assertEqual('收起');
    });

    it('relative_time', 0, () => {
      const now: number = 1800000000000;
      expect(sessionRelativeTime(0, now)).assertEqual('');
      expect(sessionRelativeTime(now - 59000, now)).assertEqual('刚刚');
      expect(sessionRelativeTime(now + 5000, now)).assertEqual('刚刚');
      expect(sessionRelativeTime(now - 5 * 60000, now)).assertEqual('5m');
      expect(sessionRelativeTime(now - 7 * 3600000, now)).assertEqual('7h');
      expect(sessionRelativeTime(now - 2 * 86400000, now)).assertEqual('2d');
      expect(sessionRelativeTime(now - 95 * 86400000, now)).assertEqual('3mo');
      expect(sessionRelativeTime(now - 400 * 86400000, now)).assertEqual('1y');
    });
  });
}
