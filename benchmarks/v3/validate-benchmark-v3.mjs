import fs from 'node:fs';
import { inflateRawSync } from 'node:zlib';
import { isDeepStrictEqual as same } from 'node:util';
import { cli, main, here, read, json, canonical, hash, requireThat as check } from './io.mjs';
import { model, rank, website, slice, matched, measure, finite, ratio, round } from './standard.mjs';

const doc='unified-results.v3.json', schemaDoc='unified-results.v3.schema.json', kitZip='agentsoul-benchmark-kit-v3.zip';
function readZipEntry(zipPath,targetName){
  const buf=fs.readFileSync(zipPath);
  let eocd=-1;
  for(let i=buf.length-22;i>=Math.max(0,buf.length-65557);i--){
    if(buf.readUInt32LE(i)===0x06054b50){eocd=i;break;}
  }
  check(eocd>=0,'ZIP 缺少 EOCD 记录');
  const cdCount=buf.readUInt16LE(eocd+10);
  let off=buf.readUInt32LE(eocd+16);
  for(let idx=0;idx<cdCount;idx++){
    check(buf.readUInt32LE(off)===0x02014b50,'ZIP 中央目录损坏');
    const method=buf.readUInt16LE(off+10);
    const compSize=buf.readUInt32LE(off+20);
    const nameLen=buf.readUInt16LE(off+28);
    const extraLen=buf.readUInt16LE(off+30);
    const commentLen=buf.readUInt16LE(off+32);
    const localOff=buf.readUInt32LE(off+42);
    const name=buf.subarray(off+46,off+46+nameLen).toString('utf8');
    off+=46+nameLen+extraLen+commentLen;
    if(name!==targetName)continue;
    check(buf.readUInt32LE(localOff)===0x04034b50,'ZIP 本地头损坏');
    const lNameLen=buf.readUInt16LE(localOff+26);
    const lExtraLen=buf.readUInt16LE(localOff+28);
    const dataStart=localOff+30+lNameLen+lExtraLen;
    const raw=buf.subarray(dataStart,dataStart+compSize);
    return method===0?raw:method===8?inflateRawSync(raw):(()=>{throw new Error('不支持的 ZIP 压缩方式 '+method);})();
  }
  throw new Error('ZIP 内缺失 '+targetName);
}
const seals=Object.fromEntries(read(here('reviewed-v3.sha256')).trim().split(/\r?\n/).map(x=>x.trim().split(/\s+/).reverse()));
const schema=json(here(schemaDoc));
const unique=a=>a.length===new Set(a).size;
const ids=r=>r.ids??[r.id];
const isHit=(n,max)=>Number.isInteger(n)&&n>=0&&n<=max;
function visit(v,fn){
  fn(v);
  if(v && typeof v==='object') for(const [k,x] of Object.entries(v)){fn(k);visit(x,fn);}
}

