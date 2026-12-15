import vaultErrorsTest from './VaultErrors.test';
import sessionListRulesTest from './SessionListRules.test';
import timelineTextTest from './TimelineText.test';

export default function testsuite() {
  vaultErrorsTest();
  sessionListRulesTest();
  timelineTextTest();
}
