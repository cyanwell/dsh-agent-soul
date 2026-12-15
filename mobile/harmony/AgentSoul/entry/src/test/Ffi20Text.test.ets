// 本地单测（hypium）：FFI 20 界面的文字规则（和安卓、iOS 同一组用例）。
import { describe, expect, it } from '@ohos/hypium';
import { compileFractions, focusSourceLabel, focusStepLabel, parseSyncSecs, syncLabel } from '../main/ets/view/ffi20/Ffi20Views';

export default function ffi20TextTest() {
  describe('Ffi20Text', () => {
    it('focus_labels', 0, () => {
      expect(focusSourceLabel('auto')).assertEqual('自动');
      expect(focusSourceLabel('high_surprise')).assertEqual('意外发现');
      expect(focusStepLabel('running')).assertEqual('进行中');
    });

    it('sync_interval', 0, () => {
      expect(parseSyncSecs('0')).assertEqual(0);
      expect(parseSyncSecs(' 3600 ')).assertEqual(3600);
      expect(parseSyncSecs('9')).assertEqual(-1);
      expect(parseSyncSecs('3601')).assertEqual(-1);
      expect(syncLabel(300)).assertEqual('每 5 分钟');
      expect(syncLabel(90)).assertEqual('每 90 秒');
    });

    it('compile_fractions', 0, () => {
      expect(compileFractions([100, 0, 200, 300, 400], 2000).join(',')).assertEqual('0.05,0,0.1,0.15,0.2');
      expect(compileFractions([0, 0, 0, 0, 0], 0).length).assertEqual(0);
    });
  });
}