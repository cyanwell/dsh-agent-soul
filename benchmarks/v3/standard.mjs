// No hidden coefficients or editable scores. All percentages are in [0,100] unless stated.
export const ratio=(a,b)=>b>0?100*a/b:null;
export const strata=[['single-session-user',70],['multi-session',133],['single-session-preference',30],['temporal-reasoning',133],['knowledge-update',78],['single-session-assistant',56]];
export const slice=strata.flatMap(([,n],j)=>{
  const start=strata.slice(0,j).reduce((s,[,k])=>s+k,0), m=Math.max(6,Math.round(n/5));
  return Array.from({length:m},(_,i)=>start+Math.floor(i*(n/m)));
});
export const definitions={
  'CN-LongDoc':['中文长文多跳','真章达成率','找出正确章节后，能答到直接给出真章时的几成？'],
  'EN-LongMem':['国际长程记忆','共同有效净胜','大家都交了答卷的题里，查记忆比翻全文多答对多少？'],
  'EN-MultiSession':['国际多会话记忆','Core J-Score','跨好几次聊天，最后答对了多少？'],
  'Local-Governance':['本地治理','Golden 80','该找的能找到，该拒绝的能停住吗？'],
  'EN-Extended':['2026 扩展赛道（缺测登记）','BEAM 1M / 10M · PersonaMem · LifeBench','超长上下文与人设/生活记忆新基准：ECHO 当前标 N/A（未测），单列竞品 2026 自报与缺测原因。']
};

