// Ground truth here is exhaustive mathematical enumeration over synthetic
// records, never a question/answer file. No read or write of user memories.
import test from 'node:test';
import assert from 'node:assert/strict';
import {compileWorlds,projectRole,annotateSidecar,nextRead,inspectUtterance,bindOneReference,localFrontier,inspectPair,proposeTransfer,inspectBatch,proposedEdge} from './event-worlds.mjs';
import {effectEnvelope,twoWorlds,replayToy} from './causal-bounds.mjs';

const rec=(id,l,h,extra={})=>({id,occurred:[l,h],timeBasis:'certified',...extra});
const key=(scope,key)=>({scope,key});
const freeze=value=>{
  if(value&&typeof value==='object')Object.values(value).forEach(freeze);
  return Object.freeze(value);
};
const lists=(n,alphabet)=>n===0?[[]]:lists(n-1,alphabet).flatMap(v=>alphabet.map(x=>[...v,x]));
const perms=ns=>ns.length===0?[[]]:ns.flatMap(i=>perms(ns.filter(x=>x!==i)).map(q=>[i,...q]));
const names=['a','b','c'];
const fields=['atom','phase','episode'];
const partitions=[[0,0,0],[0,0,1],[0,1,0],[0,1,1],[0,1,2]];
const times=lists(3,[0,1,2]);
function enumerate(rows,edges,policy) {
  const models=[];
  for(const p of partitions){
    let valid=true;
    for(let i=0;i<3;i++)for(let j=0;j<i;j++){
      const same=p[i]===p[j];
      for(const field of fields){
        const a=rows[i][field],b=rows[j][field];
        if(a&&b&&a.scope===b.scope){
          if(same&&a.key!==b.key)valid=false;
          if(field==='atom'&&a.key===b.key&&!same)valid=false;
        }
      }
    }
    if(!valid||policy.equal?.some(([a,b])=>p[names.indexOf(a)]!==p[names.indexOf(b)])||
      policy.different?.some(([a,b])=>p[names.indexOf(a)]===p[names.indexOf(b)]))continue;
    for(const t of times){
      if(rows.some(({occurred:[l,h]},i)=>t[i]<l||t[i]>h))continue;
      if(p.some((v,i)=>t[p.indexOf(v)]!==t[i]))continue;
      if(edges.some(([a,b,l,h])=>{const d=t[names.indexOf(b)]-t[names.indexOf(a)];return d<l||d>h}))continue;
      models.push({p,t});
    }
  }
  return models;
}

