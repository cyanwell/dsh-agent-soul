import fs from 'node:fs'
import path from 'node:path'
import {randomUUID} from 'node:crypto'
import {generate,hash,extract} from './summary.mjs?v=2'
const root='/api/p/roundtable'
function write(file,obj){
 const part=file+'.'+randomUUID()+'.tmp'
 fs.writeFileSync(part,JSON.stringify(obj,null,2),'utf8')
 fs.renameSync(part,file)
}
function safe(condition,msg){if(!condition)throw Error(msg)}
const date=()=>new Date().toISOString()
const snapshotKey=s=>hash(JSON.stringify([s.id,s.createdAt,s.terminatedAt||'',s.boardSeq]))
export function createManager(ctx){
 const dir=ctx.pluginDataDir
 fs.mkdirSync(dir,{recursive:true})
 const records=new Map(),jobs=new Map(),errors=new Map(),locks=new Set()
 let disposed=false,service,detach
 const get=k=>ctx.getService(k)
 const linked=sw=>sw?.meta?.extra?.committeeId||Object.values(get('committee')?.state?.committees||{}).some(c=>c?.swarmId===sw.id)
 for(const name of fs.readdirSync(dir)){
  if(!/^[a-f0-9]{64}\.json$/.test(name))continue
  try{
   const x=JSON.parse(fs.readFileSync(path.join(dir,name),'utf8'))
   if(snapshotKey(x.meeting)===x.key&&name===x.key+'.json')records.set(x.key,x)
  }catch{ctx.log('一份会议快照无法读取，保留原文件。','warn')}
 }
 function persist(x){
  safe(!disposed,'插件已停用')
  write(path.join(dir,x.key+'.json'),x)
  records.set(x.key,x)
 }
 function attach(){
  const m=get('swarm')
  if(service===m&&m)return
  detach?.()
  safe(m,'Swarm 暂未启动')
  service=m
  const undo=[]
  for(const name of ['listSwarmsDetailed','listSwarms']){
   const orig=m[name],own=Object.hasOwn(m,name)
   if(typeof orig!=='function')continue
   function filtered(...args){
    return orig.apply(this,args).filter(x=>{
     if(disposed||x.status!=='terminated')return true
     const sw=m.getSwarm(x.id)
     return !sw||linked(sw)||!records.get(key(sw))?.archivedAt
    })
   }
   m[name]=filtered
   undo.push(()=>{if(m[name]===filtered){if(own)m[name]=orig;else delete m[name]}})
  }
  // The native client sends only the selected card and its Steer text.
  const prior=m.steerControl,own=Object.hasOwn(m,'steerControl')
  async function steer(id,opt={}){
   if(disposed||!/^\/wake\.?\s*$/i.test(String(opt.text||'').trim()))return prior.call(this,id,opt)
   try{
    safe(!ctx.readonly,'只读模式不可操作')
    safe(opt.target&&!opt.broadcast&&opt.target!=='all','请先选中单个席位。')
    const sw=lookup(id)
    const result=await seat(id,key(sw),opt.target,'wake')
    return {ok:true,swarmId:id,mode:'single',targets:[opt.target],results:[result]}
   }catch(e){return {ok:false,code:'ROUND_TABLE',message:e.message}}
  }
  m.steerControl=steer
  undo.push(()=>{if(m.steerControl===steer){if(own)m.steerControl=prior;else delete m.steerControl}})
  detach=()=>undo.reverse().forEach(fn=>fn())
 }
 const key=sw=>snapshotKey({...sw.meta,id:sw.id,boardSeq:sw.board.seq})
 function lookup(id){
  attach()
  const sw=service.getSwarm(id)
  safe(sw&&!linked(sw),'仅支持普通 Swarm 圆桌，不读取委员会记录。')
  return sw
 }
 function brief(sw){
  const k=key(sw)
  return {id:sw.id,title:sw.meta.title||sw.id,status:sw.meta.status,createdAt:sw.meta.createdAt,terminatedAt:sw.meta.terminatedAt,boardSeq:sw.board.seq,
   members:sw.roster.list({includeKilled:true}).map(m=>({name:m.name,role:m.role,host:m.host,
   state:m.meta?.roundtableAway?'away':m.killed?'killed':m.status,connected:!!get('doorbell-seats')?.supports(sw.id,m)}))}
 }
 function capture(sw){
  const meeting=brief(sw)
  let entries=sw.board.entries
  if(entries.length<meeting.boardSeq){
   safe(sw.board.boardPath&&fs.existsSync(sw.board.boardPath),'板报未完整载入，请稍后再试')
   entries=fs.readFileSync(sw.board.boardPath,'utf8').split(/\r?\n/).filter(Boolean).map(line=>JSON.parse(line))
  }
  safe(entries.length===meeting.boardSeq&&entries.every((e,i)=>e.seq===i+1),'板报序号不连续，未覆盖历史档案。')
  meeting.entries=entries.map(({seq,time,agent,kind,channel,text,meta})=>({seq,time,agent,kind,channel,text,event:meta?.event}))
  return {key:key(sw),meeting,summary:null,archivedAt:null}
 }
 function list(){
  attach()
  const all=new Map()
  for(const sw of service.swarms.values()){
   if(linked(sw))continue
   const k=key(sw),x=records.get(k)
   all.set(k,{...brief(sw),key:k,current:true,archivedAt:x?.archivedAt,hasSummary:!!x?.summary})
  }
  for(const [k,x] of records)if(!all.has(k)&&x.archivedAt&&!linked(service.getSwarm(x.meeting.id)||{id:x.meeting.id})){
   const {entries,...meta}=x.meeting
   all.set(k,{...meta,key:k,current:false,archivedAt:x.archivedAt,hasSummary:!!x.summary})
  }
  return [...all.values()].sort((a,b)=>String(b.archivedAt||b.createdAt).localeCompare(a.archivedAt||a.createdAt))
 }
 function getRecord(k){
  const row=list().find(x=>x.key===k)
  safe(row,'会议已变化，请刷新列表。')
  return records.get(k)||capture(lookup(row.id))
 }
 function detail(k){
  const x=getRecord(k)
  return {...x,job:jobs.has(k),error:errors.get(k)||''}
 }
 function archive(k,restore=false){
  const x=getRecord(k),sw=lookup(x.meeting.id)
  safe(sw.meta.status==='terminated'&&k===key(sw),'仅能归档或还原已终止的当前会议。')
  safe(!locks.has(sw.id),'成员状态正在变化')
  persist({...x,archivedAt:restore?null:x.archivedAt||date()})
 }
 function summarize(k,replace=false,local=false){
  const x=getRecord(k)
  safe(x.meeting.status==='terminated','请先结束讨论，保留完整会议后再生成摘要。')
  if(jobs.has(k)||x.summary&&!replace)return
  safe(!jobs.size,'另一场会议正在生成摘要，请稍后再试。')
  if(local){persist({...x,summary:extract(x.meeting)});errors.delete(k);return}
  const llm=get('llm')
  safe(llm?.chat,'V4 模型未就绪')
  errors.delete(k)
  const job=generate(llm,x.meeting,()=>!disposed).then(summary=>{
   if(!disposed)persist({...records.get(k)||x,summary})
  }).catch(e=>{errors.set(k,e.message);ctx.log('摘要生成失败，保留旧记录。','warn')}).finally(()=>jobs.delete(k))
  jobs.set(k,job)
 }
 async function seat(id,k,name,action){
  const sw=lookup(id),m=sw.roster.get(name),bridge=get('doorbell-seats')
  safe(['wake','away','return'].includes(action)&&m&&k===key(sw),'会议或成员已变化，请刷新')
  safe(!locks.has(id),'本场有操作正在完成')
  safe(m.host==='external','暂时只管理外部席位，原生任务请使用 V4 调度。')
  const away=action==='away',wake=action==='wake'
  if(away)safe(!m.killed&&sw.meta.status==='active','该成员已经离席')
  else safe(m.killed,'成员已在席')
  if(action==='return')safe(m.meta?.roundtableAway&&sw.meta.status==='active','请使用唤起')
  if(wake)safe(bridge?.supports(id,m),'请启用敲门并确认该席位已绑定接收端。')
  locks.add(id)
  const prev=structuredClone(m),meta={...sw.meta},manager=service,oldRecord=records.get(k)
  let resumed=false
  try{
   if(sw.meta.status==='terminated'){
    safe(wake,'已终止的圆桌请使用唤起')
    archiveBeforeResume(sw)
    sw.meta.status='active'
    delete sw.meta.terminatedAt;delete sw.meta.terminateReason
    sw.meta.updatedAt=date()
    resumed=true
    await manager._saveIndex()
   }
   if(away)bridge?.pause(id,name)
   await sw.roster.update(name,{killed:away,status:away?'killed':'waiting',killedAt:away?date():null,
    lastReadSeq:sw.board.seq,meta:{roundtableAway:away,killReason:away?'roundtable-away':null}})
   if(wake){
    safe(!disposed&&await bridge.connect(id),'敲门未接通')
    const r=await manager.steerControl(id,{target:name,broadcast:false,channel:'general',sender:'team-mission-control',
     text:'已请你回到原圆桌。请简短确认到席，暂时无需点名其他成员。'})
    safe(r.ok,'成员恢复失败')
   }
   return {name,action,resumed}
  }catch(e){
   sw.roster.members.set(name,prev)
   await sw.roster.save()
   if(resumed){sw.meta=meta;await manager._saveIndex();if(!oldRecord?.archivedAt&&!disposed)persist({...records.get(k),archivedAt:null})}
   throw e
  }finally{locks.delete(id)}
 }
 function archiveBeforeResume(sw){
  const x=records.get(key(sw))||capture(sw)
  persist({...x,archivedAt:x.archivedAt||date()})
 }
 attach()
 return {list,detail,archive,summarize,seat,attach,wait:k=>jobs.get(k),close(){disposed=true;detach?.()}}
}
export function activate(ctx){
 const api=createManager(ctx)
 ctx.onDispose(()=>api.close())
 ctx.setInterval(()=>api.attach(),5000)
 const html=fs.readFileSync(new URL('./panel.html',import.meta.url),'utf8')
 ctx.registerRoute('GET',root+'/ui',(_req,res)=>{
  res.writeHead(200,{'Content-Type':'text/html; charset=utf-8','Cache-Control':'no-store'})
  res.end(html)
 })
 ctx.registerRoute('POST',root+'/api',async req=>{
  try{
   safe(['127.0.0.1','::1','::ffff:127.0.0.1'].includes(req.socket.remoteAddress)&&req.headers['x-roundtable']==='1'&&(!req.headers.origin||new URL(req.headers.origin).host===req.headers.host),'仅限本机面板')
   const {action,key,id,name}=req.body||{}
   if(action==='list')return {ok:true,items:api.list()}
   if(action==='detail')return {ok:true,item:api.detail(key)}
   safe(!ctx.readonly,'只读模式不可操作')
   if(action==='archive'||action==='restore')api.archive(key,action==='restore')
   else if(action==='local'||action==='summary')api.summarize(key,req.body.replace===true,action==='local')
   else if(['away','return','wake'].includes(action))await api.seat(id,key,name,action)
   else throw Error('未知操作')
   return {ok:true}
  }catch(e){return {ok:false,error:e.message}}
 })
}
