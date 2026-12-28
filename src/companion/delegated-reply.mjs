import {randomUUID} from 'node:crypto';
import {FRAME,sanitizeAttachmentRef} from '../session/frame.mjs';
import {mapDelegateEmotionToAction,normalizeDelegateEmotion} from './profile.mjs';
import {parseCompanionReply} from './reply-parser.mjs';

// A foreground delegation is a single handoff, never a regular tool loop.
// Do not use a model-invented task body, logs or a previous turn's files.
export async function finishDelegatedReply({store,sid,turnId,turnOpts,emit,call,signal,usage}) {
  const cancelled=()=>({aborted:true,reason:'cancelled',steps:1,maxSteps:1,text:''});
  if(signal?.aborted)return cancelled();
  const frames=typeof store.tailFrames==='function'?store.tailFrames(sid,32)?.frames:store.load(sid)?.frames;
  const conversations=(frames||[]).filter(f=>(f.type===FRAME.USER||f.type===FRAME.ASSISTANT)&&!f.deleted&&!f.revoked&&!f.redacted&&f.readable!==false);
  const pos=conversations.findLastIndex(x=>x.type===FRAME.USER);
  const current=conversations[pos];
  if(!current) return {steps:1,maxSteps:1,text:'',error:'找不到本次委派的用户原话'};
  const rawUserInput=String(current.text??current.payload?.text??'');
  const recentTurns=conversations.slice(Math.max(0,pos-6),pos)
    .map(x=>({role:x.type,text:String(x.text??'').slice(0,4000)})).filter(x=>x.text);
  const files=turnOpts?.attachments?.length?turnOpts.attachments:current.attachments;
  const attachments=(Array.isArray(files)?files:[]).map(x=>sanitizeAttachmentRef(x)).filter(Boolean);
  const args=call?.args&&typeof call.args==='object'?call.args:{};
  const argsTruncated=typeof args.__raw==='string' && args.__raw.length>0;
  const emotion=normalizeDelegateEmotion(argsTruncated?'think':args.emotion);
  const {action,shy}=mapDelegateEmotionToAction(emotion);
  const companionAction={action,emotion,shy,source:'delegate_tool'};
  const cleaned=!argsTruncated&&typeof args.reply_to_user==='string'?parseCompanionReply(args.reply_to_user).cleanText:'';
  let reply=cleaned||'我记下这件事了。';
  let receipt=null;
  if(typeof turnOpts.onDelegateToBackend==='function'){
    try{
      receipt=await turnOpts.onDelegateToBackend({foregroundSid:sid,rawUserInput,recentTurns,attachments,emotion,replyToUser:reply});
    }catch{
      receipt={accepted:false,queueStatus:'error'};
    }
  }
  const accepted=receipt?.accepted===true;
  if(receipt && receipt.accepted===false)reply='后台未接收这次任务，请稍后再试。';
  const taskId=typeof receipt?.taskId==='string'&&receipt.taskId?receipt.taskId:'dt_'+randomUUID();
  const workerSid=typeof receipt?.workerSid==='string'?receipt.workerSid:null;
  const queueStatus=typeof receipt?.queueStatus==='string'?receipt.queueStatus:(accepted?'queued':'unassigned');
  const queueState=receipt?.queueState??null;
  const event={taskId,workerSid,queueStatus,queueState,accepted,emotion,action,replyToUser:reply};
  // A cancellation arriving during enqueue cannot erase an accepted action.
  // Record only its receipt; no stale assistant reply goes to the caller.
  if(signal?.aborted && !accepted)return cancelled();
  if(!signal?.aborted)store.append(sid,FRAME.ASSISTANT,{turnId,text:reply,delegatedTaskId:taskId,companionAction});
  store.append(sid,FRAME.EVENT,{
    turnId,eventType:'delegated_task_opened',delegatedTaskId:taskId,workerSid,
    queueStatus,accepted,emotion,argsTruncated,...(argsTruncated?{warning:'delegate_args_truncated'}:{}),
  });
  if(signal?.aborted)return cancelled();
  emit({kind:'companion_action',sessionId:sid,turnId,...companionAction});
  emit({kind:'text',sessionId:sid,turnId,text:reply});
  emit({kind:'delegated_task_opened',sessionId:sid,turnId,...event});
  return {text:reply,steps:1,maxSteps:1,delegated:{...event,receipt},usage};
}