test('temporal closure and event equivalence match every finite interpretation',t=>{
  const slots=[[0,0],[0,1],[0,2],[1,1],[1,2],[2,2]];
  const chains=[[],[['a','b',1,2]],[['a','c',-2,-1]],[['a','b',0,0]],
    [['a','b',0,2],['b','c',1,2]],[['a','b',0,1],['b','c',0,1],['c','a',1,2]],
    [['a','b',-1,0],['c','b',-1,1]],[['b','a',1,2],['a','c',-1,1]]];
  const id=key('event-v1','s'),ep=key('show','R');
  const declarations=[{}, {equal:[['a','c']]},{different:[['a','b']]},
    {equal:[['a','b'],['b','c']],different:[['a','c']]},
    {rows:[{atom:id},{atom:id},{atom:key('event-v1','t')}]},
    {rows:[{episode:ep,phase:key('stage','start')},{episode:ep,phase:key('stage','finish')},{episode:ep}]},
    {rows:[{atom:id},{atom:key('other','s')},{episode:ep}],different:[['a','c']]}];
  let checked=0,pairs=0,inconsistent=0;
  for(const spans of lists(3,slots))for(const lags of chains)for(const rules of declarations){
    const mentions=spans.map(([l,h],i)=>rec(names[i],l,h,rules.rows?.[i]));
    const g=compileWorlds({mentions,lags,equal:rules.equal,different:rules.different});
    const all=enumerate(mentions,lags,rules);
    checked++;
    assert.equal(g.state==='feasible',!!all.length);
    if(!all.length){inconsistent++;assert.equal(g.compare('a','b').identity,'unresolved');continue;}
    for(let i=0;i<3;i++)for(let j=0;j<3;j++){
      const v=g.compare(names[i],names[j]);
      const linked=all.map(m=>m.p[i]===m.p[j]);
      const deltas=all.map(m=>m.t[j]-m.t[i]);
      const lo=Math.min(...deltas),hi=Math.max(...deltas);
      assert.deepEqual(v.lag,[lo,hi]);
      assert.equal(v.order,lo>0?'before':hi<0?'after':lo===hi&&hi===0?'coincident':'unresolved');
      assert.equal(v.identity,linked.every(Boolean)?'same':linked.some(Boolean)?'unresolved':'different');
      const proof=g.examples(names[i],names[j],{preferLag:1});
      for(const [hypothesis,sample]of Object.entries(proof)){
        const together=hypothesis==='together';
        assert.equal(!!sample,linked.includes(together));
        if(!sample)continue;
        const e=sample.events;
        assert.equal(e[i].event===e[j].event,together);
        assert(all.some(({t,p})=>e.every(({time,event},k)=>
          t[k]===time&&e.every((other,l)=>(event===other.event)===(p[k]===p[l])))));
      }
      pairs++;
    }
  }
  t.diagnostic(JSON.stringify({checked,pairs,inconsistent}));
});

test('overlapping intervals are not a transitive link; a fresh event is possible',()=>{
  const g=compileWorlds({mentions:[rec('a',0,0),rec('b',0,1),rec('c',1,1)]});
  assert.equal(g.compare('a','b').identity,'unresolved');
  assert.equal(g.compare('b','c').identity,'unresolved');
  assert.equal(g.compare('a','c').identity,'different');
  assert.equal(bindOneReference(g,'b',['a']).state,'unresolved');
  assert.equal(bindOneReference(g,'b',['a','c'],{complete:true}).state,'unresolved');
  assert.equal(bindOneReference(g,'a',['b','c'],{complete:true}).ref,'b');
  assert.equal(bindOneReference(g,'a',['c'],{complete:true}).state,'reference-conflict');
  const unknown=compileWorlds({mentions:[rec('x',5,5,{timeBasis:'reported',loggedAt:1}),{id:'y',loggedAt:2}]});
  assert.deepEqual(unknown.compare('x','y').lag,[null,null]);
  assert.equal(unknown.compare('x','y').order,'unresolved');
});
test('an inconsistent clock does not entail everything and runs stay isolated',()=>{
  const a=rec('a',0,0,{atom:key('log.1','r')});
  const b=rec('b',2,2,{atom:key('log.1','r')});
  assert.equal(compileWorlds({mentions:[a,b]}).state,'time-conflict');
  const m={mentions:[a,{...a,id:'b',atom:key('log.2','r')}]};
  assert.equal(compileWorlds(m).compare('a','b').identity,'unresolved');
  assert.equal(compileWorlds(m,{limit:1}).state,'incomplete');
  assert.equal(compileWorlds({...m,truncated:true}).state,'incomplete');
  assert.throws(()=>compileWorlds({mentions:[a,a]}),/duplicate/);
  assert.throws(()=>compileWorlds({mentions:[a],lags:[['a','lost',1,2]]}),/unknown/);
  assert.equal(compileWorlds({mentions:[a,{...b,allowed:false}]}).state,'incomplete');
  assert.equal(compileWorlds({mentions:[a,rec('b',0,0)]}).compare('a','b').identity,'unresolved');
});

