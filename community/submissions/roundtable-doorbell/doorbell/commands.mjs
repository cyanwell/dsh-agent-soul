import {valid,roster} from './routing.mjs'

const error=message=>({ok:false,code:'DOORBELL_COMMAND',message,error:message})
const syntax='用法 /to alice bob. 正文可省略，名单用英文句点结束。'

export function parseCommand(text,people){
 const line=String(text??'').trim()
 if(!/^\/(?:to|list|stop)(?=$|[^a-zA-Z])/i.test(line))return null
 if(/^\/(list|stop)\.?$/i.test(line))return {action:line.slice(1).replace('.','').toLowerCase()}
 const parts=/^\/to\s+([^\.]+)\.([\s\S]*)$/i.exec(line)
 if(!parts)return error(syntax)
 const names=[...new Set(parts[1].trim().split(/\s+/))]
 const all=names.length===1&&names[0]==='all'
 if(!all&&names.some(n=>!valid(n)))return error(syntax+' all 只能单独使用。')
 const missing=all?[]:names.filter(n=>!people.has(n))
 if(missing.length)return error('未找到可用成员 '+missing.join('、')+'，整条未发送。用 /list 查看名单。')
 const targets=all?[...people.keys()]:names
 if(!targets.length)return error('当前没有可用成员')
 const body=parts[2].trim()
 return {action:'to',all,targets,body:body||'仅敲门，请简短确认收到，不必再点名。'}
}

// Intercept Steer before it expands a blank target into a broadcast.
// Save and restore the instance method, leaving other teams and normal text alone.
export function installCommands(manager,id,stop){
 let active=true
 const original=manager.steerControl
 const own=Object.hasOwn(manager,'steerControl')
 async function steer(team,opts={}){
  if(!active||team!==id||!/^\/(?:to|list|stop)(?=$|[^a-zA-Z])/i.test(String(opts.text??'').trim()))
   return original.call(this,team,opts)
  const sw=manager.getSwarm(id)
  if(!sw||sw.meta.status==='terminated')return error('该团队不可用')
  const people=roster(sw)
  const cmd=parseCommand(opts.text,people)
  if(cmd.ok===false)return cmd
  const agent=opts.sender||'team-mission-control',channel=opts.channel||'general'
  if(cmd.action!=='to'){
   const text=cmd.action==='list'?'可点名成员 · '+([...people.keys()].join('、')||'无'):
    '已停止当前敲门讨论，取消待处理的外部点名 '+stop()+' 个。'
   const r=await manager.post(team,{agent,channel,text,kind:'system',autoWake:false,mentions:[]})
   return {...r,mode:cmd.action,targets:[],results:[]}
  }
  const targets=cmd.targets
  const body=cmd.body.replace(/@(?=[a-zA-Z0-9])/g,'＠')
  const mode=cmd.all?'broadcast':targets.length===1?'single':'multi'
  const results=[],entries=[]
  // One board entry for the external seats. Native agents keep their supervisor,
  // including in-flight steering and concurrency/turn budgets.
  const ext=targets.filter(n=>people.get(n).host==='external')
  if(ext.length){
   const r=await manager.post(team,{agent,channel,kind:'directive',mentions:ext,autoWake:false,
    text:'[to '+ext.map(n=>'@'+n).join(' ')+'] '+body,
    meta:{event:'mission_control_multicast',targets:ext,wake:opts.wake!==false}})
   if(!r.ok)return r
   entries.push(r.entry)
   for(const name of ext)results.push({name,host:'external',ok:true,action:'board_posted',delivered:false,mode:'poll'})
  }
  for(const name of targets){
   if(people.get(name).host==='external')continue
   if(!active||roster(sw).get(name)?.sessionId!==people.get(name).sessionId)
    return error('团队状态已变化，已停止后续投递')
   const r=await original.call(manager,team,{...opts,target:name,broadcast:false,text:body})
   if(!r.ok)return r
   entries.push(r.entry);results.push(...r.results)
  }
  return {ok:true,swarmId:id,mode,targets,results,entry:entries[0],entries}
 }
 manager.steerControl=steer
 return ()=>{
  active=false
  if(manager.steerControl!==steer)return
  if(own)manager.steerControl=original
  else delete manager.steerControl
 }
}
