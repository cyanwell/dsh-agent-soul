import vaultErrorsTest from './VaultErrors.test';
import sessionListRulesTest from './SessionListRules.test';
import timelineTextTest from './TimelineText.test';
import soulthemeAuditTest from './SoulthemeAudit.test';
import ffi20TextTest from './Ffi20Text.test';
import ffi21TextTest from './Ffi21Text.test';

export default function testsuite() {
  vaultErrorsTest();
  sessionListRulesTest();
  timelineTextTest();
  soulthemeAuditTest();
  ffi20TextTest();
  ffi21TextTest();
}