test('claims may disagree on a shared event; a correction never resurrects an ancestor',()=>{
  const g=compileWorlds({mentions:[{id:'a'},{id:'b'},{id:'c'}],equal:[['a','b']]});
  const old={mention:'a',role:'recipient',value:'林舟',status:'asserted',root:'aa'};
  const newer={...old,mention:'b',value:'唐禾',root:'bb'};
  const removal={...old,status:'withdrawal',value:'withdrawn',root:'rr'};
  const link={old:'aa',by:'bb',verified:true};
  const close={old:'bb',by:'rr',verified:true};
  const run=(claims,edges)=>projectRole(g,'b','recipient',claims,edges);
  assert.equal(run([old,newer]).state,'claim-conflict');
  assert.equal(run([old,newer],[link]).value,'唐禾');
  assert.equal(run([old,newer,removal],[link,close]).state,'unresolved');
  assert.equal(run([old,newer],[link,{old:'bb',by:'aa',verified:true}]).state,'revision-conflict');
  assert.equal(run([old,{...newer,mention:'c'}],[link]).state,'revision-unresolved');
  assert.equal(run([old,{...newer,mention:'c'}]).state,'unresolved');
  assert.deepEqual(run([old,{...old}]).roots,['aa']);
  assert.equal(run([old,{...newer,root:'aa'}]).state,'provenance-conflict');
});
test('a source can attribute causality without identifying it',()=>{
  const cases=[['重启后服务恢复。','narrated-order'],['因为重启，服务恢复了。','attributed'],
    ['也许是重启导致恢复。','tentative'],['服务恢复并非因为重启。','denied'],['重启导致了恢复吗？','question']];
  for(const [text,v]of cases){
    const r=inspectUtterance({ref:'demo',speaker:'A',text});
    assert.equal(r.attribution,v);assert.equal(r.causalEffect,'unidentified');assert.deepEqual(r.hardConstraints,[]);
  }
  assert.deepEqual(inspectUtterance({allowed:false,text:'不读取'}),{state:'not-in-scope'});
  const [a,b]=twoWorlds();
  assert.deepEqual(a.observed,b.observed);assert.deepEqual([a.effect,b.effect],[1,0]);
  assert.equal(replayToy({blocked:true,independentRecovery:true}).effect,0);
  assert.equal(replayToy({blocked:true,independentRecovery:false}).effect,1);
});

