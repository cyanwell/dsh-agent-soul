import vaultErrorsTest from './VaultErrors.test';
import sessionListRulesTest from './SessionListRules.test';
import timelineTextTest from './TimelineText.test';
import soulthemeAuditTest from './SoulthemeAudit.test';

export default function testsuite() {
  vaultErrorsTest();
  sessionListRulesTest();
  timelineTextTest();
  soulthemeAuditTest();
}
