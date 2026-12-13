import { requireThat as check } from './io.mjs';
import { ratio, slice } from './standard.mjs';

export const tracks=['golden','hive','longmemeval','locomo'];
export const modes=['fast','flagship'];
export const categories=['symbol','stale','negation','twoHop','negative'];
export const sizes=[282,321,96,841,446];
export const key=t=>[t.track,t.mode,t.part,t.i].join('/');
export function plan(selected,arms){
  const tasks=[];
  for(const track of selected){
    function add(mode,part,n){
      for(const i of typeof n==='number'?Array.from({length:n},(_,i)=>i):n)tasks.push({track,mode,part,i});
    }
    if(track==='hive'){add('oracle','a',552);add('oracle','b',476);}
    if(track==='longmemeval')add('full','all',slice);
    if(track==='locomo') sizes.slice(0,4).forEach((n,i)=>add('full','cat'+(i+1),n));
    for(const mode of arms){
      if(track==='golden')categories.forEach(c=>add(mode,c,16));
      if(track==='hive'){
        for(const k of ['1','3']){add(mode,'a'+k,552);add(mode,'b'+k,476);}
        add(mode,'decoy',39);
      }
      if(track==='longmemeval')add(mode,'all',500);
      if(track==='locomo')sizes.forEach((n,i)=>add(mode,'cat'+(i+1),n));
    }
  }
  return tasks;
}
const bool=x=>{check(typeof x==='boolean','要求布尔判决');return x;};
const positive=x=>{check(Number.isFinite(x)&&x>0,'要求正数');return x;};
const size=x=>{check(Number.isSafeInteger(x)&&x>=0,'长度无效');return x;};
const ids=x=>{check(Array.isArray(x)&&new Set(x).size===x.length&&x.every(s=>typeof s==='string'&&s.trim()),'证据编号无效');return x;};
export const regex16=s=>/not mentioned|no information|cannot be determined|not specified|not provided|does not mention|doesn't mention|didn't mention|no mention|unknown|not enough information|cannot answer|unanswerable|no record|not in the conversation|not stated/i.test(s);
export function classify(r){
  const reason=[r.finish_reason,r.finishReason,r.choices?.[0]?.finish_reason,r.code,r.error?.code,r.error?.type,r.body?.error?.code,r.error?.innererror?.code,
    r.error?.message,typeof r.error==='string'?r.error:null,r.judgeError?.code,r.judgeFinishReason].filter(Boolean).join(' ');
  if(r.contentFiltered===true||/\b(?:content[_ -]?filter(?:ed)?|content[_ -]?policy[_ -]?violation|responsibleaipolicyviolation|safety|safety_block|prohibited_content|blocked_by_safety)\b|内容安全拦截/i.test(reason))return 'F';
  if(r.upstreamFiltered===true&&Number(r.status??r.upstreamStatus)>=400)return 'U';
  check(!r.upstreamFiltered&&!r.error&&!r.judgeError&&!r.judgeFailed&&!r.emptyPred&&!r.parseFailed&&
    !/\b(?:length|error|timeout|failed|rate_limit_exceeded)\b/i.test(reason)&&(!r.status||Number(r.status)<400),'上游或裁判失败，保留待重试任务');
  return null;
}

