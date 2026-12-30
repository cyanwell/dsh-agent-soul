import {SessionStore} from '../src/session/store.mjs';
import {createOneChat} from '../src/harness/onechat.mjs';
import test from 'node:test';
import {inspectBoundEvidence,projectBoundEvidence,usableAnchors} from '../src/memory/echo-context-evidence.mjs';
import {compactNativeSession,compactNativeSessionAsync,prepareHarnessContext} from '../src/agent/context-manager.mjs';
import assert from 'node:assert/strict';
import {mkdtempSync,rmSync} from 'node:fs';
import path from 'node:path';
import os from 'node:os';

async function runGenerations(){
  const dir=mkdtempSync(path.join(os.tmpdir(),'ags-generations-'));
  const store=new SessionStore(dir);
  const calls=[];
  const harnessRuntime={activeTurns:new Map(),async runTurn(sid,_input,options){
    assert.equal(options.llmCall.isContextCurrent(),true);
    calls.push(options.runtimeContext);
    const text='已核对这次明确选择的原话。';
    store.append(sid,'assistant',{text});
    return {ok:true,text};
  }};
  const open=()=>createOneChat({store,dataDir:dir,workspace:dir,harnessRuntime});
  let board=open();
  const src=board.enroll({title:'试航日主码头'}),dst=board.enroll({title:'值班交接'});
  const ledger=[];
  const field='main-pier';
  const all=[];
  function question(key,value,from,extra={}){
    const line=store.append(src.sessionId,'user',{text:value,contextEvidence:{key,from,...extra}});
    store.append(src.sessionId,'assistant',{text:'猜测应为干扰位 Z-99。'});
    return line;
  }
  let carry=null,turns=0;
  const anchorAt=row=>board.quotes({topic:src.id,text:'#'+row.seq}).anchors.find(t=>t.seq===row.seq);
  try{
    for(const generation of [1,2,3,4,5]){
      let row,added=0;
      const say=(label,from,extra={})=>{
        const line=question(field,'主码头席位 '+label,from,extra);added++;all.push(line);return line;
      };
      if(generation===1)row=say('L-31',10);
      if(generation===2)row=say('L-47',20);
      if(generation===3){
        store.append(src.sessionId,'user',{text:'撤回 #seq='+all.at(-1).seq});added++;
        store.append(src.sessionId,'assistant',{text:'已记录。'});
      }
      if(generation===4){say('L-63',40);say('L-65',40);}
      if(generation===5)row=say('L-82',50);
      if(generation===1){question('other-pier','东码头保留原排期。',5);added++;}
      for(let i=added;i<30;i++){
        store.append(src.sessionId,'user',{text:'请核验前一项的附件编号。'+'航班气象资料仅供本次复盘参考。'.repeat(16)});
        store.append(src.sessionId,'assistant',{text:'已核验当前附录。'+'回顾前一次的演练经过。'.repeat(16)});
      }
      turns+=30;
      const compact=generation%2?compactNativeSession:compactNativeSessionAsync;
      const plan=await compact({checkpointOpts:{auditWorker:true},store,sessionId:src.sessionId,reason:'manual-lung-huanqi',
        keepTailFrames:4,ratio:0.8,force:true,rejectNonPositiveSavings:true});
      board.close();board=open();
      const active=all.filter(anchorAt);
      const other=board.quotes({topic:src.id,text:'东码头保留原排期'}).anchors.find(t=>t.text==='东码头保留原排期。');
      const wrong=board.quotes({topic:src.id,text:'Z-99'}).anchors.some(t=>t.text?.includes('Z-99'));
      let previous='none';
      if(carry){
        try {board.previewContext({topic:dst.id,refs:[carry]});previous='reused';}
        catch(e){previous=e.code;}
      }
      const nCall=calls.length;
      if(row&&active.includes(row)){
        const ref=anchorAt(row);
        board.send({topic:dst.id,requestId:'handoff-'+generation,text:'仅核对已选中的席位。',refs:[ref]});
        await board.wait(dst.id);
        carry=ref;
      }
      const submitted=calls.slice(nCall);
      const submittedRows=all.filter(t=>submitted.some(s=>s.includes(t.text))).map(t=>t.text);
      const summaryText=plan.compacted&&store.tailFrames(src.sessionId,3).frames.find(x=>x.seq===plan.summarySeq)?.text;
      const prepared=prepareHarnessContext({store,sessionId:src.sessionId,readonly:true,autoCompact:false,maxTokens:99999});
      const wire=JSON.stringify({messages:prepared.messages,runtimeTail:prepared.runtimeTail});
      const mentions=all.filter(row=>wire.includes(row.text)).map(r=>r.text);
      const labels=all.filter(row=>wire.includes(row.text.split(' ').at(-1))).map(r=>r.text.split(' ').at(-1));

      ledger.push({mentions,labels,sourceFrames:prepared.frames.length,otherMentioned:wire.includes('东码头保留原排期'),generation,turns,compacted:!!plan.compacted,why:plan.skippedReason||null,
        checkpoint:plan.summarySeq??null,covered:plan.coveredToSeq??null,
        checkpointMentions:all.filter(t=>summaryText&&summaryText.includes(t.text)).map(t=>t.text),
        expected:row?[row.text]:[],eligible:active.map(t=>t.text),previous,
        submitted:submittedRows,calls:submitted.length,other:!!other,assistantIncluded:wrong});
    }
    const initial=store.load(src.sessionId).frames.find(f=>f.seq===all[0].seq);
    assert.equal(initial.text,all[0].text);
    return ledger;
  }finally{
    board.close();store.closeAll();
    rmSync(dir,{recursive:true,force:true,maxRetries:3});
  }
}

