import test from 'node:test';
import assert from 'node:assert/strict';
import {applyHuanqiCompactionFidelityGate as gate} from '../src/agent/context-manager.mjs';
const original={seq:1,type:'user',text:'端口为 8210。'};
const sid='fictional-sid';
const first=gate({frames:[original],summaryText:original.text,sessionId:sid});
const checkpoint=(out,seq=2)=>({seq,type:'summary',kind:'native-checkpoint',text:out.summaryText,compactionFidelity:out.fidelity});
test('a fact already present at generation one remains tied to that human original through ten folds',()=>{
  assert.equal(first.fidelity.restoredAnchors,0);
  let f=first;
  for(let n=2;n<=10;n++){
    f=gate({frames:[checkpoint(f,n)],sessionId:sid,summaryText:'继续上次任务。',opts:{originFrames:[original]}});
    assert.equal(f.fidelity.pass,true,f.fidelity.reasons.join());
    assert.equal(f.fidelity.origins.generation,n);
    assert.deepEqual(f.fidelity.origins.refs,first.fidelity.origins.refs);
    assert.match(f.summaryText,/8210/);
    assert.match(f.summaryText,/#seq=1\b/);
  }
});
test('R04 R19 missing, changed, reattributed, inaccessible or cross-session original cannot authorize a later summary',()=>{
  for(const originFrames of [[],[{...original,text:'端口为 9111。'}],[{...original,type:'assistant'}],[{...original,readable:false}],[{...original,deleted:true}]]){
    const result=gate({frames:[checkpoint(first)],sessionId:sid,summaryText:'端口为 8210。',opts:{originFrames}});
    assert.equal(result.fidelity.pass,false);
    assert.equal(result.summaryText,'');
  }
  for(const extra of [{sessionId:'different'},{sessionId:sid,opts:{originFrames:[original],canReadOrigin:()=>false}}]){
    const o=gate({frames:[checkpoint(first)],summaryText:original.text,opts:{originFrames:[original]},...extra});
    assert.equal(o.fidelity.pass,false);
  }
});
test('R04 R22 correct the target then withdraw the correction, never restore the retired port',()=>{
  const corrected={seq:3,type:'user',text:'更正 #seq=1 端口为 8123。'};
  const opts={originFrames:[original]};
  const f=s=>gate({frames:[checkpoint(first),corrected],sessionId:sid,summaryText:s,opts});
  const ok=f('端口为 8123。');
  assert(ok.fidelity.pass,ok.fidelity.reasons.join());
  assert.deepEqual(ok.fidelity.origins.retired,[1]);
  assert(!f('端口为 8123。端口为 8210。').fidelity.pass);
  const withdrawn={seq:5,type:'user',text:'撤回 #seq=3。'};
  const g=summaryText=>gate({frames:[checkpoint(ok,4),withdrawn],sessionId:sid,summaryText,
    opts:{originFrames:[original,corrected]}});
  assert.equal(g(withdrawn.text).fidelity.pass,true);
  assert.equal(g(withdrawn.text+original.text).fidelity.pass,false);
  assert.equal(g(withdrawn.text+corrected.text).fidelity.pass,false);
  const conflict=gate({frames:[original,{...corrected,text:'端口为 8123。'}],sessionId:sid,summaryText:'端口为 8123。'});
  assert.equal(conflict.fidelity.pass,false);
  assert.ok(conflict.fidelity.reasons.includes('unresolved_binding'));
});
test('per-condition restoration cannot silently overrun the budget',()=>{
  const f=gate({frames:[{seq:1,type:'user',text:'必须保留索引。禁止修改标签。不得覆盖原始记录。'}],summaryText:'已有索引。',sessionId:sid,opts:{maxRestoreAnchors:1}});
  assert.equal(f.fidelity.pass,false);
  assert(f.fidelity.reasons.includes('condition_missing'));
});