const count=(s,c)=>s.split(c).length-1;
const mean=a=>a.reduce((s,x)=>s+x,0)/a.length;
const pair=(a,b,fn)=>Number.isFinite(a)&&Number.isFinite(b)?fn(a,b):null;
const save=(n,d)=>pair(n,d,(x,y)=>100*(1-x/y));
const pct=(b,x,n)=>b.scale==='hits'?ratio(x,n):x;
const clip=x=>Math.max(0,Math.min(100,x));
export const finite=Number.isFinite;
export const round=(n,p=2)=>finite(n)?Math.round((n+1e-12)*10**p)/10**p:null;
export const fmt=(n,p=2,unit='%')=>finite(n)?round(n,p).toFixed(p)+unit:'N/A';
export const signed=(n,p=1)=>finite(n)?(n>0?'+':'')+fmt(n,p,' pp'):'N/A';
const codes=s=>({n:s.length,ok:count(s,'1'),safety:count(s,'F'),upstream:count(s,'U'),valid:count(s,'0')+count(s,'1')});
export const validAt=(s,i)=>s[i]==='1'||s[i]==='0';
export function matched(b) {
  return slice.flatMap((i,j)=>validAt(b.anchor.outcomes,j)&&b.rows.every(r=>validAt(r.outcomes,i))?[{i,j}]:[]);
}
export function measure(b,r){
  const a=b.anchor;
  switch(b.type){
    case 'hive': {
      const split=(row,n,ref)=>row?{
        n,balanced:pct(b,row.score,n),reference:ref==null?null:pct(b,ref,n),
        attainment:ref==null?null:ratio(row.score,ref),
        top1:row.top1==null?null:ratio(row.top1,n),top3:row.top3==null?null:ratio(row.top3,n),
        chars:row.chars,p50:row.p50,empty:row.empty,alternate:row.alternate?{
          balanced:pct(b,row.alternate.score,n),chars:row.alternate.chars,attainment:ref==null?null:ratio(row.alternate.score,ref)
        }:null}:null;
      const A=split(r.a,552,a?.a), B=split(r.b,476,a?.b);
      const weighted=k=>pair(A[k],B?.[k],(x,y)=>(552*x+476*y)/1028);
      const joint=(x,y)=>b.scale==='hits'?x+y:x*552+y*476;
      const attainment=B&&a?ratio(joint(r.a.score,r.b.score),joint(a.a,a.b)):null;
      return {attainment,top1:weighted('top1'),top3:weighted('top3'),chars:weighted('chars'),
        arm:r.arm,A,B,decoy:r.decoy,spoof:r.decoy?ratio(r.decoy.top3,39):null};
    }
    case 'decoyOnly':return {top1:ratio(r.top1,39),top3:ratio(r.top3,39),p50:r.p50};
    case 'paired': {
      const {outcomes:s,tokens,p50}=r,C=matched(b),all=codes(s),base=codes(a.outcomes);
      const ok=C.filter(({i})=>s[i]==='1').length,ref=C.filter(({j})=>a.outcomes[j]==='1').length;
      const abs=codes([...s].filter((_,i)=>b.abs[i]==='1').join(''));
      let off=0;
      const byType=Object.fromEntries(strata.map(([key,n])=>{
        const raw=codes(s.slice(off,off+=n));
        return [key,{...raw,overall:ratio(raw.ok,n),effective:ratio(raw.ok,raw.valid)}];
      }));
      return {...all,effective:ratio(all.ok,all.valid),overall:ratio(all.ok,500),commonN:C.length,commonOk:ok,fullOk:ref,
        common:ratio(ok,C.length),full:ratio(ref,C.length),deltaPp:ratio(ok-ref,C.length),
        abstention:ratio(abs.ok,abs.valid),abs,byType,base,tokens,fullTokens:a.tokens,saving:save(tokens,a.tokens),p50};
    }
    case 'overall':
      return {overall:r.overall,effective:null,abstention:r.abstention,deltaPp:null,commonN:null,pref:r.pref,
        slice101:r.slice101,reportedBase:a?.score??null,reportedDelta:a?.n===500?round(r.overall-a.score):null,
        tokens:r.tokens,fullTokens:a?.tokens??null,saving:save(r.tokens,a?.tokens),p50:r.p50};
    case 'core': {
      const c=r.cat5;
      return {j:pct(b,r.score,1540),relative:a?ratio(r.score,a.score):null,full:a?pct(b,a.score,1540):null,
        tokens:r.tokens,fullTokens:a?.tokens??null,saving:save(r.tokens,a?.tokens),p50:r.p50,
        regex:c?ratio(c.regex,446):null,strict:c?ratio(c.strict,446):null,cat5:c,crag:r.crag,
        parts:r.parts?.map((x,i)=>ratio(x,[282,321,96,841][i]))??null};
    }
    case 'golden':
      return {recall:mean(r.recall),falseAbstain:ratio(r.falseAbstain.reduce((x,y)=>x+y),64),
        negative:ratio(r.negative,16),stale:ratio(r.stale,16),negation:ratio(r.negation,16),mrr:r.mrr,p95:r.p95,
        groupRecall:r.recall,groupFalse:r.falseAbstain,certified:r.certified};
    case 'wave':return {...r,pollution:r.pollutions===0&&r.detected===r.leaks&&r.verified===r.roundTrips};
    case 'legacy':return {reported:r.reported};
    case 'extended':
      return {
        beam1m:r.beam1m,beam10m:r.beam10m,beam100k:r.beam100k,beam500k:r.beam500k,
        personaMem32k:r.personaMem32k,lifeBenchEn:r.lifeBenchEn,sdeBench:r.sdeBench,
        beam1mTokens:r.beam1mTokens,beam10mTokens:r.beam10mTokens
      };
  }
}
export const objectives={hive:['attainment','chars'],decoyOnly:[null,null],paired:['deltaPp','tokens'],overall:['overall','tokens'],core:['j','tokens'],golden:['recall',null],legacy:[null,null],wave:[null,null],extended:['beam1m','beam1mTokens']};
export const missing='N/A · 此配置在该批未测、未披露或缺少同批对照，保留缺口。';
export const axes=[
  ['zh','中文长文','两组合并后相对真章的得分，上限 100。','看长书能答对多少？'],
  ['intl','英文记忆','有效 Overall 与 Core J 各半，要求同一配置两项齐全。','隔了很多天和很多次聊天，还记得多少？'],
  ['honest','抗骗弃权','诱饵 Top-3、不可答弃权与 Cat-5 协议一各占三分之一。','被骗时会不会跟着编？'],
  ['speed','检索效率','对数延迟与上下文精简度各半。','能否又快又少读？'],
  ['local','写入本地性','写入架构分档，独立于查询耗时。','记笔记时有多依赖云端？'],
  ['lossless','原文治理','原文保留、可逆隔离、负路由分别占 50、30、20 分。','能找回原话、撤销改动、避开禁用内容吗？']
];
export const tierPoints={local_zero_llm:100,local_embed_only:75,local_offline_index:70,no_index_full_context:45,
  cloud_light_extract:35,cloud_heavy_reflect:18,cloud_closed_saas:10};
const inverse=(x,l,h)=>clip(100*Math.log(h/x)/Math.log(h/l));
export function radar(s,boards){
  const get=type=>{
    const relevant=boards.filter(b=>b.type===type&&b.rows.some(r=>r.ids.includes(s.id)));
    return relevant.length===1?relevant[0].rows.find(r=>r.ids.includes(s.id)).metrics:null;
  };
  const h=get('hive'),l=get('paired'),m=get('core');
  const values=[h?.attainment??null,pair(l?.effective,m?.j,(a,b)=>(a+b)/2),null,null,tierPoints[s.tier]??null,null];
  if([h?.spoof,l?.abstention,m?.regex].every(finite)) values[2]=mean([h.spoof,l.abstention,m.regex]);
  const ms=[h?.A.p50,l?.p50,m?.p50];
  if(ms.every(v=>finite(v)&&v>0)&&h?.chars>0&&[l?.saving,m?.saving].every(finite)){
    const lat=inverse(Math.exp(mean(ms.map(Math.log))),5,25000);
    values[3]=(lat+mean([inverse(h.chars,2000,30000),clip(l.saving),clip(m.saving)]))/2;
  }
  if([s.verbatim,s.reversible,s.negative].every(v=>typeof v==='boolean'))
    values[5]=50*s.verbatim+30*s.reversible+20*s.negative;
  const scores=values.map(v=>finite(v)?round(clip(v),1):null);
  return {id:s.id,values:scores,coverage:scores.filter(finite).length,gaps:axes.filter((a,i)=>scores[i]===null).map(([key])=>key)};
}

