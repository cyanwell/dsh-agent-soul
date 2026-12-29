import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import fs from 'node:fs';
import os from 'node:os';
import {SessionStore} from '../src/session/store.mjs';
import {frameTokens,estimateTokens} from '../src/agent/context-budget.mjs';
import {prepareOriginLedger,verifyOrigins} from '../src/memory/huanqi/origin-ledger.mjs';
import {applyHuanqiCompactionFidelityGate as fidelity,compactNativeSession,compactNativeSessionAsync,frameToolText,selectActiveWindowFrames,prepareHarnessContext,assembleSixSlotMessages} from '../src/agent/context-manager.mjs';
import {quoteDialogueBlock,quoteOmittedUsers,verifyQuotes} from '../src/memory/huanqi/dialogue-repair.mjs';
import {compactFailureCounters} from '../src/agent/loop.mjs';
import {isMachineUser,archiveCompletedTools,scalarLookup} from '../src/memory/huanqi/history-archive.mjs';
import {executeInternalAurabotTurn,groupSpeakerFields} from '../src/aurabot/adapter/native-runtime.mjs';
import {ToolRegistry} from '../src/tools/registry.mjs';

const sid='s_test464';
function room(t){
 const dir=fs.mkdtempSync(path.join(os.tmpdir(),'ags464-turn-'));
 t.after(()=>{fs.rmSync(dir,{force:true,recursive:true,maxRetries:4})});
 const store=new SessionStore(dir);store.create(dir,'unit',{id:sid});return {store,dir};
}
function feed(s,count=16) {
 for(let i=0;i<count;i++){
   s.append(sid,'user',{text:'请检查归档的清单。'});
   s.append(sid,'tool_call',{callId:'r'+i,name:'read_file',args:{path:'items.md'}});
   s.append(sid,'tool_result',{callId:'r'+i,name:'read_file',ok:true,content:'归档清单仅供参考。'.repeat(120)});
   s.append(sid,'assistant',{text:'完成了对清单的复核。'});
 }
}
const auto=store=>({store,sessionId:sid,reason:'watermark',keepTailFrames:6,budgetTokens:48000,checkpointOpts:{modelFill:false,auditWorker:true}});
test('A correction preserves the unrelated directive through a second fold and a withdrawal',()=>{
  const a={seq:1,type:'user',text:'端口为 8210，禁止自动付款。'};
  const b={seq:2,type:'user',text:'更正 #seq=1 端口为 8123。'};
  const first=fidelity({sessionId:sid,frames:[a,b],summaryText:'端口为 8123。'});
  assert.equal(first.fidelity.pass,true,first.fidelity.reasons.join());
  assert.match(first.summaryText,/禁止自动付款/);
  assert.doesNotMatch(first.summaryText,/8210/);
  assert.deepEqual(first.fidelity.origins.retired,[1]);
  const checkpoint=(r,seq)=>({seq,type:'summary',kind:'native-checkpoint',text:r.summaryText,compactionFidelity:r.fidelity});
  const c={seq:4,type:'user',text:'撤回 #seq=2。'};
  const second=fidelity({sessionId:sid,frames:[checkpoint(first,3),c],opts:{originFrames:[a,b]},summaryText:c.text});
  assert.equal(second.fidelity.pass,true,second.fidelity.reasons.join());
  assert.match(second.summaryText,/禁止自动付款/);
  assert.doesNotMatch(second.summaryText,/8210|8123/);
  const follow=summaryText=>fidelity({sessionId:sid,frames:[checkpoint(second,5)],opts:{originFrames:[a,b,c]},summaryText});
  assert.equal(follow(c.text).fidelity.pass,true);
  for(const n of [8210,8123])assert.equal(follow(c.text+'端口为 '+n+'。').fidelity.pass,false);
  const denied=fidelity({sessionId:sid,frames:[checkpoint(first,3),c],opts:{originFrames:[{...a,revoked:true},b]},summaryText:c.text});
  assert.equal(denied.fidelity.pass,false);
});

