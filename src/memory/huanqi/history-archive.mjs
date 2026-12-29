// Compaction may index old, completed tool exchanges without treating the
// output of a program as a human instruction. Originals never leave the log.
import {createHash} from 'node:crypto';

const MACHINE_KINDS = new Set(['system','system-push','plugin','plugin-push','automation',
  'scheduler','scheduled','heartbeat','pulse','world-event','world-pulse','autonomy','system-event']);
export function isMachineUser(f) {
  if(!f || f.type!=='user'||f.steer===true)return false;
  // Do not classify a real message by its body. A quoted banner is still
  // something the user typed. Markers must originate at the host boundary.
  const s=f.source;
  if(s?.isOwner===true||s?.human===true)return false;
  return f.synthetic===true||f.automated===true||s?.synthetic===true||
    MACHINE_KINDS.has(typeof s==='string'?s:s?.kind)||MACHINE_KINDS.has(s?.origin);
}

const readable=(f,permit)=>f&&Number.isSafeInteger(f.seq)&&f.seq>=0&&!f.deleted&&!f.redacted&&!f.revoked&&
   f.accessDenied!==true&&f.readable!==false&&!f.pinned&&!f.keepRaw&&!f.requireExact&&
   f.pending!==true&&(!permit||permit(f)===true);
function key(f) {
  return typeof f.callId==='string'&&f.callId?JSON.stringify([f.turnId??'',f.callId]):null;
}

// Older summaries can use a range for a scalar with no exact frame.
// Only rebind after scanning the available original dialogue and finding
// one unmodified dialogue frame contains the full value. No fuzzy joins.
export function scalarLookup(checkpoint,sid) {
  const rows=checkpoint?.compactionFidelity?.pass===true?checkpoint.compactionFidelity.restoredItems:null;
  const pending=new Map();
  for(const a of Array.isArray(rows)?rows.slice(0,96):[]){
    if(a?.seq!=null||a?.kind!=='critical_restore'||a.unitCount!==1||
      !['file_path','version','identifier','error_code'].includes(a.type)||
      typeof a.raw!=='string'||a.raw.length<4||a.raw.length>150)continue;
    const id='v4log:'+sid+'#seq=';
    const match=String(a.ptr||'').startsWith(id)&&String(a.ptr).slice(id.length).match(/^(\d+)-(\d+)$/u);
    if(!match || +match[2]>checkpoint.coveredToSeq || +match[2]<+match[1])continue;
    if(pending.size>=12)break;
    pending.set(a,{lo:+match[1],hi:+match[2],hit:null,count:0});
  }
  let budget=16000000;
  return {needed:pending.size,accept(f) {
    if(!pending.size||budget<=0||!Number.isSafeInteger(f?.seq)||!['user','assistant'].includes(f.type))return;
    const body=String(f.text||f.content||'');
    budget-=body.length*pending.size;
    if(budget<=0)return;
    for (const [a,r] of pending){
      if(f.seq<r.lo||f.seq>r.hi||!body.includes(a.raw))continue;
      r.hit=f;r.count++;
    }
  }, matches() {
    return budget<=0?[]:[...pending].filter(([,r])=>r.count===1&&readable(r.hit)&&!isMachineUser(r.hit))
      .map(([anchor,r])=>[anchor,r.hit]);
  }};
}

export function rebindCheckpoint(active,checkpoint,sid,lookup,permit) {
  if(!checkpoint||!Array.isArray(active)||!lookup?.needed)return active;
  const index=active.findLastIndex(x=>x?.type==='summary' && x.seq===checkpoint.seq);
  if(index<0)return active;
  const matched=new Map(lookup.matches().filter(([,f])=>!permit||permit(f)===true));
  if(!matched.size)return active;
  const cf=checkpoint.compactionFidelity;
  const restoredItems=cf.restoredItems.map(x=>{
    const match=matched.get(x);
    return match?{...x,seq:match.seq,ptr:'v4log:'+sid+'#seq='+match.seq}:x;
  });
  const out=active.slice();
  out[index]={...checkpoint,compactionFidelity:{...cf,restoredItems}};
  return out;
}

