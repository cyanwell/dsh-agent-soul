// OneChat is a routing index. All conversation frames stay in SessionStore.
// Only the explicit, local UI can enroll a session. Routing does not expand ACLs.
import {mkdirSync,readFileSync,writeFileSync,existsSync,renameSync,unlinkSync,lstatSync,realpathSync} from 'node:fs';
import path from 'node:path';
import {randomUUID} from 'node:crypto';
import {createContextScope, topicTerms, contextStamp, usableAnchors, isDialogueFrame} from '../memory/echo-context-scheduler.mjs';
import {planWork, inspectHandoff, workflow, digest} from './wanwo-workflow.mjs';
import {LIMITS, makeRun, recordState, controlState, canRun, finishStep, runDirective, visibleAnswer} from './persistent-run.mjs';

const sidRx=/^s_[a-zA-Z0-9_-]{1,96}$/;
const requestRx=/^[a-zA-Z0-9_-]{8,96}$/;
const limitTopics=256, retainedRuns=192;
const cleanTitle=x=>String(x??'').replace(/[\u0000-\u001f\u007f]/g,' ').trim().slice(0,60);
const publicRun=run=>run&&({
  requestId:run.requestId,topic:run.topic,status:run.status,reason:run.reason,persistent:run.persistent,
  round:run.round,maxRounds:run.maxRounds,maxMinutes:run.maxMinutes,deadline:run.deadline,
  updatedAt:run.updatedAt,revision:run.revision,epoch:run.epoch,selfChecked:run.selfChecked,
  linked:run.refs.length,contextTokens:run.contextTokens||0,history:run.history.slice(-8),
  kind:run.plan?.kind,step:run.phase||'E02',trace:run.plan?.steps||[],roles:run.plan?.roles||[],
  methods:run.plan?.methods||[],modules:run.plan?.modules||[],review:run.review||null,
});
function failure(code,status=409){
  throw Object.assign(new Error(code),{code,status});
}
function readRecent(store,id){
  const x=store.tailFrames(id,96);
  if (!x?.frames) failure('SOURCE_UNAVAILABLE');
  return x.frames;
}
const identity=header=>digest(JSON.stringify([header.id,header.t,header.cwd,header.source,header.v,header.persona]));
const stamp=f=>f&&digest(JSON.stringify([f.seq,f.t,f.type,f.text||'',f.revoked,f.readable,f.redacted,f.deleted,
  f.synthetic,f.automated,f.accessDenied,f.private,f.secret,f.actor,f.source,f.callId,f.oneChatRequest]));
function safeFrame(f) {
  return isDialogueFrame(f)&&typeof f.text==='string';
}