test('An uncertain or dependent correction, whole compound withdrawal or truncated proof keeps the original window',()=>{
  const change={seq:2,type:'user',text:'更正 #seq=1 端口为 8123。'};
  const fact={seq:1,type:'user',text:'端口为 8210。'};
  for(const frames of [
    [fact,{...change,text:change.text.replace('。',' 可能不正确。')}],
    [{...fact,text:'端口为 8210，只有我确认后才能改地址。'},change],
    [{...fact,text:'端口为 8210，禁止自动付款。'},{...change,text:'撤回 #seq=1。'}],
    [fact,{...change,truncated:true}],
  ]){
    const r=fidelity({sessionId:sid,frames,summaryText:'端口为 8123。'});
    assert.equal(r.fidelity.pass,false);
    assert.equal(r.summaryText,'');
  }
});

test('A group speaker is not a nickname, a room or the primary recipient of a mixed turn',()=>{
  const write=(seq,bodyText,userId='speakerA',chatKey='group:west',nickname='阿岚 🌙',single=true)=>{
    const head='【群聊 暮海】刚才新说的（1 条）\n[1] '+nickname+'('+userId+')：';
    const prefix='['+nickname+'] ';
    const body={isGroup:true,userMessage:head+bodyText,userId,authoredStartUtf16:single?head.length:null};
    const fields=groupSpeakerFields(body,chatKey,prefix.length);
    return {type:'user',seq,text:prefix+body.userMessage,source:{kind:'aurabot-rust',managedBy:'agentsoul',chatKey,...fields}};
  };
  const initial=write(1,'端口为 8210。');
  const command='更正 #seq=1 端口为 8123。';
  const ok=write(2,command,'speakerA','group:west','改过昵称');
  assert.match(initial.source.speakerKey,/^[a-f0-9]{64}$/);
  assert.equal(initial.source.speakerKey,ok.source.speakerKey);
  assert.equal(JSON.stringify(initial.source).includes('speakerA'),false);
  const run=b=>prepareOriginLedger({sid,entries:[initial,b],frames:[initial,b],available:[initial,b],clean:s=>s});
  const accepted=run(ok);
  assert.equal(accepted.ok,true,accepted.reason);
  assert.deepEqual(accepted.origins.retired,[1]);
  for(const b of [
    write(2,command,'speakerB'),
    write(2,command,'speakerA','group:east'),
    write(2,command,'speakerA','group:west','阿岚 🌙',false),
    write(2,command,'unknown'),
  ]){
    assert.equal(run(b).reason,'change_actor_mismatch');
    const response=fidelity({frames:[initial,b],sessionId:sid,summaryText:'端口为 8123。'});
    assert.equal(response.fidelity.pass,false);
  }
  const swap={...ok,source:{...ok.source,speakerKey:'0'.repeat(64)}};
  assert.equal(verifyOrigins(accepted.origins,[initial,swap],sid,x=>x).ok,false);
  const shift={...ok,source:{...ok.source,speakerPrefixChars:ok.source.speakerPrefixChars+1}};
  assert.equal(verifyOrigins(accepted.origins,[initial,shift],sid,x=>x).ok,false);
  const valid=fidelity({frames:[initial,ok],sessionId:sid,summaryText:ok.text});
  assert.equal(valid.fidelity.pass,true,JSON.stringify(valid.fidelity.reasons));
  assert.doesNotMatch(valid.summaryText,/8210/);
});

test('Nested identity and visibility are checked again when reopening a previous checkpoint',()=>{
  const a={seq:1,type:'user',text:'端口为 6120。',source:{kind:'aurabot-rust',userId:'one',chatKey:'group:a'}};
  const first=fidelity({sessionId:sid,frames:[a],summaryText:a.text});
  assert.ok(first.fidelity.pass);
  const checkpoint={seq:2,type:'summary',kind:'native-checkpoint',text:first.summaryText,compactionFidelity:first.fidelity};
  for (const ch of [{userId:'two'},{chatKey:'group:b'},{isOwner:true}]){
    const originFrames=[{...a,source:{...a.source,...ch}}];
    const r=fidelity({sessionId:sid,frames:[checkpoint],opts:{originFrames},summaryText:a.text});
    assert.equal(r.fidelity.pass,false);
    assert.ok(r.fidelity.reasons.includes('origin_changed'));
  }
});