// Smaller X, larger Y. A tie at the same coordinate keeps all owners.
export function frontier(points){
  const out=[];
  for(const p of points.filter(p=>finite(p.x)&&finite(p.y)).sort((a,b)=>a.x-b.x||b.y-a.y)){
    const last=out.at(-1);
    if(last?.x===p.x && last.y===p.y) last.ids.push(p.id);
    else if(!last||p.y>last.y) out.push({x:p.x,y:p.y,ids:[p.id]});
  }
  return out;
}
export function rank(rows){
  const sorted=rows.slice().sort((a,b)=>(b.score??-Infinity)-(a.score??-Infinity)||a.id.localeCompare(b.id,'en'));
  let pos=null;
  return sorted.map((r,i)=>{
    if(r.score==null) pos=null;
    else if(!i||r.score!==sorted[i-1].score) pos=i+1;
    return {...r,rank:pos};
  });
}
export function model(data){
  const systems=data.systems.map(s=>({...s,tracks:data.batches.filter(b=>b.rows.some(r=>(r.ids??[r.id]).includes(s.id))||b.anchor?.id===s.id).map(b=>b.id)}));
  const boards=data.batches.map(({rows,...b})=>{
    const [y,x]=objectives[b.type];
    const measured=rows.map(r=>{
      const ids=r.ids??[r.id],metrics=measure({...b,rows},r);
      const name=ids.map(id=>systems.find(s=>s.id===id).name).join(' / ');
      const value=metrics[y]??null;
      const na={};
      for(const [key,v] of Object.entries(metrics)){
        if(v!==null)continue;
        if(b.type==='overall'&&['effective','commonN','deltaPp'].includes(key))na[key]='没有逐题有效掩码，无法计算共同口径。';
        else if(key==='attainment'||key==='B')na[key]='缺少 476 题同批测量。';
        else if(key==='relative'||key==='full')na[key]='没有同批全文分母。';
        else if(key==='saving')na[key]='缺成对的材料用量。';
        else if(ids.includes('echo-v401-dsb-2050'))na[key]='消融仅覆盖 Core，打包时间不等于完整检索时间。';
        else if(b.type==='extended'&&ids.includes('echo-v401-flagship'))na[key]='ECHO 尚未跑测此 2026 扩展基准（N/A）；47.8 万窗常驻内存压测≠BEAM 问答，BEAM 正处修订期。';
        else na[key]='该来源未提供此项同口径观测。';
      }
      return {ids,id:ids[0],name,metrics,na,value,score:b.scope==='history'||b.scope==='vendor_2026'||ids.length>1?null:value,...(r.claim?{claim:r.claim}:{})};
    });
    if(measured.filter(r=>finite(r.score)).length<2) measured.forEach(r=>r.score=null);
    const ordered=rank(measured);
    const points=x?ordered.filter(r=>finite(r.score)&&finite(r.metrics[x])).map(r=>({id:r.id,x:r.metrics[x],y:r.score})):[];
    const excluded=ordered.filter(r=>!points.some(p=>p.id===r.id)).map(r=>r.id);
    const {abs,anchor,...info}=b;
    const base=b.type==='paired'?{id:anchor.id,tokens:anchor.tokens,...codes(anchor.outcomes)}:anchor??null;
    return {...info,anchor:base,primary:y,cost:x,rows:ordered,points,frontier:frontier(points),excluded,
      rankPolicy:'同一批同一尺按未舍入主分降序。独项、缺测、历史、共享测量和全文对照不排名。'};
  });
  return {version:'agentsoul-bench-viz/3.0',asOf:data.asOf,kind:data.kind,definitions,metrics,missing,systems,boards,
    radar:{axes,systems:systems.map(s=>radar(s,boards))}};
}
export function website(model){
  return '// Generated by pareto-radar-v3.mjs · data only\nwindow.AGENTSOUL_BENCH_VIZ_V3 = '+
    JSON.stringify(model,null,2).replaceAll('<','\\u003c')+';\n';
}
export const metrics={
  attainment:['真章达成率','按两组题量汇总平衡准确率，再除以同批真章成绩。','直接给出正确章节的答题成绩算作一百分。'],
  balanced:['平衡准确率','正例命中率与负例识别率的算术均值。','真话认得出，假话也能识破。'],
  top1:['检索 Top-1','拒取处理后首章命中数除以全部断言数。','第一章就找对了吗？'],
  top3:['检索 Top-3','拒取处理后前三章含真章的断言占比。','前三章里有答案吗？'],
  chars:['平均注入字数','同一主臂每题材料字数的加权平均，空材料按零字。','每道题要读多少字？'],
  spoof:['假标题 Top-3','独立诱饵集拒取后前三章命中率。','假标题能骗过它吗？'],
  effective:['有效 Overall','答对数除以有效作答数，披露上游排除。','能正常交卷的题里答对多少？'],
  overall:['全量 Overall','答对数除以规定题数，未服务题不获分。','所有发下去的题里答对多少？'],
  deltaPp:['共同有效 Δpp','在各臂与全文有效交集上计算准确率之差，单位为百分点。','同样的题，比看全文多答对几道？'],
  abstention:['不可答弃权','无答案题中被裁判判为正确弃权的占比。','没线索时会承认不知道吗？'],
  j:['Core J-Score','四类核心题按题数加权的裁判正确率。','核心题里裁判判对多少？'],
  relative:['相对全文','Core J 除以同批全文 Core J 后乘百。','只看选中片段能保住全文几成成绩？'],
  regex:['Cat-5 协议一','对抗题中命中 16 短语正则的占比。','有几次说了没提到？'],
  strict:['Cat-5 协议二','裁判确认拒答且未采信错误前提的比例。','说不知道后有没有又跟着编？'],
  saving:['省 Token','一减去平均材料量与同批全文材料量之比，乘百。自测按材料文本长度除以四估算，不代表账单。','比每次读全文少读多少？'],
  p50:['检索 P50','同路径检索时间的中位数，单位毫秒。','一半的查找能在多久内完成？'],
  recall:['Golden Recall@5','64 道正题逐题计算前五条覆盖的目标比例再取平均。','前五条找回了多少需要的证据？'],
  falseAbstain:['误弃权','正题中拒答或未返回结果的比例。','明明有答案却没找到几次？'],
  negative:['负例正确拒答','16 道负题中拒答或无结果的比例。','没有答案时能忍住不编吗？'],
  stale:['压制旧事实','更新题中现行事实进入前五且排在旧事实之前的比例。','学了新说法，会不会又用旧说法？'],
  negation:['否定 Top-1','否定约束题首条命中目标的比例。','能分清要和不要吗？'],
  mrr:['MRR@10','可答题首个正确结果的排名倒数均值，前十未中取零。','正确线索是不是排得靠前？'],
  prefix:['前缀复用','跨轮共同字节前缀占上一请求长度的平均比例。','接着聊时，前面的内容有多少能接着用？'],
  pollution:['防污染','隐式写回次数与注入泄漏检出数分报，须零写回且全部检出。','会把自己说的话误当事实存起来吗？'],
  locality:['零云写','写入路径是否依赖云端模型或托管存储，架构声明单列。','记下来时需要传到云上吗？'],
  tokens:['检索 Token','每查询注入答题模型的平均或中位上下文 Token 数。','每道题要读多少 Token？'],
  beam1m:['BEAM 1M','BEAM 100 万 Token 超长上下文问答准确率。','一百万 Token 历史里还能答对多少？'],
  beam10m:['BEAM 10M','BEAM 1,000 万 Token 超长上下文问答准确率。','一千万 Token 历史里还能答对多少？'],
  beam100k:['BEAM 100K','BEAM 10 万 Token 档位问答准确率。','十万 Token 历史里答对多少？'],
  beam500k:['BEAM 500K','BEAM 50 万 Token 档位问答准确率。','五十万 Token 历史里答对多少？'],
  personaMem32k:['PersonaMem-32K','人设偏好与长期个体记忆 32K 基准得分。','记住用户人设和长期偏好了吗？'],
  lifeBenchEn:['LifeBench-EN','跨生活场景英文长期记忆基准得分。','跨生活事件记忆能答对多少？'],
  sdeBench:['SDE-Bench','软件工程长程记忆基准得分。','跨软件工程任务的长期记忆表现如何？'],
  beam1mTokens:['BEAM 1M Token','BEAM 1M 档位每查询平均注入 Token 数。','1M 档位每题注入多少 Token？'],
  beam10mTokens:['BEAM 10M Token','BEAM 10M 档位每查询平均注入 Token 数。','10M 档位每题注入多少 Token？']

};
