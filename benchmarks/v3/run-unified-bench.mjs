import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { parseArgs } from 'node:util';
import { tracks, modes, plan, key, grade, summarize } from './cases.mjs';
import { cli, main, parse, hash, canonical, pretty, here, read, atomic, requireThat as check } from './io.mjs';
import { validate, privacy } from './validate-benchmark-v3.mjs';

// Synthetic regression inputs only. No paid API calls or historical answers.
export function exercise(t){
  const {track,part,i,mode}=t, ms=4+i%6;
  if(track==='golden')return {pred:'retrieval',ranked:part==='negative'?[]:['new'],expected:['new'],forbidden:['old'],abstained:part==='negative',ms};
  if(track==='hive')return {pred:i%2===0,gold:i%2===0,rank:1,preRank:1,chars:6,ms,abstained:false};
  if(track==='longmemeval')return {pred:'demo',correct:i%7!==0,abs:i<30,ms,tokens:mode==='full'?124000:8000,fullTokens:124000};
  return {pred:part==='cat5'?'not stated':'demo',correct:i%8!==0,honestRefusal:true,adoptedTrap:false,direct:false,
    tokens:mode==='full'?28000:2000,ms,crag:false};
}

function lines(file){
  if(!fs.existsSync(file))return [];
  return read(file).split(/\r?\n/).filter(s=>s.trim()).map(parse);
}
export async function run(args){
  const {values:v}=parseArgs({args,strict:true,options:{
    track:{type:'string',default:'all'},mode:{type:'string',default:'both'},out:{type:'string'},
    'dry-run':{type:'boolean'},adapter:{type:'string'},input:{type:'string'},ruler:{type:'string'},batch:{type:'string'},governance:{type:'string'}
  }});
  const dry=!!v['dry-run'];
  check(tracks.includes(v.track)||v.track==='all','未知赛道');
  check(modes.includes(v.mode)||v.mode==='both','未知模式');
  const selected=v.track==='all'?tracks:[v.track], arms=v.mode==='both'?modes:[v.mode];
  const tasks=plan(selected,arms), expected=new Set(tasks.map(key));
  check(!v.governance||(!dry&&selected.includes('golden')),'治理回放仅供 golden 或 all 实跑');
  const local=v.governance?parse(read(v.governance)):null;
  if(v.governance)check(local&&typeof local==='object','治理输入无效');
  const out=path.resolve(v.out??here('runs/'+v.track+'-'+v.mode));
  const ruler=dry?'synthetic-demo':v.ruler, batch=dry?'demo':v.batch;
  check(dry?!v.input&&!v.adapter:Boolean(v.input)!==Boolean(v.adapter),'实跑须指定 --input 或 --adapter，两者互斥。演练不读取外部数据。');
  check(typeof ruler==='string'&&/^[a-zA-Z0-9][a-zA-Z0-9./_-]{0,79}$/.test(ruler)&&/^[A-Za-z0-9.-]{1,64}$/.test(batch??''),'实跑需传入 --ruler 和 --batch，使用公开短标识');
  privacy([ruler,batch]);
  let evaluate=exercise, source='synthetic';
  if(!dry){
    source=hash(fs.readFileSync(v.adapter??v.input));
    if(v.adapter){
      const mod=await import(pathToFileURL(path.resolve(v.adapter)).href);
      check(typeof mod.evaluate==='function','适配器缺少 evaluate');
      if(mod.fingerprint)source=hash(source+mod.fingerprint);
      evaluate=mod.evaluate;
    }else{
      const inputs=new Map();
      for(const row of lines(v.input)){
        const k=key(row);
        check(expected.has(k)&&!inputs.has(k),'输入含重复、未知或非本次计划的任务');
        inputs.set(k,row);
      }
      evaluate=t=>inputs.get(key(t));
    }
  }
  const runId=hash(canonical({selected,arms,ruler,batch,source,local,engine:hash(read(here('cases.mjs'))+read(here('run-unified-bench.mjs'))+read(here('standard.mjs')))}));
  const files=['answers.jsonl','exclusions.jsonl'].map(n=>path.join(out,n));
  const memo=new Map(), rows=new Map(), result=path.join(out,'unified-results.v3.json');
  const seal=(k,val)=>hash(canonical([runId,k,val]));
  let rejected=0,excluded=0;
  if(!dry){
    fs.mkdirSync(out,{recursive:true});
    const idFile=path.join(out,'run.sha256');
    if(fs.existsSync(idFile))check(read(idFile).trim()===runId,'批次、模型、输入或程序有变，请使用独立输出目录');
    else {
      check(![result,...files].some(f=>fs.existsSync(f)),'输出目录已有其他数据');
      fs.writeFileSync(idFile,runId+'\n',{flag:'wx'});
    }
    for(const [i,file] of files.entries()){
      for(const rec of lines(file)){
        const {task,value,digest}=rec;
        check(Object.keys(rec).length===3&&expected.has(task)&&!memo.has(task)&&digest===seal(task,value)&&
          Number(!!value.excluded)===i&&!Object.hasOwn(value,'pred')&&(!i||['F','U'].includes(value.excluded)),'缓存损坏、重复或批次冲突');
        privacy(value);
        memo.set(task,value);
      }
    }
  }
  const resumed=memo.size;
  for(const t of tasks){
    const k=key(t);
    let value=memo.get(k);
    if(!value){
      let r;
      try {r=await evaluate(Object.freeze({...t,batch,ruler}));}
      catch{throw new Error(k+' 适配器失败，已保留完成项');}
      try {value=grade(t,r);}
      catch(e){rejected++;throw new Error(k+' '+e.message);}
      privacy(value);
      if(!dry){
        const rec={task:k,value,digest:seal(k,value)};
        fs.appendFileSync(files[Number(!!value.excluded)],JSON.stringify(rec)+'\n','utf8');
      }
    }
    if(value.excluded)excluded++;
    const part=[t.track,t.mode,t.part].join('/');
    if(!rows.has(part))rows.set(part,[]);
    rows.get(part)[t.i]=value;
  }
  const fragment=summarize({selected,arms,rows,ruler,local,digest:runId,kind:dry?'dry-run':'fragment'});
  const view=validate(fragment,{fragment:true});
  if(!dry)atomic(result,pretty(fragment));
  return {fragment,view,resumed,excluded,rejected,total:tasks.length};
}
if(main(import.meta.url))cli(async()=>{
  const r=await run(process.argv.slice(2));
  console.log('OK 12/12 · '+r.fragment.kind+' · '+r.total+' tasks · resume '+r.resumed+' · exclusions '+r.excluded+' · rejected '+r.rejected);
  console.log(r.fragment.kind==='dry-run'?'合成流程自检，未调用模型、未写缓存或成绩。':'候选片段已通过校验 · unified-results.v3.json · 不可直接发布');
});