test('A supporting quote cannot outvote cancellation, a simultaneous opposite or a question',()=>{
  const a={seq:1,type:'user',text:'端口为 8210，禁止自动付款。'};
  const b={seq:2,type:'user',text:'更正 #seq=1 端口为 8123。'};
  const run=s=>fidelity({sessionId:sid,frames:[a,b],summaryText:'端口为 8123。'+s});
  for (const text of ['不禁止自动付款。','禁止自动付款的规定已经作废。','撤销“禁止自动付款”。',
    '允许自动付款。禁止自动付款。','禁止自动付款。允许自动付款。','自动付款已开启。','禁止自动付款？']){
    const result=run(text);
    assert.equal(result.fidelity.pass,false,text);
    assert.ok(result.fidelity.reasons.some(r=>['condition_ambiguous','condition_conflict'].includes(r)),text);
  }
  for(const text of ['禁止自动付款。','收到，禁止自动付款。','允许手动付款。禁止自动付款。','只保留记录。']){
    const result=run(text);
    assert.equal(result.fidelity.pass,true,text+result.fidelity.reasons);
    assert.match(result.summaryText,/禁止自动付款/);
  }
  const dup=[{...a,userId:'u1'},{...a,userId:'u2'},{...b,userId:'u2'}];
  const result=fidelity({sessionId:sid,frames:dup,summaryText:'端口为 8123。禁止自动付款。'});
  assert.equal(result.fidelity.pass,false);
  assert.ok(result.fidelity.reasons.includes('ambiguous_origin'));
});

test('Rule audit is bidirectional and remains scoped to the original action',()=>{
  const inspect=(text,output)=>{
    const f={type:'user',text,seq:1};
    const l=prepareOriginLedger({entries:[f],frames:[f],available:[f],sid,clean:v=>v});
    assert.ok(l.ok);
    return l.inspect(output).failure;
  };
  for (const [raw,opposite,other] of [
    ['禁止发布草稿','允许发布草稿','允许保存草稿'],
    ['必须留存备份','不得留存备份','不得删除备份'],
    ['不允许打印原件','允许打印原件','允许打印副本'],
    ['允许只读访问','禁止只读访问','禁止写入日志'],
    ['never send records','may send records','may send receipts'],
    ['must archive logs','do not archive logs','do not archive logsBackup'],
  ]){
    assert.equal(inspect(raw,raw+'。'+other),null,raw);
    for (const x of [raw+'。'+opposite,opposite+'。'+raw]){
      assert.equal(inspect(raw,x),'condition_conflict',x);
    }
  }
});

test('Legacy room history can conserve verified words but cannot be upgraded into a speaker',()=>{
  const scope='ab-rust-group-coast';
  const text='端口为 8210。';
  const frame={seq:1,type:'user',text,source:{kind:'aurabot-rust',chatKey:'group:coast',isGroup:true}};
  // Construct an actual v1 receipt by going through the flat actor path.
  const v1=fidelity({sessionId:scope,frames:[{seq:1,type:'user',text}],summaryText:text});
  const prior=v1.fidelity.origins;
  const confirm=(r,origins=prior,s=scope)=>verifyOrigins(origins,[r],s,x=>x);
  const opened=confirm(frame);
  assert.ok(opened.ok);
  assert.equal(opened.entries[0].canBind,false);
  const cp={type:'summary',kind:'native-checkpoint',compactionFidelity:v1.fidelity,text,seq:2};
  const next=fidelity({sessionId:scope,frames:[cp],summaryText:text,opts:{originFrames:[frame]}});
  assert.ok(next.fidelity.pass,next.fidelity.reasons.join());
  const sealed=next.fidelity.origins;
  assert.notEqual(sealed.refs[0].digest,prior.refs[0].digest);
  assert.equal(confirm(frame,sealed).entries[0].canBind,false);
  for(const bad of [
    {...frame,text:'端口为 8898。'},
    {...frame,readable:false},
    {...frame,role:'assistant',type:'assistant'},
    {...frame,source:{...frame.source,userId:'alleged'}},
    {...frame,source:{...frame.source,speakerKey:'b'.repeat(64)}},
    {...frame,source:{...frame.source,chatKey:'group:elsewhere'}},
    {...frame,source:{...frame.source,kind:'another'}},
  ]){
    assert.equal(confirm(bad).ok,false);
    assert.equal(confirm(bad,sealed).ok,false);
  }
  assert.equal(confirm(frame,{...prior,sid:'ab-rust-group-other'},'ab-rust-group-other').ok,false);
  const edit={...frame,seq:3,text:'更正 #seq=1 端口为 8898。'};
  const r=fidelity({sessionId:scope,frames:[cp,edit],summaryText:'端口为 8898。',opts:{originFrames:[frame]}});
  assert.equal(r.fidelity.pass,false);
  assert.ok(r.fidelity.reasons.includes('change_actor_mismatch'));
});