// Tool failures keep their outcome and exact pointer, not a fabricated success.
// The receipt is a locator only. It never authorizes a read or a future action.
export function archiveCompletedTools(frames,available,sid,permit,readTool,{keepPacked=false}={}) {
  if(!/^[A-Za-z0-9._~-]{1,128}$/u.test(sid)||!Array.isArray(available))return null;
  const events=new Map(), bySeq=new Map(), packed=new Set();
  const inBatch=new Set(frames);
  const heads=new Set();
  for(const f of frames){
    if(f?.type==='summary'&&f.compactionFidelity?.pass===true){
      for(const a of (f.compactionFidelity.restoredItems||[]).slice(0,96))if(Number.isSafeInteger(a?.seq))heads.add(a.seq);
    }
  }
  for(const f of available){
    if(!f||!Number.isSafeInteger(f.seq))continue;
    if(bySeq.has(f.seq))return null;
    bySeq.set(f.seq,f);
    if(!['tool_call','tool_result'].includes(f.type))continue;
    const id=key(f);
    if(!id)continue;
    const v=events.get(id)||{};
    if(v[f.type])v.ambiguous=true;
    v[f.type]=f;events.set(id,v);
  }
  const older=new Set();
  for(const v of events.values()){
    const a=v.tool_call,b=v.tool_result;
    if(v.ambiguous||!a||!b||a.seq>=b.seq||a.name!==b.name)continue;
    if(!inBatch.has(b)&&!heads.has(b.seq))continue;
    if(!readable(a,permit)||!readable(b,permit))continue;
    if(b.truncated&&!b.toolPtr&&!b.outputRef)continue;
    if(!String(readTool(b)||'').trim()&&!b.toolPtr&&!b.outputRef)continue;
    if(inBatch.has(a)&&inBatch.has(b)){
      packed.add(a);packed.add(b);
    }else if(!inBatch.has(a)&&!inBatch.has(b)&&heads.has(b.seq)){
      older.add(b.seq);
    }
  }
  const results=new Map();let stripped=0,verifiedBundles=0;
  const projected=[];
  for(const f of frames){
    if(packed.has(f)){
      if(f.type==='tool_result')results.set(f.seq,f);
      continue;
    }
    if(f?.type==='summary'&&f.compactionFidelity?.pass===true&&Array.isArray(f.compactionFidelity.restoredItems)){
      const restoredItems=f.compactionFidelity.restoredItems.filter(a=>{
        if(!older.has(a?.seq)||!a.raw||a.kind==='source_condition')return true;
        const previous=bySeq.get(a.seq);
        const snapshot=String(readTool(previous)||'').replace(/\s+/gu,' ').trim();
        const raw=String(a.raw).replace(/\s+/gu,' ').trim();
        // The v4.5+ packer joins up to six scalar units from the same
        // frame with " ; ". They need not be adjacent in the original.
        // Never parse arbitrary prose, trust a partial match or cross frames.
        if(!raw || (a.ptr && a.ptr!=='v4log:'+sid+'#seq='+a.seq))return true;
        if(!snapshot.includes(raw)){
          if(keepPacked)return true;
          if(!['critical_restore','conflict_restore'].includes(a.kind)||
             !['identifier','metric','file_path','version','error_code'].includes(a.type)||
             !Number.isInteger(a.unitCount)||a.unitCount<2||a.unitCount>6||raw.length>150)return true;
          const parts=raw.split(' ; ');
          if(parts.length!==a.unitCount||new Set(parts).size!==parts.length||
              parts.some(x=>!x.trim()||/[;；]/u.test(x)||!snapshot.includes(x)))return true;
          verifiedBundles++;
        }
        results.set(a.seq,previous);stripped++;return false;
      });
      projected.push({...f,compactionFidelity:{...f.compactionFidelity,restoredItems}});
    }else projected.push(f);
  }
  if(!results.size)return null;
  const ordered=[...results.values()].sort((a,b)=>a.seq-b.seq);
  const failed=ordered.filter(f=>f.ok===false||String(readTool(f)).startsWith('[失败]'));
  const digest=createHash('sha256');
  for(const f of ordered)digest.update(JSON.stringify([sid,f.seq,f.turnId,f.callId,f.name,f.ok,readTool(f)]));
  const refs=[...new Set([ordered[0],...failed.slice(-2),ordered.at(-1)])].map(f=>'v4log:'+sid+'#seq='+f.seq);
  const receipt={version:1,count:ordered.length,verifiedBundles,removedOldToolAnchors:stripped,failed:failed.length,
    truncated:ordered.filter(f=>f.truncated).length,first:ordered[0].seq,last:ordered.at(-1).seq,
    proof:digest.digest('hex'),refs};
  const note='【历史工具索引】已配对 '+receipt.count+' 项，含失败 '+receipt.failed+' 项，原来已截断 '+receipt.truncated+
    ' 项。仅供定位，结论与参数须凭权限回查 tool_log_read。示例位置 '+refs.join(' ');
  return {projected,receipt,note};
}
