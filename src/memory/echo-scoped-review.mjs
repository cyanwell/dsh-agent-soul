// Request-local supplementary evidence review. This path never writes a
// score, acknowledges a memory, authorizes a tool or supplies an answer.
import {createHash} from 'node:crypto';
import {eligibleUserWord} from './echo-cold-review.mjs';
import {createEvidenceBridge} from './echo-evidence-bridge.mjs';
import {classifyChineseStateTransition,inspectUtterance} from './echo-event-worlds.mjs';
import {isInjectedText} from '../db/echo-injection-guard.mjs';

const sha=x=>createHash('sha256').update(JSON.stringify(x)).digest('hex');
const unavailable=()=>Object.assign(new Error('原件或所属版本不可用于补查'),{code:'SCOPE_UNAVAILABLE'});
const readSource=(db,id)=>db.prepare('SELECT * FROM echo_index_sources WHERE echo_source_id=?').get(id);
const epoch=s=>sha([s.echo_source_id,s.namespace,s.generation,s.state,s.source_sha256,s.source_version,s.words_count]);
const validOrigin=/^(log|v4log):([^#\r\n]{1,255})#seq=(\d+)$/u;

// An event can mention a disabled device without withdrawing a claim.
// Interrogative sentences (e.g. "取消了吗？", "is it cancelled?") are queries, never transitions.
// Describe textual cues, never a new authorization or an inferred cause.
const INTERROGATIVE_CUE_RE = /(?:[?？]\s*$|(?:吗|呢|么|否)\s*[。.!！?？]*$|(?:是否|是不是|会不会|有没有|到底|究竟)(?=.*(?:撤回|撤销|废止|取消|废弃|停用|改为|改成|调整为|变更为|替换为|更新为|改到|withdrawn|revoked|cancelled|changed))|^\s*(?:is|was|were|are|did|does|has|have|can|could|should|would)\b[^.!。\n]{0,48}\b(?:withdraw\w*|revok\w*|cancell?ed|chang\w*|revis\w*))/iu;

export function evidenceCue(text) {
  const raw = String(text ?? '');
  const attribution=inspectUtterance({text: raw}).attribution;
  if (INTERROGATIVE_CUE_RE.test(raw.trim())) {
    return {attribution,transition:'none'};
  }
  let transition=classifyChineseStateTransition(raw).transition;
  if(transition==='withdraw' && !/(?:撤回|撤销|废止|取消|废弃|不再有效|不再适用|withdrawn|revoked|cancelled)/iu.test(raw)){
    transition=/(?:调整为|改为|变更为|替换为|改成|更新为|改到|changed to)/iu.test(raw)?'revise':'none';
  }
  return {attribution,transition};
}

export function reviewEvidenceWindow(store,{ptr,sourceId,query,previousEpoch=null}={},access={}){
  if(!store?.db||typeof store.echoOpen!=='function'||typeof access.allow!=='function')throw unavailable();
  const m=typeof ptr==='string'&&ptr.match(validOrigin);
  if(!m||!Number.isSafeInteger(+m[3])||typeof sourceId!=='string'||!sourceId||sourceId.length>180||
    typeof query!=='string'||!query.trim()||query.length>512)throw unavailable();
  const session=m[2],seq=+m[3];
  const source=readSource(store.db,sourceId);
  if(source?.state!=='committed'||source.namespace!==m[1])throw unavailable();
  const scope=sha([epoch(source),session]);
  if(previousEpoch!=null&&previousEpoch!==scope)throw unavailable();
  const open=(id,requireHuman=true)=>{
    const hit=store.echoOpen(id,{echoSourceId:sourceId,viewer:access.viewer,contextRadius:0,
      includeCold:false,includeV4Fallback:false});
    const w=hit?.word;
    if(!w||hit.kind!=='word'||hit.ok===false||hit.ptr!==id||hit.source?.echoSourceId!==sourceId||
       w.session!==session||!Number.isSafeInteger(w.seq)||source.namespace+':'+session+'#seq='+w.seq!==id||
       w.truncated||w.revoked||w.accessDenied||w.deleted||w.redacted||w.readable===false||access.allow(w)!==true||
       typeof w.text!=='string'||!w.text.trim()||isInjectedText(w.text))return null;
    if(requireHuman&&(!eligibleUserWord(source,w)||w.text.length>4096))return null;
    return {ptr:id,scope,role:w.role,text:w.text,allowed:true,current:true,
      order:w.seq,revision:sha([scope,id,w.role,w.kind,w.text])};
  };
  const root=open(ptr,false);
  if(!root)throw unavailable();
  // A bounded index scan on (source,session,seq). The shared repository
  // never becomes one search scope. Re-open each retained hit independently.
  const select=(before)=>store.db.prepare(`SELECT seq FROM echo_words
     WHERE echo_source_id=? AND session=? AND seq `+(before?'<=':'>')+
     ` ? AND role='user' AND truncated=0 AND content_class='dialogue'
       ORDER BY seq `+(before?'DESC':'ASC')+' LIMIT 49').all(sourceId,session,seq);
  const left=select(true),right=select(false);
  const bridge=createEvidenceBridge({scope,capacity:96});
  const seen=new Set();
  let incomplete=left.length>48||right.length>48;
  try {
    for(const row of [...left.slice(0,48).reverse(),...right.slice(0,48)]){
      if(!Number.isSafeInteger(row.seq)||seen.has(row.seq))throw unavailable();
      seen.add(row.seq);
      const id=source.namespace+':'+session+'#seq='+row.seq;
      let value;
      try{value=open(id)}catch{value=null}
      if(!value){incomplete=true;continue}
      bridge.put(value);
    }
    const result=bridge.suggest(query,{scope,base:[{ptr}],limit:3,reopen:open});
    const items=result.additional.map(item=>{
      const row=open(item.ptr);
      if(!row||row.revision!==item.revision)throw unavailable();
      return {ptr:item.ptr,via:item.relation,...evidenceCue(row.text)};
    });
    if(epoch(readSource(store.db,sourceId))!==epoch(source)||open(ptr,false)?.revision!==root.revision)throw unavailable();
    return {ok:true,epoch:scope,items,partial:incomplete || result.code==='cutoff',windowLimit:96,
      automaticPush:false,write:false,causalEffect:'unidentified',verifiedAnswer:false};
  } finally {bridge.clear()}
}
