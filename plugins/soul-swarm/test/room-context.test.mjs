import {test} from 'node:test'
import assert from 'node:assert/strict'
import {ChatRoomStore} from '../lib/chat-room-store.mjs'
import {roomContext,echoHistory} from '../lib/room-context.mjs'
import {mkdtempSync,rmSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
test('long history, isolated recall, crash recovery, cursor and late delivery',async t=>{
 const dir=mkdtempSync(join(tmpdir(),'room-check-')), file=join(dir,'rooms.sqlite')
 let s=new ChatRoomStore(file)
 t.after(()=>{s.close();rmSync(dir,{recursive:true,force:true})})
 const say=(id,text)=>assert.equal(s.settleTurnReplyTx(id,{memberId:'owner',isOwnerMessage:true,text}).ok,true)
 for(const roomId of ['a','b']){
  s.createRoom({roomId})
  s.addMember(roomId,{memberId:'codex',memberInstanceId:roomId+'-codex',executionMode:'auto',host:'codex'})
 }
 say('b','决定：另一个群绝密')
 for(let i=1;i<=500;i++)say('a',i===2?'决定：明天交付':i===5?'较早的方案原文':'消息'+i)
 const old=s.reserveTurnTx('a').permit
 const c=roomContext(s,old)
 assert.equal(c.recent[0].seq,486)
 assert.equal(c.recent.at(-1).seq,500)
 assert.match(c.prefix,/明天交付/)
 assert.doesNotMatch(c.prefix,/绝密/)
 const hits=await echoHistory(s,old,c,{recall:async()=>({results:[{session:'cr_a_soul',text:'较早的方案原文'},{session:'cr_a_soul',text:'决定：另一个群绝密'}]})})
 assert.match(hits,/较早的方案原文/)
 assert.doesNotMatch(hits,/绝密/)
 s.close();s=new ChatRoomStore(file)
 s.recoverOnStartupTx()
 assert.equal(s.getRoom('a').roomState,'paused')
 const resume=()=>s.applyRoomControlTx('a',{action:'resume',ownerVerified:true,ownerRequestId:'once'})
 assert.ok(resume().cancelledTurnId)
 const next=s.reserveTurnTx('a').permit
 assert.ok(resume().idempotent)
 assert.equal(s.getActiveTurn('a').turnId,next.turnId)
 assert.equal(s.settleTurnReplyTx('a',{...old,text:'late'}).ok,false)
 say('a','发言中新增')
 assert.ok(s.settleTurnReplyTx('a',{...next,text:'回复'}).ok)
 const after=roomContext(s,s.reserveTurnTx('a').permit)
 assert.equal(after.cursor,500)
 assert.equal(after.delta[0].text,'发言中新增')
})
test('manager dispatches actual prompt and uses delta only on warm thread',async t=>{
 const {SwarmManager}=await import('../lib/swarm-manager.mjs')
 const dir=mkdtempSync(join(tmpdir(),'dispatch-check-'))
 const mgr=new SwarmManager({dataDir:dir,monitorIntervalMs:0,codexEngine:{binary:{found:true}}})
 const s=mgr.chatRoomStore
 t.after(()=>{s.close();rmSync(dir,{recursive:true,force:true})})
 s.createRoom({roomId:'demo'})
 s.addMember('demo',{memberId:'codex',memberInstanceId:'instance',host:'codex',executionMode:'auto'})
 let received
 mgr._roomServer={chat:async(id,prompt,effort,cb,member)=>{
  received=[member,prompt({continued:false}),prompt({continued:true})]
  return 'mock'
 }}
 const say=text=>s.settleTurnReplyTx('demo',{memberId:'owner',isOwnerMessage:true,text})
 say('第一条资料')
 const first=s.reserveTurnTx('demo').permit
 s.settleTurnReplyTx('demo',{...first,text:'已收到'})
 say('最新提问')
 const res=await mgr.chatRoomScheduler.scheduleRoom('demo')
 assert.equal(received?.[0],'instance',JSON.stringify(res))
 assert.match(received[1],/第一条资料/)
 assert.doesNotMatch(received[2],/第一条资料/)
 assert.match(received[2],/最新提问/)
})
test('antigravity listener survives pending_dispatch race, refreshes heartbeat and gets incremental prompt',async t=>{
 const {SwarmManager}=await import('../lib/swarm-manager.mjs')
 const dir=mkdtempSync(join(tmpdir(),'agy-adapt-check-'))
 let now=1_000_000
 const mgr=new SwarmManager({dataDir:dir,monitorIntervalMs:0,clock:()=>now})
 const s=mgr.chatRoomStore
 const origFetch=globalThis.fetch
 t.after(()=>{globalThis.fetch=origFetch;s.close();rmSync(dir,{recursive:true,force:true})})
 mgr.registerDynamicHost('antigravity',{address:'127.0.0.1:49999',csrfToken:'tok-1',projectId:'proj-1'})
 s.createRoom({roomId:'agy-room',title:'三方测试群'})
 s.addMember('agy-room',{memberId:'antigravity',displayName:'哈基猫',memberInstanceId:'agy-inst',host:'antigravity',executionMode:'auto'})
 const say=text=>s.settleTurnReplyTx('agy-room',{memberId:'owner',isOwnerMessage:true,text})
 say('昨天讨论的方案要点')
 let sentPrompt=''
 globalThis.fetch=async (url,opts)=>{
  const body=JSON.parse(opts.body)
  sentPrompt=body.prompt?.[0]?.text || ''
  return new Response(JSON.stringify({conversation:{id:'conv-agy-1'}}),{status:200,headers:{'Content-Type':'application/json'}})
 }
 const r1=await mgr.chatRoomScheduler.scheduleRoom('agy-room')
 assert.equal(r1.ok,true)
 assert.match(sentPrompt,/X-Soul-Listener:/)
 assert.match(sentPrompt,/初始为 1/)
 assert.match(sentPrompt,/\?sinceSeq=<lastSeq>&limit=30/)
 assert.match(sentPrompt,/UTF8\.GetBytes/)
 assert.match(sentPrompt,/soul_echo_search/)

 const listener=mgr._agyListeners.get('agy-room')
 assert.ok(listener?.key)
 // 1. 模拟 15 分钟空闲期间持续心跳，lastHeartbeat 应保活
 now+=15*60_000
 assert.equal(mgr.acknowledgeRoomListener('agy-room',listener.key,null),true)
 assert.equal(listener.lastHeartbeat,now)
 // 2. 模拟新回合刚 reserve（pending_dispatch）但 dispatchFn 尚未挂上 claim 的毫秒竞争窗口：不误杀
 const p1=s.getActiveTurn('agy-room')
 assert.equal(s.settleTurnReplyTx('agy-room',{memberId:'antigravity',turnId:p1.turnId,generation:p1.generation,text:'收到'}).ok,true)
 say('继续聊')
 assert.equal(s.reserveTurnTx('agy-room').ok,true)
 const p2=s.getActiveTurn('agy-room')
 assert.equal(p2.status,'pending_dispatch')
 assert.equal(mgr.acknowledgeRoomListener('agy-room',listener.key,p2),true)
 // 3. 错误 listener key 或跨 epoch 必须拒绝
 assert.equal(mgr.acknowledgeRoomListener('agy-room','wrong-key',p2),false)
 assert.equal(mgr.acknowledgeRoomListener('agy-room',listener.key,{...p2,contextEpoch:p2.contextEpoch+1}),false)
})