// Implements the complete keyword set used in the pinned JSON Schema (Draft 2020-12).
function schemaCheck(v,s=schema,p='$'){
  if(s.$ref) return schemaCheck(v,schema.$defs[s.$ref.split('/').at(-1)],p);
  const fail=ok=>check(ok,'Schema '+p);
  if(s.oneOf){
    const options=s.oneOf.filter(o=>schema.$defs[o.$ref.split('/').at(-1)].properties.type.const===v?.type);
    fail(options.length===1);
    return schemaCheck(v,options[0],p);
  }
  if(s.anyOf) return schemaCheck(v,s.anyOf[v===null?1:0],p);
  if('const' in s) return fail(v===s.const);
  if(s.enum) return fail(s.enum.includes(v));
  switch(s.type){
    case 'object':
      fail(v&&typeof v==='object'&&!Array.isArray(v)&&s.required.every(k=>Object.hasOwn(v,k))&&
        Object.keys(v).every(k=>Object.hasOwn(s.properties,k)));
      for(const [k,x] of Object.entries(v)) schemaCheck(x,s.properties[k],p+'.'+k);
      break;
    case 'array':
      fail(Array.isArray(v)&&v.length>=s.minItems&&v.length<=s.maxItems);
      v.forEach((w,i)=>schemaCheck(w,s.items,p+'['+i+']'));
      break;
    case 'number':case 'integer':
      fail(finite(v)&&v>=s.minimum&&v<=s.maximum&&(s.type!=='integer'||Number.isInteger(v)));break;
    case 'string':
      fail(typeof v==='string'&&[...v].length>=s.minLength&&[...v].length<=s.maxLength&&new RegExp(s.pattern,'u').test(v));break;
    case 'boolean':fail(typeof v==='boolean');break;
    case 'null':fail(v===null);break;
    default:throw new Error('未支持的 Schema 约束');
  }
}
const PUBLIC_BENCH_URL=/^https:\/\/(?:www\.)?(?:mem0\.ai|getzep\.com|supermemory\.ai|benchmarks\.hindsight\.vectorize\.io)(?:\/[A-Za-z0-9._~/%-]*)?$/u;
export function privacy(obj){
  visit(obj,s=>{
    if(typeof s!=='string')return;
    const subject=PUBLIC_BENCH_URL.test(s)?s.slice(8):s;
    check(!/(?:[a-z]:[\\/]|\\\\|\/(?:home|users|root|tmp|mnt|var|private|data)\/|file:|https?:\/\/|[\w.+-]+@[\w.-]+\.[a-z]{2,}|bearer\s+|sk-[\w-]{8,}|api[_-]?key|password|authorization|cookie|(?:^|\W)1[3-9]\d{9}(?:$|\W)|[\u0000-\u001f<>]|[\da-f]{8}-(?:[\da-f]{4}-){3}[\da-f]{12})/iu.test(subject)&&
      !/^(?:pred|prompt|query|question|questionId|judgeRaw|sessionId|roleText|answer|raw|secret|userId|payload|email)$/i.test(s)&&!/override/i.test(s),'出现私密内容、原始答卷、路径或覆写');
  });
}
function verifyRank(board){
  const eligible=board.rows.filter(r=>finite(r.value)&&r.ids.length===1&&!['history','vendor_2026'].includes(board.scope));
  let previous=Infinity;
  for(const row of board.rows){
    const active=eligible.length>=2&&eligible.includes(row);
    const expected=active?1+eligible.filter(t=>t.value>row.value).length:null;
    check(row.rank===expected&&row.score===(active?row.value:null),'名次或主分不符');
    check((row.score??-Infinity)<=previous,'预排序错误');
    previous=row.score??-Infinity;
  }
}
function verifyPlane(b){
  const {points,frontier}=b;
  const expected=points.filter(p=>!points.some(q=>q.x<=p.x&&q.y>=p.y&&(q.x<p.x||q.y>p.y)));
  check(frontier.every((p,i)=>!i||(frontier[i-1].x<p.x&&frontier[i-1].y<p.y)),'前沿非严格单调');
  check(same(expected.map(p=>p.id).sort(),frontier.flatMap(p=>p.ids).sort())&&frontier.every(p=>p.ids.every(id=>points.some(q=>q.id===id&&p.x===q.x&&p.y===q.y))),'非支配集错误');
  for(const p of points){
    const r=b.rows.find(r=>r.id===p.id);
    check(r?.rank>0&&p.x===r.metrics[b.cost]&&p.y===r.metrics[b.primary],'错误坐标或混入锚点');
  }
}
export function validate(data,{fragment=false,verbose=false,compiled=null,zipFile=null}={}){
  let n=0,view;
  const step=(label,fn)=>{
    const tag=String(++n).padStart(2,'0')+' '+label;
    try {fn();}catch(e){throw new Error(tag+' · '+e.message);}
    if(verbose)console.log('PASS '+tag);
  };
  const bs=data?.batches;
  step('Schema 与发布类型',()=>{
    check(hash(canonical(schema))===seals[schemaDoc],'Schema 指纹不符');
    schemaCheck(data);
    check(fragment?['fragment','dry-run'].includes(data.kind):data.kind==='release','禁止用片段或演练发布');
  });
  step('有限数值与完整计量',()=>{
    visit(data,v=>check(typeof v!=='number'||finite(v),'非有限数'));
    check(new Date(data.asOf).toISOString().slice(0,10)===data.asOf,'日期无效');
    check(unique(data.evidence.map(e=>e.file)),'证据文件重复');
    if(!fragment)check(new Set(bs.map(b=>b.track)).size===5,'缺赛道');
  });
  step('配置唯一与来源可追溯',()=>{
    const names=data.systems.map(s=>s.id),used=new Set();
    check(unique(names)&&unique(bs.map(b=>b.id)),'配置或批次重复');
    for(const b of bs){
      const members=b.rows.flatMap(ids);
      if(b.anchor?.id) members.push(b.anchor.id);
      check(unique(members)&&members.every(id=>names.includes(id)),'配置重复或未注册');
      members.forEach(id=>used.add(id));
      check(unique(b.sources)&&b.sources.every(file=>data.evidence.some(e=>e.file===file)),'来源未登记');
    }
    check(used.size===names.length,'孤立配置');
  });
  step('同批锚与量纲',()=>{
    for(const b of bs){
      const a=b.anchor,valid=(x,n)=>b.scale==='hits'?isHit(x,n):x<=100;
      if(b.type==='hive'&&a)check(valid(a.a,552)&&(a.b===null?['paper','paper_2025'].includes(b.scope)&&b.rows.every(r=>r.b===null):valid(a.b,476)),'真章上限异常');
      if(b.type==='decoyOnly')check(b.scope==='history'&&b.rows.every(r=>r.top1<=r.top3),'诱饵专项异常');
      if(b.type==='core'&&a)check(valid(a.score,1540),'全文异常');
      if(['live','run'].includes(b.scope)&&['hive','core','paired'].includes(b.type)){
        check(a&&(b.type==='paired'||b.scale==='hits'),'缺本批计数锚');
        if(b.type!=='hive')check(a.tokens>0&&a.id&&b.rows.every(r=>r.tokens>0),'缺全文输入量');
      }
      if(a?.id)check(data.systems.find(s=>s.id===a.id).role==='anchor','全文必须是本批对照');
      if(b.type==='overall'&&a)check(b.rows.every(r=>(a.n===101)===(r.slice101!=null)),'历史切片与全量混算');
    }
  });
  step('跨尺、跨批、历史与试跑隔离',()=>{
    const seen=new Set(), ruler=new Map();
    for(const b of bs){
      check((b.scope==='run')===fragment,'发布域混入试跑域');
      for(const id of b.rows.flatMap(ids)){
        const role=data.systems.find(s=>s.id===id).role;
        const unit=id+'|'+(b.type==='decoyOnly'?b.type:b.track);
        check(role!=='anchor'&&(!fragment||role==='trial')&&!seen.has(unit),'混用档位或重复赛道');
        seen.add(unit);
        if(b.track!=='Local-Governance'){
          const k=b.scope+'|'+b.ruler;
          check(!ruler.has(id)||ruler.get(id)===k,'同一配置跨尺拼接');
          ruler.set(id,k);
        }
      }
    }
  });
  step('Hive 分母、命中与主臂',()=>{
    for(const b of bs.filter(b=>b.type==='hive'))for(const r of b.rows){
      for(const [x,n] of [[r.a,552],[r.b,476]]){
        if(!x){check(b.anchor?.b==null,'缺少同批分组');continue;}
        for(const a of [x,x.alternate].filter(Boolean))
          check(b.scale==='hits'?isHit(a.score,n):a.score<=100,'判断分越界');
        check((x.top1===null&&x.top3===null)||(x.top1!==null&&x.top3!==null&&x.top1<=x.top3&&x.top3<=n),'Top-k 倒挂');
        check(x.empty===null||x.empty<=n,'空材料计数异常');
        if(['live','run'].includes(b.scope))check(x.chars!==null&&x.top1!==null,'主臂缺测');
      }
      const d=r.decoy;
      if(d)check(d.top1<=d.top3&&(d.pre3===null||d.pre3>=d.top3)&&d.top3+(d.refusals??0)<=39,'诱饵计数异常');
    }
  });
  step('LongMemEval 空答、失败分类与逐题交集',()=>{
    for(const b of bs.filter(b=>b.type==='paired')){
      check(slice.length===101&&unique(slice)&&[...b.abs].filter(c=>c==='1').length===30,'样本层数不符');
      const C=matched(b);
      check(C.length>0,'交集为空');
      for(const r of b.rows){
        const m=measure(b,r);
        check(m.valid+m.safety+m.upstream===500&&m.ok<=m.valid&&m.abs.valid>0,'失效作答混入');
        let win=0,loss=0,n=0;
        slice.forEach((i,j)=>{
          const pair=r.outcomes[i]+b.anchor.outcomes[j];
          if(b.rows.some(x=>!/[01]/.test(x.outcomes[i]))||!/[01]$/.test(pair))return;
          n++;win+=Number(pair==='10');loss+=Number(pair==='01');
        });
        check(n===m.commonN&&m.deltaPp===ratio(win-loss,n),'切片净胜分母不一致');
      }
    }
  });
  step('LoCoMo Core 加权与双协议恒等式',()=>{
    for(const b of bs.filter(b=>b.type==='core'))for(const r of b.rows){
      if(b.scale==='hits'){
        check(r.parts?.every((x,i)=>isHit(x,[282,321,96,841][i]))&&r.parts.reduce((a,x)=>a+x)===r.score,'四类和不符');
        check(r.cat5||data.systems.find(s=>s.id===r.id).role==='ablation','漏报对抗协议');
      }else check(r.score<=100,'J 越界');
      const c=r.cat5;
      if(c)check(c.regex+c.fn-c.fp===c.strict&&c.fp<=c.regex&&c.fn<=446-c.regex,'Cat-5 交叉表错误');
    }
  });
  step('治理分母与必要披露',()=>{
    for(const b of bs){
      check(b.notes.every(x=>x.trim().length>=8)&&unique(b.notes),'缺诚实说明');
      if(b.type==='golden') for(const r of b.rows){
        check(r.recall.every((x,i)=>x<=ratio(16-r.falseAbstain[i],16)+1e-8)&&
          r.stale+r.falseAbstain[1]<=16&&r.negation+r.falseAbstain[2]<=16,'误弃权与成功数冲突');
        check(!r.certified,'禁止自动签发生产认证');
      }
      if(b.type==='wave')for(const r of b.rows)check(r.requests>=r.turns&&r.roundTrips>0&&measure(b,r).pollution,'治理红线失败');
      if(b.scope==='vendor_2026'){
        for(const r of b.rows){
          check(r.claim&&typeof r.claim==='object','厂商自报缺四元组 claim 元数据');
          const rowTokens=b.type==='extended'?r.beam1mTokens:r.tokens;
          check(r.claim.tokensPerQuery===rowTokens,'厂商自报 tokensPerQuery 与主表不一致');
        }
      }
    }
    if(!fragment){
      const notes=bs.flatMap(b=>b.notes).join(' ');
      for(const word of ['错章','空材料','三章','502','共同有效','软白化','假阳性','1339','误弃权','未获生产认证','未重测','零云写','消融','厂商自报','BEAM','51 处缺陷'])
        check(notes.includes(word),'缺披露 '+word);
    }
  });
  step('标准竞赛 1-1-3 与预排序',()=>{
    view=model(data);
    check(same(rank([3,4,4].map((score,i)=>({id:String(i),score}))).map(r=>r.rank),[1,1,3]),'并列自检失败');
    for(const b of view.boards)verifyRank(b);
  });
  step('前沿单调、缺测与协议一',()=>{
    view.boards.forEach(verifyPlane);
    for(const r of view.radar.systems){
      check(r.values.length===6&&r.values.every(x=>x===null||finite(x)&&x>=0&&x<=100)&&r.coverage+r.gaps.length===6,'雷达值错误');
      const get=t=>view.boards.find(b=>b.type===t&&b.rows.some(x=>x.id===r.id))?.rows.find(x=>x.id===r.id)?.metrics;
      const c=get('core'),h=get('hive'),l=get('paired');
      const amounts=[c?.regex,h?.spoof,l?.abstention];
      check(r.values[2]===(amounts.every(finite)?round(amounts.reduce((x,y)=>x+y)/3,1):null),'抗骗轴替换或补零');
    }
    visit(view,v=>check(v!==undefined&&(typeof v!=='number'||finite(v)),'派生非数值'));
  });
  step('隐私白名单、审定指纹与产物一致性',()=>{
    privacy(data);privacy(view);
    if(!fragment)check(hash(canonical(data))===seals[doc],'与已审定证据不一致，禁止发布');
    if(compiled!==null)check(compiled===website(view),'官网数据过期或被手改');
    if(!fragment&&zipFile&&fs.existsSync(zipFile)){
      const zipped=JSON.parse(readZipEntry(zipFile,doc).toString('utf8'));
      check(hash(canonical(zipped))===hash(canonical(data)),'ZIP 内 '+doc+' 摘要与散装 JSON 不一致（请重跑 build-kit-v3.mjs）');
    }
  });
  return view;
}
export const release=()=>json(here(doc));
if(main(import.meta.url))cli(async()=>{
  const args=process.argv.slice(2), fragment=args.includes('--fragment');
  const files=args.filter(x=>x!=='--fragment');
  check(files.length<=1&&(!fragment||files.length===1),'用法 node validate-benchmark-v3.mjs [--fragment] [file]');
  const file=files[0]?.replace(/^--input=/,''), js=here('bench-viz-v3.generated.js'), zipPath=here(kitZip);
  const view=validate(file?json(file):release(),{fragment,verbose:true,compiled:!fragment&&fs.existsSync(js)?read(js):null,zipFile:!fragment&&!file&&fs.existsSync(zipPath)?zipPath:null});
  if(!fragment&&fs.existsSync(js)){
    const {artifacts}=await import('./pareto-radar-v3.mjs');
    for(const [name,text] of Object.entries(artifacts(file?json(file):release())))
      check(fs.existsSync(here(name))&&read(here(name))===text,'产物缺失或过期 '+name);
  }
  console.log('OK 12/12 · '+view.kind+' · '+view.boards.length+' 批 · '+view.systems.length+' 配置');
});
