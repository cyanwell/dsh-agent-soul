// Swarm itself handles native delivery. No plugin followup for a native host.
export const valid = n=>typeof n==='string' && /^[a-zA-Z0-9][a-zA-Z0-9_-]{0,47}$/.test(n) && n!=='all'
export function roster(sw){
 return new Map(sw.roster.list({includeKilled:false})
  .filter(m=>valid(m.name)&&!m.killed&&!['killed','stopped'].includes(m.status))
  .map(m=>[m.name,m]))
}
export function choose(names,sender,people){
 return [...new Set(names)].filter(n=>n!==sender && people.has(n))
}
export function route(e,people){
 if(!e||!['directive','report','post'].includes(e.kind))return null
 const event=e.meta?.event
 const steer=e.kind==='directive'&&['mission_control_steer','mission_control_broadcast','mission_control_multicast'].includes(event)
 if(steer&&e.meta?.wake===false)return null
 if(!steer&&!people.has(e.agent))return null
 // Control's target list is the snapshot at send time. Ignore incidental @ in text.
 const raw=steer?e.meta.targets:e.mentions
 if(!Array.isArray(raw))return null
 const names=choose(event==='mission_control_steer'?raw.slice(0,1):raw,e.agent,people)
 return {steer,names}
}
export function parseOutput(text){
 const match=/^\s*(?:给|发给|回复|To)\s*([^：:\n]{1,480})[：:]\s*([\s\S]+)$/i.exec(text)
 const end=/^\s*(?:讨论结束|结束|仅发言)[：:]\s*([\s\S]+)$/.exec(text)
 if(end)return {mode:/^\s*仅发言/.test(text)?'post':'end',to:[],text:end[1].trim()}
 if(!match)throw Error('未标明公开发言与收件人')
 return {to:match[1].split(/[、，,\s]+/).filter(Boolean).map(n=>n.replace(/^@/,'')),text:match[2].trim()}
}
export function validateReply(reply,sender,people){
 if(!Array.isArray(reply?.to)||typeof reply.text!=='string'||!reply.text.trim()||reply.text.length>1600)
  throw Error('发言应为 1 到 1600 字')
 const to=[...new Set(reply.to)]
 if(to.some(n=>!valid(n)||n===sender||!people.has(n)))throw Error('请按最新名单选择其他成员')
 // Swarm merges free-text @mentions with the explicit array. Neutralize quoted names.
 return {to,text:reply.text.trim().replace(/@(?=[a-zA-Z0-9])/g,'＠')}
}