test('machine role is determined by trusted origin metadata, never just words',()=>{
 assert.ok(isMachineUser({type:'user',source:{kind:'plugin'}}));
 for(const f of [{text:'【系统消息】禁止发送'},{source:{kind:'plugin',isOwner:true}},{source:{kind:'plugin'},steer:true}])
   assert.equal(isMachineUser({type:'user',...f}),false);
});
test('no summary on mismatched tool, permission, pin, incomplete or duplicated pairing',()=>{
 const a={seq:1,type:'tool_call',callId:'one',name:'shell',turnId:'t'};
 const b={...a,type:'tool_result',seq:2,ok:false,content:'false'};
 const apply=(x,all=x,permit)=>archiveCompletedTools(x,all,sid,permit,frameToolText);
 assert.equal(apply([a,b]).receipt.failed,1);
 assert.equal(apply([a,b],[a,b],x=>x.type!=='tool_result'),null);
 for(const patch of [{name:'different'},{callId:'two'},{turnId:'b'},{pending:true},{revoked:true},{pinned:true},{truncated:true},{content:''}]) {
   assert.equal(apply([a,{...b,...patch}]),null);
 }
 assert.equal(apply([a,b,{...b,seq:3}]),null);
 assert.equal(apply([a],[a,b]),null);
 const summary=(raw)=>({seq:3,type:'summary',compactionFidelity:{pass:true,restoredItems:[
   {seq:2,ptr:'v4log:'+sid+'#seq=2',kind:'critical_restore',type:'identifier',unitCount:2,raw}
 ]}});
 for(const [raw,ok]of [['first ; second',true],['first ; missing',false],['first ; first',false],['first,second',false]]){
   const s=summary(raw),p=apply([s],[a,{...b,content:'first · another record · second'},s]);
   assert.equal(Boolean(p),ok);
 }
});
test('a quote is bound to the original speaker, permission, text, and session on every handoff',()=>{
 const original={type:'user',text:'第一条。\n另一条件。',seq:5,source:{kind:'aurabot-rust',userId:'u3'}};
 const q=quoteDialogueBlock({entries:[original],available:[original],sessionId:sid,maxRows:10,tokenBudget:1000,countTokens:estimateTokens});
 const checkpoint={compactionFidelity:{restoredItems:q.items}};
 assert.equal(verifyQuotes(checkpoint,[original],sid),null);
 assert.equal(verifyQuotes(checkpoint,[original],sid,()=>false),'origin_unavailable');
 assert.equal(verifyQuotes(checkpoint,[],sid),'origin_unavailable');
 assert.equal(verifyQuotes(checkpoint,[{...original,type:'assistant'}],sid),'origin_changed');
 assert.equal(verifyQuotes(checkpoint,[{...original,text:'第一条。'}],sid),'origin_changed');
 assert.equal(verifyQuotes(checkpoint,[{...original,source:{...original.source,userId:'u2'}}],sid),'origin_changed');
 assert.equal(verifyQuotes(checkpoint,[original],'elsewhere'),'origin_changed');
 assert.equal(verifyQuotes(checkpoint,[original,original],sid),'ambiguous_origin');
});
test('an ambiguous historical range is never rebound to a convenient first hit',()=>{
 const c={type:'summary',seq:11,coveredToSeq:10,compactionFidelity:{pass:true,restoredItems:[
  {raw:'map.md',type:'file_path',kind:'critical_restore',unitCount:1,seq:null,ptr:'v4log:'+sid+'#seq=1-10'}
 ]}};
 const l=scalarLookup(c,sid);
 l.accept({seq:1,type:'user',text:'map.md'});assert.equal(l.matches().length,1);
 l.accept({seq:2,type:'user',text:'map.md'});assert.equal(l.matches().length,0);
});
test('raw inline receipt is charged once, and missing numeric telemetry cannot fabricate an origin',()=>{
 const text='可见摘要。'.repeat(150);
 assert.equal(frameTokens({type:'tool_result',inlineContent:text}),estimateTokens(text));
 assert.equal(frameTokens({type:'tool_result',pointerText:text,content:text}),estimateTokens(text));
 assert.equal(frameToolText({type:'tool_result',text}),text);
 const r=compactFailureCounters({fidelityBlockDetails:{conflictCount:1,reasons:['private'],restoredItems:[{raw:'private'}]}});
 assert.deepEqual(r,{conflictCount:1});
});
test('automatic dry run and commit agree on tiny histories; malformed tail cannot create coverage',async t=>{
 const {store}=room(t);
 for(let i=0;i<20;i++)store.append(sid,i%2?'assistant':'user',{text:'嗯'});
 for(const dryRun of [true,false]){
   const out=compactNativeSession({...auto(store),dryRun});
   assert.equal(out.skippedReason,'low-savings');assert.equal(out.wouldCommit,false);
 }
 fs.appendFileSync(path.join(store.dir(sid),'frames.jsonl'),'{"partial":');
 const out=await compactNativeSessionAsync(auto(store));
 assert.equal(out.skippedReason,'source-incomplete');assert.equal(out.savedTokens,0);
});
test('off-thread checkpoint, repeated generations, protected user conditions and intact original frames',async t=>{
 const {store}=room(t);
 store.append(sid,'user',{text:'必须只读核查清单。严禁写入原始文件。'});
 feed(store);
 const head=fs.readFileSync(path.join(store.dir(sid),'frames.jsonl'));
 const one=await compactNativeSessionAsync(auto(store));
 assert.equal(one.wouldCommit,true,one.skippedReason);
 assert.equal(one.telemetry.auditExecution,'worker');assert.ok(one.fidelity.pass);
 assert.ok(one.savedTokens>=1000);assert.ok(one.fidelity.restoredAnchors<=96);
 assert.ok(one.fidelity.archive.count>0);
 for(let k=0;k<2;k++){
   for(let i=0;i<12;i++){
      const id='more-'+k+'-'+i;
      store.append(sid,'tool_call',{name:'read_file',callId:id,args:{path:'items.md'}});
      store.append(sid,'tool_result',{name:'read_file',callId:id,content:'回读已核查的内容。'.repeat(180)});
      store.append(sid,'assistant',{text:'清单核对完毕。'});
   }
   const r=compactNativeSession(auto(store));
   assert.ok(r.compacted,r.skippedReason);
   const cp=selectActiveWindowFrames(store.load(sid).frames).checkpoint;
   assert.match(cp.text,/严禁写入原始文件/);
   assert.ok(cp.compactionFidelity.pass);assert.ok(cp.compactionFidelity.restoredAnchors<=96);
 }
 assert.deepEqual(fs.readFileSync(path.join(store.dir(sid),'frames.jsonl')).subarray(0,head.length),head);
});
test('a verified page plan reflects append, in-place changes, permissions and a new checkpoint',t=>{
 const {store,dir}=room(t);
 store.closeAll();
 const file=path.join(store.dir(sid),'frames.jsonl');
 const source={type:'user',seq:1,text:'旧方案只用于核实，必须保留该限制。'};
 const q=quoteDialogueBlock({entries:[source],available:[source],sessionId:sid,maxRows:1,tokenBudget:512,countTokens:estimateTokens});
 const cp={type:'summary',seq:4,coveredFromSeq:1,coveredToSeq:2,text:'核验旧方案。'+q.appendix,
   compactionFidelity:{pass:true,restoredItems:q.items}};
 const records=[{type:'session',seq:0,id:sid},source,{type:'assistant',seq:2,text:'🌊'.repeat(168000)},
   {type:'user',seq:3,text:'保留这个窗口。'},cp,{type:'assistant',seq:5,text:'已经收到。'}];
 const serial=()=>records.map(x=>JSON.stringify(x)).join('\r\n')+'\r\n';
 fs.writeFileSync(file,serial());
 let allow=true;
 const disk={root:store.root,dir:id=>store.dir(id),canReadOrigin:()=>allow,load(){throw Error('no fallback to full load')}};
 const read=()=>prepareHarnessContext({sessionId:sid,store:disk,currentTurnId:'next',autoCompact:false,readonly:true,maxTokens:24000,attachmentsDir:dir});
 const a=read(),b=read();
 assert.deepEqual(a.messages,b.messages);assert.equal(b.checkpoint.seq,4);
 assert.equal(b.skippedBeforeCheckpoint,a.skippedBeforeCheckpoint);
 allow=false;assert.equal(read().checkpoint,null);
 allow=true;assert.equal(read().checkpoint.seq,4);
 const old=fs.statSync(file);
 source.text=source.text.replace('旧','新');
 fs.writeFileSync(file,serial());
 fs.utimesSync(file,old.atime,old.mtime);
 assert.equal(fs.statSync(file).size,old.size);
 assert.equal(read().checkpoint,null);
 source.text=source.text.replace('新','旧');fs.writeFileSync(file,serial());
 assert.equal(read().checkpoint.seq,4);
 fs.appendFileSync(file,JSON.stringify({type:'user',seq:6,text:'刚刚追加的消息。'})+'\n');
 assert.ok(read().frames.some(f=>f.seq===6));
 const last=JSON.stringify({type:'summary',seq:7,coveredToSeq:5,text:'新检查点。'}).replace('"summary"','"summ\\u0061ry"');
 fs.appendFileSync(file,last+'\n');
 const updated=read();assert.equal(updated.checkpoint.seq,7);
 assert.ok(updated.frames.some(f=>f.seq===6));assert.ok(!updated.frames.some(f=>f.seq===3));
 fs.appendFileSync(file,'{"seq":8');
 assert.ok(read().frames.some(f=>f.seq===6));
 assert.equal(compactNativeSession({...auto(disk),force:true}).skippedReason,'source-incomplete');
});

