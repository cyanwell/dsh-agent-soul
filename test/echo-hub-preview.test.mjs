import test from 'node:test';
import assert from 'node:assert/strict';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import {mkdtempSync,readFileSync,rmSync,existsSync,mkdirSync,writeFileSync} from 'node:fs';
import {inspectLocalKit} from '../src/harness/wanwo-kit.mjs';
import {memoryLayers,inspectEvidence,memoryOverview,compareMemoryTrials} from '../src/memory/echo-hub.mjs';
import {createEchoMemoryKernel} from '../src/memory/echo-kernel.mjs';
import {contextStamp, createContextScope,usableAnchors} from '../src/memory/echo-context-scheduler.mjs';
import {reviewEvolution,moduleSet} from '../src/harness/wanwo-workflow.mjs';
import {classifyHttp} from '../src/security/write-manifest.mjs';
import {createServer} from '../src/web/server.mjs';
import {SessionStore} from '../src/session/store.mjs';
import {DEFAULTS} from '../src/config.mjs';

test('All 12 screens have exactly one owner and all module dependencies are resolved',()=>{
  const source=readFileSync(new URL('../src/web/echo.html',import.meta.url),'utf8');
  const ids=memoryLayers.flatMap(x=>x.tabs);
  assert.equal(ids.length,new Set(ids).size);
  assert.deepEqual([...source.matchAll(/data-tab="(\w+)"/g)].map(m=>m[1]).sort(),[...ids].sort());
  for(const id of ids)assert.ok(source.includes('id="panel-'+id+'"'));
  const paper=moduleSet([],['paper']);
  assert.ok(paper.indexOf('kb')>=0&&paper.indexOf('kb')<paper.indexOf('autoloop'));
  assert.ok(paper.indexOf('autoloop')<paper.indexOf('paper'));
  assert.equal(classifyHttp('GET','/api/echo/workspace').verdict,'read');
  assert.equal(classifyHttp('POST','/api/echo/workspace').verdict,'read');
  assert.equal(classifyHttp('POST','/api/onechat').verdict,'write');
});
test('Health path is count-only and remains available without opening a vector, ledger or log store',async()=>{
  const k=createEchoMemoryKernel({readonly:true,resolveMetaPath:()=>null,enableVector:false});
  try{
    const summary=memoryOverview({kernel:k,context:()=>{throw Error('offline');}});
    assert.equal(summary.ports.context,true);
    assert.equal(summary.process.totalRecalls,0);
    assert.equal(summary.workspace.topics,null);
    assert.equal(summary.latest.elapsedMs,null);
    const clean=memoryOverview({kernel:{getStatus:()=>({counters:{totalRecalls:3,fullText:'private'},
      latestTrace:{queryPreview:'private',returnedPtrs:['private'],returnedCount:0,elapsedMs:5}})}});
    assert.equal(clean.process.totalRecalls,3);assert.equal(clean.latest.returnedCount,0);
    assert.equal(JSON.stringify(clean).includes('private'),false);
    assert.equal(memoryOverview().process.totalRecalls,null);
  }finally{await k.close?.();}
});
const row=(seq,text,extra={})=>({seq,t:100+seq,type:'user',text,...extra});
const claim=(seq,key,from,extra={})=>row(seq,key+' 原文',{contextEvidence:{key,from,...extra}});
test('Corrections, withdrawn replacements and missing parents never promote an older value',()=>{
  const old=claim(1,'port',1),head=claim(2,'port',10,{until:12}),child=claim(3,'service',11,{parents:[2]});
  const pick=at=>usableAnchors([old,head,child],{at}).map(f=>f.seq);
  assert.deepEqual(pick(9),[1]);assert.deepEqual(pick(10),[2]);
  assert.deepEqual(pick(11),[2,3]);assert.deepEqual(pick(12),[]);
  assert.deepEqual(usableAnchors([old,{...head,revoked:true},child],{at:11}),[]);
  assert.deepEqual(usableAnchors([old,head,child,claim(4,'port',10)],{at:11}),[]);
  assert.deepEqual(usableAnchors([old,row(2,'撤回 #seq=1'),row(3,'撤销 #seq=2')]),[]);
  assert.deepEqual(usableAnchors([old,row(2,'撤回 #seq=1',{automated:true})]),[old]);
});
test('Suggesting cannot attach anything. The selected child and its upstream quote are indivisible',()=>{
  const a={id:'a',sessionId:'s_a',identity:'local',title:'云南旅行'};
  const b={id:'b',sessionId:'s_b',identity:'local',title:'材料清单'};
  const rows=[row(1,'云南旅行第三天住大理。',{contextEvidence:{key:'place',from:1}}),
    row(2,'云南旅行第三天去洱海。',{contextEvidence:{key:'plan',from:2,parents:[1]}})];
  const ports={lookup:id=>id==='a'?a:null,readFrames:()=>rows,topicId:'b'};
  const scoped=createContextScope();scoped.index.update(a);scoped.index.update(b);
  const p=scoped.propose('云南旅行第三天住哪里？',{...ports,index:scoped.index});
  assert.ok(p.items.length);assert.equal(p.consumed,0);assert.equal(p.grantsPermission,false);
  assert.ok(p.items.every(r=>r.topic==='a'));
  const refs=rows.map(f=>({topic:'a',seq:f.seq,stamp:contextStamp(a,f)}));
  assert.equal(scoped.schedule(refs.slice(1),ports).ok,false);
  assert.equal(scoped.schedule(refs,ports).ok,true);
  assert.equal(scoped.schedule(refs,{...ports,budget:1}).ok,false);
  rows[0].revoked=true;assert.equal(scoped.schedule(refs,ports).ok,false);
});
test('Evidence and trial previews separate topic relevance, quality and permission',()=>{
  const a=inspectEvidence({query:'为什么会议改期？',passage:'会议改到了周五。'});
  assert.equal(a.automaticDelivery,false);assert.equal(a.proven,false);
  assert.throws(()=>inspectEvidence({query:'?',passage:'  '}));
  const pairs=[{cluster:'a',domain:'数字',before:.7,after:.9},{cluster:'b',domain:'因果',before:.8,after:.6}];
  const report=compareMemoryTrials({pairs},reviewEvolution);
  assert.equal(report.applied,false);assert.equal(report.status,'provisional');assert.equal(report.regressions,1);
  assert.equal(report.grantsPermission,false);
  for(const p of [[],[...pairs,pairs[0]],[{...pairs[0],before:-3}],[{...pairs[0],after:null}]])
    assert.throws(()=>compareMemoryTrials({pairs:p},reviewEvolution));
});
test('Two Web services use their own kernel, no shared state, no private text and no startup mutations',async t=>{
  async function open(id){
    const dir=mkdtempSync(join(tmpdir(),'ags-eh-'));
    const cfg=structuredClone(DEFAULTS);cfg.dataDir=dir;cfg.workspace=dir;cfg.quiet=true;
    cfg.__managedTemp=true;cfg.memory={...cfg.memory,libraryDir:dir};cfg.soul={root:''};
    const store=new SessionStore(dir),llm={ready:()=>false};
    const kernel={createContextScope,getStatus:()=>({counters:{totalRecalls:id},latestTrace:{query:'forbidden',elapsedMs:null}})};
    const srv=createServer({config:cfg,store,loop:{llm},llm,echoKernel:kernel});
    await new Promise(r=>srv.listen(0,'127.0.0.1',r));
    t.after(async()=>{srv.closeAllConnections();await new Promise(r=>srv.close(r));store.closeAll();
      rmSync(dir,{recursive:true,force:true,maxRetries:4});});
    const base='http://127.0.0.1:'+srv.address().port;
    const token=readFileSync(join(dir,'token.txt'),'utf8').trim();
    return {dir,token,req:(path,body,auth=true)=>fetch(base+path,{headers:auth?{'X-Soul-Token':token,'Content-Type':'application/json'}:{},
      ...(body?{method:'POST',body:JSON.stringify(body)}:{})})};
  }
  const services=[await open(4),await open(9)];
  for(const [i,sv] of services.entries()){
    const route='/api/echo/workspace';
    const reply=await sv.req(route),state=await reply.json();
    assert.equal(reply.status,200);assert.equal(state.process.totalRecalls,[4,9][i]);
    assert.ok(!JSON.stringify(state).includes('forbidden'));
    assert.ok(!existsSync(join(sv.dir,'onechat')));
    const cfg=await (await sv.req('/api/config')).json();
    const fields=cfg.groups.flatMap(g=>g.fields);
    const backend=fields.find(f=>f.key==='ledger.backend');
    assert.equal(backend.readOnly,true);assert.equal(backend.value,'sqlite');
    assert.equal(backend.hotReload,false);assert.equal(backend.restart,true);
    assert.equal(cfg.stats.restart,fields.filter(f=>f.restart&&!f.readOnly&&f.wired!==false).length);
    const change=await sv.req('/api/config',{patch:{'ledger.backend':'jsonl','ledger.enabled':false}});
    assert.equal(change.status,400);
    const rejected=await change.json();
    assert.equal(rejected.wrote,false);
    assert.ok(rejected.errors.some(e=>e.field==='ledger.backend'));
    for(const url of [route,'/api/onechat']){
      assert.ok([401,403].includes((await sv.req(url,null,false)).status));
      assert.ok([401,403].includes((await sv.req(url+'?token=untrusted',null,true)).status));
    }
    assert.equal((await sv.req(route,{action:'inspect',query:'会议',passage:'会议改期。'})).status,200);
    const catalog=await (await sv.req(route+'?workflow=1')).json();
    assert.equal(catalog.project.state,'no_catalog');
    assert.equal(catalog.modules.length,18);
    assert.equal(catalog.project.entries.length,0);
    const study={action:'study',blocks:[{cluster:'a',S:0.1,h:0}]};
    const small=await (await sv.req(route,study)).json();
    assert.equal(small.report.status,'provisional');
    assert.equal(small.report.highestPassedGate,'NONE');
    assert.equal(small.report.applied,false);
    assert.equal((await sv.req(route,study,false)).status,401);
    assert.equal((await sv.req(route,{...study,blocks:[...study.blocks,...study.blocks]})).status,400);
    assert.equal((await sv.req(route,{action:'activate'})).status,400);
    assert.equal((await sv.req('/api/onechat',{action:'send',text:'测试',requestId:'no-spend'})).status,503);
    assert.ok(!existsSync(join(sv.dir,'onechat')));
  }
});
test('Project readiness checks local descriptions, transitive dependencies and configuration without executing the kit',async t=>{
  const dir=mkdtempSync(join(tmpdir(),'as-ui-kit-'));
  t.after(()=>rmSync(dir,{recursive:true,force:true,maxRetries:3}));
  assert.equal((await inspectLocalKit(dir)).state,'no_catalog');
  assert.equal((await inspectLocalKit('relative')).state,'not_configured');
  const write=(file,value)=>writeFileSync(file,JSON.stringify(value));
  const project={modules:{}};
  const {workflow}=await import('../src/harness/wanwo-workflow.mjs');
  for(const {id,version} of workflow.catalog){
    project.modules[id]={version,config:{sensitive:'not-to-return'}};
    const folder=join(dir,'modules',id);mkdirSync(folder,{recursive:true});
    write(join(folder,'module.json'),{name:id,version,required:id==='collab'?['member']:[]});
  }
  const config=join(dir,'project.json');
  write(config,project);
  const ready=await inspectLocalKit(dir);
  assert.equal(ready.matched,18);
  assert(ready.entries.find(x=>x.id==='collab').needsConfiguration);
  assert(!JSON.stringify(ready).includes('not-to-return'));
  assert.equal(ready.grantsPermission,false);
  project.modules.kb.version='older';write(config,project);
  const invalid=await inspectLocalKit(dir);
  assert.equal(invalid.entries.find(x=>x.id==='kb').state,'different');
  assert.equal(invalid.entries.find(x=>x.id==='coscientist').state,'incomplete');
  writeFileSync(config,' '.repeat(262145));
  assert.equal((await inspectLocalKit(dir)).matched,0);
});
