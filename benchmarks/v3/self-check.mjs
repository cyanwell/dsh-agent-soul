import fs from 'node:fs';
import path from 'node:path';
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import { root,here,parse,main,cli,read,json } from './io.mjs';
import { validate,release } from './validate-benchmark-v3.mjs';
import { round,frontier,rank,website } from './standard.mjs';
import { plan,grade,classify,regex16,governance } from './cases.mjs';
import { run,exercise } from './run-unified-bench.mjs';
import { artifacts } from './pareto-radar-v3.mjs';

export async function selfCheck(){
  const base=release(),v=validate(base);
  const get=(type,id)=>v.boards.find(b=>b.type===type&&b.scope==='live').rows.find(r=>r.id===id).metrics;
  const flagship='echo-v401-flagship',fast='echo-v401-fast',dsb='echo-v401-dsb-2050';
  assert.deepEqual(v.boards.find(b=>b.id==='hive-401').rows.map(r=>r.rank),[1,1,3]);
  assert.equal(round(get('hive',fast).attainment),99.42);
  assert.equal(round(get('hive',fast).A.attainment,1),100.2);
  assert.deepEqual([flagship,fast].map(id=>{
    const m=get('paired',id);
    return [m.valid,m.ok,m.commonN,m.commonOk,m.fullOk,round(m.deltaPp,1),m.upstream,m.safety];
  }),[[491,396,92,77,75,2.2,9,0],[489,398,92,76,75,1.1,11,0]]);
  assert.equal(round(get('core',dsb).j),78.05);
  assert.equal(get('core',dsb).regex,null);
  assert.equal(get('core',flagship).cat5.fp,1);
  assert.equal(round(get('golden',flagship).falseAbstain),17.19);
  assert.deepEqual(v.radar.systems.find(s=>s.id===dsb).values.slice(0,4),[null,null,null,null]);
  assert.deepEqual(rank([0,12,null,12].map((score,i)=>({score,id:'s'+i}))).map(r=>r.rank),[1,1,3,null]);
  const points=[[2,2],[3,3],[2,2],[1,0],[0,null],[2,1],[4,3]].map(([x,y],i)=>({x,y,id:i}));
  assert.deepEqual(frontier(points).map(r=>r.ids),[[3],[0,2],[1]]);
  assert.equal(regex16('It is not stated.'),true);
  assert.equal(regex16('I have an answer.'),false);
  const mutations=[
    d=>delete d.batches[0].ruler,
    d=>d.batches[0].rows[0].rank=2,
    d=>d.batches[0].rows[0].a.top1=NaN,
    d=>d.batches[0].rows[0].a.p50=Infinity,
    d=>d.batches[0].rows[0].a.top3=1,
    d=>d.batches[0].rows[0].a.score++,
    d=>d.batches[0].anchor.a--,
    d=>d.batches.find(b=>b.type==='paired').ruler='wrong-ruler',
    d=>d.batches.find(b=>b.type==='paired').rows[0].outcomes=' '.repeat(500),
    d=>d.batches.find(b=>b.type==='paired').anchor.outcomes='F'.repeat(101),
    d=>d.batches.find(b=>b.type==='core').rows[0].cat5.fp=0,
    d=>d.batches.find(b=>b.type==='core').rows[1].parts[0]++,
    d=>d.batches.find(b=>b.type==='wave').rows[0].pollutions=1,
    d=>d.batches.find(b=>b.type==='golden').rows[0].recall[0]=100,
    d=>d.batches[0].notes.shift(),
    d=>d.systems[0].name='demo'+'@'+'invalid.example',
    d=>d.systems[0].radarOverride={},
    d=>d.systems[1].id=d.systems[0].id,
    d=>d.systems.find(s=>s.id==='mem0').tier='local_zero_llm',
    d=>d.batches.find(b=>b.id==='mem0-mini').rows[1].score+=.01,
    d=>d.kind='fragment'
  ];
  for(const change of mutations){
    const bad=structuredClone(base);
    change(bad);
    assert.throws(()=>validate(bad));
  }
  const wrong=website(v).replace('"rank": 1','"rank": 2');
  assert.throws(()=>validate(base,{compiled:wrong}));
  assert.throws(()=>parse('{"x":1,"\\u0078":2}'));
  assert.throws(()=>parse('{"x":NaN}'));
  assert.equal(classify({choices:[{finish_reason:'content_filter'}]}),'F');
  assert.equal(classify({error:{code:'content_policy_violation'}}),'F');
  assert.equal(classify({status:502,upstreamFiltered:true}),'U');
  assert.throws(()=>classify({status:502}));
  const t={track:'longmemeval',part:'all',mode:'fast',i:1};
  for(const pred of ['',null,undefined,'   ','\u200b','HTTP 502 error'])
    assert.throws(()=>grade(t,{...exercise(t),pred}));
  assert.throws(()=>grade(t,{...exercise(t),judgeFailed:true}));
  assert.equal(grade(t,{...exercise(t),pred:'',finish_reason:'content_filter'}).excluded,'F');
  assert.equal(grade({track:'hive',mode:'oracle'},{pred:false,gold:false}).correct,true);
  const all=await run(['--track=all','--mode=both','--dry-run']);
  assert.equal(all.total,11991);
  assert.throws(()=>validate(all.fragment));
  const f=artifacts(base);
  for(const name of ['porcelain','void']){
    const svg=f['panorama-'+name+'.svg'];
    assert.ok(f['panorama-'+name+'.html'].includes(svg));
    assert.ok(svg.includes('<polyline'));
    const partial=svg.split('data-radar="'+dsb+'">')[1].split('</g>')[0];
    assert.ok(!partial.includes('<polygon'));
    assert.equal(partial.match(/<circle/g).length,2);
  }

  // Keep all smoke-test I/O inside the kit, including short-lived invalid examples.
  const dir=fs.mkdtempSync(here('.check-')),file=n=>path.join(dir,n);
  try{
    const bad=structuredClone(base);bad.batches[0].anchor.a--;
    fs.writeFileSync(file('bad.json'),JSON.stringify(bad));
    const child=spawnSync(process.execPath,[here('validate-benchmark-v3.mjs'),file('bad.json')],{encoding:'utf8',windowsHide:true});
    assert.equal(child.status,1);
    assert.match(child.stderr,/FAIL/);
    const args=['--track=golden','--mode=fast','--batch=smoke','--ruler=demo','--out='+dir];
    const bank=plan(['golden'],['fast']).map(t=>({...t,...exercise(t)}));
    const input=file('input.jsonl');
    fs.writeFileSync(input,bank.map(row=>JSON.stringify(row)).join('\n'));
    const local={boundaries:[{common:9,previous:10}],requests:2,roundTrips:[true],implicitWrites:[false],injectedLeaks:[true],cloudCalls:0,remoteBytes:0};
    assert.equal(governance(local).prefix,90);
    assert.throws(()=>governance({...local,implicitWrites:[true]}));
    assert.throws(()=>governance({...local,remoteBytes:1}));
    assert.throws(()=>governance({...local,injectedLeaks:[false]}));
    fs.writeFileSync(file('governance.json'),JSON.stringify(local));
    const opts=[...args,'--input='+input,'--governance='+file('governance.json')];
    const first=await run(opts), repeat=await run(opts);
    assert.equal(first.total,80);
    assert.equal(repeat.resumed,80);
    assert.deepEqual(repeat.fragment,first.fragment);
    validate(json(file('unified-results.v3.json')),{fragment:true});
    const raw=read(file('answers.jsonl'));
    assert.doesNotMatch(raw,/pred|expected|ranked|retrieval/);
    fs.appendFileSync(file('answers.jsonl'),raw.split('\n')[0]+'\n');
    await assert.rejects(run(opts),/缓存/);
    await assert.rejects(run(opts.map(x=>x==='--batch=smoke'?'--batch=other':x)),/批次/);
    const adapter=file('demo.mjs');
    fs.writeFileSync(adapter,`let first=true;
export function evaluate({i,part}){
  if (i===3 && first){first=false;return {pred:' '}}
  return {pred:'ok',abstained:part==='negative',ranked:part==='negative'?[]:['a'],expected:['a'],forbidden:['b'],ms:1}
}`);
    const recovery=[...args.slice(0,-1),'--adapter='+adapter,'--out='+file('resume')];
    await assert.rejects(run(recovery),/空答/);
    assert.equal(read(file('resume/answers.jsonl')).trim().split('\n').length,3);
    assert.equal((await run(recovery)).resumed,3);
  }finally{
    const resolved=fs.realpathSync(dir);
    assert.equal(path.dirname(resolved),fs.realpathSync(root));
    assert.ok(path.basename(resolved).startsWith('.check-'));
    fs.rmSync(resolved,{recursive:true});
  }
  console.log('OK  '+mutations.length+' 次篡改拦截 · 错数 exit 1 · 图形、空答、缓存恢复、全赛道演练通过');
}
if(main(import.meta.url))cli(selfCheck);