export function createOneChat({store,harnessRuntime,workspace,dataDir,readonly=()=>false,
  ready=()=>true,now=()=>Date.now(),invalidate=()=>{},maxParallel=3,contextScope=createContextScope()}){
  const root=path.resolve(workspace);
  const scope=digest(root);
  const dir=path.join(dataDir,'onechat');
  const file=path.join(dir,scope+'.json');
  const live=new Map(),{index}=contextScope;
  let disposed=false;
  let state={schema:'agentsoul.onechat/1',scope,topics:[],runs:[],retired:[],last:null,revision:0};
  if(existsSync(file)){
    if(lstatSync(file).isSymbolicLink()||lstatSync(dir).isSymbolicLink()||lstatSync(file).size>8*1024*1024)
      failure('INVALID_STORE');
    const loaded=JSON.parse(readFileSync(file,'utf8'));
    if(loaded.schema!==state.schema||loaded.scope!==scope||!Array.isArray(loaded.topics)||!Array.isArray(loaded.runs))failure('INVALID_STORE');
    state=loaded;
    if(state.retired==null)state.retired=[];
    if(!Array.isArray(state.retired)||state.retired.length>2048||
      !state.retired.every(key=>typeof key==='string'&&/^[a-f0-9]{64}$/.test(key)))failure('INVALID_STORE');
  }
  // Removing an index entry does not make an uncertain send safe to replay.
  // Keep bounded request fingerprints only, with no text or transcript IDs.
  function retire(records){
    if(records.length)state.retired=state.retired.concat(records.map(r=>digest(r.requestId))).slice(-2048);
  }
  function writeable(){
    if(disposed)failure('SERVER_CLOSING',503);
    if(readonly())failure('SOUL_READONLY',403);
  }
  function save(){
    writeable();
    if(!existsSync(dir))mkdirSync(dir,{recursive:true,mode:0o700});
    if(lstatSync(dir).isSymbolicLink()||realpathSync(dir)!==path.join(realpathSync(dataDir),'onechat'))failure('INVALID_STORE');
    const tmp=file+'.'+randomUUID()+'.tmp';
    const value=JSON.stringify({...state,revision:state.revision+1});
    if(Buffer.byteLength(value)>8*1024*1024)failure('BOARD_LIMIT');
    try {
      writeFileSync(tmp,value,{flag:'wx',mode:0o600,flush:true});
      renameSync(tmp,file);state.revision++;
    } finally {
      if(existsSync(tmp))unlinkSync(tmp);
    }
  }
  function headerFor(sid){
    if(!sidRx.test(sid))return null;
    try {
      const h=store.readHeader(sid)?.header;
      if(!h||h.id!==sid||!['native','onechat'].includes(h.source)||!h.cwd||
         path.resolve(h.cwd)!==root||h.archived||h.deleted||h.revoked||h.accessDenied||h.readable===false)return null;
      if(typeof store.dir==='function'){
        const p=store.dir(sid);
        if(lstatSync(p).isSymbolicLink()||lstatSync(path.join(p,'frames.jsonl')).isSymbolicLink())return null;
      }
      return h;
    }catch{return null;}
  }
  function readable(topic){
    const h=topic&&!topic.archived&&headerFor(topic.sessionId);
    return !!h && topic.identity===identity(h);
  }
  function lookup(id){const topic=state.topics.find(t=>t.id===id);return readable(topic)?topic:null;}
  function requireTopic(id){return lookup(id)||failure('SOURCE_UNAVAILABLE',404);}
  const latestRun=id=>state.runs.findLast(r=>r.topic===id);
  function head(topic){
    return {id:topic.id,sessionId:topic.sessionId,title:topic.title,updatedAt:topic.updatedAt,
      run:publicRun(latestRun(topic.id))||null,active:live.has(topic.id)};
  }
  for(const t of state.topics)if(readable(t))index.update(t);
  // Recovery projection stays in memory until the next explicit write.
  for(const run of state.runs)if(run.status==='running'){
    recordState(run,'paused','restart-review',now());run.phase='E27';
  }


  function route(text,pinned=null){
    const request=String(text||'').trim();
    if(!request||request.length>24000)failure('INVALID_MESSAGE',400);
    if(pinned)requireTopic(pinned);
    for(let attempt=0;attempt<4;attempt++){
      const answer=index.route(request,{last:state.last,pinned});
      const unavailable=answer.options.filter(o=>!lookup(o.id));
      if(answer.topic&&!lookup(answer.topic))unavailable.push({id:answer.topic});
      if(!unavailable.length)return answer;
      for(const row of unavailable)index.drop(row.id);
    }
    return {decision:'choose',options:[],reason:'sources-changed',topic:null};
  }
  function enroll({title,sessionId}={}){
    writeable();
    if(sessionId){
      const already=state.topics.find(t=>t.sessionId===sessionId);
      if(already){
        if(already.archived||!readable(already))failure('SOURCE_UNAVAILABLE');
        return already;
      }
    }
    if(state.topics.length>=limitTopics)failure('TOPIC_CAPACITY');
    const name=cleanTitle(title);
    if(!name)failure('TITLE_REQUIRED',400);
    const h=sessionId?headerFor(sessionId):store.create(root,null,{source:'onechat',title:name,titleLocked:true});
    if(!h||!sidRx.test(h.id))failure('INELIGIBLE_SESSION',403);
    const topic={id:randomUUID(),sessionId:h.id,title:name,updatedAt:now(),identity:identity(h),terms:[],revision:1};
    if(!readable(topic))failure('INELIGIBLE_SESSION',403);
    if(sessionId)topic.terms=topicTerms(usableAnchors(readRecent(store,h.id)).slice(-6).reverse().map(f=>f.text).join('\n'));
    state.topics.push(topic);
    try{save()}catch(e){state.topics.pop();throw e;}
    index.update(topic);invalidate();return topic;
  }
  function sourceWindow(topic,trackRevision=false){
    const window=store.readEvidenceWindow(topic.sessionId,{trackRevision});
    if(!window||!readable(topic))failure('REFERENCE_CHANGED');
    return window;
  }
  function quotes({topic,text=''}){
    if(typeof text!=='string'||text.length>768)failure('INVALID_MESSAGE',400);
    const src=requireTopic(topic);
    return contextScope.findQuotes(src,sourceWindow(src),text);
  }
  function goalFor(run,recent){
    const local=recent.find(f=>f.seq===run.goalSeq);
    const source=run.goalPointer
      ? store.readFrameAt(run.sessionId,run.goalPointer)
      : local;
    if(!source||source.seq!==run.goalSeq||source.oneChatRequest!==run.requestId||
      stamp(source)!==run.goalStamp||(local&&stamp(local)!==run.goalStamp))return null;
    // A valid byte pointer alone does not show whether an intervening turn
    // withdrew the goal. Include the entire intervening suffix or pause.
    const history=local?recent:store.readEvidenceWindow(run.sessionId)?.frames;
    const active=history&&usableAnchors(history).find(f=>f.seq===run.goalSeq);
    return active&&stamp(active)===run.goalStamp?active:null;
  }
  function snapshot(id=null,{timeline=false}={}){
    // The main view combines recent replies only for display. No combined
    // transcript is persisted or exposed to another topic's model context.
    const topics=state.topics.filter(readable).sort((a,b)=>b.updatedAt-a.updatedAt).map(head);
    const active=id?requireTopic(id):null;
    let messages=[],anchors=[];
    if(active){
      const frames=readRecent(store,active.sessionId);
      const usable=usableAnchors(frames);
      const allow=new Set(usable.map(f=>f.seq));
      messages=frames.filter(safeFrame).slice(-56).map(f=>({
        role:f.type,seq:f.seq,at:f.t,retired:f.type==='user'&&!allow.has(f.seq),
        text:visibleAnswer(f.text||f.content||'').slice(0,12000)
      })).filter(r=>r.text);
      anchors=usable.slice(-8).map(f=>({
        topic:active.id,seq:f.seq,stamp:contextStamp(active,f),preview:f.text.slice(0,180),parents:f.contextEvidence?.parents||[]
      }));
    }
    if(timeline&&!active){
      for(const t of topics.slice(0,6)){
        const frames=store.tailFrames(t.sessionId,24)?.frames??[];
        const allow=new Set(usableAnchors(frames).map(f=>f.seq));
        for(const f of frames.filter(safeFrame).slice(-8)){
          const text=visibleAnswer(f.text).slice(0,4000);
          if(text)messages.push({topic:t.id,role:f.type,seq:f.seq,at:f.t,text,
            retired:f.type==='user'&&!allow.has(f.seq)});
        }
      }
      messages=messages.sort((a,b)=>a.at-b.at||a.seq-b.seq).slice(-32);
    }
    return {schema:state.schema,revision:state.revision,topics,selected:id,last:topics.some(t=>t.id===state.last)?state.last:null,
      messages,anchors,readonly:!!readonly(),modelReady:!!ready()&&typeof harnessRuntime?.runTurn==='function',
      active:live.size,maxParallel,limits:LIMITS,
      workflow:{nodes:workflow.nodes.length,gates:Object.keys(workflow.rules).length,methods:workflow.methods.length,
        modules:workflow.modules.length,permissions:false}};
  }
  function context(topic,links,receipt=null){
    // Only a single in-flight turn can reuse its own selected proof. Validate
    // scope, current bytes, and the next activation/expiry on every request.
    // Other conversations, user drafts and unselected windows are never cached.
    const track=!!(receipt&&links?.length&&typeof store.evidenceRevision==='function');
    const at=Date.now(),key=track?JSON.stringify([topic.id,links]):null;
    if(track&&receipt.key===key&&at>=receipt.at&&at<receipt.until&&
      receipt.stamps.every(row=>{
        const t=lookup(row.id);
        return t&&t.identity===row.identity&&t.sessionId===row.sid&&t.title===row.title&&
          store.evidenceRevision(row.sid,row.revision)===row.revision;
      })){
      const end=Date.now();
      if(end>=at&&end<receipt.until)return receipt.plan;
    }
    const stamps=[];
    let until=Infinity,valid=track;
    const readFrames=t=>{
      const window=sourceWindow(t,track);
      if(track){
        if(!window.revision)valid=false;
        stamps.push({id:t.id,sid:t.sessionId,identity:t.identity,title:t.title,revision:window.revision});
        for(const f of window.frames){
          const m=f.contextEvidence;
          if(!m)continue;
          if(Number.isFinite(m.from)&&m.from>at)until=Math.min(until,m.from);
          if(Number.isFinite(m.until)&&m.until>at)until=Math.min(until,m.until);
        }
      }
      return window.frames;
    };
    const plan=contextScope.schedule(links,{topicId:topic.id,lookup,readFrames});
    if(!plan.ok)failure(plan.reason==='parent-not-selected'?'PARENT_REQUIRED':'REFERENCE_CHANGED');
    if(valid&&stamps.length){
      const end=Date.now();
      if(end<at||end>=until)failure('REFERENCE_CHANGED');
      Object.assign(receipt,{key,at,until,stamps,plan});
    }else if(receipt)receipt.key=null;
    return plan;
  }
  function recommend({text,topic}){
    if(typeof text!=='string'||!text.trim()||text.length>24000)failure('INVALID_MESSAGE',400);
    if(topic)requireTopic(topic);
    return contextScope.propose(text,{index,topicId:topic,lookup,readFrames:t=>readRecent(store,t.sessionId),
      readWindow:t=>sourceWindow(t)});
  }
  function previewContext({topic,refs}){
    const plan=context(topic?requireTopic(topic):{id:''},refs);
    return {ok:true,count:plan.selected.length,tokens:plan.tokens,budget:900};
  }
  // Plain turns still support external executors. They do not receive the
  // Core runtime tail or its per-step revocation checks.
  const lacksContextChecks=topic=>!!(topic&&harnessRuntime?.getSessionModelConfig?.(topic.sessionId)?.externalBackend);
  function idle(topic){
    if(!ready()||typeof harnessRuntime?.runTurn!=='function')failure('MODEL_NOT_READY',503);
    if(harnessRuntime.getDrainReadiness?.()?.draining)failure('DRAINING',409);
    if(live.size>=maxParallel)failure('CAPACITY',429);
    if(topic&&(live.has(topic.id)||harnessRuntime.activeTurns?.has(topic.sessionId)))failure('TOPIC_BUSY');
  }
  function updateIndex(t,rows){
    t.terms=topicTerms(usableAnchors(rows).slice(-6).reverse().map(r=>r.text).join('\n'));
    index.update(t);
  }
  function send(body){
    writeable();
    const requestId=String(body.requestId||'');
    const text=String(body.text||'').trim();
    if(!text||text.length>24000||!requestRx.test(requestId))failure('INVALID_MESSAGE',400);
    const signature=digest(JSON.stringify([body.topic||'',text,body.newTopic===true,body.persistent===true,body.refs??[],body.maxRounds,body.maxMinutes,body.title]));
    const existing=state.runs.find(r=>r.requestId===requestId);
    if(existing){
      if(existing.signature!==signature)failure('REQUEST_ID_REUSED');
      requireTopic(existing.topic);
      return {run:publicRun(existing),reused:true};
    }
    if(state.retired.includes(digest(requestId)))failure('REQUEST_RETIRED');
    const decision=body.newTopic===true?{decision:'new'}:route(text,body.topic||null);
    if(decision.decision==='choose')return {needsChoice:true,route:decision};
    if(!['new','resume'].includes(decision.decision))failure('STALE_TARGET');
    let topic=decision.topic?requireTopic(decision.topic):null;
    idle(topic);
    if(topic&&latestRun(topic.id)?.persistent && !['complete','stopped'].includes(latestRun(topic.id)?.status))
      failure('TASK_NEEDS_DECISION');
    const refs=body.refs??[];
    const validated=context(topic||{id:''},refs);
    if((body.persistent===true||refs.length)&&lacksContextChecks(topic))failure('UNSUPPORTED_CONTEXT_BACKEND');
    const run=makeRun({requestId,topic:topic?.id,sessionId:topic?.sessionId,goalSeq:null,
      continuation:body.persistent===true,rounds:body.maxRounds,minutes:body.maxMinutes,now:now(),
      refs:refs.map(({topic,seq,stamp})=>({topic,seq,stamp}))});
    let disposable=-1,removed=null;
    if(state.runs.length>=retainedRuns){
      disposable=state.runs.findIndex(r=>r.status==='complete'||r.status==='stopped'||(!r.persistent&&r.status!=='running'));
      if(disposable<0)failure('RUN_CAPACITY');
    }
    if(!topic)topic=enroll({title:body.title||text.slice(0,38)});
    const previousRetired=state.retired;
    if(disposable>=0){removed=state.runs.splice(disposable,1)[0];retire([removed]);}
    Object.assign(run,{topic:topic.id,sessionId:topic.sessionId,signature,
      contextTokens:validated.tokens,phase:'E02',plan:planWork(text,{design:/UI|界面|设计/i.test(text),sourceCount:refs.length})});
    // Reserve the request before touching the transcript. A crashed process
    // recovers a paused handoff. It must not submit an extra copy of the turn.
    state.runs.push(run);
    try{save()}catch(e){
      state.runs.pop();state.retired=previousRetired;
      if(removed)state.runs.splice(disposable,0,removed);
      throw e;
    }
    try{
      const offset=store.readHeader(topic.sessionId)?.bytes;
      const frame=store.append(topic.sessionId,'user',{text,inputOrigin:'chat',oneChatRequest:requestId},'operator');
      run.goalSeq=run.tailSeq=frame.seq;run.goalStamp=stamp(frame);
      run.tailStamp=stamp(frame);
      if (typeof store.readFrameAt==='function'&&Number.isSafeInteger(offset))
        run.goalPointer={seq:frame.seq,offset,bytes:Buffer.byteLength(JSON.stringify(frame))+1};
      topic.updatedAt=now();topic.revision++;state.last=topic.id;
      updateIndex(topic,readRecent(store,topic.sessionId));
      save();
    }catch(e){
      recordState(run,'paused','input-unconfirmed',now());save();throw e;
    }
    launch(run);
    return {run:publicRun(run),route:decision};
  }
  function launch(run){
    const ctrl=new AbortController();
    const job={ctrl,epoch:run.epoch};
    live.set(run.topic,job);
    const owns=()=>live.get(run.topic)===job && run.epoch===job.epoch && run.status==='running';
    const pause=(why)=>{
      if(!owns())return;
      run.phase='E13';
      recordState(run,'paused',why,now());
      if(!readonly()&&!disposed)save();
    };
    async function execute(){
      while(owns()){
        if(readonly()||disposed||harnessRuntime.getDrainReadiness?.()?.draining)return pause('draining');
        if(!ready())return pause('model-unavailable');
        const limit=canRun(run,now());
        if(limit)return pause(limit);
        const topic=lookup(run.topic);
        if(!topic || topic.sessionId!==run.sessionId)return pause('source-changed');
        const guarded=run.persistent||run.refs.length>0;
        if(guarded&&lacksContextChecks(topic))return pause('backend-unsupported');
        if(harnessRuntime.activeTurns?.has(run.sessionId))return pause('session-busy');
        const before=readRecent(store,run.sessionId);
        const goal=goalFor(run,before);
        if(!goal||stamp(goal)!==run.goalStamp)return pause('goal-changed');
        if(!before.length||stamp(before.at(-1))!==run.tailStamp)return pause('history-changed');
        const receipt={};
        const references=context(topic,run.refs,receipt);
        run.contextTokens=references.tokens;
        run.round++;
        run.phase=run.reviewDue?'E06':run.plan.kind==='research'?'R07':'E04';
        const tools=new Set();
        let failedAction=false,needsApproval=false;
        const onEvent=e=>{
          if(!owns())return;
          const kind=e?.kind||e?.type;
          const id=e?.callId||e?.id||e?.toolCallId;
          if(['tool','tool_call','tool_start'].includes(kind)) {
            tools.add(id||'unbound');
            if(['ask_user','request_approval','confirm_action'].includes(e?.name))needsApproval=true;
          }
          if(['tool_result','tool_end'].includes(kind)){
            if(!id||!tools.delete(id)||e.ok!==true||e.error)failedAction=true;
          }
          if(['approval','approval_required','ask_user','permission_required'].includes(kind))needsApproval=true;
        };
        if(run.round>1&&!run.operatorFrame){
          // Continue under the existing session policy without pretending a
          // synthetic continuation was a new user decision.
          const row=store.append(run.sessionId,'user',{
            text:run.reviewDue?'按原目标复核上轮产物，汇报证据和缺口。':'沿已确认的目标推进下一步，不重复已完成的动作。',
            synthetic:true,automated:true,continueTurn:true,source:{kind:'automation'},
            oneChatRequest:run.requestId,inputOrigin:'onechat-continuation'
          },'internal');
          run.tailSeq=row.seq;run.tailStamp=stamp(row);
        }
        run.operatorFrame=false;
        run.revision++;run.updatedAt=now();save();
        const timer=setTimeout(()=>ctrl.abort('time-limit'),Math.max(1,run.deadline-now()));
        timer.unref?.();
        // A single turn can contain several tool calls, retries, and transport
        // fallbacks. A change is sticky for this turn, even if a later edit
        // happens to restore the old text. Do not store this closure on disk.
        let outcome,invalidated='',settled=false;
        const reject=why=>{invalidated=why;return false;};
        const isContextCurrent=()=>{
          if(settled||invalidated||ctrl.signal.aborted||!owns())return false;
          try {
            if(now()>=run.deadline)return reject('time-limit');
            if(disposed||readonly()||harnessRuntime.getDrainReadiness?.()?.draining)return reject('draining');
            if(!readable(topic))return reject('source-changed');
            const recent=readRecent(store,run.sessionId);
            if(!goalFor(run,recent))return reject('goal-changed');
            if(recent.some(f=>f.seq>run.tailSeq&&f.type==='user'&&!f.synthetic&&!f.automated))
              return reject('operator-intervened');
            if(run.refs.length&&context(topic,run.refs,receipt).text!==references.text)return reject('reference-changed');
            return now()<run.deadline||reject('time-limit');
          }catch(e){
            return reject(e?.code==='SOURCE_UNAVAILABLE'?'source-changed':'reference-changed');
          }
        };
        try{
          outcome=await harnessRuntime.runTurn(run.sessionId,null,{
            origin:'onechat',managedBy:'onechat',signal:ctrl.signal,queueWhenBusy:false,
            ...(guarded?{llmCall:{isContextCurrent}}:{}),
            runtimeContext:[references.text,
              before.some(f=>f.seq===goal.seq)?'':'原始任务目标（只读回引） '+JSON.stringify(goal.text),
              runDirective(run)].filter(Boolean).join('\n\n'),
            ...(run.persistent?{maxSteps:LIMITS.stepLimit}:{}),onEvent,
          });
        }catch(e){
          if(invalidated)return pause(invalidated);
          throw e;
        }finally{ settled=true;clearTimeout(timer); }
        if(!owns())return;
        if(invalidated)return pause(invalidated);
        if(outcome?.code==='UNSUPPORTED_CONTEXT_BACKEND')return pause('backend-unsupported');
        if(readonly()||disposed)return pause('draining');
        if(!readable(topic))return pause('source-changed');
        const after=readRecent(store,run.sessionId);
        if(!goalFor(run,after))return pause('goal-changed');
        context(topic,run.refs,receipt);
        const last=after.at(-1);
        if(!last)return pause('history-changed');
        const intervening=after[0]?.seq<=run.tailSeq+1?after:store.readEvidenceWindow(run.sessionId)?.frames;
        if(!intervening?.length||intervening[0].seq>run.tailSeq+1)return pause('history-changed');
        if(intervening.some(f=>f.seq>run.tailSeq&&f.type==='user'&&!f.synthetic&&!f.automated))
          return pause('operator-intervened');
        run.tailSeq=last.seq;run.tailStamp=stamp(last);
        const receipts=after.filter(f=>f.seq>before.at(-1).seq);
        const reply=receipts.findLast(f=>f.type==='assistant'&&safeFrame(f)&&String(f.text||'').trim());
        if(outcome?.ok&&(!reply||!visibleAnswer(reply.text).trim())&&!outcome.maxStepsReached&&!outcome.delegated)
          return pause('missing-output');
        finishStep(run,outcome,{now:now(),toolPending:tools.size>0,needsApproval,failedAction});
        run.phase=run.status==='running'?(run.reviewDue?'E06':'E04'):
          run.status==='complete'?'E08':run.status==='review'?'E07':run.status==='waiting'?'E20':'E13';
        run.receipt={sessionId:topic.sessionId,epoch:run.epoch,requestId:run.requestId,
          revision:run.revision,seq:last.seq};
        topic.updatedAt=now();
        updateIndex(topic,after);save();invalidate();
        if(run.status!=='running')return;
        // Yield to pause/stop/drain and permission events between turns.
        await new Promise(resolve=>setImmediate(resolve));
      }
    }
    job.promise=Promise.resolve().then(execute).catch(e=>{
      try{pause(e?.code==='REFERENCE_CHANGED'?'reference-changed':'turn-error');}catch{ctrl.abort('storage-failed');}
    }).finally(()=>{if(live.get(run.topic)===job)live.delete(run.topic);});
  }
  function control({topic:id,requestId,revision,command,text}){
    const reply=typeof text==='string'?text.trim():'';
    if(reply.length>24000||reply&&command!=='resume')failure('INVALID_MESSAGE',400);
    writeable();
    const run=latestRun(id);
    if(!run||run.requestId!==requestId||run.revision!==revision)failure('STALE_RUN');
    if(command==='resume'&&run.status==='waiting'&&run.reason==='user-input'&&!reply)failure('ANSWER_REQUIRED',400);
    const task=live.get(id);
    if(command!=='stop'&&command!=='pause') {
      const t=requireTopic(id);
      if(task)failure('TOPIC_BUSY');
      if(command==='resume'){
        idle(t);
        if((run.persistent||run.refs.length)&&lacksContextChecks(t))failure('UNSUPPORTED_CONTEXT_BACKEND');
      }
      const tail=readRecent(store,t.sessionId);
      const goal=goalFor(run,tail);
      if(!goal||stamp(goal)!==run.goalStamp||stamp(tail.at(-1))!==run.tailStamp)failure('HISTORY_CHANGED');
      context(t,run.refs);
      const handoff=inspectHandoff(run,{lastSeq:tail.at(-1).seq,receipt:run.receipt,authorized:true});
      if(command==='accept'&&handoff.state!=='RECEIPT_VERIFIED')failure('REVIEW_REQUIRED');
      if(command==='resume'&&run.reason==='restart-review'&&handoff.state==='LOCAL_EFFECT_FOUND')failure('REVIEW_REQUIRED');
    }
    try{controlState(run,command,revision,now());}catch(e){failure(e.message);}
    run.phase=command==='accept'?'E08':command==='resume'?'E27':'E11';
    if(command==='stop'||command==='pause')task?.ctrl.abort('operator-'+command);
    if(command==='resume'&&reply){
      try{
        const frame=store.append(run.sessionId,'user',{text:reply,inputOrigin:'chat',oneChatRequest:requestId},'operator');
        run.tailSeq=frame.seq;run.tailStamp=stamp(frame);run.operatorFrame=true;run.reviewDue=false;run.selfChecked=false;
        const topic=requireTopic(id);
        topic.updatedAt=now();topic.revision++;
        updateIndex(topic,readRecent(store,run.sessionId));
      }catch(e){recordState(run,'paused','input-unconfirmed',now());save();throw e;}
    }
    try{save();}catch(e){if(command==='resume')recordState(run,'paused','storage-failed',now());throw e;}
    if(command==='resume')launch(run);
    return {run:publicRun(run)};
  }
  function archive(id){
    writeable();
    const t=state.topics.find(topic=>topic.id===id);
    if(!t)failure('SOURCE_UNAVAILABLE',404);
    if(live.has(id)||harnessRuntime?.activeTurns?.has(t.sessionId))failure('TOPIC_BUSY');
    if(latestRun(id)?.persistent&&!['complete','stopped'].includes(latestRun(id).status))failure('TASK_NEEDS_DECISION');
    const previous=state;
    state={...state,topics:state.topics.filter(x=>x.id!==id),runs:state.runs.filter(r=>r.topic!==id),
      last:state.last===id?null:state.last};
    retire(previous.runs.filter(r=>r.topic===id));
    try{save();}catch(e){state=previous;throw e;}
    index.drop(id);
    return {removed:true,sessionDeleted:false};
  }
  function summary(){
    const usable=state.topics.filter(readable);
    const ok=new Set(usable.map(t=>t.id));
    const accessible=state.runs.filter(r=>ok.has(r.topic));
    const recent=accessible.slice(-48);
    return {topics:ok.size,active:live.size,waiting:accessible.filter(r=>r.status==='waiting').length,
      paused:accessible.filter(r=>r.status==='paused').length,pendingReview:accessible.filter(r=>r.status==='review').length,
      admitted:recent.reduce((n,r)=>n+r.refs.length,0),reviewed:recent.filter(r=>r.reason==='operator-accepted').length,
      rejected:recent.filter(r=>['source-changed','goal-changed','history-changed','reference-changed'].includes(r.reason)).length,
      contextTokens:recent.reduce((n,r)=>n+(r.contextTokens||0),0),window:recent.length,
      telemetryOnly:true,grantsPermission:false};
  }
  async function wait(id){await live.get(id)?.promise;}
  function close(){
    if(disposed)return;
    for(const [id,job] of live){
      const run=latestRun(id);
      if(run?.status==='running')recordState(run,'paused','core-closed',now());
      job.ctrl.abort('core-closed');
    }
    if(live.size&&!readonly())save();
    disposed=true;
  }
  function tick(){return {revision:state.revision,active:live.size};}
  return {snapshot,send,route,control,archive,summary,wait,close,previewContext,tick,recommend,quotes,
    enroll:body=>head(enroll(body)),isRunning:sessionId=>[...live.keys()].some(id=>state.topics.find(t=>t.id===id)?.sessionId===sessionId)};
}
