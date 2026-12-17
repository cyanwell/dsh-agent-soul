import fs from 'node:fs'
import path from 'node:path'
import assert from 'node:assert/strict'
import test from 'node:test'
import {createTeamHub} from '../../../app/4.2.7-preview.1/src/team/team-hub.mjs'
import {SwarmManager} from '../../../plugins/soul-swarm/lib/swarm-manager.mjs'
import {createDoor} from '../doorbell/index.mjs'
import {createManager} from './index.mjs'
import {sections} from './summary.mjs'
test('archive, model, resume, leave and rejoin',async t=>{
 const root=fs.mkdtempSync(path.resolve('sample-'))
 const m=new SwarmManager({dataDir:path.join(root,'sw'),monitorIntervalMs:0})
 await m.init()
 const id='old',sent=[]
 await m.createSwarm({id,owner:'chair'})
 for(const name of ['chair','guest'])await m.registerExternalMember(id,{name,sessionId:name+'-session',meta:{keep:true}})
 await m.post(id,{agent:'chair',text:'请讨论测试文档的更新。'})
 await m.killSwarm(id)
 const sw=m.getSwarm(id)
 let door,a,calls=0
 const {ownerSession}=mockOwner('chair-session')
 const svc={swarm:m,store:{load:()=>true},harnessRuntime:{runTurn:()=>{throw Error('unexpected turn')}},llm:{chat:async()=>{
  calls++
  return calls===1?JSON.stringify(Object.fromEntries(sections.map((k,i)=>[k,i?[]:[{text:'测试文档',refs:[1]}]]))):'invalid'
 }}}
 const ctx={pluginDataDir:path.join(root,'archive'),getService:k=>svc[k],log:()=>{},registerTailProvider:()=>{}}
 const hub=createTeamHub({pluginHost:ctx,autoInitNative:false})
 t.after(async()=>{door?.close();a?.close();await hub.dispose();await m.dispose();fs.rmSync(root,{recursive:true,force:true})})
 svc['doorbell-seats']={supports:()=>true,pause:(_,name)=>door.pauseMember(name),connect:async()=>{
  if(!door)door=await createDoor({...ctx,pluginDataDir:path.join(root,'door')},{bind:{swarm:id,ownerSession,links:[{name:'guest',sessionId:'guest-session',thread:'fake'}]},queue:async thread=>sent.push(thread)})
  return true
 }}
 a=createManager(ctx)
 const current=()=>a.list().find(x=>x.current).key
 const k=current()
 a.summarize(k,true,true);assert.equal(calls,0)
 a.summarize(k,true);a.summarize(k,true);await a.wait(k);assert.equal(calls,1)
 assert.equal(a.detail(k).summary.calls,1)
 a.summarize(k,true);await a.wait(k);assert.ok(a.detail(k).error);assert.equal(a.detail(k).summary.calls,1)
 a.archive(k);a.close();a=createManager(ctx)
 assert.equal((await hub.listInstances()).instances.length,0)
 a.archive(k,true);assert.equal((await hub.listInstances()).instances.length,1)
 const steer=(text,target='guest')=>hub.steerInstance('swarm',id,{target,text})
 const reply=await steer('/wake.')
 assert.ok(reply.ok,JSON.stringify(reply))
 await door.tick()
 assert.deepEqual(sent,['fake'])
 assert.equal(sw.roster.get('guest').sessionId,'guest-session')
 assert.ok(sw.roster.get('guest').meta.keep)
 assert.ok(sw.roster.get('chair').killed)
 assert.ok(a.detail(k).archivedAt)
 assert.throws(()=>a.archive(current()))
 await a.seat(id,current(),'guest','away')
 assert.equal(a.list().find(x=>x.current).members.find(x=>x.name==='guest').state,'away')
 assert.equal((await steer('/to guest. test')).ok,false)
 await m.post(id,{agent:'chair',mentions:['guest'],text:'@guest missed message'})
 await a.seat(id,current(),'guest','return')
 await door.tick()
 assert.deepEqual(sent,['fake'])
 assert.equal(sw.roster.get('guest').lastReadSeq,sw.board.seq)
 assert.ok((await steer('/to guest. new message')).ok)
 await door.tick()
 assert.deepEqual(sent,['fake','fake'])
})

function mockOwner(ownerSession){return {ownerSession}}