test('partial range over all missing outcomes is exact under consistency',t=>{
  let count=0;let completions=0;
  for(let n=1;n<=4;n++){
    const allowed=Array.from({length:n},(_,i)=>Array.from({length:n},(_,j)=>i===j));
    const all=lists(n,[[0,0],[0,1],[1,0],[1,1]]);
    for(const x of lists(n,[0,1]))for(const y of lists(n,[0,1,null])){
      const e=effectEnvelope({exposures:x,results:y,allowed});
      let lo=Infinity,hi=-Infinity;
      for(const potential of all){
        if(y.some((bit,i)=>bit!==null&&potential[i][x[i]]!==bit))continue;
        const diff=potential.reduce((v,[a,b])=>v+b-a,0);
        lo=Math.min(diff,lo);hi=Math.max(diff,hi);completions++;
      }
      assert.deepEqual(e.numerator,[lo,hi]);
      assert(lo<=0&&hi>=0); count++;
    }
  }
  t.diagnostic(JSON.stringify({count,completions}));
});
test('one-to-one linkage bounds agree with all permutations, even with missing reports',t=>{
  const assignments=perms([0,1,2]);
  let checked=0,impossible=0;
  for(const mask of lists(9,[true,false])){
    const graph=[mask.slice(0,3),mask.slice(3,6),mask.slice(6)];
    const valid=assignments.filter(cols=>cols.every((j,i)=>graph[i][j]));
    for(const x of lists(3,[0,1]))for(const y of lists(3,[0,1,null])){
      const e=effectEnvelope({exposures:x,results:y,allowed:graph});checked++;
      if(!valid.length){assert.equal(e.state,'no-feasible-linkage');impossible++;continue}
      const low=cols=>cols.filter((j,i)=>y[j]!==null&&y[j]!==x[i]).length;
      const high=cols=>cols.filter((j,i)=>y[j]===null||y[j]!==x[i]).length;
      assert.equal(e.dMin,Math.min(...valid.map(low)));assert.equal(e.dMax,Math.max(...valid.map(high)));
      assert.equal(low(e.leastDiscord),e.dMin);assert.equal(high(e.mostDiscord),e.dMax);
      assert.equal(new Set(e.mostDiscord).size,3);
      assert(e.leastDiscord.every((j,i)=>graph[i][j]));
      assert(e.mostDiscord.every((j,i)=>graph[i][j]));
    }
  }
  assert.equal(effectEnvelope({exposures:[0,1],results:[1],allowed:[]}).state,'incomplete');
  t.diagnostic(JSON.stringify({checked,impossible}));
});
test('more uncertainty cannot tighten the bounds; a complete linkage never proves an effect',()=>{
  const example={exposures:[0,1],results:[0,1]};
  const narrow=effectEnvelope({...example,allowed:[[true,false],[false,true]]});
  const wide=effectEnvelope({...example,allowed:[[true,true],[true,true]]});
  assert.deepEqual(narrow.range,[0,1]);
  assert.deepEqual(wide.range,[-1,1]);
  assert.deepEqual(effectEnvelope({...example,allowed:[[true,true],[true,true]],truncated:true}).range,[-1,1]);
});
test('choose an authorized distinguishing source and abstain when all may be missing',()=>{
  const worlds=[{answer:'early',outcomes:{clock:['1'],title:['x'],private:[1],maybe:[1,null]}},
   {answer:'late',outcomes:{clock:['2'],title:['x'],private:[2],maybe:[2,null]}}];
  const reads=[{id:'private',cost:.1,allowed:false},{id:'clock',cost:2,allowed:true},
    {id:'title',cost:1,allowed:true},{id:'maybe',cost:1,allowed:true}];
  assert.deepEqual(nextRead(worlds,reads),{id:'clock',cost:2,gain:1,worst:1});
  assert.equal(nextRead(worlds,reads.filter(x=>x.id!=='clock')),null);
  assert.equal(nextRead([...worlds,worlds[0]],reads).gain,1);
});
test('side notes preserve every byte, repeated copies do not vote, and surface matching cannot merge',()=>{
  const a={id:'r1',source:'book-A',ptr:'record:1',rank:0,score:.94,body:'雨天方案',allowed:true,action:'签到',root:'a'};
  const b={id:'r2',source:'book-B',ptr:'record:1',rank:1,score:.93,body:'签收',allowed:true,action:'签到',root:'b'};
  const m=freeze({mentions:[a,b]});
  const frozen=JSON.stringify(m);
  const q=[{left:'r1',right:'r2'}];
  const first=annotateSidecar(m,q);
  assert.equal(first.annotations[0].identity,'unresolved');
  assert.deepEqual(annotateSidecar(m,q),first);
  assert.deepEqual(localFrontier({action:'签到'},[a,b,a,{...b,root:'c',allowed:false}]).front,['a','b']);
  assert.deepEqual(localFrontier({action:'签到'},[a,{...a,action:'开场'}]).inconsistentCopies,['a']);
  assert.equal(JSON.stringify(m),frozen);
});

test('unlabelled quotes suggest roles but do not authorize a merge',()=>{
  const quote=(ref,text)=>({ref,text,allowed:true});
  const a=quote('A','林舟把样片交给唐禾。'), b=quote('B','唐禾收到了林舟交来的样片。');
  const c=quote('C','唐禾把样片交给林舟。');
  const result=inspectPair(a,b);
  assert.equal(result.identity,'unresolved');
  assert.equal(result.roleStatus,'compatible-only');
  assert.deepEqual(result.shared,['action','agent','object','recipient']);
  const meta=new Map(['A','B','C'].map(ref=>[ref,{atom:key('archive','one')}]));
  assert.equal(inspectPair(a,b,meta).identity,'same');
  assert.equal(inspectPair(a,c,meta).identity,'same');
  assert.equal(inspectPair(a,c,meta).roleStatus,'claim-conflict');
  assert.deepEqual(inspectPair(a,c,meta).opposed,['agent','recipient']);
  assert.equal(inspectPair(a,{...b,allowed:false}).state,'not-in-scope');
  for(const s of ['林舟计划把样片交给唐禾。','他把样片交给唐禾。','林舟没有把样片交给唐禾。','林舟把样片交给谁？'])
    assert.equal(proposeTransfer(s),null);
});

