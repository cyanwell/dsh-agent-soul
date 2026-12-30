// Session-level continuation is explicit, finite and recoverable. There is
// no startup resume, timer-based background service or model-supplied command.
import {digest} from './wanwo-workflow.mjs';
export const LIMITS = Object.freeze({rounds:30, minutes:240, repeated:3, stepLimit:24});
const fixInt=(value,fallback,max)=>{
  if(value===undefined||value===null||value==='')return fallback;
  if(!Number.isSafeInteger(value)||value<1||value>max)throw new RangeError('invalid run limit');
  return value;
};
const finalWord = text => String(text||'').trim().split(/\r?\n/).at(-1)?.trim();
const markers = new Set(['[PERSISTENT_WAIT_USER]','[PERSISTENT_DONE]','[PERSISTENT_CONTINUE]']);
export function visibleAnswer(text) {
  const out=String(text||'').trimEnd();
  const last=finalWord(out);
  return markers.has(last) ? out.slice(0,-last.length).trimEnd() : out;
}
export function makeRun({requestId,topic,sessionId,goalSeq,continuation=false,now,rounds,minutes,refs=[]}){
  const maxRounds = continuation?fixInt(rounds,8,LIMITS.rounds):1;
  const maxMinutes = continuation?fixInt(minutes,30,LIMITS.minutes):30;
  return {requestId,topic,sessionId,goalSeq,tailSeq:goalSeq,refs,persistent:!!continuation,
    status:'running',reason:'started',revision:1,epoch:1,round:0,maxRounds,maxMinutes,
    startedAt:now,updatedAt:now,deadline:now+maxMinutes*60000,
    streak:0,lastSignature:'',reviewDue:false,selfChecked:false,history:[]};
}
export function runDirective(run) {
  if(!run.persistent)return '';
  const stage=run.reviewDue
    ? '现在做一次单独复核。先列出未验证的条件，再依据可重开的产物核查。不得重复已成功的外部动作。'
    : '完成当前目标，在已经授权的范围内推进。不得自行扩大权限或重复已完成的外部动作。';
  return [
    '当前是用户主动开启的持续任务。第 '+run.round+' 轮，上限 '+run.maxRounds+' 轮。',
    stage,
    '需要用户选择或批准，最后一行使用 [PERSISTENT_WAIT_USER]。',
    '还有明确可执行的下一步，最后一行使用 [PERSISTENT_CONTINUE]。',
    '认为已完成，列出实际完成的内容与证据，最后一行使用 [PERSISTENT_DONE]。标记本身不代表通过验收。'
  ].join('\n');
}
export function canRun(run,now=Date.now()) {
  if(now>=run.deadline)return 'time-limit';
  if(run.round>=run.maxRounds)return 'round-limit';
  if(run.streak>=LIMITS.repeated)return 'repeat-limit';
  return null;
}
export function recordState(run,status,reason,now=Date.now()){
  run.revision++;
  run.status=status;
  run.reason=reason;
  run.updatedAt=now;
  run.history.push({epoch:run.epoch,round:run.round,status,reason,at:now});
  if(run.history.length>48)run.history.splice(0,run.history.length-48);
  return run;
}
export function finishStep(run,outcome,{now=Date.now(),toolPending=false,needsApproval=false,failedAction=false}={}) {
  if(run.status!=='running')return run;
  const end=(status,reason)=>recordState(run,status,reason,now);
  if (now>=run.deadline)return end('paused','time-limit');
  if(outcome?.aborted)return end('paused','aborted');
  if(outcome?.draining)return end('paused','draining');
  if(outcome?.busy)return end('paused','session-busy');
  if(!outcome?.ok || outcome.error)return end('paused','turn-error');
  if(toolPending || failedAction)return end('waiting','tool-unverified');
  if(needsApproval || outcome.safetyCap===true || outcome.delegated || outcome.loopGuardTriggered || outcome.huanqiBreak || outcome.canContinue===false)
    return end('waiting','runtime-guard');
  if(!run.persistent)return end('complete','turn-finished');
  const text=String(outcome.text||'');
  const marker=finalWord(text);
  if(marker==='[PERSISTENT_WAIT_USER]')return end('waiting','user-input');
  const signature=digest(visibleAnswer(text).replace(/\s+/g,' ').trim());
  run.streak=signature===run.lastSignature?run.streak+1:1;
  run.lastSignature=signature;
  if(run.streak>=LIMITS.repeated)return end('paused','repeat-limit');
  if(marker==='[PERSISTENT_DONE]' && run.reviewDue){
    run.selfChecked=true;run.reviewDue=false;
    return end('review','review-returned');
  }
  run.reviewDue=marker==='[PERSISTENT_DONE]';
  if(!run.reviewDue && marker!=='[PERSISTENT_CONTINUE]' && !outcome.maxStepsReached)
    return end('review','missing-receipt');
  if(run.round>=run.maxRounds)return end('paused','round-limit');
  return end('running',run.reviewDue?'self-review':'continuation');
}

export function controlState(run,action,revision,now=Date.now()) {
  if(!run||!Number.isSafeInteger(revision)||revision!==run.revision)throw new Error('STALE_RUN');
  if(['complete','stopped'].includes(run.status))throw new Error('TERMINAL_RUN');
  if(action==='stop')return recordState(run,'stopped','user-stop',now);
  if(action==='pause'&&run.status==='running')return recordState(run,'paused','user-pause',now);
  if(action==='accept'&&run.status==='review')return recordState(run,'complete','operator-accepted',now);
  if(action==='resume'&&['paused','waiting','review'].includes(run.status)){
    if(!run.persistent||canRun(run,now))throw new Error('LIMIT_REACHED');
    run.epoch++;
    return recordState(run,'running','operator-resumed',now);
  }
  throw new Error('INVALID_TRANSITION');
}