test('spare quotation budget never copies denied, ambiguous, synthetic, retired or assistant rows',()=>{
 const texts=['约好今天去接人。','只在授权时读取。','发言人不明。','自动推送条目。','助手建议。','先前明确撤回的安排。'];
 const available=texts.map((text,i)=>({text,type:i===4?'assistant':'user',seq:i+1}));
 available[3].synthetic=true;available.push({...available[2]});
 const entries=available.slice(0,5); // row 6 has already left the active ledger
 const opts={entries,available,permit:f=>f.seq!==2,sessionId:sid,maxRows:8,countTokens:estimateTokens,
   tokenBudget:1024,already:'时间线'};
 const proposal=quoteOmittedUsers(opts);
 assert.deepEqual(proposal.items.map(x=>x.seq),[1]);
 assert.equal(quoteOmittedUsers({...opts,already:texts[0]}),null);
 assert.equal(quoteOmittedUsers({...opts,maxRows:0}),null);
 assert.equal(quoteOmittedUsers({...opts,tokenBudget:1}),null);
 const cp={compactionFidelity:{restoredItems:proposal.items}};
 assert.equal(verifyQuotes(cp,available,sid),null);
 available[0].redacted=true;
 assert.equal(verifyQuotes(cp,available,sid),'origin_unavailable');
});

