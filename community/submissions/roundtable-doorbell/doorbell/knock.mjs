import fs from 'node:fs'
import path from 'node:path'
import {fileURLToPath} from 'node:url'
import {valid,validateReply} from './routing.mjs'
const here=fileURLToPath(new URL('.',import.meta.url))
const dir=path.join(here,'data')
const config=JSON.parse(fs.readFileSync(path.join(here,'bindings.json'),'utf8'))
const [op,k,...to]=process.argv.slice(2)
const json=p=>JSON.parse(fs.readFileSync(p,'utf8'))
function fail(reason){console.error(reason);process.exit(1)}
function roster(){
 const source=path.join(here,'../soul-swarm/data/swarms',config.swarm,'roster.json')
 return new Map(json(source).members.filter(m=>valid(m.name)&&!m.killed&&!['killed','stopped'].includes(m.status)).map(m=>[m.name,m]))
}
if(op==='members'){console.log([...roster().keys()].join(' '));process.exit(0)}
if(op==='bind'){
 const m=roster().get(k),thread=process.env.CODEX_THREAD_ID
 if(!m||m.host!=='external'||m.sessionId===config.ownerSession||!thread||!/^[a-f0-9-]{36}$/i.test(thread))
  fail('仅支持从目标 Codex 窗口绑定本队在册的外部成员')
 const file=path.join(dir,'links.json')
 const links=fs.existsSync(file)?json(file):[]
 if([...config.links,...links].some(x=>x.sessionId===m.sessionId||x.thread===thread))fail('该席位或窗口已有绑定')
 const tmp=file+'.new'
 fs.writeFileSync(tmp,JSON.stringify([...links,{name:k,sessionId:m.sessionId,thread}]),{flag:'wx'})
 fs.renameSync(tmp,file)
 console.log('已绑定 '+k+'，下次收到点名时生效。');process.exit(0)
}
const inbox=()=>json(path.join(dir,'inbox.json'))
function find(){
 const state=inbox()
 if(!state.enabled)fail('通路已关闭')
 const t=state.tickets.find(t=>t.key===k&&t.mode!=='v4')
 if(!t||Date.now()>=t.deadline||roster().get(t.name)?.sessionId!==t.sessionId)
  fail('点名已失效，请勿回复。')
 return t
}
if(op==='redeliver'){
 if(!inbox().enabled||!/^\d+$/.test(k))fail('通路已关闭或序号无效')
 const tmp=path.join(dir,'redeliver.tmp')
 fs.writeFileSync(tmp,JSON.stringify({seq:Number(k),expires:Date.now()+10000}),{flag:'wx'})
 fs.renameSync(tmp,path.join(dir,'redeliver.json'))
 console.log('已请求补送原文，不重复发帖。');process.exit(0)
}
if(op==='inbox'){
 const state=inbox()
 const m=roster().get(k)
 if(!m||m.host!=='external')fail('无有效外部席位')
 console.log(JSON.stringify(state.enabled?state.tickets.filter(t=>t.mode==='poll'&&t.name===k&&t.sessionId===m.sessionId&&Date.now()<t.deadline).map(t=>({key:t.key,seq:t.message.seq})):[]))
 process.exit(0)
}
if(!/^[a-f0-9]{32}$/.test(k||'')||!['read','reply','end','post'].includes(op))fail('需要有效的命令和凭证')
const t=find(), file=path.join(dir,k)
if(op==='read'){
 fs.writeFileSync(file+'.read','1')
 console.log(JSON.stringify({身份:t.name,只读:!!t.readOnly,可点名:t.readOnly?[]:[...roster().keys()].filter(n=>n!==t.name),纠偏:t.steer,讨论材料:t.message}))
}else{
 if(t.readOnly)fail('仅供阅读，不能回复')
 if(!fs.existsSync(file+'.read')||op==='reply'&&!to.length||op==='post'&&to.length)
  fail('请先读消息。reply 后需指定收件人，只读结语用 end，静默发帖用 post。')
 const text=fs.readFileSync(0,'utf8').replace(/^\uFEFF/,'').trim()
 if(text.includes('\ufffd'))fail('请使用 UTF-8')
 const r=validateReply({text,to:to.map(n=>n.replace(/^@/,''))},t.name,roster())
 const tmp=file+'.writing'
 fs.writeFileSync(tmp,JSON.stringify({...r,mode:op}),{flag:'wx'})
 try{find();if(fs.existsSync(file+'.reply'))fail('已提交');fs.renameSync(tmp,file+'.reply')}
 finally{fs.rmSync(tmp,{force:true})}
 console.log('已提交，最终以板报记录为准。')
}
