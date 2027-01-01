import test from 'node:test';
import assert from 'node:assert/strict';
import {decisionAt,minimumProof,bindApprovedEntry,separation} from '../src/memory/echo-proof.mjs';
import {progress,preparationBound,allocateContribution,attributionBounds,observedRange,predictionGain,compareAssignments,replayCompetition} from '../src/memory/research/echo-competition.mjs';

const clock={scope:'release/intro',owner:'editor',recorded:1,effective:1,authorized:true};
const query={...clock,knownAt:9,validAt:9};
const base={...clock,action:'assert',value:'blue',id:'a'};
const fix={...base,id:'b',action:'correct',targets:['a'],recorded:4,effective:2,value:'red'};
test('R02 R04 R22 authority, targeted change, two clocks, erasure and no resurrection',()=>{
  const at=(a,o={})=>decisionAt([base,...a],{...query,...o});
  assert.equal(at([fix],{knownAt:3}).value,'blue');
  assert.equal(at([fix],{validAt:1}).value,'blue');
  assert.equal(at([fix]).value,'red');
  assert.equal(at([{...fix,scope:'other'}]).value,'blue');
  assert.equal(at([{...fix,authorized:false}]).value,'blue');
  assert.equal(at([{...fix,action:'assert',targets:[]}]).state,'conflict');
  assert.equal(at([{...fix,targets:['other']}]).state,'unknown');
  assert.equal(at([{...fix,erased:true}]).value,null);
  assert.equal(at([fix],{readable:x=>x.id!=='b'}).value,null);
  assert.equal(at([fix,{...fix,recorded:6,id:'c',action:'withdraw',targets:['b']}]).state,'withdrawn');
  assert.equal(at([fix,{...fix,recorded:6,id:'c',action:'withdraw',targets:['b']},
    {...base,recorded:7,id:'d'}]).current[0].id,'d');
});
test('R03 no binding by ordinal alone, duplicate or out of scope',()=>{
  const a={sourceId:'one',scope:'A',replyTo:'log:1',revision:'7',authorized:true,active:true,ordinal:2};
  const row={...a,ptr:'log:1',entries:['A','B'],available:true};
  assert.equal(bindApprovedEntry(a,[{...row,revision:'8'},row]).text,'B');
  for(const extra of [{active:false},{sourceId:'two'},{revision:''},{ordinal:3}])
    assert.equal(bindApprovedEntry({...a,...extra},[row]).state,'unknown');
  assert.equal(bindApprovedEntry(a,[row,row]).state,'conflict');
});
const unit=(id,cost,covers,requires=[])=>({id,cost,covers,requires,available:true});
test('minimum proof charges shared originals once and rejects missing prerequisites/cycles',()=>{
  const a=[unit('p',2,[]),unit('b',3,['direction'],['p']),unit('c',1,['current'],['p']),
    unit('d',7,['direction','current'])];
  const roles=['direction','current'];
  assert.equal(minimumProof(roles,a).cost,6);
  assert.equal(minimumProof(roles,a,{budget:5}).state,'budget');
  assert.equal(minimumProof(roles,a.slice(1)).cost,7);
  assert.equal(minimumProof(roles,[{...a[0],requires:['b']},...a.slice(1,3)]).complete,false);
  assert.equal(minimumProof(roles,a.slice(0,3),{maxStates:1}).state,'limit');
});
test('300 seeded problems including shared dependencies agree with exhaustive subset selection',()=>{
  let seed=440471;
  const rand=n=>((seed=(Math.imul(1664525,seed)+1013904223)>>>0)>>>12)%n;
  for(let t=0;t<300;t++){
    const roles=['o','v','s','k'].slice(0,1+rand(4));
    const a=Array.from({length:4+rand(5)},(_,i)=>unit(String(i),1+rand(12),
      roles.filter(()=>!rand(3)),i&&!rand(3)?[String(rand(i))]:[]));
    const brute=[];
    for(let j=1;j<1<<a.length;j++){
      const subset=a.filter((_,i)=>j&(1<<i));
      if(subset.every(u=>u.requires.every(v=>j&(1<<Number(v)))) && roles.every(r=>subset.some(u=>u.covers.includes(r))))
        brute.push(subset.reduce((s,u)=>s+u.cost,0));
    }
    const o=minimumProof(roles,a);
    assert.equal(o.cost,brute.length?Math.min(...brute):null);
    if(o.complete) assert(o.optimal);
  }
});
test('direction and status separate distinct answers, unknown coverage stays unknown',()=>{
  const a=['A','B','none','none'].map((answer,i)=>({answer,observation:i>>1}));
  assert.equal(separation(a,{closed:true}),.8);
  assert.equal(separation(a),null);
  assert.equal(separation(a.map((r,i)=>({...r,observation:i%2})),{closed:true}),.6);
});
test('R05 R06 R10 R11 allocation, no positive loops or prediction from induced talk',()=>{
  const v=S=>Number(S.includes('d')||S.includes('b')&&S.includes('c'));
  const scores=allocateContribution(['b','c','d',...Array(100).fill('b')],v);
  assert.deepEqual(scores.map(x=>Math.round(6*x.credit)),[1,1,4]);
  assert.equal(progress([4,1,4,1]),3);
  assert.deepEqual(preparationBound([4,7],[1,2],1),[1,5]);
  assert.equal(predictionGain(.2,.8,1,{observed:true,unprompted:false}),null);
});
test('R18 R20 all 176851 joint tables satisfy both sharp bounds',()=>{
  let n=0;
  for(let i=0;i<=100;i++)for(let m=0;m<=100;m++){
    const r=attributionBounds(i/100,m/100);
    let lo=101,hi=-1,lh=101,hh=-1;
    for(let j=0;j<=100;j++) {
      if(i<j||m<j||100-i-m+j<0)continue;
      n++;lo=Math.min(lo,m-j);hi=Math.max(hi,m-j);lh=Math.min(lh,i-j);hh=Math.max(hh,i-j);
    }
    assert.deepEqual([...r.benefit,...r.harm].map(x=>Math.round(100*x)),[lo,hi,lh,hh]);
  }
  assert.equal(n,176851);
  assert.deepEqual(observedRange({opportunities:100,successes:25,unknown:40}),[.25,.65]);
  assert.equal(compareAssignments([]).state,'unidentified');
  const rows=['internal','specific'].map((action,i)=>({eligible:true,key:String(i),plan:'p',group:'task',action,utility:i,preassigned:true,comparable:true,probabilities:{internal:.5,specific:.5},observed:true}));
  assert.equal(compareAssignments(rows).delta,1);
  assert.equal(compareAssignments([...rows,rows[0]]).state,'unidentified');
  assert.equal(compareAssignments([{...rows[0],observed:false},rows[1]]).state,'unidentified');
});
test('R06 R22 generations change only on distinct opportunities and revisions replace old results',()=>{
  const a=[1,0,0,1,0,1,0,0].map((y,i)=>({event:String(i),group:String(i),revision:1,cold:4*y,ready:1,scale:4,measured:true}));
  const r=replayCompetition([...a,...Array(100).fill(a[0])]);
  assert.equal(r.readyShare,2/3);assert.equal(r.removeToLoseLead,2);assert(r.regret<=r.regretBound);
  assert.equal(replayCompetition([...a,{...a[0],revision:2,cold:0}]).readyShare,.5);
});
