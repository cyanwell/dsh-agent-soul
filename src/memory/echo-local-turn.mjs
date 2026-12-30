import {OWNER_VIEWER} from '../security/audience-policy.mjs';
import {isContinuationQuery} from './echo-continuation.mjs';

// Internal marker carried across object spread. HTTP JSON, tool arguments,
// queue persistence and a subsequent unrelated turn cannot grant this option.
export const LOCAL_ECHO_TURN = Symbol('verified local recall request');

export function localRecallRequest(sessionId,text) {
  if (!sessionId || typeof text!=='string' || !text.trim() || !isContinuationQuery(text)) return {};
  return { [LOCAL_ECHO_TURN]: Object.freeze({sessionId,text:text.trim()}) };
}

export function continuationViewer(turn, security, sessionId, userText) {
  const claim=turn?.[LOCAL_ECHO_TURN];
  if (!claim || !sessionId || claim.sessionId!==sessionId || typeof userText!=='string' ||
      claim.text!==userText.trim() || !isContinuationQuery(userText)) return {};
  if (!security || security.sessionId!==sessionId || security.channel!=='primary' ||
      security.identityDomain!=='owner_private' || security.sourceTrust!=='owner' ||
      security.readonly || security.isExternal || security.parentSessionId ||
      turn.aclScope!=null || turn.managedBy || turn.parentSessionId || turn.companionOptions ||
      turn.readonly || turn.preset?.readonly || turn.isExternal || turn.sourceTrust==='untrusted' ||
      turn.origin==='onechat' || turn.runContext?.origin==='onechat') return {};
  return {viewer: OWNER_VIEWER};
}