test('six-slot rolling costs match the general serializer at every budget boundary',()=>{
 const messages=[];
 for(let i=0;i<45;i++) {
   messages.push({role:'user',content:i%5?'发言 '+i+'。'.repeat(i):
     [{type:'text',text:'带图问题'+i},{type:'image_url',image_url:{url:'data:fixture'}}]});
   if(i%3===0)messages.push({role:'assistant',tool_calls:[{id:'t'+i,type:'function',function:{name:'check',arguments:'{}'}}]},
     {role:'tool',tool_call_id:'t'+i,content:'回执'.repeat(i)});
   messages.push({role:'assistant',content:'答复'+i});
 }
 for(const maxTokens of [50,200,513,900,1023,2048,4096,10000]){
   const opt={historyMessages:messages,persona:'固定前缀',maxTokens,minHistoryTurns:2,toolsTokens:42};
   const current=assembleSixSlotMessages({...opt,runtimeTail:true});
   const reference=assembleSixSlotMessages({...opt,runtimeTail:false});
   assert.deepEqual(current.messages,reference.messages);
   assert.equal(current.totalTokens,reference.totalTokens);
   assert.equal(current.droppedHistoryMessages,reference.droppedHistoryMessages);
 }
});

test('late worker result cannot overwrite a newer turn',async t=>{
 const {store}=room(t);feed(store);
 const pending=compactNativeSessionAsync(auto(store));
 store.append(sid,'user',{text:'新条件，在上一轮开始核查以后到达。'});
 const r=await pending;
 assert.equal(r.skippedReason,'source-changed');
 assert.equal(r.compacted,false);assert.ok(!store.load(sid).frames.some(x=>x.type==='summary'));
});
test('parent cancellation interrupts checkpoint model fill even if the provider ignores AbortSignal',async t=>{
 const {store}=room(t);feed(store);
 const ac=new AbortController();let child;
 const done=compactNativeSessionAsync({...auto(store),llm:{async chat(m,tools,d,opts){
   child=opts.signal;ac.abort('stop');return new Promise(()=>{});
 }},callOpts:{signal:ac.signal},checkpointOpts:{modelFill:true,timeoutMs:2000}});
 const r=await done;
 assert.ok(child?.aborted);assert.equal(r.skippedReason,'compaction-cancelled');
 assert.ok(!store.load(sid).frames.some(x=>x.type==='summary'));
});
const body={userMessage:'只在测试环境里查清单',chatKey:'group:sim',groupId:'sim',isGroup:true,
 visionMode:'on',images:['data:image/png;base64,AAAA'],webSearchEnabled:false};