test('clock offsets are shared per device and are never assumed synchronized', t=>{
  let cases=0;
  for(const lag of [-3,-1,0,1,3]){
    for(const err of [0,1,3,4]){
      for(const sameClock of [true,false]){
        const mentions=[rec('a',10,10,{clock:'desk'}),rec('b',10+lag,10+lag,{clock:sameClock?'desk':'phone'})];
        const g=compileWorlds({mentions,clockOffsets:{desk:[-err,err],phone:[-err,err]}});
        const values=[];
        for(let x=-err;x<=err;x++)for(let y=-err;y<=err;y++){
          if(sameClock&&x!==y)continue;
          values.push(lag+y-x);
        }
        const [lo,hi]=[Math.min(...values),Math.max(...values)];
        assert.deepEqual(g.compare('a','b').lag,[lo,hi]);cases++;
        const noSync=compileWorlds({mentions});
        assert.deepEqual(noSync.compare('a','b').lag,sameClock?[lag,lag]:[null,null]);
      }
    }
  }
  t.diagnostic(JSON.stringify({clockChecks:cases}));
  const bad=annotateSidecar({mentions:[{id:'a',clock:''}]},[]);
  assert.equal(bad.scope,'invalid-observations');
  assert.deepEqual(bad.annotations,[]);
});

test('batch order cannot manufacture equivalence, even with quoted identifiers or denied records',()=>{
  const inputs=freeze([{ref:'a',text:'苏禾把样片交给李舟。',allowed:true},
    {ref:'b',text:'李舟收到苏禾交来的样片。',allowed:true},
    {ref:'c',text:'编号#2，我猜还是同一件事。',allowed:true}]);
  const open=inspectBatch(inputs);
  assert.equal(open.pairs.length,3);
  assert(open.pairs.every(p=>p.identity==='unresolved'));
  assert.equal(inspectBatch(inputs,new Map(),{limit:2}).state,'incomplete');
  const secret={ref:'no',allowed:false,get text(){throw Error('must not be read')}};
  assert.equal(inspectBatch([...inputs,secret]).state,'not-in-scope');
  const meta=new Map([['a',{atom:key('receipts','2')}],['b',{atom:key('receipts','2')}]]);
  for(const perm of perms([0,1,2])){
    const {pairs}=inspectBatch(perm.map(i=>inputs[i]),meta);
    for(const pair of pairs)assert.equal(pair.identity,[pair.left,pair.right].includes('c')?'unresolved':'same');
  }
});
test('a zero amount, explicit false and no known role are distinct',()=>{
  const graph=compileWorlds({mentions:[{id:'a'}]});
  for(const value of [false,0,'0']){
    const claim={root:'first',mention:'a',role:'amount',status:'asserted',value};
    assert.equal(projectRole(graph,'a','amount',[claim]).value,value);
    assert.equal(projectRole(graph,'a','other',[claim]).state,'unresolved');
  }
});

