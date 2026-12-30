import test from 'node:test'
import assert from 'node:assert/strict'
import path from 'node:path'
import fs from 'node:fs'
import {execFileSync} from 'node:child_process'
import {fileURLToPath} from 'node:url'
const location=new URL('../../../plugins/soul-swarm/lib/swarm-manager.mjs',import.meta.url)
const {SwarmManager}=await import(location)
process.chdir(fileURLToPath(new URL('.',import.meta.url)))
import {createDoor} from './index.mjs'
import {parseOutput,validateReply} from './routing.mjs'
const sleep=ms=>new Promise(r=>setTimeout(r,ms))
async function setup(t,{response='讨论结束：收到',count=5}={}){
 const root=fs.mkdtempSync(path.resolve('sample-'))
 const dir=path.join(root,'doorbell','data')
 const manager=new SwarmManager({dataDir:path.join(root,'soul-swarm/data'),monitorIntervalMs:0})
 await manager.init()
 const id='unit'
 await manager.createSwarm({id,owner:'5'})
 const sw=manager.getSwarm(id)
 async function add(name){
  await manager.registerExternalMember(id,{name,sessionId:'ext-'+name,role:'advisor'})
 }
 for(let i=1;i<count;i++)await add(''+i)
 const wakes=[],queued=[],calls=[],state=()=>JSON.parse(fs.readFileSync(path.join(dir,'inbox.json')))
 let time=Date.now()
 const rt={activeTurns:new Map(),runTurn:async(s,p,o)=>{calls.push(p);return {ok:true,text:response}},abort:()=>{}}
 const frames=[];let tail
 const services={swarm:manager,store:{load:()=>true,recent:()=>frames,append:(sid,type,f)=>frames.push({sid,type,...f})},harnessRuntime:rt}
 const {ownerSession}=mockOwner('session-V4')
 const bind={swarm:id,ownerSession,links:[{name:'2',sessionId:'ext-2',thread:'codex2'}]}
 const door=await createDoor({pluginDataDir:dir,registerTailProvider:p=>{tail=p.handler},getService:n=>services[n]},{
  bind,now:()=>time,queue:async(thread,key)=>queued.push({thread,key})})
 const cwd=path.dirname(dir)
 for(const f of ['knock.mjs','routing.mjs'])fs.copyFileSync(f,path.join(cwd,f))
 fs.writeFileSync(path.join(cwd,'bindings.json'),JSON.stringify(bind))
 const cli=(args,input)=>execFileSync(process.execPath,['knock.mjs',...args],{cwd,input,encoding:'utf8',stdio:'pipe'})
 t.after(async()=>{door.close();await manager.dispose();fs.rmSync(root,{recursive:true,force:true})})
 const post=(agent,mentions,text='请讨论',more={})=>manager.post(id,{agent,mentions,text,...more})
 const steer=(target,text='纠偏')=>manager.steerControl(id,{target,text})
 const names=()=>state().tickets.map(t=>t.name).sort()
 async function wait(pred){
  for(let n=0;n<100;n++){if(pred())return;await sleep(10)}
  assert.fail('timeout '+JSON.stringify(state()))
 }
 return {frames,tail,manager,door,sw,dir,add,wakes,queued,calls,rt,cli,names,steer,state,post,wait,advance:()=>time+=1200001}
}
test('1 只敲 2 和 4，排除本人、重复与未登记名字',async t=>{
 const a=await setup(t);await a.post('1',['1','2','4','4','6'])
 assert.deepEqual(a.names(),['2','4']);assert.equal(a.queued.length,1);assert.equal(a.calls.length,0)
})
test('Steer 单点以 target 为准，即使正文提及其他人',async t=>{
 const a=await setup(t);await a.steer('2','请评估 @4 和 @5')
 assert.deepEqual(a.names(),['2']);assert.equal(a.calls.length,0)
})
test('广播按新花名册投递，跳过离队者，原负责人仅调用一次',async t=>{
 const a=await setup(t);await a.add('6');await a.sw.roster.update('3',{killed:true})
 const s=await a.steer('all');assert.equal(s.mode,'broadcast')
 await a.wait(()=>a.calls.length===1&&!a.names().includes('5'))
 assert.deepEqual(a.names(),['1','2','4','6']);assert.equal(a.queued.length,1)
})
test('CLI 显式回复多人，引用其他 @ 不唤醒，读者游标独立推进',async t=>{
 const a=await setup(t);await a.steer('1')
 const k=JSON.parse(a.cli(['inbox','1']))[0].key
 const r=JSON.parse(a.cli(['read',k]));assert.equal(r.身份,'1')
 a.cli(['reply',k,'2','4'],'举例 @3');await a.door.tick()
 assert.deepEqual(a.names(),['2','4']);assert.deepEqual(a.sw.board.entries.at(-1).mentions,['2','4'])
 assert.equal(a.sw.roster.get('3').lastReadSeq,0)
})
test('V4 选两名，普通回帖不误唤醒全体',async t=>{
 const a=await setup(t,{response:'给 2,4：讨论一下 @1 的例子'});await a.steer('5')
 await a.wait(()=>a.names().length===2);assert.deepEqual(a.names(),['2','4'])
})
test('纠偏只替换目标的旧票，关闭后无法再投递',async t=>{
 const a=await setup(t);await a.post('1',['2','4']);const before=a.state().tickets
 await a.steer('2')
 const key=n=>a.state().tickets.find(x=>x.name===n).key
 assert.equal(key('4'),before[1].key);assert.notEqual(key('2'),before[0].key)
 assert.throws(()=>a.cli(['read',before[0].key]))
 a.door.close();await a.steer('all');assert.deepEqual(a.names(),[]);assert.equal(a.calls.length,0)
})
test('过期、离队、改用同名新会话后不投递给原窗口',async t=>{
 const a=await setup(t);await a.post('1',['2','4'])
 await a.sw.roster.update('2',{killed:true});await a.door.tick();assert.deepEqual(a.names(),['4'])
 await a.manager.registerExternalMember('unit',{name:'2',sessionId:'fresh'})
 await a.steer('2');assert.equal(a.queued.length,1)
 a.advance();await a.door.tick();assert.deepEqual(a.names(),[])
})
test('原生分身由 Swarm 唤醒且不重复，插件只补外部投递',async t=>{
 const a=await setup(t);let runs=0
 a.manager.adapters.soul={capabilities:{followup:true},followup:async()=>{runs++;return {ok:true,delivered:true}}}
 await a.sw.roster.add({name:'native',host:'soul',sessionId:'x',status:'waiting'})
 await a.post('1',['native','4']);assert.equal(runs,1);assert.deepEqual(a.names(),['4'])
})
test('静默发帖不会唤醒他人，同一条消息不会反复触发',async t=>{
 const a=await setup(t)
 const r=await a.post('1',['4']);const k=a.state().tickets[0].key
 a.cli(['read',k]);a.cli(['post',k],'结语 @2');await a.door.tick()
 for(const fn of a.manager._boardListeners)fn({swarmId:'unit',entry:r.entry})
 assert.deepEqual(a.names(),[]);assert.equal(a.queued.length,0)
 assert.throws(()=>parseOutput('私聊文本'));assert.throws(()=>validateReply({text:'hi',to:['all']},'2',new Map()))
})
test('成员入队可自行绑定当前 Codex 会话，无需重载',async t=>{
 const a=await setup(t);await a.add('6')
 const old=process.env.CODEX_THREAD_ID
 try{
  process.env.CODEX_THREAD_ID='aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee'
  a.cli(['bind','6'])
  await a.post('1',['6'])
  assert.equal(a.queued[0].thread,process.env.CODEX_THREAD_ID)
 }finally{if(old)process.env.CODEX_THREAD_ID=old;else delete process.env.CODEX_THREAD_ID}
})
test('开关关闭后，仍在生成的 V4 回答不能发出',async t=>{
 const a=await setup(t);let release,aborted=false
 a.rt.runTurn=sid=>{a.rt.activeTurns.set(sid,{});return new Promise(r=>release=r)}
 a.rt.abort=()=>{aborted=true}
 await a.steer('5');a.door.close();release({ok:true,text:'给 2：已停止'})
 await sleep(20);assert.equal(aborted,true);assert.equal(a.queued.length,0)
})
test('两人反复互相点名时每人最多 4 轮',async t=>{
 const a=await setup(t,{response:'给 2：继续'})
 await a.steer('5')
 for(let i=0;i<4;i++){
  await a.wait(()=>a.names().includes('2'))
  const k=a.state().tickets.find(x=>x.name==='2').key
  fs.writeFileSync(path.join(a.dir,k+'.read'),'1')
  fs.writeFileSync(path.join(a.dir,k+'.reply'),JSON.stringify({text:'继续',to:['5']}))
  await a.door.tick()
 }
 await sleep(25)
 assert.equal(a.calls.length,4);assert.equal(a.queued.length,4);assert.deepEqual(a.names(),[])
})
test('/to 在全员模式只点 2 和 4，正文提及及重复项不增发',async t=>{
 const a=await setup(t)
 const result=await a.steer('all','/to  2  4 2. 请讨论 @5 的问题。')
 assert.deepEqual(result.targets,['2','4']);assert.deepEqual(a.names(),['2','4'])
 assert.equal(a.calls.length,0);assert.equal(a.sw.board.seq,1)
 assert.deepEqual(result.entry.mentions,['2','4'])
})
test('/to 空正文、首个点分隔及 all 广播',async t=>{
 const a=await setup(t)
 const r=await a.steer('4','/to 2.')
 assert.match(r.entry.text,/简短确认/);assert.deepEqual(a.names(),['2'])
 const b=await a.steer('2','/to all. 版本 2.1.')
 assert.deepEqual(b.targets.sort(),['1','2','3','4','5']);assert.match(b.entry.text,/2\.1\./)
 assert.equal(a.calls.length,1)
})
test('错名、缺句点、空名单、混用 all 均拦截整条指令',async t=>{
 const a=await setup(t)
 for(const line of ['/to 2 xxx.','/to 2','/to .','/to 3。','/to all 2.','/to','/list hello','/stop test']){
  assert.equal((await a.steer('all',line)).ok,false,line)
 }
 assert.equal(a.sw.board.seq,0);assert.equal(a.calls.length,0);assert.deepEqual(a.names(),[])
})
test('/list 和 /stop 不触发广播，停止后可重新点名，卸载恢复原方法',async t=>{
 const a=await setup(t)
 assert.match((await a.steer('all','/list')).entry.text,/1、2、3、4、5/)
 assert.deepEqual(a.names(),[]);await a.steer('all','/to 2 4.')
 const k=a.state().tickets[0].key
 await a.steer('all','/stop');assert.deepEqual(a.names(),[])
 assert.throws(()=>a.cli(['read',k]));await a.steer('2','/to 4.');assert.deepEqual(a.names(),['4'])
 a.door.close();assert.equal(a.manager.steerControl,SwarmManager.prototype.steerControl)
})
test('混合团队只叫选中原生成员，其他团队行为不变',async t=>{
 const a=await setup(t);const calls=[]
 a.manager.adapters.soul={capabilities:{followup:true},followup:async({sessionId})=>{calls.push(sessionId);return {ok:true,delivered:true}}}
 for(const name of ['A','B'])await a.sw.roster.add({name,host:'soul',sessionId:name,status:'waiting'})
 await a.steer('all','/to A 4. 讨论 @B')
 assert.deepEqual(calls,['A']);assert.deepEqual(a.names(),['4'])
 await a.manager.createSwarm({id:'other'})
 // 4.2.7 treats /to as ordinary text outside this plugin. Since 4.5 the
 // manager has its own parser. Compare the other team's result with the
 // uncaptured prototype and require its version-specific dispatch behavior.
 const command={text:'/to A.'}
 const expected=await SwarmManager.prototype.steerControl.call(a.manager,'other',command)
 const actual=await a.manager.steerControl('other',command)
 assert.deepEqual([actual.ok,actual.mode,actual.code],[expected.ok,expected.mode,expected.code])
 if(typeof SwarmManager.prototype.knockMembers==='function'){
  assert.equal(actual.ok,false)
  assert.equal(actual.code,'MEMBER_NOT_FOUND')
  assert.deepEqual(actual.missing,['A'])
 }else{
  assert.equal(actual.mode,'broadcast')
 }
 assert.deepEqual(calls,['A']);assert.deepEqual(a.names(),['4'])
})
test('end 结语只入原 V4 会话，投递原文且不调用模型，不进入其他会话',async t=>{
 const a=await setup(t);await a.post('5',['2'])
 const k=a.state().tickets[0].key;a.cli(['read',k]);a.cli(['end',k],'我会先听听他口中的“人格”指什么。')
 await a.door.tick()
 assert.equal(a.calls.length,0);assert.equal(a.frames.length,1);assert.equal(a.frames[0].sid,'session-V4')
 assert.equal(a.frames[0].text,a.sw.board.entries.at(-1).text)
 assert.equal(a.tail({sessionId:'elsewhere'}),null)
 assert.match(a.tail({sessionId:'session-V4'}).text,/人格/)
 assert.equal(a.sw.roster.get('5').lastReadSeq,2)
 assert.deepEqual(a.names(),[]);assert.equal(a.sw.board.seq,2)
 a.cli(['redeliver','2']);await a.door.tick()
 assert.equal(a.frames.length,1);assert.equal(a.sw.board.seq,2)
 a.frames.push({type:'assistant'});assert.equal(a.tail({sessionId:'session-V4'}),null)
})
test('外部只读凭证可读不可回，不能触发接力',async t=>{
 const a=await setup(t);await a.post('2',['5'])
 await a.wait(()=>a.names().includes('2'))
 const k=a.state().tickets.find(x=>x.name==='2').key
 assert.equal(JSON.parse(a.cli(['read',k])).只读,true)
 assert.throws(()=>a.cli(['reply',k,'5'],'不应发出'))
 await a.door.tick();assert.deepEqual(a.names(),[]);assert.equal(a.calls.length,1)
 assert.equal(a.sw.board.seq,2)
})
test('post 不投递只读事件，亦不能被补送',async t=>{
 const a=await setup(t);await a.post('5',['1'])
 const k=a.state().tickets[0].key;a.cli(['read',k]);a.cli(['post',k],'静默')
 await a.door.tick();a.cli(['redeliver','2']);await a.door.tick()
 assert.equal(a.frames.length,0);assert.deepEqual(a.names(),[]);assert.equal(a.calls.length,0)
})

function mockOwner(ownerSession){return {ownerSession}}