test('Five checkpoints keep a correction, a withdrawal and a tie out of both assembled history and borrowed quotes',async()=>{
  const proof=await runGenerations();
  assert.deepEqual(proof.map(x=>x.labels),[['L-31'],['L-47'],[],[],['L-82']]);
  for(const row of proof){
    assert.ok(row.compacted,JSON.stringify(row));
    assert.deepEqual(row.checkpointMentions,[]);
    assert.deepEqual(row.eligible,row.expected);
    assert.deepEqual(row.submitted,row.expected);
    assert.deepEqual(row.mentions,row.expected);
    assert.equal(row.calls,row.expected.length);
    assert.equal(row.assistantIncluded,false);
    assert.ok(row.otherMentioned&&row.other);
    if(row.generation>1)assert.equal(row.previous,'REFERENCE_CHANGED');
  }
});

const item=(seq,key,from,extra={})=>({type:'user',seq,t:seq,actorId:'A',
  text:key+'-value-'+seq,contextEvidence:{key,from,...extra}});
const note=(seq,text,actorId='A')=>({type:'user',seq,actorId,text});
const sid='s_head';
function archive(rows){
  const result=inspectBoundEvidence(rows,sid,null,10);
  assert.ok(result.ok,result.reason);
  return {type:'summary',seq:rows.at(-1).seq+1,kind:'native-checkpoint',coveredToSeq:rows.at(-1).seq,
    text:'independent baseline',compactionFidelity:{contextBindings:{version:1,sid,refs:result.refs}}};
}
function render(cp,raw,permit=null,now=10){
  const state=inspectBoundEvidence([...raw,cp],sid,permit,now);
  const out=projectBoundEvidence({checkpoint:cp,frames:[cp]},state);
  return {ok:state.ok,text:out.frames[0].text,active:[...state.visible]};
}
test('A missing, mutated, unreadable or expired binding cannot revive the previous or orphan its dependents',()=>{
  const [old,head,child,other]=[item(1,'west',1),item(2,'west',2,{until:20}),
    item(3,'work',3,{parents:[2]}),item(4,'east',1)];
  const all=[old,head,child,other],cp=archive(all),before=JSON.stringify(cp);
  assert.deepEqual(render(cp,all).active,[2,3,4]);
  assert.deepEqual(render(cp,all,null,20).active,[4]);
  for(const condition of [
    ()=>render(cp,[old,child,other]),
    ()=>render(cp,[old,{...head,text:'different'},child,other]),
    ()=>render(cp,[old,{...head,contextEvidence:{...head.contextEvidence,from:60}},child,other]),
    ()=>render(cp,[old,{...head,actorId:'B'},child,other]),
    ()=>render(cp,all,f=>f.seq!==2)
  ]){
    const read=condition();
    assert.equal(read.ok,false);
    assert.deepEqual(read.active,[4]);
    assert.equal(read.text.includes('west-value'),false);
    assert.equal(read.text.includes('work-value'),false);
    assert.ok(read.text.includes('east-value-4'));
  }
  assert.equal(JSON.stringify(cp),before);
  assert.ok(!before.includes('east-value'));
});
test('A missing withdrawal remains a tombstone. A different author or a question is not an edit',()=>{
  const rows=[item(1,'house',1),item(2,'house',2),item(3,'garden',1)];
  for(const command of [note(4,'撤回 #seq=2 吗？'),note(4,'撤回 #seq=2','B'),
    {...note(4,'撤回 #seq=2'),synthetic:true},note(4,'如果撤回 #seq=2'),note(4,'更正 #seq=2 吗？')]){
    assert.ok(usableAnchors([...rows,command]).some(f=>f.seq===2),command.text);
  }
  const all=[...rows,note(4,'撤回 #seq=2')],cp=archive(all);
  assert.deepEqual(render(cp,all).active,[3]);
  assert.deepEqual(render(cp,rows).active,[3]);
  assert.deepEqual(usableAnchors([...rows,{...item(4,'house',4),actorId:'B'}]).map(f=>f.seq),[2,3,4]);
  assert.deepEqual(usableAnchors([...rows,{...item(4,'house',4),private:true}]).map(f=>f.seq),[3]);
});
test('No unannotated summary is reinterpreted. Oversized or malformed sets block compaction',()=>{
  const regular=[note(1,'讨论主码头'),note(2,'只是提及 #seq=1')];
  assert.equal(inspectBoundEvidence(regular,sid),null);
  const over=Array.from({length:193},(_,i)=>item(i+1,'part'+i,1));
  assert.equal(inspectBoundEvidence(over,sid).reason,'binding-budget');
  assert.equal(inspectBoundEvidence([item(1,'orphan',1,{parents:[5]})],sid).ok,false);
  assert.equal(inspectBoundEvidence([item(1,'a',1),item(1,'a',4)],sid).ok,false);
  const cp=archive([item(1,'west',1)]);
  assert.equal(inspectBoundEvidence([item(1,'west',1),cp],'s_another').ok,false);
});