test('surface order, grammatical cause and actual intervention remain separate',()=>{
  const parse=text=>proposedEdge({text,allowed:true,speaker:'scheduler'});
  const expected={from:'回滚',to:'恢复',type:'speaker-cause'};
  for(const q of ['回滚导致服务恢复。','服务恢复是因为回滚。','因为回滚，所以服务恢复。','服务恢复归因于回滚。']){
    assert.deepEqual(parse(q).reported,expected);
    assert.equal(parse(q).causalEffect,'unidentified');
  }
  for(const q of ['服务恢复之前先回滚。','先回滚再恢复。','回滚后服务恢复。'])
    assert.deepEqual(parse(q).reported,{...expected,type:'speaker-before'});
  for(const q of ['没有证据表明回滚导致恢复。','是不是因为回滚才恢复？','可能是回滚导致恢复。','先回滚再切换最后恢复。','“回滚导致恢复”是错误说法。'])
    assert.equal(parse(q).reported,null);
});

test('the same calibration governs individual and batch inspections',()=>{
  const a=freeze({ref:'a',text:'林舟把样片交给唐禾。',allowed:true});
  const b=freeze({ref:'b',text:'唐禾收到了林舟交来的样片。',allowed:true});
  const checkedTime=freeze({clockOffsets:{phone:[-1,1]}});
  for(const atom of [undefined,key('desk','distinct-identifier')]){
    const meta=new Map([['a',freeze(rec('a',0,0,{atom}))],['b',freeze(rec('b',2,2,{atom,clock:'phone'}))]]);
    const loose=inspectPair(a,b,meta);
    assert.equal(loose.identity,atom?'same':'unresolved');
    const both=inspectBatch([a,b],meta,checkedTime),one=inspectPair(a,b,meta,checkedTime);
    assert.equal(both.state,one.state);
    if(atom){
      assert.equal(one.state,'time-conflict');
      assert.equal(one.identity,'unresolved');
      assert.deepEqual(both.pairs,[]);
    }else{
      assert.equal(one.identity,'different');
      assert.equal(one.order,'before');
      assert.deepEqual(one.lag,[1,3]);
      assert.deepEqual(both.pairs[0].lag,one.lag);
    }
    assert.equal(inspectPair(a,b,meta,{truncated:true}).identity,'unresolved');
  }
});

test('constructive alternatives respect clock calibrations and share no mutable state',()=>{
  const a=rec('a',0,0,{episode:key('stage','A')});
  const b=rec('b',2,2,{clock:'phone',episode:key('stage','A')});
  const g=compileWorlds({mentions:[a,b],clockOffsets:{phone:[-3,3]}});
  const cases=g.examples('a','b',{preferLag:2});
  assert.deepEqual(cases.together.events.map(x=>[x.event,x.time]),[[1,0],[1,0]]);
  assert.deepEqual(cases.apart.events.map(x=>[x.event,x.time]),[[1,0],[2,2]]);
  assert.equal(cases.together.clocks[0].offset,-2);
  assert.equal(cases.apart.clocks[0].offset,0);
  cases.together.events[0].time=-2;
  a.id='changed';a.episode.key='B';
  assert.equal(g.compare('a','b').sameEpisode,true);
  const fresh=g.examples('a','b');
  assert.deepEqual(fresh.together.events[0],{ref:'a',event:1,time:0});
  const loose=compileWorlds({mentions:[{id:'h',clock:'h'},{id:'t',clock:'t'}]});
  const witness=loose.examples('h','t',{preferLag:-13});
  assert.equal(witness.apart.events[1].time-witness.apart.events[0].time,-13);
  assert.equal(witness.together.events[1].time-witness.together.events[0].time,0);
});

test('a plan, a negated outcome or an unsupported paraphrase must not invent an event',()=>{
  const parse=text=>proposedEdge({text,allowed:true});
  for(const line of ['重启后服务没有恢复。','重启后服务未恢复。','计划先回滚再恢复。','回滚不会导致恢复。','服务没恢复是因为回滚。']){
    assert.equal(parse(line).reported,null);
    assert.equal(parse(line).causalEffect,'unidentified');
  }
  assert.deepEqual(proposeTransfer('林舟把样片交给了唐禾。'),proposeTransfer('唐禾收到林舟交来的样片。'));
});
