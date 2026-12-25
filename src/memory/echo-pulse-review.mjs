// An opt-in register of user-authored follow-ups. No model-generated duties,
// unsolicited notifications or implicit changes to fitness. No copy of drafts.
import { openDatabase, configureConnection } from '../db/engine.mjs';
import { existsSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { randomUUID, createHash } from 'node:crypto';
import { minimumProof } from './echo-proof.mjs';
import { treeCosts, chances } from './echo-pulse-math.mjs';
import { projectEchoPulseAtlas, verifyEchoPulseProjection } from './echo-pulse-projection.mjs';

const clean = (v,n) => typeof v==='string'?v.normalize('NFKC').replace(/[\p{Cc}\p{Cf}]/gu,' ').trim().slice(0,n):'';
const norm = s => clean(s,16384).toLowerCase().replace(/\s+/g,' ');
const digest = obj => createHash('sha256').update(JSON.stringify(obj)).digest('hex');
const fail = (code,message,status=400)=> {throw Object.assign(new Error(message),{code,status});};
const schema = 'echo-pulse/4.4';
const codeKey = /^[a-zA-Z0-9._:-]{1,128}$/;
const stateOf = (row,now) => row.state==='later'&&row.until_ms<=now?'open':row.state;
const reviewable = (r,t) => stateOf(r,t)==='open';
const fields = x => {
  const scope=clean(x.scope,64),title=clean(x.title,160);
  const checks=[...new Set((Array.isArray(x.checks)?x.checks:String(x.checks||'').split(/[,;，、；\n]/u)).map(k=>clean(k,48)).filter(Boolean))];
  if(!scope||!title||!checks.length||checks.length>8)fail('INVALID_INTENT','请填写主题、约定和 1 至 8 个核对项');
  return {scope,title,checks};
};

// Matching a literal only describes coverage of the supplied draft. A missing
// phrase does not establish a real-world omission. Require a complete snapshot
// to report an absent literal; use unknown for partial or unseen material.
export function inspectDraft(checks,text,{complete=false,budget=640}={}) {
  if(!Array.isArray(checks)||!checks.length||checks.length>8 ||typeof text!=='string'||!text.trim())
    return {state:'unknown',missing:[],unverified:checks??[],coverage:null};
  const full=complete===true && text.length<=16384;
  const lines=text.slice(0,16384).normalize('NFKC').split(/(?<=[。;\n!?！？])/u).map(s=>s.trim()).filter(Boolean);
  const units=[],mentioned=new Set(),uncertain=new Set();
  for (const [index,line] of lines.entries()){
    const covers=checks.filter(k=>norm(line).includes(norm(k)));
    if(!covers.length)continue;
    for(const k of covers)mentioned.add(k);
    if(/(?:[?？]|缺少|尚未|还没|未写|缺失|未添加|待补|计划补|取消|撤回|不含|没有|不包含|not yet|missing|todo)/iu.test(line)){
      for(const key of covers)uncertain.add(key);
      continue;
    }
    units.push({id:String(index),available:true,cost:line.length,covers});
  }
  const absent=checks.filter(k=>!mentioned.has(k));
  for (const unit of units) unit.covers=unit.covers.filter(k=>!uncertain.has(k));
  const proof=minimumProof(checks,units,{budget,maxItems:96});
  const matched=new Set(units.flatMap(x=>x.covers));
  const unverified=checks.filter(k=>!matched.has(k)&&(!full||mentioned.has(k)));
  return {state:proof.complete?'covered':proof.state==='budget'?'budget':!full||unverified.length?'unknown':
      absent.length?'gap':proof.state,missing:full?absent:[],unverified,
    coverage:matched.size/checks.length,proof:{lines:proof.selected.map(id=>Number(id)+1),
      optimal:proof.optimal,cost:proof.cost}};
}

/**
 * AgentSoul 4.5.1 · Codex Issue 03 two-stage evidence planner:
 * 1) Linear-time join-tree pruning via treeCosts();
 * 2) Optional exact shared-root union refinement via minimumProof() ONLY on surviving roots.
 */
export function planPulseEvidenceTree(
  bags,
  edges,
  { complete = true, maxRows = 100000, readBudget = Infinity, requirements = null, sharedUnits = null, proofBudget = Infinity } = {},
) {
  const tree = treeCosts(bags, edges, { complete, maxRows, readBudget });
  let proof = null;
  if (tree.status === 'candidate' && Array.isArray(requirements) && requirements.length && Array.isArray(sharedUnits)) {
    const survivingIds = new Set();
    for (const [id, cost] of tree.through.entries()) {
      if (Number.isFinite(cost)) survivingIds.add(id);
    }
    const filteredUnits = sharedUnits.filter((u) => u && survivingIds.has(u.id));
    proof = minimumProof(requirements, filteredUnits, { budget: proofBudget });
  }
  return { ...tree, proof, conclusion: 'unverified', write: false };
}

/**
 * Read-only analytical coverage forecast for non-repeating stateful sweeps (Codex Issue 03 §8).
 */
export function coverageForecast(poolSize, batchSize, k, rounds) {
  if (![poolSize, batchSize, k, rounds].every(Number.isSafeInteger) || poolSize < 1 || batchSize < 1 || k < 1 || k > poolSize || rounds < 0) {
    return null;
  }
  try {
    return chances(poolSize, Math.min(batchSize, poolSize), k, rounds);
  } catch {
    return null;
  }
}

export function createPulseReview({dataDir=null, now=Date.now, readonly=()=>false}={}) {
  const path=dataDir?join(dataDir,'echo-pulse-44.sqlite'):':memory:';
  let db=null;
  function open(write=false) {
    if(write && readonly())fail('READ_ONLY','当前为只读模式',403);
    if(db)return db;
    if(!write && (path===':memory:'||!existsSync(path)))return null;
    if(dataDir&&write)mkdirSync(dataDir,{recursive:true});
    const ro=!write&&readonly();
    const d=openDatabase(path,{readOnly:ro});
    try{
      configureConnection(d,{timeoutMs:800,readOnly:ro,memory:path===':memory:'});
      if(!readonly())d.exec(`
        CREATE TABLE IF NOT EXISTS pulse(
          id TEXT PRIMARY KEY, rev INTEGER NOT NULL, scope TEXT NOT NULL, title TEXT NOT NULL,
          checks TEXT NOT NULL, session TEXT NOT NULL, shared INTEGER NOT NULL,
          state TEXT NOT NULL, until_ms INTEGER NOT NULL, created INTEGER NOT NULL,
          updated INTEGER NOT NULL, actor TEXT NOT NULL, feedback TEXT NOT NULL, review_no INTEGER NOT NULL,
          prepared INTEGER NOT NULL DEFAULT 0, presented INTEGER NOT NULL DEFAULT 0,
          blocked INTEGER NOT NULL DEFAULT 0, last_check TEXT NOT NULL DEFAULT 'unknown'
        );
        CREATE INDEX IF NOT EXISTS pulse_cold ON pulse(state,review_no,created);
        CREATE INDEX IF NOT EXISTS pulse_session ON pulse(session,state);
        CREATE TABLE IF NOT EXISTS pulse_ops(
          op TEXT PRIMARY KEY, binding TEXT NOT NULL, id TEXT NOT NULL, at_ms INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS pulse_receipt(
          id TEXT NOT NULL, rev INTEGER NOT NULL, kind TEXT NOT NULL, event TEXT NOT NULL, at_ms INTEGER NOT NULL,
          PRIMARY KEY (id,rev,kind,event)
        );`);
      db=d;
    }catch(e){d.close();throw e;}
    return db;
  }

  const mobile = caller=>caller?.mobile===true;
  const allowed=(row,caller)=>row && (!mobile(caller)||row.shared===1);
  const visible=(row,caller,t)=>({
    id:row.id,rev:row.rev,title:row.title,scope:row.scope,checks:JSON.parse(row.checks),
    shared:!!row.shared,state:stateOf(row,t),until:row.until_ms,updated:row.updated,
    actor:row.actor||null,feedback:row.feedback||null,reviewed:row.review_no>0,
    prepared:row.prepared,displayed:row.presented,lastCheck:row.last_check,
    ...(!mobile(caller)?{sessionId:row.session}:{}),
  });
  function snapshot(caller={}) {
    const d=open(), t=now();
    const rows=d?d.prepare('SELECT * FROM pulse WHERE (?=0 OR shared=1) ORDER BY updated DESC,rowid DESC').all(+mobile(caller)):[];
    const items=rows.map(r=>visible(r,caller,t));
    const count=state=>items.filter(x=>x.state===state).length;
    return {ok:true,schema,readOnly:!!readonly(),items,stats:{
      total:items.length,open:count('open'),done:count('done'),later:count('later'),stopped:count('stopped'),
      unseen:items.filter(t=>t.state==='open'&&!t.reviewed).length,
      helpful:items.filter(t=>t.feedback==='helpful').length,
      unknown:items.filter(t=>t.lastCheck==='unknown').length,
      effect:'unidentified',
    }};
  }
  const getRow=(d,id,caller)=>{
    const row=d.prepare('SELECT * FROM pulse WHERE id=?').get(clean(id,80));
    if(!allowed(row,caller))fail('NOT_FOUND','没有这项约定或当前不可访问',404);
    return row;
  };
  function transaction(fn) {
    const d=open(true);
    d.exec('BEGIN IMMEDIATE');
    try { const result=fn(d);d.exec('COMMIT');return result; }
    catch(e){d.exec('ROLLBACK');throw e;}
  }
  function remember(d,row,kind,event,t) {
    return d.prepare('INSERT OR IGNORE INTO pulse_receipt VALUES(?,?,?,?,?)')
      .run(row.id,row.rev,kind,event,t).changes>0;
  }
  // Sign tracks first visit. Absolute rank appends new rows behind the
  // current cycle so a stream of insertions cannot starve older records.
  const tail=d=>d.prepare('SELECT COALESCE(MAX(ABS(review_no)),0) AS n FROM pulse').get().n;
  function tick(d,rows) {
    let seq=tail(d);
    const move=d.prepare('UPDATE pulse SET review_no=? WHERE id=?');
    for(const r of rows)move.run(++seq,r.id);
  }

  // Per-turn non-visible nomination, only for an explicitly linked session.
  // Returning a cue does not constitute delivery, user intent or task success.
  function nominate(sessionId,text,event) {
    if(readonly()||!sessionId||!text||!event||!open())return null;
    const t=now(), input=norm(text);
    return transaction(d=>{
      const rows=d.prepare(`SELECT * FROM pulse WHERE session=? AND
        (state='open' OR (state='later' AND until_ms<=?)) ORDER BY ABS(review_no),created,rowid`).all(sessionId,t);
      if(!rows.length)return null;
      // Scan explicit intent keys regardless of heat. Reserve one rotating
      // slot in the same scope for housekeeping, never for random messaging.
      const r=rows.find(v=>input.includes(norm(v.scope))&&v.feedback!=='irrelevant');
      tick(d,rows.slice(0,1));
      if(!r || !remember(d,r,'prepare',digest([sessionId,event]),t))return null;
      d.prepare('UPDATE pulse SET prepared=prepared+1 WHERE id=?').run(r.id);
      return {id:r.id,rev:r.rev,scope:r.scope,checks:JSON.parse(r.checks)};
    });
  }
  function current(cue,sessionId) {
    if(!cue||!sessionId||!open())return false;
    const r=db.prepare('SELECT * FROM pulse WHERE id=? AND rev=? AND session=?').get(cue.id,cue.rev,sessionId);
    return !!r&&reviewable(r,now())&&r.feedback!=='irrelevant';
  }
  function dispatch(input,caller={}) {
    const op=clean(input?.op,80),action=input?.action,t=now();
    if(!codeKey.test(op))fail('MISSING_OPERATION','需要操作标识');
    const identity=digest([caller.device||'desktop',op]);
    if((action==='create'||action==='edit') && input.shared!=null && typeof input.shared!=='boolean')
      fail('SHARING','共享范围需要明确选择');
    const binding=digest(input);
    let result=transaction(d=>{
      const done=d.prepare('SELECT * FROM pulse_ops WHERE op=?').get(identity);
      if(done){
        if(done.binding!==binding)fail('DUPLICATE_OPERATION','操作标识已被使用',409);
        if(action==='inspect') {
          const row=getRow(d,done.id,caller);
          if(row.rev!==input.rev||!reviewable(row,t))fail('STALE','这项约定已发生变化，请刷新',409);
          return {replayed:true,review:inspectDraft(JSON.parse(row.checks),input.text,{complete:input.complete===true})};
        }
        return {replayed:true};
      }
      let id=null,extra={};
      if(action==='create') {
        if(d.prepare('SELECT COUNT(*) AS n FROM pulse').get().n>=512)fail('CAPACITY','请先清理不再需要的约定',409);
        const {scope,title,checks}=fields(input);
        const session=mobile(caller)?'':clean(input.sessionId,128);
        if(session&&!codeKey.test(session))fail('SESSION','会话标识格式有误');
        id=randomUUID();
        const prior=d.prepare(`SELECT * FROM pulse WHERE scope=? AND title=? AND session=? AND
          (?=0 OR shared=1) AND state IN ('open','later')`).get(scope,title,session,+mobile(caller));
        if(prior)fail('DUPLICATE','相同主题已经有这项约定',409);
        d.prepare(`INSERT INTO pulse(id,rev,scope,title,checks,session,shared,state,until_ms,created,updated,actor,feedback,review_no)
          VALUES(?,1,?,?,?,?,?,'open',0,?,?,'','',?)`).run(id,scope,title,JSON.stringify(checks),session,+(mobile(caller)||input.shared===true),t,t,-(tail(d)+1));
      }else if(action==='rotate'){
        const cold=d.prepare(`SELECT * FROM pulse WHERE (?=0 OR shared=1) AND
          (state='open' OR (state='later' AND until_ms<=?)) ORDER BY ABS(review_no),created,rowid LIMIT 8`).all(+mobile(caller),t);
        tick(d,cold);
        extra.cold=cold.map(r=>r.id);
      }else{
        const row=getRow(d,input.id,caller);
        if(row.rev!==input.rev)fail('STALE','其他端已更新，请刷新后再操作',409);
        id=row.id;
        if(action==='inspect'){
          if(!reviewable(row,t))fail('INACTIVE','这项约定当前不在复核范围',409);
          const result=inspectDraft(JSON.parse(row.checks),input.text,{complete:input.complete===true});
          tick(d,[row]);
          d.prepare('UPDATE pulse SET last_check=? WHERE id=?').run(result.state,id);
          extra.review=result;
        }else if(action==='shown'){
          if(!reviewable(row,t))fail('INACTIVE','该版本已停止展示',409);
          // A client confirms a rendered, concrete cue once per goal version.
          // Never infer reading or benefit from a transport acknowledgement.
          if(row.last_check!=='gap')fail('NO_VISIBLE_GAP','没有已核验的缺项',409);
          if(remember(d,{...row,rev:0},'shown',digest([row.scope,row.title,row.checks]),t))
            d.prepare('UPDATE pulse SET presented=presented+1 WHERE id=?').run(id);
        }else if(action==='delete'){
          if(mobile(caller))fail('DESKTOP_ONLY','请在电脑端删除',403);
          d.prepare('DELETE FROM pulse_receipt WHERE id=?').run(id);
          d.prepare('DELETE FROM pulse WHERE id=?').run(id);
        }else if(action==='edit'){
          if(mobile(caller))fail('DESKTOP_ONLY','请在电脑端修改约定',403);
          const {scope,title,checks}=fields(input);
          const session=clean(input.sessionId??row.session,128);
          if(session&&!codeKey.test(session))fail('SESSION','会话标识格式有误');
          d.prepare(`UPDATE pulse SET title=?, scope=?, checks=?, session=?, shared=?, rev=rev+1,
            updated=?, last_check='unknown', feedback='', review_no=? WHERE id=?`)
            .run(title,scope,JSON.stringify(checks),session,+(input.shared==null ? row.shared===1 : input.shared===true),t,-(tail(d)+1),id);
        }else{
          let state=stateOf(row,t), actor=row.actor, feedback=row.feedback, until=row.until_ms;
          if(action==='helpful'||action==='irrelevant') feedback=action;
          else if(action==='reopen') {
            if(mobile(caller)&&state==='stopped')fail('DESKTOP_ONLY','请在电脑端恢复已停止的事项',403);
            state='open';until=0;actor='';feedback='';
          }else if(action==='stop') {state='stopped';until=0;actor='';}
          else if(action==='done'&&state!=='stopped'){
            state='done';until=0;
            actor=['assistant','user','other'].includes(input.actor)?input.actor:'user';
          }else if(action==='later'&&state==='open'){
            until=input.until??(t+86400000);
            if(!Number.isSafeInteger(until)||until<=t||until>t+366*86400000)fail('TIME','延后时间无效');
            state='later';
          }else fail('BAD_TRANSITION','不支持此状态变更',409);
          d.prepare(`UPDATE pulse SET rev=rev+1,updated=?, state=?,actor=?,feedback=?,until_ms=? WHERE id=?`)
            .run(t,state,actor,feedback,until,id);
        }
      }
      d.prepare('INSERT INTO pulse_ops VALUES(?,?,?,?)').run(identity,binding,id||'',t);
      return {changedId:id,...extra};
    });
    return {...snapshot(caller),...result};
  }
  return {snapshot,dispatch,nominate,current,planEvidenceTree:planPulseEvidenceTree,coverageForecast,close(){db?.close();db=null;}};
}

export function pulseReply(board,command,caller) {
  if(!board)return {status:503,body:{ok:false,code:'UNAVAILABLE',error:'当前核心未启用图脉冲复核'}};
  try{return {status:200,body:command==null?board.snapshot(caller):board.dispatch(command,caller)};}
  catch(error){
    const bad=error.status>=400&&error.status<500;
    return {status:bad?error.status:503,body:{ok:false,code:bad?error.code:'PULSE_OFFLINE',
      error:bad?error.message:'复核服务暂不可用，请稍后重试'}};
  }
}
export { projectEchoPulseAtlas, verifyEchoPulseProjection };

/**
 * Bounded 4.5.2 projection wrapper for ECHO-Pulse review snapshots.
 * Enforces privacy redaction on unauthorized items (never leaking titles/IDs).
 */
export function buildPulseAtlasProjection(items, { maxVisible = 32, maxPerQuadrant = 8, ledgerFrozen = false } = {}) {
  const safeItems = Array.isArray(items) ? items : [];
  const mapped = [];
  const seen = new Set();
  for (let i = 0; i < safeItems.length; i += 1) {
    const it = safeItems[i];
    if (!it || typeof it !== 'object') continue;
    const rawId = typeof it.id === 'string' && it.id.trim() ? it.id.trim() : `pulse-${i}`;
    if (seen.has(rawId)) continue;
    seen.add(rawId);
    const isAllowed = it.allowed !== false;
    const state = it.state || 'open';
    const group = state === 'open' ? (it.reviewed ? 0 : 3) : (state === 'later' ? 2 : 1);
    const epistemicState = state === 'done'
      ? 'historical'
      : (it.lastCheck === 'gap'
        ? 'conflict'
        : (it.lastCheck === 'covered' ? 'active' : 'gated_pending'));
    const proofKey = it.lastCheck === 'covered' ? `pulse:${rawId}:rev${Number(it.rev) || 1}` : '';
    const pulseTag = !it.reviewed && state === 'open'
      ? 'review'
      : (state === 'later' ? 'next_read' : null);
    mapped.push({
      id: rawId,
      label: isAllowed ? String(it.title || rawId) : 'redacted',
      group,
      epistemicState,
      proofKey,
      allowed: isAllowed,
      anchored: state === 'open' && Boolean(it.reviewed),
      pulseTag,
      ...(isAllowed ? {} : { reason: 'permission_denied' }),
    });
  }
  const projection = projectEchoPulseAtlas(
    { items: mapped, edges: [], ledgerFrozen: Boolean(ledgerFrozen) },
    { maxVisible, maxPerQuadrant },
  );
  return {
    schema: projection.schema,
    limits: projection.limits,
    nodes: projection.nodes,
    supplementCount: projection.supplement.length,
    pulseSummary: projection.pulseSummary,
    coverage: projection.coverage,
    auditMeta: projection.auditMeta,
  };
}
