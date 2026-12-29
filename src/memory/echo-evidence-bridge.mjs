// Optional, bounded recall supplement. No credentials, DB or model. The host
// must authorize a single scope and re-open each candidate before delivery.
import { isInjectedText } from '../db/echo-injection-guard.mjs';
const norm=x=>String(x??'').normalize('NFKC').toLowerCase().replace(/\s+/gu,'');
const noise=/^[的一了我你他她它这那么哪们个着请再和有来在就叫后说的是到底记得前上下现还会当问给把于时要能没不什么如何为什么吗呢吧呀来都那项对又好下刚才去怎样只应该过到底了当]+$/u;
const control=/^(?:请问|能否|是否|有没有|为什么|记得吗|假如|如果|你认为|你觉得)|[?？]/u;
const change=/(?:更正|调整|改为|改到|改去|改期|撤回|作废|失效|不再|取消|从现在|纠正|确认|此前|替换|废弃|删除|不能|禁用|禁止|改成|迁到|转为|修订|更新|不允许|instead|revised|withdrawn|cancelled|no longer)/iu;
const polarity=/(?:否|不要|不能|并非|不是|未确认|未定|不再|无法|never|not |without)/iu;
const tags=[
 /(?:昨天|前天|明天|明早|今晚|今日|今早|前晚|上周|周[一二三四五六日]|[年月日号]|黄昏|凌晨|时间|几天|最初|开始|最早|later|days?|when)/iu,
 /(?:位置|左|右|东|西|北|南|身后|里面|旁边|架|前面|下面|上面|哪儿|哪里|哪边|where|beside|behind)/iu,
 /(?:\d|[几多少两三四五六七八九十百千万半]|数量|总数|重量|价格|金额|费用|单价|多少|how many|cost)/iu,
 /(?:因[为果]|因此|起因|导致|引起|造成|引发|触发|使得|所以|缘故|理由|原因|从而|因为|why|because|cause)/iu,
 /(?:师父|徒弟|同事|同行|亲属|家人|[哥弟姐妹妹母父]|谁|叫[作做]|绰号|真名|关系|托付|谁的|who|brother|sister)/iu,
 /(?:约定|代表|意思|意味着|含义|所谓|名字|只指|是指|叫作|叫做|概念|等于|定义|规[矩定则]|meaning|means)/iu
];
function analyze(s){
  const text=norm(s);
  const grams=new Set();
  for(const hit of text.matchAll(/[\p{Script=Han}]+|[a-z0-9_./-]{2,}/gu)){
    const t=hit[0];
    if(/^[a-z0-9_./-]/.test(t)){grams.add(t);continue}
    for(let i=0;i<t.length;i++)for(let n=2;n<=3&&i+n<=t.length;n++){
      const g=t.slice(i,i+n);if(!noise.test(g))grams.add(g);
    }
  }
  return {grams,classes:tags.map(re=>re.test(s)),edit:change.test(s),negative:polarity.test(s)};
}
const valid=r=>r?.allowed===true&&r?.current===true&&r?.role==='user'&&typeof r.ptr==='string'&&r.ptr.length>0&&
  typeof r.revision==='string'&&r.revision.length>0&&r.truncated!==true&&typeof r.text==='string'&&
  !!r.text.trim()&&r.text.length<=4096&&!isInjectedText(r.text)&&!control.test(r.text);