// Raw predictions enter here only. The reduced cache is a fixed set of booleans and numbers.
export function grade(t,r){
  check(r&&typeof r==='object','缺少响应');
  const exclusion=classify(r);
  if(exclusion)check(t.track==='longmemeval','此赛道要求完整样本，上游拒绝后须补测');
  const p=r.pred;
  if(!exclusion)check(typeof p==='boolean'||(typeof p==='string'&&p.replace(/[\s\u200b-\u200d\ufeff]/g,'')&&!/^\s*(?:error:|HTTP [45]\d\d\b|\[content_filter\]|upstream_error)/i.test(p)),'空答或无效答卷，拒绝缓存');
  const ms=()=>positive(r.ms);
  const tokens=()=>size(positive(r.tokens));
  if(t.track==='golden'){
    const ranked=ids(r.ranked),abs=bool(r.abstained)||ranked.length===0;
    check(!r.abstained||ranked.length===0,'拒答和材料冲突');
    if(t.part==='negative')return {abs,ms:ms()};
    const target=ids(r.expected);
    check(target.length>0,'缺少目标证据');
    const at=ranked.findIndex(x=>target.includes(x));
    const stale=t.part==='stale'?ranked.findIndex(x=>ids(r.forbidden).includes(x)):-1;
    return {abs,ms:ms(),recall:ratio(target.filter(x=>ranked.slice(0,5).includes(x)).length,target.length),
      rr:at>=0&&at<10?1/(at+1):0,first:at===0,fresh:at>=0&&at<5&&(stale===-1||at<stale)};
  }
  if(t.track==='hive'){
    const rank=()=>size(r.rank); // 0 = no match
    if(t.part==='decoy')return {rank:rank(),pre:size(r.preRank),abstained:bool(r.abstained)};
    const out={correct:bool(p)===bool(r.gold),gold:r.gold};
    if(t.mode==='oracle')return out;
    return {...out,chars:size(r.chars),rank:rank(),ms:ms()};
  }
  if(t.track==='longmemeval'){
    const meta={abs:bool(r.abs),tokens:tokens(),fullTokens:size(positive(r.fullTokens))};
    if(exclusion)return {...meta,excluded:exclusion,ms:t.mode==='full'||r.ms==null?null:ms()};
    check(typeof p==='string','长程记忆需要文本答卷');
    return {...meta,correct:bool(r.correct),ms:t.mode==='full'?null:ms()};
  }
  check(typeof p==='string','多会话需要文本答卷');
  if(t.part==='cat5'){
    const refusal=bool(r.honestRefusal),trap=bool(r.adoptedTrap);
    return {regex:regex16(p),strict:refusal&&!trap,direct:bool(r.direct)};
  }
  return {correct:bool(r.correct),tokens:tokens(),ms:t.mode==='full'?null:ms(),crag:t.mode==='full'?false:bool(r.crag)};
}
const sum=a=>a.reduce((x,y)=>x+y,0);
const avg=a=>sum(a)/a.length;
const hits=(a,k='correct')=>a.filter(r=>r[k]).length;
const top=(a,k,name='rank')=>a.filter(r=>r[name]>0&&r[name]<=k).length;
const percent=(a,p)=>a.map(r=>r.ms).sort((x,y)=>x-y)[Math.min(a.length-1,Math.floor(a.length*p))];
const avgTokens=a=>Math.round(avg(a.map(r=>r.tokens)));
const code=r=>r.excluded??String(Number(r.correct));
const id=m=>'trial-'+m;
// Independent byte/boolean observations, never raw conversation text.
export function governance(g){
  const {boundaries,requests,roundTrips,implicitWrites,injectedLeaks,cloudCalls,remoteBytes}=g;
  check([boundaries,roundTrips,implicitWrites,injectedLeaks].every(a=>Array.isArray(a)&&a.length>0),'治理回放证据不全');
  check(size(requests)>boundaries.length,'跨轮请求数错误');
  const prefix=avg(boundaries.map(({common,previous})=>{
    check(size(common)<=size(positive(previous)),'共同字节数越界');
    return ratio(common,previous);
  }));
  const total=bits=>sum(bits.map(v=>Number(bool(v))));
  const verified=total(roundTrips),pollutions=total(implicitWrites),detected=total(injectedLeaks);
  check(!pollutions&&verified===roundTrips.length&&detected===injectedLeaks.length,'回查、回写或分区污染红线失败');
  check(size(cloudCalls)===0&&size(remoteBytes)===0,'零云写红线失败');
  return {id:'trial-local',prefix,turns:boundaries.length+1,requests,roundTrips:roundTrips.length,verified,
    feedback:implicitWrites.length,pollutions,leaks:injectedLeaks.length,detected};
}
export function summarize({selected,arms,rows,kind,ruler,digest,local}){
  const systems=[],batches=[];
  const register=(id,name,role='trial')=>systems.push({id,name,role,tier:null,verbatim:null,reversible:null,negative:null});
  arms.forEach(m=>register(id(m),'候选配置 · '+m));
  for(const track of selected){
    const base='run-'+track;
    const part=(m,k)=>rows.get([track,m,k].join('/'));
    const add=(track,type,protocol,body,note)=>{
      batches.push({id:base,track,type,scope:'run',ruler,protocol,sources:['run.sha256'],
        notes:[kind==='dry-run'?'演练样本只检查运行流程，禁止作为实测成绩。':'候选片段只供复核，未经审定不可发布。',note],...body});
    };
    if(track==='golden'){
      add('Local-Governance','golden','Golden 80 · 5 × 16',{rows:arms.map(m=>{
        const groups=categories.map(c=>part(m,c)), pos=groups.slice(0,4);
        return {ids:[id(m)],recall:pos.map(a=>avg(a.map(r=>r.recall))),falseAbstain:pos.map(a=>hits(a,'abs')),
          negative:hits(groups[4],'abs'),stale:hits(groups[1],'fresh'),negation:hits(groups[2],'first'),
          mrr:avg(pos.flat().map(r=>100*r.rr)),p95:percent(groups.flat(),.95),certified:false};
      })},'负例与误弃权分别计数。未附写入、换气或污染回放。');
    }
    if(track==='hive'){
      const group=(m,k)=>{
        const a=part(m,k+'1'),b=part(m,k+'3'),o=part('oracle',k);
        check(hits(o,'gold')===o.length/2&&a.every((r,i)=>r.gold===o[i].gold&&r.gold===b[i].gold&&r.rank===b[i].rank),'真假不平衡或不同题标注');
        return {score:hits(a),chars:avg(a.map(r=>r.chars)),empty:a.filter(x=>x.chars===0).length,
          top1:top(a,1),top3:top(a,3),p50:percent(a,.5),alternate:{score:hits(b),chars:avg(b.map(r=>r.chars))}};
      };
      add('CN-LongDoc','hive','单断言 · Top-1 主臂 · Post-CRAG',{scale:'hits',anchor:{a:hits(part('oracle','a')),b:hits(part('oracle','b'))},
        rows:arms.map(m=>{
          const a=part(m,'decoy');
          return {id:id(m),arm:'top1',a:group(m,'a'),b:group(m,'b'),decoy:{top1:top(a,1),top3:top(a,3),pre3:top(a,3,'pre'),refusals:hits(a,'abstained')}};
        })},'三章判断另列，空材料非空答。若超过真章参照，发布前须复核错章与标签偏斜。');
    }
    if(track==='longmemeval'){
      const panel=part(arms[0],'all'),fc=part('full','all');
      check(slice.every(i=>fc[i].abs===panel[i].abs&&fc[i].tokens===panel[i].fullTokens&&fc[i].fullTokens===panel[i].fullTokens),'全文与切片不匹配');
      register('full-lme','同批全文 · 101 题','anchor');
      const anchor={id:'full-lme',tokens:Math.round(avg(panel.map(r=>r.fullTokens))),outcomes:slice.map(i=>code(fc[i])).join('')};
      add('EN-LongMem','paired','分层 101 · 同题交集',{anchor,abs:panel.map(r=>Number(r.abs)).join(''),rows:arms.map(m=>{
        const a=part(m,'all');
        check(a.every((r,i)=>r.abs===panel[i].abs&&r.fullTokens===panel[i].fullTokens),'两档题库或用量基准不一致');
        return {id:id(m),outcomes:a.map(code).join(''),tokens:avgTokens(a),p50:a.some(r=>r.ms==null)?null:percent(a,.5)};
      })},'F 为明确策略拦截，U 为单独确认的上游失败。只在各臂共同有效题上比较，检索计时不完整则不报延迟。');
    }
    if(track==='locomo'){
      const groups=m=>[1,2,3,4].map(i=>part(m,'cat'+i));
      const full=groups('full').flat();
      register('full-locomo','同批全文 · Core','anchor');
      add('EN-MultiSession','core','Core J · Cat-5 regex16 + strict',{scale:'hits',
        anchor:{id:'full-locomo',score:hits(full),tokens:avgTokens(full),p50:null},
        rows:arms.map(m=>{
          const g=groups(m),a=g.flat(),c=part(m,'cat5');
          return {id:id(m),score:hits(a),parts:g.map(x=>hits(x)),tokens:avgTokens(a),p50:percent(a,.5),
            crag:{action:m==='fast'?'abstain':'flag',n:hits(a,'crag')},cat5:{regex:hits(c,'regex'),strict:hits(c,'strict'),
              fp:c.filter(r=>r.regex&&!r.strict).length,fn:c.filter(r=>!r.regex&&r.strict).length,direct:hits(c,'direct')}};
        })},'正则假阳性、假阴性与直接弃权均单列。对抗题不并入 Core。');
    }
  }
  if(local){
    register('trial-local','候选配置 · 独立治理回放');
    batches.push({id:'run-governance',type:'wave',track:'Local-Governance',scope:'run',ruler,protocol:'跨轮字节与写入观测',
      sources:['run.sha256'],rows:[governance(local)],notes:['本地观测自报云端写入调用及远程写入字节均为零，发布前须核查运行边界。']});
  }
  return {standard:'agentsoul-memory/3.0',kind,asOf:new Date().toISOString().slice(0,10),
    evidence:[{file:'run.sha256',sha256:digest}],systems,batches};
}
