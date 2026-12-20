// Synthetic local evidence only. No host connections, no messages or model accounts.
import { mkdtempSync,rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join,dirname } from 'node:path';
import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import {fileURLToPath,pathToFileURL} from 'node:url';
const root=dirname(dirname(fileURLToPath(import.meta.url)));
const lib=(f)=>import(pathToFileURL(join(root,'src',f)));
const {openMetaStore,buildSearchText}=await lib('db/index.mjs');
const {createEchoGraphHmmTracker}=await lib('db/echo-graph-hmm.mjs');
const {ensureGraphSchema,MO_GRAPH_SID,encodeEdgeTarget}=await lib('db/echo-graph.mjs');
const {createHmmActiveDispatcher}=await lib('organs/hmm-active-dispatcher.mjs');
test("graph dispatcher lifecycle with simultaneous sources, expiry, ledger revocation and host receipts",async t=>{
const dir=mkdtempSync(join(tmpdir(),'ion-delivery-'));
const meta=openMetaStore({path:join(dir,'meta.sqlite'),mode:'readwrite'});
const graph=openMetaStore({path:join(dir,'echo-graph.db'),mode:'readwrite'});
let now=Date.parse('2026-12-17T00:00:00Z');
const time = new Date(now).toISOString();
const hash=text=>createHash('sha256').update(text,'utf8').digest('hex');
const outcomes=[];const check=(name,ok,details)=>outcomes.push({name,pass:!!ok,...details});
const sample=[];
try{
 meta.migrate();ensureGraphSchema(graph.db);
 const db=meta.db;
 const insertSource=db.prepare("INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES (?,?,?,?,1,'committed',?,'{}',?,0,0,?,4096,?,?,'synthetic')");
 const add=db.prepare("INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES (?,?,?,?,?,'ws',?,1,'demo.jsonl','assistant','chat',?,0,?,?,?)");
 const fts=db.prepare("INSERT INTO echo_words_fts(search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES(?,?,?,?,?,?)");
 const gn=graph.db.prepare("INSERT INTO gn (sid,node_id,kind,session,seq,t_ms,calls) VALUES(?,?,?,?,?,?,0)");
 const ge=graph.db.prepare("INSERT INTO ge(sid,src,dst,kind,weight) VALUES(?,?,?,?,?)");
 const body='追查 LunarSceneRenderer 在 lunar-tide.mjs 中的夜景发丝高光混合和线条抗锯齿配置。';
 const sky='LunarSceneRenderer 在 lunar-tide.mjs 的夜景发丝高光混合怎么调？';
 const tea='炭火乌龙茶冲泡时，第一道注水九十度出汤，保留兰香。';
 const travel='周六蓝湾放映会改至海岸邮局，开场不变，提前十分钟签到。';
 const registry={};
 const addSource=(sid,rows)=>{
  insertSource.run(sid,'/demo/'+sid,'echo-index/1','v4log',rows.length,rows.length,hash(sid),time,time);
  rows.forEach(([sess,text,cls='dialogue'],i)=>{
   add.run(sid,i,i+1,time,sess,1,text.length,text,hash(text+i),cls);
   fts.run(buildSearchText(text).searchText,text,sid,i,sess,1);
   gn.run(sid,'w:'+i,'word',sess,1,now);
   registry[sess]=i;
  });
 };
 const fill=n=>Array.from({length:n},(_,i)=>['wall'+i,'普通工作记录 '+i+' 号，梳理需求、配置文件、接口日志和操作说明。']);
 const noise='如何配置文件和系统日志的显示？';
 const jobs=[
  ['PanoramaTilePainter','panorama-tiles.mjs','等距网格渲染与分片坐标'],
  ['MoonlitAudioDeck','audio-deck.mjs','频谱叠加与混响残留控制'],
  ['ScriptCutComposer','cuts.mjs','转场时间轴与片头卡点校准'],
  ['CoralCanvasPanel','paint-mesh.mjs','透视网格与画布笔刷采样'],
  ['StellarSeedCatalog','seed-index.mjs','星图索引的合并排序'],
  ['OrchidStoryBoard','orchid-board.mjs','分镜线性导入与文本拼接'],
  ['AuroraStageGallery','aurora-gallery.mjs','动态灯光插值与蒙版'],
  ['TimeSliceMixer','wave-merge.mjs','环境声跨段过渡和同拍试听']
 ];
 const card='银杏镇放映日的乐队彩排时刻与灯光调试计划，演出队员请提前集合。';
 const ledger='银杏镇放映日乐队彩排和灯光调试的集合地点设在东岸排练厅二楼。';
 db.exec('BEGIN');graph.db.exec('BEGIN');
 addSource('common',[['moon',body],['tea',tea],['rain',travel],['rehearsal',card],
   ['tool','[TOOL_REF z] 备份 OceanLensWork 在 ocean-light.mjs 里的审校结果修复。'],
   ['not-dialogue','LensShifter 在 lens-scroll.mjs 的星轨自动捕获成功。','other'],
   ...jobs.map(([name,file,t],i)=>['art-'+i,name+' 在 '+file+' 处理中，'+t+'使用采样模板分层完成。']),...fill(220)]);
 const ins=db.prepare("INSERT INTO mo_ledger (t,type,text,by,actor_session,ref,feel,by_user) VALUES(?, 'fact', ?, 'fixture', 'fixture-session', ?, null,0)");
 const old=Number(ins.run(time,ledger,'v4log:rehearsal#seq=1').lastInsertRowid);
 gn.run(MO_GRAPH_SID,'mo:'+old,'mo','mo_ledger',old,now);
 ge.run('common','w:3',encodeEdgeTarget('common',MO_GRAPH_SID,'mo:'+old),'mo_anchor',1);
 db.exec('COMMIT');graph.db.exec('COMMIT');
 const start=(opts={})=>{
  const tracker=createEchoGraphHmmTracker(opts);
  const d=createHmmActiveDispatcher({tracker,nowFn:()=>now});
  const turn=async(sid,text,params={})=>{
   now+=2000;
   const start=performance.now();
   const res=await d.observeAndDeliver({sessionId:sid,text,metaDb:db,graphDb:graph.db,nowMs:now,...params});
   sample.push(performance.now()-start);
   return res;
  };
  return {turn,d,tracker};
 };
 const {turn,d,tracker}=start();
 const f=await turn('A',sky);
 check('strong.first',f.pushed?.session==='moon',{action:f.chainAction,ptr:f.pushed?.ptr});
 const delta=d.consumePendingMcpDelta('A');check('delta.once',delta&&!d.consumePendingMcpDelta('A'));
 const original=d.getLoadedChainBlock('A');
 const held=await turn('A','LunarSceneRenderer 的这段线条再平滑一点');
 check('dwell.quiet',held.chainAction==='held'&&original===d.getLoadedChainBlock('A')&&!d.consumePendingMcpDelta('A'));
 const shift=await turn('A',tea);check('topic.withdraw',shift.chainAction==='unloaded'&&!d.getLoadedChainBlock('A'),{action:shift.chainAction});
 const tea2=await turn('A','炭火乌龙茶第一道注水九十度后怎样出汤保留兰香？');
 check('topic.new',tea2.activeChain?.primarySession==='tea',{action:tea2.chainAction});
 for(const [i,[name,file,t]] of jobs.entries()){
  const hit=await turn('work-'+i,'帮我检查 '+name+' 在 '+file+' 的'+t);
  check('strong.'+i,hit.pushed?.session==='art-'+i,{action:hit.chainAction,ptr:hit.pushed?.ptr});
 }
 for(const [i,q] of [noise,'嗯，好的','没有记录的 HazeWalkPlanner 具体价格是多少？','OceanLensWork 在 ocean-light.mjs 里的审校结果修复','核对 LensShifter 在 lens-scroll.mjs 的星轨自动捕获','想去附近的花店，哪条路方便？'].entries()){
  let pass=true;
  for(let j=0;j<3;j++){const r=await turn('N'+i,q);pass=pass&&!r.pushed&&!d.getLoadedChainBlock('N'+i)}
  check('silence.'+i,pass);
 }
 const self=await turn('moon',sky);check('own-session',!self.pushed);
 const milestone=await turn('B',sky);const changed=await turn('B',sky,{milestone:true});
 check('milestone.single',milestone.activeChain&&changed.stageVersion===2&&changed.chainAction==='updated');
 const ttl=start({idleTtlMs:1500});const first=await ttl.turn('ttl',sky);
 const post=await ttl.turn('ttl','好的');
 check('ttl.on-resume',first.pushed&&post.chainAction==='observing'&&!ttl.d.getLoadedChainBlock('ttl'),{after:post.chainAction,slot:!!ttl.d.getLoadedChainBlock('ttl')});
 const small=start({maxSessions:1});await small.turn('prior',sky);await small.turn('other',noise);
 check('lru.invalidates-slot',!small.tracker.getActiveChain('prior')&&!small.d.getLoadedChainBlock('prior')&&!small.d.consumePendingMcpDelta('prior'));
 await turn('prune',sky);tracker.pruneIdleSessions(1,now+10);
 check('prune.invalidates-slot',!d.getLoadedChainBlock('prune')&&!d.consumePendingMcpDelta('prune'));
 const active=await turn('ledger',card);check('ledger.load',active.activeChain?.primaryNodeId==='mo:'+old,{ptr:active.activeChain?.primaryPtr,action:active.chainAction});
 const current=Number(ins.run(time,'银杏镇放映日彩排改至西岸剧场。','v4log:rehearsal#seq=1').lastInsertRowid);
 const schema=db.prepare("pragma table_info('mo_ledger_supersede')").all();
 const cols=schema.filter(c=>c.name!=='id'&&!c.dflt_value);
 db.prepare('INSERT INTO mo_ledger_supersede('+cols.map(c=>c.name)+') VALUES ('+cols.map(()=>'?')+')').run(...cols.map(c=>c.name==='old_mo_id'?old:c.name==='new_mo_id'?current:c.name==='t'?time:'fixture'));
 const updated=await turn('ledger',card);
 check('ledger.revoke-resident',active.activeChain?.primaryNodeId==='mo:'+old&&updated.activeChain?.primaryNodeId!=='mo:'+old&&!d.getLoadedChainBlock('ledger').includes('东岸排练厅'),{ptr:updated.activeChain?.primaryPtr});
 const fresh=await turn('new-ledger',card);
 check('ledger.reject-superseded',fresh.activeChain?.primaryNodeId!=='mo:'+old,{ptr:fresh.activeChain?.primaryPtr});
 // Cross-source competition. More out-of-scope lexical matches than the oversampling limit.
 addSource('external',Array.from({length:49},(_,i)=>['near'+i,body+' '+i]));
 addSource('focus',[['sole-target',body+' 这份记录是当前团队已复核的画面规范。'],...fill(220).map(([s,t])=>['f-'+s,t])]);
 const scoped=start();
 const pull=await scoped.turn('scope',sky,{echoSourceId:'focus'});
 check('scope.pre-limit',pull.pushed?.session==='sole-target',{ptr:pull.pushed?.ptr,action:pull.chainAction});
 const gone=await scoped.turn('scope',sky,{echoSourceId:'missing'});
 check('scope.drop-resident',!!pull.activeChain&&!gone.activeChain&&!scoped.d.getLoadedChainBlock('scope'));
 // Same source, familiar strong identifiers, different information need.
 const clockSession=start();
 const anchor=await clockSession.turn('clock-check',sky,{echoSourceId:'common'});
 assert.equal(anchor.pushed?.session,'moon');
 const missing=await clockSession.turn('clock-check','LunarSceneRenderer 在 lunar-tide.mjs 的夜景高光校准几点开始？',{echoSourceId:'common'});
 assert.ok(!missing.pushed && !clockSession.d.getLoadedChainBlock('clock-check'));
 assert.ok(!clockSession.d.consumePendingMcpDelta('clock-check'));
 // A -> B -> A. A shifted node can survive in the inspector, but the old
 // dwell count and weight cannot pay for the first push of a new topic.
 const epochs=start({enableFastTrack:false});
 const repeat=()=>epochs.turn('epochs',sky,{echoSourceId:'common'});
 for(let i=0;i<5;i++) await repeat();
 const departure=await epochs.turn('epochs',tea,{echoSourceId:'common'});
 assert.ok(departure.topicShifted);
 const oldNode=epochs.tracker.getSessionState('epochs',now).hotNodes.find(c=>c.session==='moon');
 assert.ok(oldNode?.shiftedOut && oldNode.ephemeralWeight>0);
 const returned=await repeat();
 assert.ok(returned.topicShifted);
 const restarted=epochs.tracker.getSessionState('epochs',now).hotNodes.find(c=>c.session==='moon');
 assert.equal(restarted.turnsAccumulated,1);
 assert.ok(restarted.ephemeralWeight>0 && restarted.ephemeralWeight<=.62);
 assert.ok(!returned.pushed && !epochs.d.getLoadedChainBlock('epochs'));
 const confirmed=await repeat();
 assert.equal(confirmed.pushed?.session,'moon');
 assert.ok(confirmed.pushed.reasoningTrace.length>0 && confirmed.pushed.reasoningTrace.every(step=>step.turn>=7));
 // The time exists in the stored record but beyond the MCP delta.
 const draft='LunarSceneRenderer 在 lunar-tide.mjs 的夜景高光校准安排。';
 addSource('clipped',[['part-one',draft+'现场准备，请按工作清单安排布景和摄影。'.repeat(9)+'签到时间是 19:20。']]);
 const sampleQ='LunarSceneRenderer 在 lunar-tide.mjs 的夜景高光校准几点签到？';
 const clipped=start();
 const hidden=await clipped.turn('clip',sampleQ,{echoSourceId:'clipped'});
 assert.ok(hidden.topCandidates.some(c=>c.session==='part-one'));
 assert.ok(!hidden.pushed && !clipped.d.getLoadedChainBlock('clip'));
 assert.ok(!clipped.d.consumePendingMcpDelta('clip'));
 const calls=graph.db.prepare('select sum(calls) as n from gn').get().n;
 check('no-auto-reinforcement',calls===0);
 const sorted=sample.slice().sort((a,b)=>a-b);
 t.diagnostic('Observed '+sample.length+' turns with '+outcomes.length+' checks, median '+sorted[Math.floor(sorted.length/2)].toFixed(2)+'ms');
 assert.deepEqual(outcomes.filter(x=>!x.pass),[]);
}finally{
 meta.close();graph.close();
 rmSync(dir,{recursive:true,force:true});
}});