export function createEvidenceBridge({scope,capacity=4096}={}){
  if(typeof scope!=='string'||!scope.trim())throw new TypeError('scope required');
  const cap=Number.isSafeInteger(capacity)?Math.min(16384,Math.max(1,capacity)):4096;
  const postings=new Map(),docs=new Map();
  const erase=ptr=>{
    const v=docs.get(ptr);
    if(!v)return;
    for(const g of v.grams){
      const z=postings.get(g);z.delete(ptr);if(!z.size)postings.delete(g);
    }
    docs.delete(ptr);
  };
  function put(r){
    if(!r||r.scope!==scope||typeof r.ptr!=='string')return false;
    erase(r.ptr);
    if(!valid(r))return false;
    const d=analyze(r.text);
    docs.set(r.ptr,{...d,revision:r.revision,order:Number.isFinite(r.order)?r.order:0});
    for(const g of d.grams){if(!postings.has(g))postings.set(g,new Set());postings.get(g).add(r.ptr)}
    while(docs.size>cap)erase(docs.keys().next().value);
    return true;
  }
  function suggest(query,{base=[],limit=3,reopen,scope:requestedScope,workLimit=16000}={}){
    const original=base.slice(),additional=[];
    const result=(code,work=0)=>({code,original,additional,work,automaticPush:false,asFact:false});
    if(requestedScope!==scope||typeof reopen!=='function')return result('scope-unavailable');
    const k=Number.isSafeInteger(limit)?Math.min(12,Math.max(0,limit)):0;
    if(!k||!Number.isSafeInteger(workLimit)||workLimit<1)return result('no-budget');
    const q=analyze(String(query||'').slice(0,1024)),n=docs.size;
    const weights=new Map();let work=0;
    const blocked=new Set(original.map(x=>typeof x==='string'?x:x?.ptr));
    const rarity=g=>Math.log(1+n/(1+(postings.get(g)?.size||0)));
    // In a small, explicitly scoped review the fixed weight may be
    // unattainable even for a term occurring exactly once. Allow a rare
    // literal overlap with at most ceil(sqrt(n)) postings as a lead only.
    const directFloor=Math.min(1.5,Math.log(1+n/(1+Math.ceil(Math.sqrt(n)))));
    const vote=(gs,factor,exclude)=>{
      for(const g of [...gs].filter(k=>postings.has(k)).sort((a,b)=>postings.get(a).size-postings.get(b).size)){
        const set=postings.get(g);
        if(set.size>Math.max(80,n*.4))continue;
        const credit=rarity(g)*(g.length>2?1.35:1)*factor;
        for(const p of set){
          if(work>=workLimit)return false;
          work++;
          if(exclude?.has(p))continue;
          let v=weights.get(p);
          if(!v){v={direct:0,via:0,matched:0};weights.set(p,v)}
          if(factor===1){v.direct+=credit;v.matched++}else v.via+=credit;
        }
      }
      return true;
    };
    if(!vote(q.grams,1))return result('cutoff',work);
    const direct=[...weights].sort((a,b)=>b[1].direct-a[1].direct||b[1].matched-a[1].matched||docs.get(b[0]).order-docs.get(a[0]).order);
    const roots=direct.filter(([,v])=>v.direct>=directFloor).slice(0,3).map(([p])=>p);
    if(!roots.length)return result('no-anchor',work);
    // Two-hop candidate generation. A shared term does not establish identity.
    for(const p of roots){
      const crossing=[...docs.get(p).grams].filter(g=>!q.grams.has(g)&&postings.get(g)?.size>1&&postings.get(g).size<=Math.max(6,n*.03));
      if(!vote(crossing,.38,new Set([p])))return result('cutoff',work);
    }
    const ranked=[];
    for(const [p,signal]of weights){
      if(blocked.has(p))continue;
      const d=docs.get(p);const tag=q.classes.reduce((z,t,i)=>z+Number(t&&d.classes[i]),0);
      const score=(signal.direct+Math.min(signal.via,15)+.6*tag+Number(d.edit)+.4*Number(q.negative&&d.negative))/Math.pow(Math.max(12,d.grams.size),.18);
      if(signal.direct<directFloor&&signal.via<2.5)continue;
      ranked.push({ptr:p,revision:d.revision,score,order:d.order,relation:signal.direct>0?'shared-term':'bridge'});
    }
    ranked.sort((a,b)=>b.score-a.score||b.order-a.order||(a.ptr<b.ptr?-1:a.ptr>b.ptr?1:0));
    for(const hit of ranked.slice(0,Math.min(k*3,36))){
      if(additional.length>=k)break;
      let now;try{now=reopen(hit.ptr)}catch{continue}
      if(!valid(now)||now.ptr!==hit.ptr||now.scope!==scope||now.revision!==hit.revision)continue;
      additional.push({...hit,text:now.text});
    }
    return result('ok',work);
  }
  return {put,suggest,erase,clear(){docs.clear();postings.clear()},size(){return docs.size}};
}
