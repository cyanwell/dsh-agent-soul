// Read-only bridge to a locally held set of audited, de-duplicated raw results.
import fs from 'node:fs';
import path from 'node:path';
import {hash,parse,requireThat as check} from './io.mjs';
import {strata} from './standard.mjs';
import {release} from './validate-benchmark-v3.mjs';

const base=process.env.V401_DIR;
check(base,'请将 V401_DIR 指向本机 v40 证据目录');
const answers='lme_v401_e2e_cache.jsonl', retrieval='lme_v401_rerank_cache.jsonl';
const load=name=>fs.readFileSync(path.join(base,name));
const raw=load(answers), rr=load(retrieval);
export const fingerprint=hash(hash(raw)+hash(rr));
check(hash(raw)===release().evidence.find(x=>x.file===answers).sha256,'答卷文件与审定版本不同');
const records=buf=>buf.toString('utf8').trim().split(/\r?\n/).map(parse);
const groups=new Map();
for(const row of records(raw)){
  const k=row.ctxLabel;
  if(!groups.has(k))groups.set(k,new Map());
  check(!groups.get(k).has(row.qi),'重复的原始题号');
  groups.get(k).set(row.qi,row);
}
const bank=records(rr).sort((x,y)=>x.qi-y.qi);
const tasks=strata.flatMap(([name,n])=>{
  const part=bank.filter(r=>r.questionType===name);
  check(part.length===n,'原始分层错误');
  return part;
});
export function evaluate({track,mode,i,ruler}){
  check(track==='longmemeval'&&ruler==='deepseek-v4.1-flash','回放仅适用于同版长程赛道');
  const r=tasks[i];
  const label={fast:'fast_no_rr',flagship:'flagship_rr',full:'full_context_124k'}[mode];
  let row=groups.get(label).get(r.qi);
  if(!row&&mode==='fast'){
    check(JSON.stringify(r.rrTop5ChronSids)===JSON.stringify(r.fastTop5ChronSids),'拒绝跨上下文共享');
    row=groups.get('flagship_rr').get(r.qi);
  }
  check(row.questionId===r.questionId&&row.isAbs===r.isAbs,'题目索引不一致');
  const tokens=mode==='full'?r.fullToks:mode==='fast'?r.fastEchoToks:r.rrEchoToks;
  const meta={abs:r.isAbs,tokens,fullTokens:r.fullToks,ms:mode==='fast'?r.fastMs:r.rrMs};
  if(row.upstreamFiltered)return {...meta,upstreamFiltered:true,status:row.upstreamStatus};
  return {...meta,pred:row.pred,correct:row.correct};
}
