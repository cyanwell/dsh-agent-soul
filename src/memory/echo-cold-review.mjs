import { isInjectedText } from '../db/echo-injection-guard.mjs';

// Browse one authorized source/session in index order. This is not a second
// vector ranking. Only explicit user clauses are proposed; nothing is adopted.
const cue=/(?:请记住|下次|一定要|需要|务必|别忘|必须|不要|禁止|约定|记得|届时|待办|提醒我|还要|发布前|keep in mind|remember to|please remember|next time|do not|must|before release)/iu;
const qualifier=/(?:[?？]|已经撤回|已取消|不再需要|不用再|假如|假设|if we|cancelled|superseded)/iu;
const dataError=(code,message)=>Object.assign(new Error(message),{code});
export function reviewColdOrigins(store,{ptr,sourceId,cursor=null,epoch=null,limit=8}={}) {
  if(typeof ptr!=='string'||typeof sourceId!=='string'||!sourceId||sourceId.length>180||
    !/^(?:v4log|log):[^#\r\n]{1,255}#seq=\d+$/u.test(ptr))throw dataError('COLD_ORIGIN_REQUIRED','请选择带来源的会话原件');
  const root=store.echoOpen(ptr,{echoSourceId:sourceId});
  if(root?.kind!=='word'||root.source?.echoSourceId!==sourceId||root.ptr!==ptr||!root.word?.session)
    throw dataError('COLD_ORIGIN_REQUIRED','当前原件无法核实');
  const {session}=root.word;
  const source=store.db.prepare('SELECT state,generation,namespace,source_sha256 FROM echo_index_sources WHERE echo_source_id=?').get(sourceId);
  if(source?.state!=='committed'||!['v4log','log'].includes(source.namespace))throw dataError('COLD_SOURCE_UNAVAILABLE','该来源暂不可读');
  const stamp=String(source.generation)+'/'+source.source_sha256;
  if(epoch!=null && epoch!==stamp)throw dataError('COLD_SOURCE_CHANGED','原件版本已变化，请重新打开');
  const start=cursor==null?-1:Number(cursor);
  if(!Number.isSafeInteger(start)||start< -1 || (start>=0&&epoch==null))
    throw dataError('COLD_CURSOR','请重新打开原件');
  const count=Math.min(12,Math.max(1,Number.isInteger(limit)?limit:8));
  const rows=store.db.prepare(`SELECT word_ord,seq FROM echo_words
    WHERE echo_source_id=? AND session=? AND word_ord>? AND role='user'
      AND truncated=0 AND content_class='dialogue' ORDER BY word_ord LIMIT 33`).all(sourceId,session,start);
  let last=start,processed=0;
  const items=[];
  for(const row of rows){
    if(items.length===count||processed>=32)break;
    last=row.word_ord;processed++;
    const ref=source.namespace+':'+session+'#seq='+row.seq;
    let o;
    try{o=store.echoOpen(ref,{echoSourceId:sourceId});}catch{continue;}
    if(o.source?.echoSourceId!==sourceId||o.ptr!==ref||o.word?.session!==session||
       o.word?.role!=='user'||o.word.truncated||!['human','chat','user','message'].includes(o.word.kind))continue;
    const text=String(o.word.text||'');
    if(!text||text.length>8000||isInjectedText(text))continue;
    const clause=text.split(/(?<=[。！？?!\n])|\.\s+/u).map(s=>s.trim()).find(s=>s.length>=4&&s.length<=200&&cue.test(s)&&!qualifier.test(s));
    if(clause)items.push({ptr:ref,sourceId,clause});
  }
  return {ok:true,items,epoch:stamp,processed,next:processed<rows.length?last:null};
}