const provider={model:'sim',ready:()=>true,resolveProfile:()=>({model:'sim'}),chat:async()=>({text:'local'})};
test('A local chat turn persists only verified single-message offsets and room-scoped speaker keys',async t=>{
  const {store,dir}=room(t);
  let actualSession='';
  const harnessRuntime={runTurn:async id=>{actualSession=id;return {text:'收到。'};}};
  const run=async (payload)=>{
    const r=await executeInternalAurabotTurn(payload,{
      store,tools:new ToolRegistry(),harnessRuntime,llm:provider,
      config:{dataDir:dir,workspace:dir}
    });
    assert.ok(r.ok);
    return store.load(actualSession).frames.filter(f=>f.type==='user').at(-1);
  };
  const head='【群聊 潮汐 🌊】刚才新说的（1 条）\n[1] 船员(sailor)：';
  const message='端口为 6132。';
  const item={userMessage:head+message,chatKey:'group:test-room',groupId:'test-room',isGroup:true,
    senderName:'船员',userId:'sailor',authoredStartUtf16:head.length,visionMode:'off',webSearchEnabled:false};
  const single=await run(item);
  assert.equal(single.text.slice(single.source.speakerPrefixChars),message);
  assert.match(single.source.speakerKey,/^[a-f0-9]{64}$/);
  assert.equal(JSON.stringify(single.source).includes('sailor'),false);
  for(const offset of [null,undefined,-1,0,head.length+message.length+1]){
    const mixed=await run({...item,authoredStartUtf16:offset});
    assert.equal(mixed.source.speakerKey,undefined);
  }
});

test('the harness cannot replay a turn after attempting a tool, even if a subsequent image is rejected',async t=>{
 const {store,dir}=room(t);let runs=0;
 const harnessRuntime={runTurn:async (sid,input,o)=>{
    runs++;
    await o.tools.execute('fictional_noop',{}, {callId:'test'});
    throw Error('model does not support image');
 }};
 const r=await executeInternalAurabotTurn(body,{store,tools:new ToolRegistry(),harnessRuntime,llm:provider,config:{dataDir:dir,workspace:dir}});
 assert.equal(runs,1);assert.equal(r.ok,false);
});
test('external stop before or during a turn always dominates a late response',async t=>{
 const {store,dir}=room(t);
 for(const prior of [true,false]){
   const ctrl=new AbortController();let n=0;
   if(prior)ctrl.abort();
   const r=await executeInternalAurabotTurn(body,{signal:ctrl.signal,store,tools:new ToolRegistry(),llm:provider,
     config:{dataDir:dir,workspace:dir},harnessRuntime:{runTurn:async()=>{n++;ctrl.abort();return {text:'late'}}}});
   assert.equal(n,prior?0:1);assert.equal(r.ok,false);assert.equal(r.aborted,true);
   assert.ok(!r.generatedImages);assert.ok(!r.reply);
 }
});
